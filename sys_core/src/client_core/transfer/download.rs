//! 手动下载。探测、调度、断点、校验、发布和回执均由客户端核心持有。
use super::{Progress, Task};
use crate::client_core::api::debug::DebugRequest;
use crate::client_core::{Endpoint, Result};
use crate::upload_planner::{self as planner, Planner, PlannerInput, PlannerNodeConfig, Report};
use futures_util::{stream::FuturesUnordered, StreamExt};
use reqwest::{Client, RequestBuilder, Response};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

struct Session<'a> {
    task: &'a Task,
    client: Client,
    id: String,
}

async fn bounded(mut r: Response, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(b) = r.chunk().await.map_err(|_| "下载响应中断")? {
        if b.len() > max - bytes.len() {
            return Err("下载响应超过上限".into());
        }
        bytes.extend_from_slice(&b);
    }
    Ok(bytes)
}

impl Session<'_> {
    fn auth(&self, r: RequestBuilder) -> RequestBuilder {
        r.header("Token", &self.task.token)
            .header("Device-Id", &self.task.device)
    }

    fn range(&self, base: &str, start: u64, end: u64) -> Result<RequestBuilder> {
        let url = Endpoint::new(base)?.url("file/download")?;
        let t = self.task;
        let source = t.extra["source_device_id"].as_str().unwrap_or("");
        let request = self
            .client
            .get(url)
            .query(&[
                ("path", t.remote.as_str()),
                ("name", &t.name),
                ("device_id", &t.device),
                ("source_device_id", source),
                ("receipt", "1"),
                ("session_id", &self.id),
            ])
            .header("Range", format!("bytes={start}-{end}"))
            .header("Accept-Encoding", "identity");
        Ok(self.auth(request))
    }

    async fn init(&self) -> Result<(u64, u64)> {
        let r = self
            .range(&self.task.base, 0, 0)?
            .header("X-Download-Init", "1")
            .timeout(Duration::from_secs(20))
            .send_logged()
            .await
            .map_err(|_| "下载探测失败")?;
        let history = r
            .headers()
            .get("X-History-ID")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| format!("未建立下载会话 HTTP {}", r.status()))?;
        let range = r
            .headers()
            .get("Content-Range")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if r.status() == 416 && range == "bytes */0" {
            return Ok((history, 0));
        }
        let size = range
            .strip_prefix("bytes 0-0/")
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n > 0)
            .ok_or("文件大小无效")?;
        if r.status() != 206 || r.content_length() != Some(1) || bounded(r, 1).await?.len() != 1 {
            return Err("探测未返回精确 Range".into());
        }
        Ok((history, size))
    }

    async fn receipt(&self, event: &str, size: u64, hash: &str) -> Result<()> {
        let url = Endpoint::new(&self.task.base)?.url("file/download/receipt")?;
        let r = self
            .auth(self.client.post(url))
            .json(&json!({
                "session_id":self.id,"event":event,"size":size,"hash":hash
            }))
            .timeout(Duration::from_secs(if event == "verify" { 300 } else { 8 }))
            .send_logged()
            .await
            .map_err(|_| "下载回执连接失败")?;
        match r.status().as_u16() {
            422 => return Err("文件 BLAKE3 校验不一致".into()),
            409 => return Err("下载会话失效或源文件已变化".into()),
            200 => {}
            code => return Err(format!("下载确认失败 HTTP {code}")),
        }
        let body = bounded(r, 65536).await?;
        if let Ok(text) = std::str::from_utf8(&body) {
            crate::client_core::api::debug::log_text("下载回执", text);
        }
        let v: Value = serde_json::from_slice(&body).map_err(|_| "回执格式错误")?;
        if v["code"] != 200 {
            return Err("下载确认被拒绝".into());
        }
        Ok(())
    }

    async fn identify(&self, base: &str) -> Result<String> {
        let r = self
            .client
            .get(Endpoint::new(base)?.url("ping")?)
            .timeout(Duration::from_secs(4))
            .send_logged()
            .await
            .map_err(|_| "探测失败")?;
        if r.status() != 200 {
            return Err("节点不可用".into());
        }
        let body = bounded(r, 65536).await?;
        if let Ok(text) = std::str::from_utf8(&body) {
            crate::client_core::api::debug::log_text("下载节点探测", text);
        }
        let v: Value = serde_json::from_slice(&body).map_err(|_| "探测失败")?;
        v["data"]["node"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && *s != "unknown")
            .map(str::to_owned)
            .ok_or_else(|| "未知节点".into())
    }

    async fn probe(&self, p: &planner::ProbeTask, primary: &str) -> Result<()> {
        if p.node != "active" && self.identify(&p.url).await? != primary {
            return Err("后端不一致".into());
        }
        if p.kind == planner::ProbeKind::Throughput {
            let req = self
                .client
                .get(Endpoint::new(&p.url)?.url("net/speedtest/download")?)
                .query(&[("bytes", p.bytes)])
                .header("Accept-Encoding", "identity");
            let r = self
                .auth(req)
                .timeout(Duration::from_secs(6))
                .send_logged()
                .await
                .map_err(|_| "测速失败")?;
            if r.status() != 200
                || r.content_length() != Some(p.bytes)
                || bounded(r, p.bytes as usize).await?.len() as u64 != p.bytes
            {
                return Err("测速响应不完整".into());
            }
        }
        Ok(())
    }

    async fn fetch(
        &self,
        job: planner::Task,
        total: u64,
        primary: &str,
    ) -> Result<(Report, Option<(u64, Vec<u8>)>)> {
        let start = Instant::now();
        let ms = || (start.elapsed().as_millis() as u64).max(1);
        match job {
            planner::Task::Probe(p) => {
                let ok = self.probe(&p, primary).await.is_ok();
                let report = if ok {
                    Report::ProbeOk {
                        node: p.node,
                        kind: p.kind,
                        bytes: p.bytes,
                        elapsed_ms: ms(),
                        backend_node: primary.into(),
                    }
                } else {
                    Report::ProbeFailed {
                        node: p.node,
                        kind: p.kind,
                        bytes: 0,
                        elapsed_ms: ms(),
                    }
                };
                Ok((report, None))
            }
            planner::Task::Chunk(c) => {
                let seq = c.seq;
                let end = c.offset + c.bytes - 1;
                let r = match self
                    .range(&c.url, c.offset, end)?
                    .timeout(Duration::from_millis(c.timeout_ms))
                    .send_logged()
                    .await
                {
                    Ok(r) => r,
                    Err(_) => return Ok((Report::ChunkCongested { seq }, None)),
                };
                if r.status().is_server_error() {
                    return Ok((Report::ChunkUnavailable { seq }, None));
                }
                if r.status() != 206
                    || r.headers()
                        .get("Content-Range")
                        .and_then(|x| x.to_str().ok())
                        != Some(format!("bytes {}-{end}/{total}", c.offset).as_str())
                    || r.content_length() != Some(c.bytes)
                {
                    return Ok((Report::ChunkDataError { seq }, None));
                }
                match bounded(r, c.bytes as usize).await {
                    Ok(data) if data.len() as u64 == c.bytes => Ok((
                        Report::ChunkOk {
                            seq,
                            bytes: c.bytes,
                            elapsed_ms: ms(),
                        },
                        Some((c.offset, data)),
                    )),
                    _ => Ok((Report::ChunkCongested { seq }, None)),
                }
            }
            _ => Err("下载调度状态异常".into()),
        }
    }

    async fn transfer(&self, target: &mut Partial, total: u64, progress: &Progress) -> Result<()> {
        let mut done = target.prefix;
        progress(done, total);
        if done == total {
            return Ok(());
        }
        let base = self.task.base.trim_end_matches('/');
        let mut nodes = vec![PlannerNodeConfig {
            id: "active".into(),
            url: base.into(),
            parent: None,
        }];
        let mut primary = String::from("active");
        if total > 1024 * 1024 && !self.task.nodes.is_empty() {
            if let Ok(identity) = self.identify(base).await {
                primary = identity;
                // 核心统一用 active 指代当前入口，保留该入口与其他节点的带宽父链。
                let active = self
                    .task
                    .nodes
                    .iter()
                    .find(|n| n.url.trim_end_matches('/') == base);
                nodes[0].parent = active.and_then(|n| n.parent.clone());
                for n in &self.task.nodes {
                    if Endpoint::new(&n.url).is_ok()
                        && !nodes.iter().any(|p| {
                            p.id == n.id
                                || p.url.trim_end_matches('/') == n.url.trim_end_matches('/')
                        })
                    {
                        let mut node = n.clone();
                        if active.is_some_and(|a| node.parent.as_deref() == Some(a.id.as_str())) {
                            node.parent = Some("active".into());
                        }
                        nodes.push(node);
                    }
                }
            }
        }
        let mut planner = Planner::new(PlannerInput {
            total_size: total,
            main_node: "active".into(),
            nodes,
            now_ms: 0,
            state: Default::default(),
            adjust_cooldown_ms: planner::ADJUST_COOLDOWN_MS,
            weight_exponent: planner::DEFAULT_WEIGHT_EXPONENT,
        })?;
        planner.begin_transfer(&self.id, &[(done, total)]);
        let mut pending = FuturesUnordered::new();
        let mut last = Instant::now();
        loop {
            while pending.len() < 8 {
                match planner.next_task() {
                    job @ (planner::Task::Chunk(_) | planner::Task::Probe(_)) => {
                        pending.push(self.fetch(job, total, &primary))
                    }
                    planner::Task::Wait => break,
                    planner::Task::Recover { after_ms } => {
                        if !pending.is_empty() {
                            break;
                        }
                        if last.elapsed() > Duration::from_secs(120) {
                            return Err("所有下载节点暂时不可用".into());
                        }
                        tokio::time::sleep(Duration::from_millis(after_ms.max(10))).await;
                    }
                    planner::Task::Failed { reason } => return Err(reason),
                    planner::Task::Reinit => return Err("下载会话已失效".into()),
                    planner::Task::Done => {
                        return if target.prefix == total {
                            Ok(())
                        } else {
                            Err("未完整接收文件".into())
                        }
                    }
                }
            }
            let (report, data) = pending.next().await.ok_or("下载调度无可用节点")??;
            if let (Report::ChunkOk { seq, .. }, Some((offset, bytes))) = (&report, data) {
                if !planner.is_chunk_inflight(*seq) {
                    continue;
                }
                target
                    .write(offset, &bytes)
                    .map_err(|_| "写入下载文件失败")?;
                done += bytes.len() as u64;
                progress(done, total);
                last = Instant::now();
            }
            planner.report(report);
        }
    }
}

// 只把已连续写入的前缀作为断点，崩溃或暂停后重新调度剩余区间。
// 临时名使用任务摘要，不能由远端文件名修改目录。
struct Partial {
    file: File,
    checkpoint: File,
    prefix: u64,
    waiting: BTreeMap<u64, u64>,
}
fn paths(task: &Task) -> (PathBuf, PathBuf) {
    let tag = blake3::hash(task.id.as_bytes()).to_hex();
    let path = Path::new(&task.path);
    (
        path.with_file_name(format!(".{tag}.part")),
        path.with_file_name(format!(".{tag}.offset")),
    )
}
pub(super) fn cleanup(task: &Task) {
    if Path::new(&task.path).file_name().is_none() {
        return;
    }
    let (part, state) = paths(task);
    let _ = fs::remove_file(part);
    let _ = fs::remove_file(state);
}
impl Partial {
    fn open(part: &Path, state: &Path, total: u64) -> std::io::Result<Self> {
        let open = |path: &Path| {
            let mut opts = OpenOptions::new();
            opts.read(true).write(true).create(true).truncate(false);
            #[cfg(target_os = "android")]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.custom_flags(libc::O_NOFOLLOW).mode(0o600);
            }
            opts.open(path)
        };
        let file = open(part)?;
        let mut checkpoint = open(state)?;
        let mut data = [0u8; 16];
        let mut prefix = 0;
        if file.metadata()?.len() == total
            && std::io::Read::read_exact(&mut checkpoint, &mut data).is_ok()
        {
            let first = u64::from_le_bytes(data[..8].try_into().unwrap());
            let check = u64::from_le_bytes(data[8..].try_into().unwrap());
            if first <= total && check == !first {
                prefix = first;
            }
        }
        checkpoint.set_len(0)?;
        file.set_len(total)?;
        let mut output = Self {
            file,
            checkpoint,
            prefix,
            waiting: BTreeMap::new(),
        };
        output.save()?;
        Ok(output)
    }
    fn save(&mut self) -> std::io::Result<()> {
        self.checkpoint.rewind()?;
        self.checkpoint.write_all(&self.prefix.to_le_bytes())?;
        self.checkpoint.write_all(&(!self.prefix).to_le_bytes())
    }
    fn write(&mut self, offset: u64, data: &[u8]) -> std::io::Result<()> {
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.write_all(data)?;
        self.waiting.insert(offset, offset + data.len() as u64);
        if self.prefix == offset {
            while let Some(next) = self.waiting.remove(&self.prefix) {
                self.prefix = next;
            }
            self.save()?;
        }
        Ok(())
    }
}

pub(super) async fn run(task: &Task, progress: Progress) -> Result<Value> {
    execute(task, progress, |from, to| fs::rename(from, to)).await
}

/// 桌面端自行管理暂停和取消，只借用核心的单文件执行器，不进入持久化队列。
/// nodes 必须由宿主从当前服务器的可信入口中选取，执行器还会核对后端身份。
pub async fn download_once(
    client: &crate::client_core::api::client::ApiClient,
    dest: &Path,
    remote: &str,
    name: &str,
    nodes: Vec<PlannerNodeConfig>,
    progress: crate::upload::ProgressFn,
) -> Result<()> {
    if dest.try_exists().map_err(|_| "无法检查保存位置")? {
        return Err("保存位置已有同名文件，请另选名称".into());
    }
    let (token, device) = client.download_identity();
    let task = Task {
        id: uuid::Uuid::new_v4().to_string(),
        path: dest.to_str().ok_or("保存路径无法编码")?.into(),
        base: Endpoint::new(client.server_url())?.0,
        token: token.into(),
        device: device.into(),
        remote: remote.into(),
        name: name.into(),
        nodes,
        ..Task::default()
    };
    // 与可恢复队列不同，单次任务取消后不会复用暂存文件。
    struct Temporary<'a>(&'a Task);
    impl Drop for Temporary<'_> {
        fn drop(&mut self) {
            cleanup(self.0);
        }
    }
    let _guard = Temporary(&task);
    let report = std::sync::Arc::new(move |done: u64, total: u64| {
        progress(done as i64, total as i64);
    });
    execute(&task, report, publish_new).await.map(|_| ())
}

// 用户选择保存路径之后，其他程序仍可能创建同名文件，发布时须原子地拒绝覆盖。
#[cfg(windows)]
fn publish_new(source: &Path, dest: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileW(source: *const u16, dest: *const u16) -> i32;
    }
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (from, to) = (wide(source), wide(dest));
    // SAFETY: 两个缓冲区均以零结尾，调用期间保持有效；MoveFileW 不覆盖既有文件。
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn publish_new(source: &Path, dest: &Path) -> std::io::Result<()> {
    // 临时文件与目标同目录，离开执行器时由 Temporary 清理临时名。
    fs::hard_link(source, dest)
}

async fn execute(
    task: &Task,
    progress: Progress,
    publish: fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<Value> {
    let path = Path::new(&task.path);
    if !path.is_absolute()
        || path.file_name().is_none()
        || task.name.is_empty()
        || task.name.contains(['/', '\\', '\0'])
        || matches!(task.name.as_str(), "." | "..")
    {
        return Err("下载路径无效".into());
    }
    let client = Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "网络初始化失败")?;
    let session = Session {
        task,
        client,
        id: uuid::Uuid::new_v4().to_string(),
    };
    let (history, total) = session.init().await?;
    let (part, state) = paths(task);
    let prepared = async {
        if task.total != 0 && task.total != total {
            return Err("文件大小已变化，请刷新列表".into());
        }
        fs::create_dir_all(path.parent().ok_or("目标目录无效")?).map_err(|_| "创建下载目录失败")?;
        let mut output =
            Partial::open(&part, &state, total).map_err(|_| "预分配失败，请检查存储空间与权限")?;
        session.transfer(&mut output, total, &progress).await?;
        output.file.sync_all().map_err(|_| "下载内容落盘失败")?;
        drop(output);
        let source = part.clone();
        let hash = tokio::task::spawn_blocking(move || crate::upload::file_blake3_hex(&source))
            .await
            .map_err(|_| "校验任务中断")?
            .map_err(|_| "计算 BLAKE3 失败")?;
        if !task.hash.is_empty() && !hash.eq_ignore_ascii_case(&task.hash) {
            return Err("文件 BLAKE3 校验不一致".into());
        }
        session.receipt("verify", total, &hash).await?;
        publish(&part, path).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => "保存位置已有同名文件，请另选名称",
            _ => "文件发布失败",
        })?;
        let _ = fs::remove_file(&state);
        Ok::<_, String>(hash)
    }
    .await;
    let hash = match prepared {
        Ok(hash) => hash,
        Err(e) => {
            if e.contains("BLAKE3") || e.contains("已变化") {
                cleanup(task);
            }
            let _ = session.receipt("failed", total, "").await;
            return Err(e);
        }
    };
    for attempt in 1..=3 {
        if session.receipt("completed", total, &hash).await.is_ok() {
            return Ok(json!({"history_id":history,"hash":hash,"path":task.path,"size":total}));
        }
        tokio::time::sleep(Duration::from_millis(300 * attempt)).await;
    }
    Err("文件已保存，服务端未确认完成".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resume_only_contiguous_prefix() {
        let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let state = base.with_extension("offset");
        let mut part = Partial::open(&base, &state, 9).unwrap();
        part.write(6, b"ghi").unwrap();
        part.write(0, b"abc").unwrap();
        drop(part);
        let mut part = Partial::open(&base, &state, 9).unwrap();
        assert_eq!(part.prefix, 3);
        part.write(6, b"ghi").unwrap();
        part.write(3, b"def").unwrap();
        assert_eq!(part.prefix, 9);
        drop(part);
        assert_eq!(fs::read(&base).unwrap(), b"abcdefghi");
        fs::write(&state, [255; 16]).unwrap();
        assert_eq!(Partial::open(&base, &state, 9).unwrap().prefix, 0);
        fs::remove_file(base).unwrap();
        fs::remove_file(state).unwrap();
    }
}

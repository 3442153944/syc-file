// upload_worker.rs
// 职责：同步场景的文件上传 worker 池。
// 只做调度：从 channel 取任务 → 分片上传（目标已存在时由服务端 init 决定秒传/拒绝，
// 不在客户端先删旧文件）→ 上报 file_changed。
// 哈希统一用 blake3（与 chunked_uploader / file_lib 一致），base_store 存 blake3 hex。
use crate::api::{
    client::NODE_SWITCHED,
    sync::{api as sync_api, params::NotifyParams},
};
use crate::chunked_uploader::{self, UploadOptions};
use crate::config::SharedSyncConfig;
use parking_lot::Mutex;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::AppHandle;
use tokio::sync::mpsc;

/// 一次上传任务
#[derive(Debug)]
pub struct UploadTask {
    pub local_path: PathBuf,
    pub remote_dir: String,
    pub folder_id: u64,
    pub relative_path: String,
    /// create / modify（空串回退 "modify" 兼容旧调用方）
    pub action: String,
}

/// 正在上传的本地路径。
static UPLOADING: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

/// 持有期间该路径算「上传中」，drop 时自动登出。
struct UploadGuard(PathBuf);

impl UploadGuard {
    /// 该路径已在上传中返回 None。
    fn acquire(path: &PathBuf) -> Option<Self> {
        UPLOADING
            .get_or_init(|| Mutex::new(HashSet::new()))
            .lock()
            .insert(path.clone())
            .then(|| UploadGuard(path.clone()))
    }
}

impl Drop for UploadGuard {
    fn drop(&mut self) {
        if let Some(set) = UPLOADING.get() {
            set.lock().remove(&self.0);
        }
    }
}

pub fn start_upload_workers(
    worker_count: usize,
    config: SharedSyncConfig,
    app: AppHandle,
) -> mpsc::Sender<UploadTask> {
    let (tx, rx) = mpsc::channel::<UploadTask>(256);
    let rx = std::sync::Arc::new(tokio::sync::Mutex::new(rx));

    for _ in 0..worker_count {
        let rx = rx.clone();
        let config = config.clone();
        let app = app.clone();
        tokio::spawn(async move {
            loop {
                let task = { rx.lock().await.recv().await };
                match task {
                    None => break,
                    Some(t) => {
                        // 启动时「首次全量同步」和 WS 连上后的追赶会把同一个文件各入队一次，
                        // 同一路径不并发上传：等前一个传完再来，此时基线已更新，重复任务会被
                        // 回声抑制直接跳过；而传输途中又被改动的文件仍会照常重传。
                        let _guard = loop {
                            match UploadGuard::acquire(&t.local_path) {
                                Some(g) => break g,
                                None => tokio::time::sleep(Duration::from_millis(300)).await,
                            }
                        };
                        upload_file(t, &config, &app).await
                    }
                }
            }
        });
    }
    tx
}

async fn upload_file(task: UploadTask, config: &SharedSyncConfig, app: &AppHandle) {
    let path_str = task.local_path.to_string_lossy().to_string();

    let (mut client, device_id) = {
        let cfg = config.read();
        if cfg.server_url.is_empty() || cfg.token.is_empty() {
            return;
        }
        (
            crate::api::new_client(&cfg.server_url, &cfg.token, &cfg.device_id),
            cfg.device_id.clone(),
        )
    };

    let file_name = match task.local_path.file_name() {
        Some(n) => n.to_string_lossy().to_string(),
        None => return,
    };

    // 回声抑制：当前内容与基线一致 → 多半是本机刚从服务端下载/发布的文件被
    // watcher 抓到，原样回传只会让服务端再派发一圈（乒乓循环）。直接跳过。
    if let Some(base) = crate::base_store::get(task.folder_id, &task.relative_path) {
        if let Ok(cur) = chunked_uploader::file_blake3_hex(&task.local_path) {
            if cur == base.hash {
                crate::logger::debug(
                    "upload",
                    format!("内容与基线一致，跳过回传: {}", task.relative_path),
                );
                return;
            }
        }
    }

    emit_progress(app, &path_str, "uploading", None);

    // 不再先删远端旧文件：base 丢失/被清时会把早就同步过的文件误判成本地新文件，
    // 这里如果照旧先删除服务端正确内容再重传，重传一失败就是真实数据丢失。服务端
    // init 本来就会处理"内容相同"（同路径+同大小+同哈希直接秒传成功，不必真删重传），
    // 真冲突（同名不同内容）会被拒绝，交给上层冲突协议处理，好过静默删掉对方的数据。

    // 分片上传（blake3 + merkle + 乱序并发 + 断点续传 + 秒传 + SessionGone 重试一次）
    // 覆盖式上传带上本机已知的基线：服务端据此区分「基于最新版本的修改（含离线编辑）」和「与其它设备分叉」，
    // 前者快进为新版本，后者转入冲突待办——本地副本隔离到 .syncpending，由用户选保留哪个。
    let base_for_cas = crate::base_store::get(task.folder_id, &task.relative_path)
        .map(|b| b.hash)
        .unwrap_or_default();
    let options = UploadOptions::new(device_id.clone()).with_sync_base(base_for_cas);
    let on_progress: chunked_uploader::ProgressFn = Arc::new(|_, _| {});

    // 上传中途被切了节点时重来一次：那个错误是客户端自己掐的（见 net.rs 的世代号），
    // 不是服务端的问题。两个节点打的是同一台后端，upload_id 还在，分片上传本来就带
    // 断点续传，换成新节点的 client 重跑会从已传完的分片之后接着传，不必整文件重来。
    let mut retried = false;
    let complete = loop {
        let on_progress: chunked_uploader::ProgressFn = on_progress.clone();
        match chunked_uploader::upload(
            &client,
            &task.local_path,
            &task.remote_dir,
            &options,
            on_progress,
            config,
        )
        .await
        {
            Ok(d) => break d,
            Err(e) if !retried && e.contains(NODE_SWITCHED) => {
                retried = true;
                crate::logger::warn(
                    "upload",
                    format!("节点已切换，改用新节点续传: {}", path_str),
                );
                let cfg = config.read();
                client = crate::api::new_client(&cfg.server_url, &cfg.token, &cfg.device_id);
            }
            Err(e) if e.contains(chunked_uploader::SYNC_CONFLICT) => {
                // 服务端已登记冲突待办并经 WS 通知本机隔离本地副本，这里不重试
                crate::logger::warn("upload", format!("与服务端版本冲突，已转入冲突待办: {}", path_str));
                emit_progress(app, &path_str, "error", Some("与服务端版本冲突，请在冲突待办中选择保留哪个版本".into()));
                return;
            }
            Err(e) => {
                crate::logger::error("upload", format!("上传失败 {}: {}", path_str, e));
                emit_progress(app, &path_str, "error", Some(e));
                return;
            }
        }
    };

    let file_hash = complete.file_hash.clone();
    let file_size = complete.file_size;

    // 上报 file_changed（带 base_hash 供服务端 CAS）
    let mtime = task
        .local_path
        .metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);

    let folder_id = task.folder_id;
    let rel = task.relative_path.clone();
    let base_hash = crate::base_store::get(folder_id, &rel).map(|b| b.hash);
    let action = if task.action.is_empty() {
        "modify"
    } else {
        &task.action
    };

    sync_api::notify(
        &client,
        NotifyParams {
            device_id,
            folder_id,
            relative_path: rel.clone(),
            file_name,
            action: action.into(),
            file_size: Some(file_size),
            file_hash: Some(file_hash.clone()),
            base_hash,
            is_dir: false,
            mtime,
        },
    )
    .await
    .ok();

    // 上传被接受后，trunk hash 即为本次内容；更新基线（若实际冲突，conflict 处理会再纠正）。
    crate::base_store::set_with_file(folder_id, &rel, &file_hash, &task.local_path);
    crate::logger::info(
        "upload",
        format!("已上传并上报: {} ({} bytes)", rel, file_size),
    );

    emit_progress(app, &path_str, "done", None);
}

fn emit_progress(_app: &AppHandle, path: &str, status: &str, error: Option<String>) {
    // 同步引擎的上传进度记进统一的传输状态（transfers.rs），窗口销毁重建后仍能看到
    crate::transfers::sync_upload_progress(path, status, error);
}

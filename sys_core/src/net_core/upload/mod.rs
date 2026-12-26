// 上传编排（协议 v2：字节区间流式上传）。
//
// 流程：算整文件 blake3 → 流式 init（服务端返回缺失字节区间）→ 多路径按区间传输
// （长度按链路实时测速自适应）→ complete（服务端整文件哈希校验）→ 校验失败时按块修复。
//
// 所有端共用这一套核心：桌面进程内直接调用，Android 走 JNI、鸿蒙走 NAPI 的同一桥接。
// 调度器 `upload_planner` 只做决策（DRR/AIMD/探测/退避），本模块负责把任务变成 tokio
// 任务、把结果喂回调度器，并处理会话过期（404 → 重新 init → resume）。
//
// 进度：字节级，基线取 init 返回的 received_bytes，之后每个成功段累加。
// 取消：调用方取消 upload future 即停止等待与派发；在途段随之取消。
// 慢段：超过 planner 给的期限 → ChunkSlow（链路通但慢，降窗/退避/重排，不移出池）。
// 断链：连接失败/5xx → ChunkUnavailable（移出池、退避重连、重排该链路在途段）。
// 修复：complete 422 verify_failed → 按 1MiB 块把期望哈希发给 /upload/verify，
// 服务端剔除坏区间，客户端只重传这些范围（最多 3 轮）。
//
// 哈希：整文件 blake3 由 `file_blake3_hex` 计算（mmap + rayon 分块并行），
// 与服务端/其它端逐字节一致；不再需要叶子/Merkle 树。
pub mod bridge;
mod bridge_ffi;
mod executor;
mod host;
mod logging;
pub mod protocol;
mod session;
mod stream_session;
mod streamed;

pub use crate::file_core::file::file_blake3_hex;
pub use bridge_ffi::{
    fc_upload_body_free, fc_upload_bridge_version, fc_upload_cancel, fc_upload_poll,
    fc_upload_reply, fc_upload_start, fc_upload_take_body,
};
pub use host::{
    Client, HostFuture, PlannerSettings, RequestBody, Response, UploadHost, UploadRequest,
};
use std::path::Path;
use std::sync::Arc;

/// 进度回调类型：`(已发送字节, 总字节)`。Arc 以便多 task 共享。
pub type ProgressFn = Arc<dyn Fn(i64, i64) + Send + Sync + 'static>;

#[derive(Clone)]
pub struct UploadOptions {
    /// 预留：段长现在由调度器按链路实时测速决定（64KiB~8MiB），该字段仅用于兼容桥接参数。
    pub chunk_size: Option<usize>,
    /// 预留：并发由 planner 的 per-node AIMD 窗口决定，该字段仅用于兼容桥接参数。
    pub concurrency: Option<usize>,
    /// 本机设备 id，服务端派发同步任务时排除源设备。
    pub device_id: Arc<str>,
    /// 目标同名时的策略：空/"reject" = 报错（默认，同步链路必须用这个），
    /// "timestamp" = 服务端自动给文件名加时间戳区分（发布 APK 这类同名是常态的场景）。
    pub on_conflict: Arc<str>,
    /// 同步链路的覆盖式上传：Some(base_hash) 表示带基线上传（"" = 本机没有基线），
    /// 服务端目标已存在时据此判断是快进还是与其它设备分叉；None = 普通上传。
    pub sync_base: Option<Arc<str>>,
    /// 粘贴快传：init 带 quick_share=true（服务端自算目标路径、按快传配额预检），
    /// complete 返回分享记录（QuickShareCompleteData）而非文件记录。
    pub quick_share: bool,
}

/// init 被服务端以版本冲突拒绝时，错误信息里带的标记。服务端已把冲突登记为待办并通知本机隔离本地副本，
/// 调用方见到它不要当普通失败重试。
pub const SYNC_CONFLICT: &str = "同步冲突";

impl UploadOptions {
    pub fn new(device_id: impl Into<String>) -> Self {
        UploadOptions {
            chunk_size: None,
            concurrency: None,
            device_id: Arc::from(device_id.into().into_boxed_str()),
            on_conflict: Arc::from(""),
            sync_base: None,
            quick_share: false,
        }
    }

    /// 标记为同步链路的覆盖式上传，并带上本机已知的基线 hash（没有基线传空串）。
    pub fn with_sync_base(mut self, base_hash: impl AsRef<str>) -> Self {
        self.sync_base = Some(Arc::from(base_hash.as_ref()));
        self
    }

    /// 粘贴快传模式：complete 返回分享记录，目标路径/配额由服务端按 quick_share 规则处理。
    pub fn with_quick_share(mut self) -> Self {
        self.quick_share = true;
        self
    }

    /// 同名自动加时间戳（不影响其它字段）。
    pub fn with_timestamp_on_conflict(mut self) -> Self {
        self.on_conflict = Arc::from("timestamp");
        self
    }
}

impl Default for UploadOptions {
    fn default() -> Self {
        Self::new("")
    }
}

/// 上传整份文件。
/// `on_progress(sent_bytes, total_bytes)` 在 init 后及每段成功后回调。
/// `config` 提供节点池 / 激活节点 / planner 持久化状态。
pub async fn upload(
    client: &Client,
    file: &Path,
    remote_dir: &str,
    options: &UploadOptions,
    on_progress: ProgressFn,
    config: &PlannerSettings,
) -> Result<protocol::UploadCompleteData, String> {
    let v = upload_inner(client, file, remote_dir, options, on_progress, config).await?;
    serde_json::from_value(v).map_err(|e| format!("解析上传结果失败: {}", e))
}

/// 粘贴快传上传：与 upload() 同一条多路径管道，complete 返回分享记录
/// （服务端 finalizeShareLink 的 data 原样，与旧单发快传接口形状一致）。
pub async fn quick_share_upload(
    client: &Client,
    file: &Path,
    remote_dir: &str,
    options: &UploadOptions,
    on_progress: ProgressFn,
    config: &PlannerSettings,
) -> Result<protocol::QuickShareCompleteData, String> {
    quick_share_upload_with_entry(
        client, file, remote_dir, options, on_progress, config, || Ok(String::new()),
    ).await
}

/// 上传结束后再读取首选分享入口，不改变分片使用的会话快照。
pub async fn quick_share_upload_with_entry(
    client: &Client,
    file: &Path,
    remote_dir: &str,
    options: &UploadOptions,
    on_progress: ProgressFn,
    config: &PlannerSettings,
    preferred_entry: impl FnOnce() -> Result<String, String>,
) -> Result<protocol::QuickShareCompleteData, String> {
    let session_client = client.for_upload_session();
    let v = upload_inner(
        &session_client,
        file,
        remote_dir,
        options,
        on_progress,
        config,
    )
    .await?;
    let mut data: protocol::QuickShareCompleteData =
        serde_json::from_value(v).map_err(|e| format!("解析分享结果失败: {}", e))?;
    if data.entry_candidates.is_empty() {
        data.entry_candidates
            .push(session_client.server_url().to_string());
    }
    order_share_entries(&mut data.entry_candidates, &preferred_entry()?);
    for base in &data.entry_candidates {
        let url = format!("{}{}", base.trim_end_matches('/'), data.url_path);
        if session_client.probe_share_url(&url).await.is_ok() {
            data.entry_url = base.trim_end_matches('/').to_string();
            return Ok(data);
        }
    }
    Err("文件已完成，但所有分享入口均不可下载；未复制失效链接".into())
}

fn order_share_entries(entries: &mut Vec<String>, selected: &str) {
    entries.sort_by_key(|url| !url.starts_with("https://"));
    let preferred = selected.trim_end_matches('/');
    if !preferred.is_empty() {
        entries.retain(|base| base.trim_end_matches('/') != preferred);
        entries.insert(0, preferred.to_owned());
    }
}

#[test]
fn selected_entry_precedes_https_fallbacks() {
    let mut entries = vec!["http://lan/".into(), "https://relay".into()];
    order_share_entries(&mut entries, "");
    assert_eq!(entries, ["https://relay", "http://lan/"]);
    order_share_entries(&mut entries, "http://lan");
    assert_eq!(entries, ["http://lan", "https://relay"]);
    order_share_entries(&mut entries, "http://new/");
    assert_eq!(entries, ["http://new", "https://relay", "http://lan"]);
}

/// upload() / quick_share_upload() 共用主流程，返回 complete 响应的原始 JSON。
async fn upload_inner(
    client: &Client,
    file: &Path,
    remote_dir: &str,
    options: &UploadOptions,
    on_progress: ProgressFn,
    config: &PlannerSettings,
) -> Result<serde_json::Value, String> {
    streamed::run(client, file, remote_dir, options, on_progress, config).await
}

// api/file/api.rs
// 职责：文件相关 API 调用封装。
// 每个函数只做：组装参数 + 调用 ApiClient，不包含业务逻辑。
use super::{params::*, response::*};
use crate::client_core::api::{
    client::{ApiClient, ApiResponse},
    routes,
};
use std::collections::HashMap;

pub async fn get_available_disks(
    client: &ApiClient,
    params: AvailableDisksParams,
) -> Result<ApiResponse<AvailableDisksData>, String> {
    client.post(routes::FILE_AVAILABLE_DISKS, &params).await
}

pub async fn traverse_directory(
    client: &ApiClient,
    params: TraverseDirectoryParams,
) -> Result<ApiResponse<TraverseDirectoryData>, String> {
    client.post(routes::FILE_TRAVERSE_DIRECTORY, &params).await
}

/// 构建完整下载 URL（token 放 query string，供 reqwest/Range 直接使用）
pub fn build_download_url(client: &ApiClient, params: &DownloadParams) -> String {
    let mut map = HashMap::new();
    map.insert("path", params.path.clone());
    map.insert("name", params.name.clone());
    if !params.device_id.is_empty() {
        map.insert("device_id", params.device_id.clone());
    }
    client.build_url_with_token(routes::FILE_DOWNLOAD, map)
}

/// 构建缩略图 URL（token / device_id 由 build_url_with_token 补上，供 <img> 直接使用）。
/// width 服务端只认 128/256/512；version 传文件大小即可作缓存版本号，内容变了 URL 就变，
/// 缩略图响应带 1 天缓存期，不带版本号的话文件刚被改动的一天内会一直看到旧图。
pub fn build_thumbnail_url(
    client: &ApiClient,
    path: &str,
    name: &str,
    width: u32,
    version: u64,
) -> String {
    let mut map = HashMap::new();
    map.insert("path", path.to_string());
    map.insert("name", name.to_string());
    map.insert("w", width.to_string());
    if version > 0 {
        map.insert("v", version.to_string());
    }
    client.build_url_with_token(routes::FILE_THUMBNAIL, map)
}

/// 删除远端文件（文件管理用 + 同步场景 delete-before-upload）
pub async fn delete_file(
    client: &ApiClient,
    params: DeleteFileParams,
) -> Result<ApiResponse<serde_json::Value>, String> {
    client.post(routes::FILE_DELETE, &params).await
}

pub async fn get_download_history(
    client: &ApiClient,
    params: DownloadHistoryParams,
) -> Result<ApiResponse<DownloadHistoryData>, String> {
    client.post(routes::FILE_DOWNLOAD_HISTORY, &params).await
}

pub async fn delete_download_history(
    client: &ApiClient,
    params: DeleteDownloadHistoryParams,
) -> Result<ApiResponse<serde_json::Value>, String> {
    client
        .post(routes::FILE_DELETE_DOWNLOAD_HISTORY, &params)
        .await
}

// ==================== 分片上传 ====================

/// 初始化分片上传：提交描述信息，返回 upload_id + 缺失分片（instant=true 为秒传已完成）。
pub async fn upload_init(
    client: &ApiClient,
    params: UploadInitParams,
) -> Result<ApiResponse<UploadInitData>, String> {
    client.post(routes::FILE_UPLOAD_INIT, &params).await
}

/// 上传单个分片：query 带 upload_id+index，body 是分片裸字节。
///
/// 返回原始 `ApiResponse` 由上层按业务码区分：
/// - `code == 200` → 该片成功
/// - `code == 422` → ChunkVerifyException（分片校验失败，需重传该片）
/// - `code == 404` → SessionGoneException（会话过期，需重新 init）
pub async fn upload_chunk(
    client: &ApiClient,
    upload_id: &str,
    index: i32,
    data: Vec<u8>,
) -> Result<ApiResponse<UploadChunkData>, String> {
    let index_str = index.to_string();
    let params: [(&str, &str); 2] = [("upload_id", upload_id), ("index", index_str.as_str())];
    client
        .post_raw_bytes(routes::FILE_UPLOAD_CHUNK, &params, data)
        .await
}

/// 上传单个分片到**指定节点入口**（多路径上传：task.url 指向的节点，可能不是激活节点）。
/// `timeout_ms` 是 per-request 超时（planner 按链路质量动态给），覆盖 client 默认 60s。
/// 业务码语义同 `upload_chunk`。
pub async fn upload_chunk_to(
    client: &ApiClient,
    node_url: &str,
    upload_id: &str,
    index: i32,
    data: Vec<u8>,
    timeout_ms: u64,
    attempt_id: &str,
) -> Result<ApiResponse<UploadChunkData>, String> {
    let index_str = index.to_string();
    let params: [(&str, &str); 3] = [("upload_id", upload_id), ("index", index_str.as_str()), ("attempt_id", attempt_id)];
    client
        .post_bytes_to(
            node_url,
            routes::FILE_UPLOAD_CHUNK,
            &params,
            data,
            Some(std::time::Duration::from_millis(timeout_ms)),
        )
        .await
}

/// 完成分片上传：收齐后触发服务端校验落盘。
/// complete 的 data 形状按上传模式不同：普通上传是文件记录，快传是分享记录——
/// 调用方以类型参数指明解析目标（T 只影响 data 段的反序列化）。
pub async fn upload_complete<T: serde::de::DeserializeOwned>(
    client: &ApiClient,
    params: UploadCompleteParams,
) -> Result<ApiResponse<T>, String> {
    client.post(routes::FILE_UPLOAD_COMPLETE, &params).await
}

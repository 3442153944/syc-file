// api/file/params.rs
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct AvailableDisksParams {
    pub disk_path: String,
    pub detailed: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TraverseDirectoryParams {
    pub path: String,
    pub page: i32,
    pub page_size: i32,
}

/// 下载参数，token 由 ApiClient.build_url_with_token 拼入 query
#[derive(Debug)]
pub struct DownloadParams {
    pub path: String,
    pub name: String,
    pub device_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DownloadHistoryParams {
    #[serde(rename = "pageNum")]
    pub page_num: i32,
    #[serde(rename = "pageSize")]
    pub page_size: i32,
}

// ==================== 分片上传 ====================

/// 旧分片协议（WebView 端上传路径用）。Rust 核心上传已切到 v2 流式（byte range + 整文件
/// 哈希）；服务端保留旧分片路径，WebView 这条链路暂不动，后续随 TS 上传器一起迁移。
#[derive(Debug, Serialize, Deserialize)]
pub struct UploadInitParams {
    pub path: String,
    pub name: String,
    #[serde(rename = "total_size")]
    pub total_size: i64,
    #[serde(rename = "chunk_size")]
    pub chunk_size: i64,
    #[serde(rename = "chunk_count")]
    pub chunk_count: i32,
    #[serde(rename = "merkle_root")]
    pub merkle_root: String,
    #[serde(rename = "file_hash")]
    pub file_hash: String,
    #[serde(rename = "leaf_hashes")]
    pub leaf_hashes: Vec<String>,
    #[serde(rename = "device_id", default)]
    pub device_id: String,
    #[serde(rename = "on_conflict", default, skip_serializing_if = "String::is_empty")]
    pub on_conflict: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sync: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base_hash: String,
    #[serde(
        rename = "quick_share",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub quick_share: bool,
}

/// 分片上传完成。
pub use sys_core::upload::protocol::UploadCompleteParams;

#[derive(Debug, Serialize, Deserialize)]
pub struct DeleteDownloadHistoryParams {
    pub ids: Vec<i64>,
}

/// 删除远端文件参数（文件管理用）
#[derive(Debug, Serialize, Deserialize)]
pub struct DeleteFileParams {
    pub path: String,
    pub name: String,
}

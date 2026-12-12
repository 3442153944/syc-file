use serde::{Deserialize, Serialize};

/// 上传协议 v2：init 只带整文件哈希，服务端按字节区间收片。
#[derive(Debug, Serialize, Deserialize)]
pub struct StreamInitParams {
    pub path: String,
    pub name: String,
    #[serde(rename = "total_size")]
    pub total_size: i64,
    /// 整文件 blake3 hex（秒传/去重键，complete 校验基准）
    #[serde(rename = "file_hash")]
    pub file_hash: String,
    #[serde(rename = "device_id")]
    #[serde(default)]
    pub device_id: String,
    /// 目标同名时的策略：""/"reject"=报错（默认），"timestamp"=服务端自动加时间戳
    #[serde(rename = "on_conflict")]
    #[serde(default)]
    #[serde(skip_serializing_if = "String::is_empty")]
    pub on_conflict: String,
    /// 同步链路的覆盖式上传（base_hash CAS）
    #[serde(default)]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sync: bool,
    #[serde(default)]
    #[serde(skip_serializing_if = "String::is_empty")]
    pub base_hash: String,
    /// 粘贴快传模式
    #[serde(rename = "quick_share")]
    #[serde(default)]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub quick_share: bool,
    /// 协议版本标记：true = 字节区间流式收片
    #[serde(default = "default_true")]
    pub streaming: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamInitData {
    #[serde(rename = "upload_id")]
    #[serde(default)]
    pub upload_id: String,
    /// true=秒传，已直接完成，无需再传/complete
    #[serde(default)]
    pub instant: bool,
    #[serde(default)]
    pub streaming: bool,
    #[serde(rename = "total_size")]
    #[serde(default)]
    pub total_size: i64,
    #[serde(rename = "received_bytes")]
    #[serde(default)]
    pub received_bytes: i64,
    /// 缺失字节区间 `[[start,end),...]`（按字节，不是分片索引）
    #[serde(default)]
    pub missing: Vec<[u64; 2]>,
    /// 秒传/已存在分支返回的最终文件名与路径（可能被服务端改名）
    #[serde(rename = "file_name")]
    #[serde(default)]
    pub file_name: String,
    #[serde(rename = "storage_path")]
    #[serde(default)]
    pub storage_path: String,
}

impl StreamInitData {
    pub fn missing_ranges(&self) -> Vec<(u64, u64)> {
        self.missing
            .iter()
            .map(|&[s, e]| (s, e))
            .filter(|(s, e)| e > s)
            .collect()
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StreamChunkData {
    #[serde(default)]
    pub offset: u64,
    #[serde(default)]
    pub length: u64,
    #[serde(rename = "received_bytes")]
    #[serde(default)]
    pub received_bytes: i64,
    #[serde(default)]
    pub complete: bool,
}

/// 修复阶段：按块发期望 blake3（base64 拼接），服务端回读比对并剔除坏区间。
#[derive(Debug, Serialize, Deserialize)]
pub struct VerifyParams {
    #[serde(rename = "upload_id")]
    pub upload_id: String,
    #[serde(rename = "block_size")]
    pub block_size: u64,
    #[serde(rename = "start_block")]
    pub start_block: u64,
    /// base64(N × 32B blake3)
    pub hashes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyData {
    #[serde(default)]
    pub bad: Vec<[u64; 2]>,
    #[serde(rename = "received_bytes")]
    #[serde(default)]
    pub received_bytes: i64,
}

impl VerifyData {
    pub fn bad_ranges(&self) -> Vec<(u64, u64)> {
        self.bad
            .iter()
            .map(|&[s, e]| (s, e))
            .filter(|(s, e)| e > s)
            .collect()
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct UploadCompleteParams {
    #[serde(rename = "upload_id")]
    pub upload_id: String,
    /// 本机设备 id，服务端派发同步任务时排除源设备
    #[serde(rename = "device_id")]
    pub device_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickShareCompleteData {
    /// 客户端确认可下载的入口，不使用上传启动时可能已失效的地址。
    #[serde(default)]
    pub entry_url: String,
    #[serde(default)]
    pub entry_candidates: Vec<String>,
    #[serde(rename = "share_code")]
    pub share_code: String,
    #[serde(rename = "temp_name")]
    pub temp_name: String,
    #[serde(rename = "file_name")]
    pub file_name: String,
    #[serde(rename = "file_size")]
    pub file_size: i64,
    #[serde(rename = "is_dir")]
    #[serde(default)]
    pub is_dir: bool,
    #[serde(rename = "expire_time")]
    pub expire_time: String,
    #[serde(rename = "url_path")]
    pub url_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadCompleteData {
    #[serde(rename = "file_id")]
    #[serde(default)]
    pub file_id: u64,
    #[serde(rename = "file_name")]
    pub file_name: String,
    #[serde(rename = "storage_path")]
    pub storage_path: String,
    #[serde(rename = "file_size")]
    pub file_size: i64,
    #[serde(rename = "file_hash")]
    #[serde(default)]
    pub file_hash: String,
    /// 是否已触发同步派发（目标在同步目录内）
    #[serde(default)]
    pub synced: bool,
}

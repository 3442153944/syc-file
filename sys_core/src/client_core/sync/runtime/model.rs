//! 后台配置模型。持久化和 IPC 共用字段定义，旧版字符串只在反序列化时解析。
use super::{Config, Mapping};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

/// 兼容早期 Android Properties 将数字和布尔值全部写成字符串的格式。
fn legacy_scalar<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + std::str::FromStr,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Scalar<T> {
        Native(T),
        Text(String),
    }
    match Option::<Scalar<T>>::deserialize(deserializer)? {
        None => Ok(None),
        Some(Scalar::Native(value)) => Ok(Some(value)),
        Some(Scalar::Text(value)) => value
            .parse()
            .map(Some)
            .map_err(|_| serde::de::Error::custom("配置值类型不匹配")),
    }
}

/// 各宿主使用相同的日志等级名，决定本地记录哪些日志。
#[derive(Serialize, Deserialize)]
pub(super) enum LogLevel {
    /// 记录调试信息。
    Debugger,
    /// 记录一般运行信息。
    Info,
    /// 记录警告和错误。
    Warn,
    /// 仅记录错误。
    Error,
}

/// 用户偏好。缺失字段保留为 None，以区分首次启动与用户显式关闭功能。
#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Preferences {
    /// 服务器域名或地址，不含端口。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) server: Option<String>,
    /// 服务端部署的路径前缀。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) route_path: Option<String>,
    /// 是否通过 HTTPS 连接服务器。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) is_https: Option<bool>,
    /// 服务器监听端口。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) port: Option<i32>,
    /// HTTP 建立连接的超时时间，单位为毫秒。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) connect_timeout_ms: Option<i32>,
    /// HTTP 等待响应数据的超时时间，单位为毫秒。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) read_timeout_ms: Option<i32>,
    /// WebSocket 断开后的重试间隔，单位为毫秒。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) ws_reconnect_interval_ms: Option<u64>,
    /// 上传分片大小，单位为字节。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) upload_chunk_size: Option<i32>,
    /// 允许同时上传的文件数。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) max_concurrent_uploads: Option<i32>,
    /// 允许同时下载的文件数。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) max_concurrent_downloads: Option<i32>,
    /// 用户下载文件的默认目录。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) download_dir: Option<String>,
    /// 是否启用自动同步。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) auto_sync_enabled: Option<bool>,
    /// 后台扫描间隔，单位为毫秒，与系统调度间隔分开。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) auto_sync_interval_ms: Option<u64>,
    /// 是否仅在无线局域网或以太网下同步。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) sync_on_wifi_only: Option<bool>,
    /// 是否允许持久化下载任务。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) persistent_download_enabled: Option<bool>,
    /// 是否启用常驻服务，关闭后主界面不会自动解除暂停。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) force_keep_alive_enabled: Option<bool>,
    /// 本地日志记录级别。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) logger_level: Option<LogLevel>,
    /// 本地日志目录。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) log_dir: Option<String>,
    /// 单个日志文件的最大字节数。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) log_max_file_size_bytes: Option<i64>,
    /// 最多保留的日志文件数量。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) log_max_file_count: Option<i32>,
    /// Root 模式下是否从用户目录开始浏览。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) is_user_root: Option<bool>,
    /// 文件列表每页的条目数量。
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "legacy_scalar"
    )]
    pub(super) file_page_size: Option<i32>,
}

/// 上次提交的通知摘要，用于后台冷启动时恢复显示。
#[derive(PartialEq, Deserialize, Serialize)]
pub(super) struct Notice {
    /// 通知栏标题。
    pub(super) title: String,
    /// 同步进度或当前等待原因。
    pub(super) details: String,
}

/// SQLite 加密快照的明文结构，旧版本没有写入的字段按默认值恢复。
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct State {
    /// 当前服务器和应用偏好。
    pub(super) prefs: Preferences,
    /// 当前绑定的服务器标识，与实际选中的网络入口分开。
    pub(super) server_id: Option<String>,
    /// 当前服务器的目录绑定，包含已停用的映射。
    pub(super) mappings: Vec<Mapping>,
    /// 切换服务器时暂存的目录绑定，按服务器标识隔离。
    pub(super) saved_mappings: BTreeMap<String, Vec<Mapping>>,
    /// 可恢复的同步任务，退出登录时清空。
    pub(super) job: Option<Config>,
    /// 是否请求后台运行，暂停状态优先。
    pub(super) active: bool,
    /// 用户是否从通知栏暂停，只有显式操作才能解除。
    pub(super) paused: bool,
    /// 当前生效的网络限制。
    pub(super) wifi_only: bool,
    /// 最近一次被当前版本任务接受的通知。
    pub(super) notice: Option<Notice>,
    /// 配置版本，阻止旧任务写回迟到的通知。
    pub(super) revision: u64,
    /// 网络入口及按服务器动态生成的路由键，保持 Android 字符串协议。
    pub(super) network: BTreeMap<String, String>,
}

/// 新建或修改映射时只接受路径和启用状态，编号及基线标识由后台管理。
#[derive(Deserialize)]
pub(super) struct Binding {
    /// 本地根目录绝对路径。
    pub(super) local_path: String,
    /// 是否监控该目录。
    pub(super) enabled: bool,
}

/// 各平台宿主提交的后台命令，仅在调用边界解析一次。
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(super) enum Command {
    /// 读取调度状态，不返回凭证。
    Plan,
    /// 读取网络入口。
    Network,
    /// 更改一个网络入口。
    NetworkSet { name: String, value: String },
    /// 保存指定任务版本产生的通知。
    Snapshot { revision: u64, notice: Notice },
    /// 返回偏好与全部本地映射。
    Settings,
    /// 修改服务器及偏好。
    Preferences {
        server_id: String,
        prefs: Preferences,
    },
    /// 修改目录映射，未提供绑定时解除映射。
    Map { id: u64, mapping: Option<Binding> },
    /// 主界面进入前台，允许解除手动暂停。
    UiOpen,
    /// 启动、暂停或停止后台。
    Control {
        #[serde(default)]
        active: bool,
        #[serde(default)]
        paused: bool,
    },
    /// 注销时清除可恢复任务。
    Forget,
    /// 安装自动同步任务。
    Install {
        config: Config,
        #[serde(default)]
        wifi_only: bool,
    },
}

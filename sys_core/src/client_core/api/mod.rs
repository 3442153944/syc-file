//! 原生客户端共享 HTTP 接口及 WebSocket 数据类型。调用方管理凭证和节点策略。
//! 路径使用 routes 常量，ApiClient 统一添加 /v1 前缀。
pub mod client;
pub mod debug;
pub mod file;
pub mod ping;
pub mod routes;
pub mod sync;
pub mod user;
pub mod ws;

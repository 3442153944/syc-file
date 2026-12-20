use super::{ClientRuntime, Result};
use reqwest::{RequestBuilder, Url};
use serde_json::Value;

pub struct Endpoint(pub(super) String);
impl Endpoint {
    pub fn new(base: &str) -> Result<Self> {
        let url = Url::parse(base).map_err(|_| "无效地址")?;
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.host().is_none()
        {
            return Err("无效服务器地址".into());
        }
        let local = match url.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
            Some(url::Host::Ipv6(ip)) => {
                ip.is_loopback()
                    || ip.segments()[0] & 0xfe00 == 0xfc00
                    || ip.segments()[0] & 0xffc0 == 0xfe80
            }
            Some(url::Host::Domain("localhost")) => true,
            _ => false,
        };
        if !(url.scheme() == "https" || url.scheme() == "http" && local) {
            return Err("公网请使用 HTTPS，局域网 HTTP 请使用内网 IP".into());
        }
        Ok(Self(url.as_str().trim_end_matches('/').to_string()))
    }
    pub(super) fn url(&self, path: &str) -> Result<String> {
        let route = path.trim_start_matches('/');
        let route = route.strip_prefix("v1/").unwrap_or(route);
        if route.is_empty()
            || route
                .split('/')
                .any(|s| s == ".." || s == "." || s.is_empty())
            || route.contains(['%', '?', '#', '\\'])
        {
            return Err("无效 API 路径".into());
        }
        Ok(format!("{}/v1/{}", self.0.trim_end_matches("/v1"), route))
    }
}
pub const OFFLINE: &str = "服务器暂时不可达，请检查网络或证书";

impl ClientRuntime {
    pub(super) async fn send(&self, req: RequestBuilder) -> Result<Value> {
        tokio::select! {
            biased;
            _ = self.stop.cancelled() => Err("运行时已停止".into()),
            response = read_response(req) => response,
        }
    }
}

async fn read_response(req: RequestBuilder) -> Result<Value> {
    let mut response = super::api::debug::send(req).await.map_err(|_| OFFLINE)?;
    let status = response.status();
    if status.is_server_error() || status.as_u16() == 429 {
        return Err(OFFLINE.into());
    }
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    let mut bytes = Vec::new();
    while let Some(part) = response.chunk().await.map_err(|_| OFFLINE)? {
        if bytes.len() + part.len() > 1024 * 1024 {
            return Err("控制响应过大".into());
        }
        bytes.extend_from_slice(&part);
    }
    if let Ok(text) = std::str::from_utf8(&bytes) { super::api::debug::log_text("控制请求", text); }
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| "服务器返回格式错误")?;
    match v["code"].as_i64() {
        Some(200 | 202) => Ok(v),
        Some(403) => Err("设备未授权或账户不可用，请重新配对".into()),
        Some(429 | 500..=599) => Err(OFFLINE.into()),
        Some(code) => Err(format!("业务错误 {code}")),
        None => Err("缺少状态码".into()),
    }
}

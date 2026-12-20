//! 详细网络日志仅在宿主显式开启 DEBUG 时生成。头、参数和文本帧保留原始值。
use reqwest::{Request, header::HeaderMap};
use std::sync::{OnceLock, atomic::{AtomicBool, AtomicU64, Ordering}};

type Sink = fn(&'static str, String);
static SINK: OnceLock<Sink> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn install(sink: Sink) {
    let _ = SINK.set(sink);
}
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Release);
}
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}
pub fn ws_enabled() -> bool {
    enabled() && SINK.get().is_some()
}
pub fn ws(message: String) {
    emit("WS", message);
}
fn emit(source: &'static str, message: String) {
    if enabled() {
        if let Some(sink) = SINK.get() {
            let _ = std::panic::catch_unwind(|| sink(source, message));
        }
    }
}

// 同名响应头可能出现多次，逐个输出。HeaderValue 的 Debug 实现会隐藏敏感头，不能直接用。
fn headers(values: &HeaderMap) -> String {
    let mut fields = String::new();
    for (name, value) in values {
        if !fields.is_empty() { fields.push_str(", "); }
        fields.push_str(name.as_str());
        fields.push_str(": ");
        match std::str::from_utf8(value.as_bytes()) {
            Ok(text) => fields.push_str(text),
            Err(_) => fields.push_str(&format!("{:02x?}", value.as_bytes())),
        }
    }
    fields
}

pub fn request(req: &Request) -> String {
    let kind = req.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("");
    let body = match req.body() {
        None => String::new(),
        Some(body) => match body.as_bytes() {
            Some(data) if kind.starts_with("application/octet-stream") => format!("<二进制 {} bytes>", data.len()),
            Some(data) => std::str::from_utf8(data).map(str::to_owned)
                .unwrap_or_else(|_| format!("<二进制 {} bytes>", data.len())),
            None => "<流式请求>".into(),
        },
    };
    format!("{} {} headers=[{}] body={} timeout={:?}", req.method(), req.url(),
        headers(req.headers()), body, req.timeout())
}

pub fn response(values: &HeaderMap, text: &str) -> String {
    format!("headers=[{}] body={text}", headers(values))
}

pub fn frame(text: &str) -> &str { text }

pub(crate) trait DebugRequest {
    async fn send_logged(self) -> reqwest::Result<reqwest::Response>;
}

impl DebugRequest for reqwest::RequestBuilder {
    async fn send_logged(self) -> reqwest::Result<reqwest::Response> {
        send(self).await
    }
}

/// 下载、测速与图片等直接使用 reqwest 的通道。流式响应由原调用者消费，不二次读取。
pub async fn send(builder: reqwest::RequestBuilder) -> reqwest::Result<reqwest::Response> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    if SINK.get().is_none() { return builder.send().await; }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (client, req) = builder.build_split();
    let req = req?;
    if enabled() { emit("HTTP", format!("[stream #{id}] → {}", request(&req))); }
    let start = std::time::Instant::now();
    let result = client.execute(req).await;
    if enabled() {
        let detail = match &result {
            Ok(r) => format!("{} {} {}", r.status(), r.url(), response(r.headers(), "")),
            Err(e) => e.to_string(),
        };
        emit("HTTP", format!("[stream #{id}] ← {detail} · {} ms", start.elapsed().as_millis()));
    }
    result
}

pub(crate) fn log_text(source: &'static str, text: &str) {
    if ws_enabled() { emit("HTTP", format!("← {source} body={text}")); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_url_repeated_keys_headers_and_text() {
        let req = reqwest::Client::new().post("https://example.test/file?a=1&a=2&token=example")
            .header("token", "sample-value").body("raw-body").build().unwrap();
        let line = request(&req);
        for part in ["a=1&a=2&token=example", "token: sample-value", "raw-body"] {
            assert!(line.contains(part));
        }
        assert_eq!(frame("raw WS payload"), "raw WS payload");
    }
}

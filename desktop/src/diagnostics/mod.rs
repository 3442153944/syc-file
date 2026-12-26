//! 常规摘要和明文调试日志分开写盘。详细记录只在用户打开 DEBUG 期间采集。
pub(crate) mod log_window;
pub mod storage;
use std::collections::VecDeque;
use std::sync::{Mutex, atomic::{AtomicBool, Ordering}};
use sys_core::client_core::api::{client::ApiClient, debug};

pub fn install() {
    debug::install(|source, message| record("DEBUG", source, message));
    debug::set_enabled(false);
}

pub fn debug_enabled() -> bool { debug::enabled() }

pub fn set_debug(active: bool) {
    debug::set_enabled(active);
    record("INFO", "日志", if active { "已开启 HTTP / WS 明文参数调试" } else { "已关闭详细调试" });
    if active {
        record("DEBUG", "WS", format!("调试开启时的连接状态：{}，监控推送：{}",
            if crate::websocket::connected() { "已连接" } else { "未连接" },
            if crate::websocket::monitor_live() { "活跃" } else { "暂无实时帧" }));
    }
}

#[derive(Clone)]
pub struct Entry {
    pub id: u64,
    pub stamp: String,
    pub level: String,
    pub source: String,
    pub message: String,
}

const CAPACITY: usize = 2000;
static ENTRIES: Mutex<(u64, VecDeque<Entry>)> = Mutex::new((0, VecDeque::new()));
static SCHEDULED: AtomicBool = AtomicBool::new(false);

fn refresh() {
    if SCHEDULED.swap(true, Ordering::AcqRel) { return; }
    if slint::invoke_from_event_loop(|| {
        SCHEDULED.store(false, Ordering::Release);
        crate::log_window::refresh();
    }).is_err() {
        SCHEDULED.store(false, Ordering::Release);
    }
}

pub fn record(level: &str, source: &str, message: impl Into<String>) {
    if level == "DEBUG" && !debug_enabled() { return; }
    push(level, source, message.into(), true);
}

// 文件线程报告自身故障时禁止回写，否则磁盘满或拒绝访问会产生递归日志。
fn push(level: &str, source: &str, message: String, persist: bool) {
    let stamp = chrono::Local::now().format("%H:%M:%S%.3f").to_string();
    let mut state = ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
    state.0 += 1;
    let id = state.0;
    if state.1.len() >= CAPACITY { state.1.pop_front(); }
    let entry = Entry {
        id, stamp, level: level.into(), source: source.into(), message,
    };
    if persist { storage::append(&entry); }
    state.1.push_back(entry);
    drop(state);
    refresh();
}

pub fn snapshot() -> Vec<Entry> {
    ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).1.iter().cloned().collect()
}

pub fn snapshot_since(after: u64) -> (usize, Option<u64>, Vec<Entry>) {
    let state = ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
    let lines = &state.1;
    let start = lines.partition_point(|line| line.id <= after);
    (lines.len(), lines.front().map(|e| e.id), lines.range(start..).cloned().collect())
}

pub fn clear() {
    ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).1.clear();
    refresh();
}

// 摘要始终可见；明文详情按开关即时生效，共用请求号关联。
pub fn observe(client: ApiClient) -> ApiClient {
    client.with_debug_observer(|message| record("DEBUG", "HTTP", message))
    .with_http_observer(|event| {
        let phase = if event.elapsed_ms.is_some() { "←" } else { "→" };
        let mut text = format!("[http #{}] {} {} {}", event.id, phase, event.method, event.route);
        if let Some(status) = event.status { text.push_str(&format!(" HTTP {status}")); }
        if let Some(code) = event.code { text.push_str(&format!(" 业务码 {code}")); }
        if let Some(ms) = event.elapsed_ms { text.push_str(&format!(" · {ms} ms")); }
        if let Some(reason) = event.failure { text.push_str(&format!(" · {reason}")); }
        record(if event.failure.is_some() { "ERROR" } else { "INFO" }, event.source, text);
    })
}

/// 静态资源、预览、测速等不经 ApiClient 的二进制请求。名称由调用方固定给出。
pub async fn send(
    label: &'static str,
    request: reqwest::RequestBuilder,
) -> reqwest::Result<reqwest::Response> {
    let start = std::time::Instant::now();
    record("INFO", "资源", format!("→ {label}"));
    let result = debug::send(request).await;
    let (level, status) = match &result {
        Ok(r) => (if r.status().is_success() { "INFO" } else { "WARN" }, format!("HTTP {}", r.status().as_u16())),
        Err(e) if e.is_timeout() => ("ERROR", "请求超时".into()),
        Err(_) => ("ERROR", "请求失败".into()),
    };
    record(level, "资源", format!("← {label} {status} · {} ms", start.elapsed().as_millis()));
    result
}

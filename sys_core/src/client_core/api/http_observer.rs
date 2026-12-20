//! 摘要事件只含固定来源、路由模板和数值结果；用户主动打开 DEBUG 后调试观察器接收原始参数。
use crate::client_core::api::debug;
use std::sync::{Arc, atomic::{AtomicU64, Ordering}};
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
pub struct HttpEvent {
    pub id: u64,
    pub source: &'static str,
    pub method: &'static str,
    pub route: &'static str,
    pub status: Option<u16>,
    pub code: Option<i32>,
    /// 开始事件为 None，结束事件即使耗时不足一毫秒也为 Some(0)。
    pub elapsed_ms: Option<u64>,
    pub failure: Option<&'static str>,
}

pub(super) type Observer = Arc<dyn Fn(HttpEvent) + Send + Sync>;
pub(super) type DebugObserver = Arc<dyn Fn(String) + Send + Sync>;

// 白名单中的占位符只匹配一个非空路径段。新接口未登记时不能直接回退到原路径。
fn route(path: &str) -> &'static str {
    const ROUTES: &[&str] = &[
        "/ping", "/system/init", "/system/status", "/user/login", "/user/register",
        "/user/verify", "/user/update-info", "/user/reset-password", "/user/change-password",
        "/user/quick-share-settings", "/storage/mine", "/storage/space", "/devices",
        "/devices/{id}", "/devices/{id}/kick", "/clipboard/history", "/clipboard/push",
        "/monitor/system", "/monitor/network", "/monitor/history", "/monitor/processes",
        "/monitor/ports", "/monitor/alerts", "/net/speedtest/upload", "/net/speedtest/download",
        "/file/available-disks", "/file/traverse-directory", "/file/create-directory",
        "/file/download", "/file/thumbnail", "/file/delete", "/file/download-history",
        "/file/delete-download-history", "/file/text/read", "/file/text/write",
        "/file/share-link/create", "/file/share-link/list", "/file/share-link/revoke", "/file/share-link/delete",
        "/file/share-link/download/{code}", "/file/upload/init", "/file/upload/status",
        "/file/upload/chunk", "/file/upload/complete", "/file/upload/abandon",
        "/sync/folder", "/sync/notify", "/sync/scan", "/sync/tasks", "/sync/tasks/pending",
        "/sync/tasks/{id}/complete", "/sync/tasks/{id}/failed", "/sync/tasks/{id}/blocked",
        "/sync/conflicts", "/sync/conflicts/{id}", "/sync/conflicts/{id}/resolve",
        "/update/check", "/update/publish", "/update/releases", "/update/releases/{id}",
        "/admin/users", "/admin/users/{id}", "/admin/users/{id}/level", "/admin/routes",
        "/admin/routes/{id}", "/admin/guests", "/admin/guests/{id}", "/admin/logs",
        "/admin/quick-share", "/admin/quick-share/{code}", "/admin/dsh/tokens",
        "/admin/dsh/tokens/{id}", "/admin/vps/nodes", "/admin/vps/nodes/{id}/check",
        "/admin/upload-spaces", "/admin/upload-spaces/{id}", "/admin/storage-pools",
        "/admin/storage-pools/{id}", "/vpn/admin/overview", "/vpn/admin/devices/{id}/ban",
        "/vpn/admin/devices/{id}/kick", "/vpn/admin/devices/{id}/suspend",
        "/ws/connect", "/ws/online", "/ws/my-devices", "/ws/user/{id}/connections",
        "/ws/stats", "/ws/send", "/ws/broadcast", "/ws/conn/{id}", "/ws/user/{id}",
        "/ws/device/{id}", "/ws/group", "/ws/group/send", "/ws/group/{id}/users",
    ];
    let path = path.split(['?', '#']).next().unwrap_or_default();
    for &pattern in ROUTES {
        if pattern == path { return pattern; }
        if let Some((prefix, rest)) = pattern.split_once('{') {
            let Some((_, suffix)) = rest.split_once('}') else { continue };
            if path.strip_prefix(prefix).and_then(|p| p.strip_suffix(suffix))
                .is_some_and(|id| !id.is_empty() && !id.contains('/')) {
                return pattern;
            }
        }
    }
    "/{unknown}"
}

struct Active<'a> {
    observer: Option<&'a Observer>,
    debug: Option<&'a DebugObserver>,
    start: Instant,
    event: HttpEvent,
}

pub(super) struct Trace<'a>(Option<Active<'a>>);

impl<'a> Trace<'a> {
    pub fn begin(
        observer: Option<&'a Observer>,
        debug: Option<&'a DebugObserver>,
        source: &'static str,
        method: &'static str,
        path: &str,
    ) -> Self {
        static ID: AtomicU64 = AtomicU64::new(1);
        if observer.is_none() && debug.is_none() { return Self(None); }
        let event = HttpEvent {
            id: ID.fetch_add(1, Ordering::Relaxed),
            source, method, route: route(path),
            status: None, code: None, elapsed_ms: None, failure: None,
        };
        if let Some(observer) = observer { emit(observer, event); }
        let mut active = Active { observer, debug, start: Instant::now(), event };
        // 丢弃未完成的 Future 时也有对应的结束记录。
        active.event.failure = Some("任务取消");
        Self(Some(active))
    }

    pub fn debugging(&self) -> bool {
        self.0.as_ref().is_some_and(|active| active.debug.is_some()) && debug::enabled()
    }

    fn detail(&self, phase: &str, body: impl FnOnce() -> String) {
        let Some(active) = self.0.as_ref() else { return };
        let Some(observer) = active.debug.filter(|_| debug::enabled()) else { return };
        // 参数格式化也在保护范围内，调试失败不能影响真正的 HTTP 请求。
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            observer(format!("[http #{}] {} {} {}", active.event.id, active.event.source, phase, body()));
        }));
    }

    pub fn request(&self, req: &reqwest::Request, fields: Option<&serde_json::Value>) {
        self.detail("→", || {
            let mut result = debug::request(req);
            if let Some(value) = fields.filter(|v| v.is_object()) {
                result.push_str(&format!(" multipart={value}"));
            }
            result
        });
    }

    pub fn response(&self, headers: &reqwest::header::HeaderMap, text: &str) {
        self.detail("←", || debug::response(headers, text));
    }

    pub fn status(&mut self, status: u16) {
        if let Some(active) = &mut self.0 { active.event.status = Some(status); }
    }

    pub fn finish(&mut self, code: Option<i32>, failure: Option<&'static str>) {
        if let Some(active) = &mut self.0 {
            active.event.code = code;
            active.event.failure = failure;
        }
    }

    pub fn failed(&mut self, reason: &'static str) {
        self.finish(None, Some(reason));
    }

    /// HTTP 错误或业务数据结构变化时，仍可提取响应信封中的整型业务码。
    pub fn response_error(&mut self, text: &str, reason: &'static str) {
        if self.0.is_none() {
            return;
        }
        #[derive(serde::Deserialize)]
        struct Envelope {
            code: i32,
        }
        let code = serde_json::from_str::<Envelope>(text).ok().map(|v| v.code);
        self.finish(code, Some(reason));
    }

    pub fn transport_error(&mut self, err: &reqwest::Error) {
        self.detail("×", || format!("{err:?}"));
        self.failed(if err.is_timeout() { "请求超时" }
            else if err.is_builder() { "构造请求失败" }
            else if err.is_connect() { "连接失败" }
            else if err.is_redirect() { "重定向失败" }
            else { "请求发送失败" });
    }
}

impl Drop for Trace<'_> {
    fn drop(&mut self) {
        if let Some(active) = self.0.as_ref().filter(|a| a.observer.is_none()) {
            // 调试观察器可独立使用，没有摘要观察器时也保留结果和取消原因。
            self.detail("结束", || format!(
                "{} {} HTTP={:?} 业务码={:?} {} ms {}",
                active.event.method, active.event.route, active.event.status,
                active.event.code, active.start.elapsed().as_millis(),
                active.event.failure.unwrap_or("成功"),
            ));
        }
        if let Some(mut active) = self.0.take() {
            active.event.elapsed_ms = Some(active.start.elapsed().as_millis() as u64);
            if let Some(observer) = active.observer { emit(observer, active.event); }
        }
    }
}

fn emit(observer: &Observer, event: HttpEvent) {
    // 宿主日志回调不得中断正常请求，尤其是取消时的析构路径。
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| observer(event)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_query_dynamic_and_unknown_paths() {
        assert_eq!(route("/user/login?device=x"), "/user/login");
        assert_eq!(route("/admin/quick-share/example#extra"), "/admin/quick-share/{code}");
        assert_eq!(route("/sync/tasks/123/complete"), "/sync/tasks/{id}/complete");
        assert_eq!(route("/private/a"), "/{unknown}");
        assert_eq!(route("/ws/group/a/b/users"), "/{unknown}");
    }

    #[test]
    fn cancelled_request_is_paired() {
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = events.clone();
        let observer: Observer = Arc::new(move |event| sink.lock().unwrap().push(event));
        drop(Trace::begin(Some(&observer), None, "ApiClient", "GET", "/ping"));
        let events = events.lock().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].id, events[1].id);
        assert!(events[0].elapsed_ms.is_none() && events[1].elapsed_ms.is_some());
        assert_eq!(events[1].failure, Some("任务取消"));
    }

    #[test]
    fn debug_and_summary_share_the_same_id_and_keep_parameters() {
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        let (detail_tx, detail_rx) = std::sync::mpsc::channel();
        let observer: Observer = Arc::new(move |event| event_tx.send(event).unwrap());
        let detail: DebugObserver = Arc::new(move |line| detail_tx.send(line).unwrap());
        let request = reqwest::Client::new()
            .post("https://example.test/v1/user/update-info?token=hidden-query")
            .header("Device-Id", "example")
            .header("Token", "hidden-header")
            .multipart(reqwest::multipart::Form::new().text("password", "hidden-body"))
            .build().unwrap();
        let mut trace = Trace::begin(
            Some(&observer), Some(&detail), "表单上传", "POST", "/user/update-info",
        );
        let previous = debug::enabled();
        debug::set_enabled(true);
        trace.request(&request, Some(&serde_json::json!({"password":"hidden-body", "count":3})));
        trace.status(200);
        trace.response(&Default::default(), r#"{"code":200,"data":{"token":"hidden-reply"}}"#);
        trace.finish(Some(200), None);
        debug::set_enabled(false);
        trace.request(&request, None);
        debug::set_enabled(previous);
        drop(trace);
        let summaries: Vec<_> = event_rx.try_iter().collect();
        let details: Vec<_> = detail_rx.try_iter().collect();
        assert_eq!(summaries.len(), 2);
        assert_eq!(details.len(), 2);
        assert!(details.iter().all(|line| {
            line.contains(&format!("[http #{}]", summaries[0].id))
        }));
        assert!(details[0].contains("hidden-header") && details[0].contains("hidden-query"));
        assert!(details[0].contains("hidden-body") && details[1].contains("hidden-reply"));
        assert!(details[0].contains("count"));
    }
}

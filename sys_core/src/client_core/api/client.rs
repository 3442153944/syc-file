// api/client.rs
// 职责：HTTP 客户端封装，提供 get/post/delete/multipart 方法。
// 对标 Android 的 Request.kt 单例：token 由调用方传入，不持有状态。
// 所有方法自动拼 /v1 前缀；路由常量来自 api::routes。

use futures_util::future::BoxFuture;
use std::sync::Arc;
#[path = "http_observer.rs"]
mod http_observer;
pub use http_observer::HttpEvent;
use http_observer::{DebugObserver, Observer, Trace};

/// 宿主在构造客户端时注入节点监控策略，上传会话可固定原有线路。
pub trait NodeMonitor: Send + Sync {
    fn switched(&self) -> BoxFuture<'_, ()>;
    fn transport_failure(&self, reason: &str);
}

#[cfg(windows)]
pub trait UploadPool: Send + Sync {
    fn send(&self, request: reqwest::Request) -> BoxFuture<'_, Result<reqwest::Response, String>>;
}

use reqwest::{multipart, Client, RequestBuilder, Response};
use serde::{de::DeserializeOwned, Serialize};
use std::collections::HashMap;
use std::time::Duration;

/// 统一响应信封，对应后端 {code, message, data}
#[derive(Debug, serde::Deserialize)]
pub struct ApiResponse<T> {
    pub code: i32,
    pub message: String,
    pub data: Option<T>,
}

impl<T> ApiResponse<T> {
    pub fn is_ok(&self) -> bool {
        self.code == 200
    }
}

/// HTTP 客户端，无状态，token 由调用方传入。
/// reqwest::Client 内部 Arc，clone 便宜；为方便跨 tokio::spawn 持有，derive Clone。
#[derive(Clone)]
pub struct ApiClient {
    #[cfg(windows)]
    upload_pool: Option<Arc<dyn UploadPool>>,
    client: Client,
    base_url: String,
    token: String,
    /// 登录时绑定的设备 id，随每个请求一起带上（Device-Id 头）。服务端用它核对
    /// token 签发时绑定的设备是否一致，token 被拷到别的设备上重放会直接被拒。
    device_id: String,
    /// 宿主可注入节点监听器。切节点会让在途请求立刻返回
    /// NODE_SWITCHED，无需等待 TCP 超时。
    monitor: Option<Arc<dyn NodeMonitor>>,
    observer: Option<Observer>,
    debug_observer: Option<DebugObserver>,
}

/// 节点切换导致请求被主动放弃时的错误文案。调用方（尤其是重试逻辑）可以据此
/// 判断「这不是服务端的错，是我们自己换路了」，直接重来一次即可。
pub const NODE_SWITCHED: &str = "节点已切换，本次请求已取消";

impl ApiClient {
    pub fn new(server_url: &str, token: &str, device_id: &str) -> Self {
        // Client::new() 没有任何超时：本地 localhost 请求快到永远暴露不出来，但换成远程/
        // 隧道地址（如 cf tunnel）一旦连接卡住半开，await 会永久挂起——没有 Err、UI 上也就
        // 看不到任何失败提示，进度停在原地不动（表现为"静默失败"）。这里补上超时，让这种情况
        // 至少能变成一个真实的 Err 冒泡上去。
        //
        // 强制 HTTP/1.1：后端 nginx 开了 h2，但在这类高延迟/丢包的跨境链路上，h2 的上传
        // 流控（64KB 级 stream window + 多路复用）会把吞吐打崩——实测同一路径 2MiB 上传
        // h2 25~257KB/s vs h1.1 1.1~3.7MB/s，差距 4~50 倍；下载方向两者相当。分片上传、
        // 测速探针全走这里，统一 h1.1。后端 nginx 反代到 Go 本来也是 HTTP/1.1。
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(60))
            .http1_only()
            .build()
            .unwrap_or_else(|_| Client::new());
        ApiClient {
            #[cfg(windows)]
            upload_pool: None,
            client,
            base_url: format!("{}/v1", server_url.trim_end_matches('/')),
            token: token.to_string(),
            device_id: device_id.to_string(),
            monitor: None,
            observer: None,
            debug_observer: None,
        }
    }

    /// 统一出口：所有请求都从这里走，好让「切节点」能一刀切断在途请求，
    /// 并把传输层失败上报给灾备模块去触发探测。
    async fn exec<T: DeserializeOwned>(
        &self,
        req: RequestBuilder,
        method: &'static str,
        path: &str,
        source: &'static str,
    ) -> Result<ApiResponse<T>, String> {
        self.exec_with_fields(req, method, path, source, None).await
    }

    async fn exec_with_fields<T: DeserializeOwned>(
        &self,
        req: RequestBuilder,
        method: &'static str,
        path: &str,
        source: &'static str,
        fields: Option<&serde_json::Value>,
    ) -> Result<ApiResponse<T>, String> {
        let mut trace = Trace::begin(
            self.observer.as_ref(), self.debug_observer.as_ref(), source, method, path,
        );
        // 流式请求体不能克隆。只构造一次，观察元数据后交给原客户端发送。
        let (client, request) = req.build_split();
        if let Ok(request) = &request {
            trace.request(request, fields);
        }
        let send = async move { client.execute(request?).await };
        let Some(monitor) = &self.monitor else {
            return send_and_parse(send.await, &mut trace).await;
        };
        tokio::select! {
            biased;
            // 先看有没有切节点：切了就没必要再等这条注定打在旧地址上的请求
            _ = monitor.switched() => {
                trace.failed("节点切换");
                Err(NODE_SWITCHED.to_string())
            },
            sent = send => {
                if let Err(e) = &sent {
                    // 只有连不上/超时/TLS 这类传输层错误才值得怀疑节点；
                    // HTTP 5xx 说明链路是通的，换节点解决不了问题
                    if e.is_connect() || e.is_timeout() || e.is_request() {
                        let reason = if e.is_timeout() {
                            "请求超时"
                        } else if e.is_connect() {
                            "连接失败"
                        } else {
                            "请求发送失败"
                        };
                        monitor.transport_failure(reason);
                    }
                }
                send_and_parse(sent, &mut trace).await
            }
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    /// 仅观察此客户端及其后续克隆。回调在发起请求的线程执行，宿主应尽快入队返回。
    pub fn with_http_observer(mut self, observer: impl Fn(HttpEvent) + Send + Sync + 'static) -> Self {
        self.observer = Some(Arc::new(observer));
        self
    }

    /// 调试独立于摘要事件；未设置时不格式化参数、不复制响应头。
    pub fn with_debug_observer(mut self, callback: impl Fn(String) + Send + Sync + 'static) -> Self {
        self.debug_observer = Some(Arc::new(callback));
        self
    }

    pub fn with_node_monitor(mut self, monitor: impl NodeMonitor + 'static) -> Self {
        self.monitor = Some(Arc::new(monitor));
        self
    }

    #[cfg(windows)]
    pub fn with_upload_pool(mut self, pool: impl UploadPool + 'static) -> Self {
        self.upload_pool = Some(Arc::new(pool));
        self
    }

    /// 快传会话绑定原后端和凭证；节点选择由同后端上传池负责，不能被全局选路世代取消。
    pub fn for_upload_session(&self) -> Self {
        let mut client = self.clone();
        client.monitor = None;
        client
    }

    /// 切换同一后端的可信中转入口。调用方先确认节点归属，避免向陌生服务器发送登录凭证。
    /// 已发出的请求和持有旧副本的上传任务仍使用原线路。
    pub fn with_relay(&self, server_url: &str) -> Result<Self, String> {
        crate::client_core::Endpoint::new(server_url)?;
        let mut next = self.clone();
        next.base_url = format!("{}/v1", server_url.trim_end_matches('/').trim_end_matches("/v1"));
        Ok(next)
    }

    pub fn server_url(&self) -> &str {
        self.base_url.trim_end_matches("/v1")
    }

    /// 更新检查与安装包共用登录信息，单独禁止重定向和明文连接，不改变其他业务请求。
    #[cfg(feature = "desktop_update")]
    pub(in crate::client_core) fn update_channel(&self) -> Result<Self, String> {
        let base = reqwest::Url::parse(&self.base_url).map_err(|_| "更新节点地址无效")?;
        if base.scheme() != "https" || !base.username().is_empty() || base.password().is_some()
            || base.query().is_some() || base.fragment().is_some()
        {
            return Err("请先选择 HTTPS 节点再检查更新".into());
        }
        if self.token.is_empty() { return Err("请登录后再检查更新".into()); }
        let mut channel = self.clone();
        channel.client = Client::builder().https_only(true).http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .build().map_err(|_| "更新客户端初始化失败")?;
        Ok(channel)
    }

    #[cfg(feature = "desktop_update")]
    pub(in crate::client_core) async fn download_update(&self, id: u64) -> Result<Response, String> {
        if id == 0 { return Err("安装包编号无效".into()); }
        let channel = self.update_channel()?;
        let request = channel.client.get(channel.url(&format!("/update/package/{id}")))
            .header("Token", &channel.token)
            .header("Device-Id", &channel.device_id)
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        let response = super::debug::send(request).await.map_err(|_| "更新包连接失败")?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(format!("更新包请求失败（HTTP {}）", response.status().as_u16()));
        }
        Ok(response)
    }

    /// 桌面推送沿用当前节点和登录身份，宿主无需取得会话凭证。
    pub async fn connect_desktop_ws(
        &self,
        info: &serde_json::Value,
    ) -> Result<crate::client_core::sync::Socket, String> {
        crate::client_core::sync::desktop_connect(self.server_url(), &self.token, &self.device_id, info).await
    }

    /// 仅允许核心内部的下载执行器取得当前客户端绑定的凭证和设备标识。
    pub(in crate::client_core) fn download_identity(&self) -> (&str, &str) {
        (&self.token, &self.device_id)
    }

    /// 分享下载为公开接口。只读取一个字节的响应头，确认入口不是404，不搬运整份文件。
    pub async fn probe_share_url(&self, url: &str) -> Result<(), String> {
        let mut trace = Trace::begin(
            self.observer.as_ref(), self.debug_observer.as_ref(),
            "分享探测", "GET", "/file/share-link/download/{code}",
        );
        let (client, request) = self
            .client
            .get(url)
            .header("Range", "bytes=0-0")
            .timeout(Duration::from_secs(5))
            .build_split();
        let request = request.map_err(|err| {
            trace.transport_error(&err);
            err.without_url().to_string()
        })?;
        trace.request(&request, None);
        let response = client.execute(request)
            .await
            .map_err(|e| {
                trace.transport_error(&e);
                e.without_url().to_string()
            })?;
        trace.status(response.status().as_u16());
        trace.response(response.headers(), "");
        match response.status().as_u16() {
            200 | 206
                if response
                    .headers()
                    .contains_key(reqwest::header::CONTENT_DISPOSITION) =>
            {
                trace.finish(None, None);
                Ok(())
            }
            status => {
                trace.failed("分享入口不可用");
                Err(format!("分享入口 HTTP {status}"))
            }
        }
    }

    /// GET 请求，params 为可选 query string map
    pub async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: Option<&HashMap<&str, String>>,
    ) -> Result<ApiResponse<T>, String> {
        let mut req = self
            .client
            .get(self.url(path))
            .header("Token", &self.token)
            .header("Device-Id", &self.device_id);
        if let Some(p) = params {
            req = req.query(p);
        }
        self.exec(req, "GET", path, "ApiClient").await
    }

    /// POST JSON 请求
    pub async fn post<T: DeserializeOwned, B: Serialize>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<ApiResponse<T>, String> {
        let req = self
            .client
            .post(self.url(path))
            .header("Token", &self.token)
            .header("Device-Id", &self.device_id)
            .json(body);
        self.exec(req, "POST", path, "ApiClient").await
    }

    /// POST 无 body
    pub async fn post_empty<T: DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<ApiResponse<T>, String> {
        let req = self
            .client
            .post(self.url(path))
            .header("Token", &self.token)
            .header("Device-Id", &self.device_id);
        self.exec(req, "POST", path, "ApiClient").await
    }

    /// PUT JSON 请求
    pub async fn put<T: DeserializeOwned, B: Serialize>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<ApiResponse<T>, String> {
        let req = self
            .client
            .put(self.url(path))
            .header("Token", &self.token)
            .header("Device-Id", &self.device_id)
            .json(body);
        self.exec(req, "PUT", path, "ApiClient").await
    }

    /// DELETE 请求
    pub async fn delete<T: DeserializeOwned>(&self, path: &str) -> Result<ApiResponse<T>, String> {
        let req = self
            .client
            .delete(self.url(path))
            .header("Token", &self.token)
            .header("Device-Id", &self.device_id);
        self.exec(req, "DELETE", path, "ApiClient").await
    }

    /// POST multipart 请求（文件上传专用）
    pub async fn post_multipart<T: DeserializeOwned>(
        &self,
        path: &str,
        form: multipart::Form,
    ) -> Result<ApiResponse<T>, String> {
        self.post_multipart_with_fields(path, form, serde_json::Value::Null).await
    }

    /// multipart 是一次性流。调用方另传文本字段或文件长度等元数据，禁止传文件内容。
    pub async fn post_multipart_with_fields<T: DeserializeOwned>(
        &self,
        path: &str,
        form: multipart::Form,
        fields: serde_json::Value,
    ) -> Result<ApiResponse<T>, String> {
        let req = self
            .client
            .post(self.url(path))
            .header("Token", &self.token)
            .header("Device-Id", &self.device_id)
            .multipart(form);
        self.exec_with_fields(req, "POST", path, "表单上传", Some(&fields)).await
    }

    /// POST 裸字节 body + query string（分片上传专用：upload_id/index 走 query，
    /// 分片字节走 raw body，Content-Type: application/octet-stream）。
    /// 服务端按业务码（200/422/404）区分成功/校验失败/会话过期，这里把整段 JSON 返回给调用方解析。
    pub async fn post_raw_bytes<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, &str)],
        body: Vec<u8>,
    ) -> Result<ApiResponse<T>, String> {
        let mut req = self
            .client
            .post(self.url(path))
            .header("Token", &self.token)
            .header("Device-Id", &self.device_id)
            .header("Content-Type", "application/octet-stream")
            .body(body);
        for (k, v) in params {
            req = req.query(&[(*k, *v)]);
        }
        self.exec(req, "POST", path, "分片上传").await
    }

    /// POST 裸字节到**指定节点入口**（多路径上传专用：探测与分片必须落在 planner 指定的
    /// 节点 URL 上，而不是当前激活节点的 base_url）。`node_url` 含 /file 后缀、不含 /v1，
    /// 由本方法拼。token / device_id 头与统一出口（切节点作废、传输失败上报）都与普通
    /// 请求一致。`timeout` 是 per-request 的，覆盖 client 默认 60s（分片超时由 planner
    /// 按链路质量动态给）。
    pub async fn post_bytes_to<T: DeserializeOwned>(
        &self,
        node_url: &str,
        path: &str,
        params: &[(&str, &str)],
        body: Vec<u8>,
        timeout: Option<Duration>,
    ) -> Result<ApiResponse<T>, String> {
        self.post_upload_bytes(node_url, path, params, body, timeout, None)
            .await
    }

    pub async fn post_upload_bytes<T: DeserializeOwned>(
        &self,
        node_url: &str,
        path: &str,
        params: &[(&str, &str)],
        body: Vec<u8>,
        timeout: Option<Duration>,
        stage: Option<Box<dyn Fn(bool) + Send + Sync>>,
    ) -> Result<ApiResponse<T>, String> {
        let mut req = self
            .client
            .post(format!("{}/v1{}", node_url.trim_end_matches('/'), path))
            .header("Token", &self.token)
            .header("Device-Id", &self.device_id)
            .header("Content-Type", "application/octet-stream")
            .header(reqwest::header::CONTENT_LENGTH, body.len());
        #[cfg(windows)]
        let body = match stage {
            Some(notify) => staged_body(body, notify),
            None => reqwest::Body::from(body),
        };
        #[cfg(not(windows))]
        let _ = stage;
        req = req.body(body);
        for (k, v) in params {
            req = req.query(&[(*k, *v)]);
        }
        if let Some(t) = timeout {
            req = req.timeout(t);
        }
        // 仅计入传输任务的文件数据连接，排除测速、心跳、初始化与控制请求。
        #[cfg(windows)]
        if path == "/file/upload/chunk" {
            if let Some(pool) = &self.upload_pool {
                let mut trace = Trace::begin(
                    self.observer.as_ref(), self.debug_observer.as_ref(), "上传池", "POST", path,
                );
                let request = req.build().map_err(|e| {
                    trace.transport_error(&e);
                    e.without_url().to_string()
                })?;
                trace.request(&request, None);
                let limit = timeout.unwrap_or(Duration::from_secs(60));
                return tokio::time::timeout(limit, async {
                    let response = pool.send(request).await.inspect_err(|_| trace.failed("上传池发送失败"))?;
                    send_and_parse(Ok(response), &mut trace).await
                })
                .await
                .map_err(|_| {
                    trace.failed("上传请求超时");
                    "上传请求超时".to_string()
                })?;
            }
        }
        self.exec(req, "POST", path, "上传线路").await
    }

    /// 上传会话控制指令通过仍可达的入口发送，不能依赖已经断开的分片入口。
    pub async fn post_json_to<T: DeserializeOwned, B: Serialize>(
        &self,
        node_url: &str,
        path: &str,
        body: &B,
    ) -> Result<ApiResponse<T>, String> {
        self.post_json_to_timeout(node_url, path, body, Duration::from_secs(5))
            .await
    }

    pub async fn post_json_to_timeout<T: DeserializeOwned, B: Serialize>(
        &self,
        node_url: &str,
        path: &str,
        body: &B,
        timeout: Duration,
    ) -> Result<ApiResponse<T>, String> {
        let req = self
            .client
            .post(format!("{}/v1{}", node_url.trim_end_matches('/'), path))
            .header("Token", &self.token)
            .header("Device-Id", &self.device_id)
            .timeout(timeout)
            .json(body);
        self.exec(req, "POST", path, "上传控制").await
    }

    /// 构建带 token 的完整 GET URL（用于下载、WS 等 token 需放 query string 的场景）
    pub fn build_url_with_token(&self, path: &str, mut params: HashMap<&str, String>) -> String {
        params.insert("token", self.token.clone());
        // 服务端设备绑定校验也认这个 query key；和业务层可能已塞入的同名 device_id
        // 值是一回事（都是本机设备 id），这里补上是为了没传的调用点也能通过校验
        params.insert("device_id", self.device_id.clone());
        let query: String = params
            .iter()
            .map(|(k, v)| format!("{}={}", k, urlenc(v)))
            .collect::<Vec<_>>()
            .join("&");
        format!("{}{}?{}", self.base_url, path, query)
    }
}

#[cfg(windows)]
// Preserve one HTTP request per part. Hyper pulls bounded frames under socket
// backpressure. The signal only authorizes scheduling; TCP_INFO owns metering.
pub fn staged_body(data: Vec<u8>, notify: Box<dyn Fn(bool) + Send + Sync>) -> reqwest::Body {
    let mut data = bytes::Bytes::from(data);
    let lead = (data.len() / 4).min(1 << 20);
    let mut signalled = false;
    reqwest::Body::wrap_stream(futures_util::stream::poll_fn(move |_| {
        if data.is_empty() {
            return std::task::Poll::Ready(None);
        }
        let frame = data.split_to(data.len().min(64 << 10));
        if !signalled && data.len() <= lead {
            signalled = true;
            notify(false);
        }
        if data.is_empty() {
            notify(true);
        }
        std::task::Poll::Ready(Some(Ok::<_, std::io::Error>(frame)))
    }))
}

async fn send_and_parse<T: DeserializeOwned>(
    result: Result<Response, reqwest::Error>,
    trace: &mut Trace<'_>,
) -> Result<ApiResponse<T>, String> {
    match result {
        Ok(resp) => {
            let status = resp.status();
            trace.status(status.as_u16());
            let headers = trace.debugging().then(|| resp.headers().clone());
            let text = resp.text().await.map_err(|e| {
                if let Some(headers) = &headers { trace.response(headers, ""); }
                trace.failed(if e.is_timeout() { "响应超时" } else { "读取响应失败" });
                e.without_url().to_string()
            })?;
            if let Some(headers) = &headers { trace.response(headers, &text); }
            if !status.is_success() && status.as_u16() != 200 {
                trace.response_error(&text, "HTTP 状态异常");
                return Err(format!("HTTP {}", status));
            }
            let result = serde_json::from_str::<ApiResponse<T>>(&text).map_err(|e| {
                trace.response_error(&text, "响应解析失败");
                format!("JSON 解析失败: {} 行 {} 列", e.line(), e.column())
            })?;
            trace.finish(Some(result.code), (!result.is_ok()).then_some("业务失败"));
            Ok(result)
        }
        Err(e) => {
            trace.transport_error(&e);
            Err(e.without_url().to_string())
        }
    }
}

fn urlenc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            _ => out.push_str(&format!("%{:02X}", byte)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Switched;

    impl NodeMonitor for Switched {
        fn switched(&self) -> BoxFuture<'_, ()> {
            Box::pin(std::future::ready(()))
        }

        fn transport_failure(&self, _: &str) {
            panic!("a cancelled request must not report network failure");
        }
    }

    #[tokio::test]
    async fn switch_cancels_regular_requests_but_upload_remains_pinned() {
        let (tx, rx) = std::sync::mpsc::channel();
        let client = ApiClient::new("http://127.0.0.1:1/", "", "")
            .with_node_monitor(Switched)
            .with_http_observer(move |event| { let _ = tx.send(event); });
        let result = client.get::<serde_json::Value>("/ping", None).await;
        assert_eq!(result.unwrap_err(), NODE_SWITCHED);
        assert!(client.for_upload_session().monitor.is_none());
        assert!(client.monitor.is_some());
        let events: Vec<_> = rx.try_iter().collect();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].id, events[1].id);
        assert_eq!(events[1].failure, Some("节点切换"));
        assert!(events[1].status.is_none());
    }

    #[tokio::test]
    async fn request_uses_versioned_path_device_headers_and_response_envelope() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = ApiClient::new(
            &format!("http://{}/", listener.local_addr().unwrap()),
            "testing",
            "unit",
        );
        client.client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        let server = tokio::task::spawn_blocking(move || {
            listener.set_nonblocking(true).unwrap();
            let start = std::time::Instant::now();
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && start.elapsed() < Duration::from_secs(4) => std::thread::sleep(Duration::from_millis(5)),
                    Err(e) => panic!("accept: {e}"),
                }
            };
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut lines = BufReader::new(&socket).lines().map(Result::unwrap);
            assert_eq!(lines.next().unwrap(), "GET /v1/ping HTTP/1.1");
            let headers = lines
                .take_while(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
                .to_lowercase();
            assert!(headers.contains("token: testing"));
            assert!(headers.contains("device-id: unit"));
            let body = r#"{"code":200,"message":"ok","data":27}"#;
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });
        let response = client
            .get::<u64>(super::super::routes::PING, None)
            .await
            .unwrap();
        server.await.unwrap();
        assert!(response.is_ok());
        assert_eq!(response.data, Some(27));
    }

    #[test]
    fn urlenc_encodes_utf8_and_reserved_bytes() {
        assert_eq!(
            urlenc("/@space/我的文件/a b.png"),
            "%2F%40space%2F%E6%88%91%E7%9A%84%E6%96%87%E4%BB%B6%2Fa%20b.png"
        );
    }
}

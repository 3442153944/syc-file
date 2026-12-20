//! 每个工作任务维护一条认证连接，界面消费慢时不得阻塞同步。
use super::{wire::Wire, *};
use crate::client_core::api::debug;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use futures_util::{SinkExt, StreamExt};
use std::collections::VecDeque;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::{
    tungstenite::{
        handshake::{client::generate_key, derive_accept_key},
        protocol::{Role, WebSocketConfig},
        Message,
    },
    WebSocketStream,
};

const LIMIT: usize = 1024 * 1024;

// 未启用调试时不生成字符串、不解析帧，也不改动原有的同步消息队列。
macro_rules! ws_trace {
    ($($args:tt)*) => {
        if debug::ws_enabled() {
            debug::ws(format!($($args)*));
        }
    };
}

// 工作任务退出或凭证变更会直接取消 future，不能仅依赖收到 Close 帧判断关闭。
struct ConnectionTrace;
impl Drop for ConnectionTrace {
    fn drop(&mut self) {
        ws_trace!("连接已释放");
    }
}

fn trace_handshake(response: &reqwest::Response, text: &str) {
    if !debug::ws_enabled() {
        return;
    }
    debug::ws(format!(
        "← 握手 HTTP {} {}",
        response.status().as_u16(),
        debug::response(response.headers(), text)
    ));
}

#[derive(Default)]
pub(super) struct Inbox {
    pub state: &'static str,
    frames: VecDeque<(bool, Vec<u8>)>,
    bytes: usize,
    offset: usize,
    pub read_at: Option<Instant>,
    lost: u64,
}
impl Inbox {
    fn push(&mut self, binary: bool, data: Vec<u8>) {
        // 界面重新连接后不补发长时间离线期间积累的过期事件。
        if self
            .read_at
            .is_some_and(|at| at.elapsed() > Duration::from_secs(15))
        {
            self.frames.clear();
            self.bytes = 0;
            self.offset = 0;
            return;
        }
        if self.frames.len() >= 256 || self.bytes + data.len() > 2 * LIMIT {
            self.lost += 1;
            return;
        }
        self.bytes += data.len();
        self.frames.push_back((binary, data));
    }
    pub fn poll(&mut self) -> Value {
        if self
            .read_at
            .is_some_and(|at| at.elapsed() > Duration::from_secs(15))
        {
            *self = Self {
                state: self.state,
                ..Default::default()
            };
        }
        self.read_at = Some(Instant::now());
        let mut budget = 48 * 1024;
        let mut frames = vec![];
        while let Some((binary, data)) = self.frames.front() {
            let end = (self.offset + budget).min(data.len());
            let last = end == data.len();
            frames.push(json!([
                binary,
                STANDARD.encode(&data[self.offset..end]),
                self.offset == 0,
                last
            ]));
            budget -= end - self.offset;
            self.offset = end;
            if last {
                self.bytes -= data.len();
                self.frames.pop_front();
                self.offset = 0;
            }
            if budget == 0 {
                break;
            }
        }
        json!({"state":self.state,"frames":frames,"more":!self.frames.is_empty(),"lost":self.lost})
    }
}

// 请求头只传 ASCII，按 UTF-16 码元转义设备名，
// 确保 Go 的 JSON 解码器能还原辅助平面字符。
fn device_header(info: &Value) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for unit in info.to_string().encode_utf16() {
        if (32..127).contains(&unit) {
            out.push(unit as u8 as char)
        } else {
            write!(&mut out, "\\u{unit:04x}").unwrap()
        }
    }
    out
}

pub type Socket = WebSocketStream<reqwest::Upgraded>;

/// 只建立桌面连接，不创建同步任务、额外连接或重试循环。握手和认证与同步端共用。
pub async fn desktop_connect(
    base: &str,
    token: &str,
    device: &str,
    info: &Value,
) -> std::result::Result<Socket, String> {
    let wire = Wire::new(base, token, device, Vec::new())?;
    let field = |key: &str, alias: &str| {
        info[key].as_str().or_else(|| info[alias].as_str()).filter(|s| !s.is_empty())
    };
    upgrade(
        &wire,
        info,
        field("deviceType", "device_type").unwrap_or("desktop"),
        field("deviceName", "device_name").unwrap_or(""),
        info["platform"].as_str().filter(|s| !s.is_empty()).unwrap_or(std::env::consts::OS),
        field("appVersion", "app_version").unwrap_or(""),
    ).await
}

/// 携带设备信息和当前凭证建立连接，握手失败时交由外层处理重连。
async fn handshake(w: &Wire, info: &Value) -> Result<Socket> {
    let field = |k: &str| info[k].as_str().unwrap_or("");
    upgrade(
        w,
        info,
        "android",
        field("deviceName"),
        &format!("android_{}", field("osVersion")),
        field("appVersion"),
    ).await
}

async fn upgrade(
    w: &Wire,
    info: &Value,
    device_type: &str,
    device_name: &str,
    platform: &str,
    app_version: &str,
) -> Result<Socket> {
    let mut url =
        url::Url::parse(&Endpoint::new(&w.base)?.url("ws/connect")?).map_err(|_| "地址错误")?;
    url.query_pairs_mut()
        .append_pair("device_id", &w.device)
        .append_pair("device_type", device_type)
        .append_pair("device_name", device_name)
        .append_pair("platform", platform)
        .append_pair("app_version", app_version);
    let token = w.token.lock().unwrap().clone();
    if token.is_empty() {
        ws_trace!("等待认证信息，暂不握手");
        return Err("connecting".into());
    }
    let key = generate_key();
    let request = w
        .http
        .get(url)
        .version(reqwest::Version::HTTP_11)
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Key", &key)
        .header("Sec-WebSocket-Version", "13")
        .header("Token", token)
        .header("User-Agent", "FileSyncApp/1.0.0")
        .header("X-Device-Info", device_header(info));
    if debug::ws_enabled() {
        // 仅在用户开启明文调试时生成握手副本，原始请求仍由 builder 发送。
        if let Some(snapshot) = request.try_clone().and_then(|r| r.build().ok()) {
            debug::ws(format!("→ 握手 {}", debug::request(&snapshot)));
        }
    }
    let res = request.send().await.map_err(|err| {
        let kind = if err.is_timeout() { "超时" } else if err.is_connect() { "连接失败" } else { "请求失败" };
        ws_trace!("握手{kind}");
        "offline"
    })?;
    if res.status() != 101 {
        let mut denied = res.status() == 401;
        if res.status() == 200 {
            let mut res = res;
            let mut body = vec![];
            while let Ok(Some(b)) = res.chunk().await {
                if body.len() + b.len() > 8192 {
                    break;
                }
                body.extend_from_slice(&b)
            }
            denied = serde_json::from_slice::<Value>(&body).is_ok_and(|v| v["code"] == 401);
            if debug::ws_enabled() {
                trace_handshake(&res, &String::from_utf8_lossy(&body));
            }
        } else {
            trace_handshake(&res, "");
        }
        return Err(if denied { "unauthorized" } else { "offline" }.into());
    }
    trace_handshake(&res, "");
    let header = |name: &str| {
        res.headers()
            .get(name)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("")
    };
    if !header("upgrade").eq_ignore_ascii_case("websocket")
        || !header("connection")
            .split(',')
            .any(|s| s.trim().eq_ignore_ascii_case("upgrade"))
        || header("sec-websocket-accept") != derive_accept_key(key.as_bytes())
        || res.headers().contains_key("sec-websocket-extensions")
        || res.headers().contains_key("sec-websocket-protocol")
    {
        ws_trace!("握手响应头校验失败");
        return Err("offline".into());
    }
    let stream = res.upgrade().await.map_err(|_| {
        ws_trace!("HTTP 升级失败");
        "offline"
    })?;
    let config = WebSocketConfig {
        max_message_size: Some(LIMIT),
        max_frame_size: Some(LIMIT),
        ..Default::default()
    };
    Ok(WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await)
}

fn event(text: &str) -> Option<Value> {
    let mut v: Value = serde_json::from_str(text).ok()?;
    if v["type"] != "file_sync" || !v["content"].is_object() {
        return None;
    }
    Some(v["content"].take())
}

/// 消费单条连接的消息，将同步事件交给工作任务，界面订阅与后台处理相互独立。
async fn pump(mut socket: Socket, status: &Mutex<Status>, tx: Option<&mpsc::Sender<Value>>) {
    let mut ping = tokio::time::interval(Duration::from_secs(20));
    ping.tick().await;
    let mut pending = false;
    loop {
        tokio::select! {
            _=ping.tick()=>{
                if pending {
                    ws_trace!("心跳超时，未收到 Pong");
                    return
                }
                match timeout(Duration::from_secs(8),socket.send(Message::Ping(vec![]))).await {
                    Ok(Ok(())) => { ws_trace!("→ Ping 0 B"); }
                    Ok(Err(_)) => { ws_trace!("Ping 发送失败"); return }
                    Err(_) => { ws_trace!("Ping 发送超时"); return }
                }
                pending=true;
            }
            m=socket.next()=>{
                let (binary,data)=match m{
                    Some(Ok(Message::Text(t)))=>{
                        ws_trace!("← 文本 {} B {}", t.len(), debug::frame(&t));
                        if let Some(tx)=tx{
                            if let Some(v)=event(&t){
                                if tx.try_send(v).is_err(){
                                    ws_trace!("同步事件队列已满或关闭");
                                    return
                                }
                            }
                        }
                        (false,t.into_bytes())
                    }
                    Some(Ok(Message::Binary(b)))=>{
                        ws_trace!("← 二进制 {} B {b:02x?}", b.len());
                        (true,b)
                    }
                    Some(Ok(Message::Pong(b)))=>{
                        ws_trace!("← Pong {} B {b:02x?}", b.len());
                        pending=false;
                        continue
                    }
                    Some(Ok(Message::Ping(b)))=>{
                        ws_trace!("← Ping {} B {b:02x?}", b.len());
                        // tungstenite 在读到 Ping 时已排入 Pong，沿用原来的 flush。
                        match timeout(Duration::from_secs(8),socket.flush()).await {
                            Ok(Ok(())) => { ws_trace!("→ Pong {} B {b:02x?}", b.len()); }
                            Ok(Err(_)) => { ws_trace!("Pong 发送失败"); return }
                            Err(_) => { ws_trace!("Pong 发送超时"); return }
                        }
                        continue
                    }
                    Some(Ok(Message::Close(frame)))=>{
                        ws_trace!("← Close 关闭码 {:?}", frame.map(|f| u16::from(f.code)));
                        return
                    }
                    Some(Ok(_))=>{ ws_trace!("收到未处理的底层帧"); return }
                    Some(Err(err))=>{
                        // 错误详情可能附带请求地址或文本内容，只记录传输层错误类型。
                        if let tokio_tungstenite::tungstenite::Error::Io(io) = err {
                            ws_trace!("读取异常 I/O {:?}", io.kind());
                        } else {
                            ws_trace!("WebSocket 帧读取异常");
                        }
                        return
                    }
                    None=>{ ws_trace!("对端结束消息流"); return }
                };
                status.lock().unwrap().inbox.push(binary,data)
            }
        }
    }
}

pub(super) async fn listen(
    w: Wire,
    info: Value,
    status: Arc<Mutex<Status>>,
    tx: Option<mpsc::Sender<Value>>,
    paired: bool,
    retry: u64,
) {
    let state = |s| status.lock().unwrap().inbox.state = s;
    loop {
        state("connecting");
        ws_trace!("开始连接 /ws/connect");
        let attempt = async {
            match timeout(Duration::from_secs(15), handshake(&w, &info)).await {
                Ok(Ok(socket)) => {
                    let _trace = ConnectionTrace;
                    state("connected");
                    ws_trace!("连接已建立");
                    if let Some(tx) = &tx {
                        if tx.send(Value::Null).await.is_err() {
                            ws_trace!("同步任务已关闭");
                            return;
                        }
                    }
                    pump(socket, &status, tx.as_ref()).await;
                }
                Ok(Err(e)) if e == "unauthorized" => {
                    state("unauthorized");
                    if paired {
                        ws_trace!("认证过期，通知续期，30 秒后重试");
                        w.expired.notify_one();
                        sleep(Duration::from_secs(30)).await
                    } else {
                        ws_trace!("认证失败，等待登录信息更新");
                        std::future::pending::<()>().await
                    }
                    return;
                }
                Ok(Err(_)) => { ws_trace!("连接未建立"); }
                Err(_) => { ws_trace!("握手超时（15 秒）"); }
            }
            state("offline");
            ws_trace!("等待 {} 毫秒后重试", retry.clamp(1000, 60000));
            sleep(Duration::from_millis(retry.clamp(1000, 60000))).await;
        };
        tokio::select! {
            biased;
            _ = w.changed.notified() => { ws_trace!("认证信息变更，重新连接"); }
            _ = attempt => {}
        }
    }
}
#[cfg(test)]
pub(super) async fn test_upgrade(w: &Wire) -> bool {
    let Ok(mut stream) = handshake(w, &json!({})).await else {
        return false;
    };
    matches!(timeout(Duration::from_secs(5),stream.next()).await,Ok(Some(Ok(Message::Text(s)))) if s=="ok")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    use tokio_tungstenite::{
        accept_hdr_async,
        tungstenite::handshake::server::{Request, Response},
    };

    #[tokio::test]
    async fn sync_without_ui_and_renewal() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let w = Wire::new(
            &format!("http://{}/v1", listener.local_addr().unwrap()),
            "first",
            "a &b",
            vec![],
        )
        .unwrap();
        let (tx, mut rx) = mpsc::channel(4);
        let status = Arc::new(Mutex::new(Status::default()));
        let worker = tokio::spawn(listen(
            w.clone(),
            json!({"deviceName":"中文📱"}),
            status.clone(),
            Some(tx),
            false,
            1000,
        ));
        timeout(Duration::from_secs(15), async {
            for token in ["first", "next"] {
                let (s, _) = listener.accept().await.unwrap();
                let mut socket = accept_hdr_async(s, |req: &Request, res: Response| {
                    assert_eq!(req.headers()["token"], token);
                    let info: Value =
                        serde_json::from_slice(req.headers()["x-device-info"].as_bytes()).unwrap();
                    assert_eq!(info["deviceName"], "中文📱");
                    assert_eq!(req.uri().path(), "/v1/ws/connect");
                    assert!(req.uri().query().unwrap().contains("device_id=a+%26b"));
                    Ok(res)
                })
                .await
                .unwrap();
                assert_eq!(rx.recv().await, Some(Value::Null));
                socket.send(Message::Ping(vec![7])).await.unwrap();
                assert_eq!(
                    socket.next().await.unwrap().unwrap(),
                    Message::Pong(vec![7])
                );
                socket.send(Message::Text("not json".into())).await.unwrap();
                socket.send(Message::Binary(vec![0, 2])).await.unwrap();
                let content = json!({"event":"task_created","folder_id":4,"task_id":9});
                socket
                    .send(Message::Text(
                        json!({"type":"file_sync","content":content}).to_string(),
                    ))
                    .await
                    .unwrap();
                assert_eq!(rx.recv().await, Some(content));
                let out = status.lock().unwrap().inbox.poll();
                assert_eq!(out["frames"].as_array().unwrap().len(), 3);
                assert_eq!(out["frames"][1][1], "AAI=");
                if token == "first" {
                    w.renew("next").unwrap();
                    assert!(socket.next().await.map_or(true, |r| r.is_err()));
                }
            }
        })
        .await
        .unwrap();
        worker.abort()
    }

    #[tokio::test]
    async fn unauthorized_business_response() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let w = Wire::new(
            &format!("http://{}", listener.local_addr().unwrap()),
            "bad",
            "phone",
            vec![],
        )
        .unwrap();
        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0; 4096];
            assert!(s.read(&mut buf).await.unwrap() > 0);
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\n{\"code\":401}")
                .await
                .unwrap();
        });
        assert_eq!(
            handshake(&w, &json!({})).await.err().as_deref(),
            Some("unauthorized")
        );
        server.await.unwrap();
    }

    #[test]
    fn bounded_ui_chunks() {
        let mut q = Inbox::default();
        q.push(true, vec![1; LIMIT]);
        q.push(true, vec![2; LIMIT]);
        q.push(true, vec![3; 1]);
        assert_eq!(q.lost, 1);
        let mut total = 0;
        loop {
            let msg = q.poll();
            assert!(msg.to_string().len() < 100 * 1024);
            for f in msg["frames"].as_array().unwrap() {
                total += STANDARD.decode(f[1].as_str().unwrap()).unwrap().len()
            }
            if msg["more"] != true {
                break;
            }
        }
        assert_eq!(total, 2 * LIMIT);
    }
}

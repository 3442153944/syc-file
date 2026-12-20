//! 每个工作任务维护一条认证连接，界面消费慢时不得阻塞同步。
use super::{wire::Wire, *};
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

type Socket = WebSocketStream<reqwest::Upgraded>;

/// 携带设备信息和当前凭证建立连接，握手失败时交由外层处理重连。
async fn handshake(w: &Wire, info: &Value) -> Result<Socket> {
    let mut url =
        url::Url::parse(&Endpoint::new(&w.base)?.url("ws/connect")?).map_err(|_| "地址错误")?;
    let field = |k: &str| info[k].as_str().unwrap_or("");
    url.query_pairs_mut()
        .append_pair("device_id", &w.device)
        .append_pair("device_type", "android")
        .append_pair("device_name", field("deviceName"))
        .append_pair("platform", &format!("android_{}", field("osVersion")))
        .append_pair("app_version", field("appVersion"));
    let token = w.token.lock().unwrap().clone();
    if token.is_empty() {
        return Err("connecting".into());
    }
    let key = generate_key();
    let res = w
        .http
        .get(url)
        .version(reqwest::Version::HTTP_11)
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Key", &key)
        .header("Sec-WebSocket-Version", "13")
        .header("Token", token)
        .header("User-Agent", "FileSyncApp/1.0.0")
        .header("X-Device-Info", device_header(info))
        .send()
        .await
        .map_err(|_| "offline")?;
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
        }
        return Err(if denied { "unauthorized" } else { "offline" }.into());
    }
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
        return Err("offline".into());
    }
    let stream = res.upgrade().await.map_err(|_| "offline")?;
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
                if pending {return}
                if !matches!(timeout(Duration::from_secs(8),socket.send(Message::Ping(vec![]))).await,Ok(Ok(()))){return}
                pending=true;
            }
            m=socket.next()=>{
                let (binary,data)=match m{
                    Some(Ok(Message::Text(t)))=>{
                        if let Some(tx)=tx{
                            if let Some(v)=event(&t){
                                if tx.try_send(v).is_err(){return}
                            }
                        }
                        (false,t.into_bytes())
                    }
                    Some(Ok(Message::Binary(b)))=>(true,b),
                    Some(Ok(Message::Pong(_)))=>{pending=false;continue}
                    Some(Ok(Message::Ping(_)))=>{
                        if !matches!(timeout(Duration::from_secs(8),socket.flush()).await,Ok(Ok(()))){return}
                        continue
                    }
                    _=>return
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
        let attempt = async {
            match timeout(Duration::from_secs(15), handshake(&w, &info)).await {
                Ok(Ok(socket)) => {
                    state("connected");
                    if let Some(tx) = &tx {
                        if tx.send(Value::Null).await.is_err() {
                            return;
                        }
                    }
                    pump(socket, &status, tx.as_ref()).await;
                }
                Ok(Err(e)) if e == "unauthorized" => {
                    state("unauthorized");
                    if paired {
                        w.expired.notify_one();
                        sleep(Duration::from_secs(30)).await
                    } else {
                        std::future::pending::<()>().await
                    }
                    return;
                }
                _ => {}
            }
            state("offline");
            sleep(Duration::from_millis(retry.clamp(1000, 60000))).await;
        };
        tokio::select! {biased;_=w.changed.notified()=>{},_=attempt=>{}}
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

//! Windows desktop upload meter. One pool per transfer; count only its TCP streams.
use futures_util::future::BoxFuture;
use hyper::{Request, Uri};
use hyper_tls::{HttpsConnector, MaybeHttpsStream};
use hyper_util::{
    client::{
        legacy::{
            connect::{proxy::Tunnel, Connected, Connection, HttpConnector},
            Client,
        },
        proxy::matcher::Matcher,
    },
    rt::{TokioExecutor, TokioIo, TokioTimer},
};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    io,
    mem::size_of,
    os::windows::io::AsRawSocket,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};
use tower_service::Service;
use windows_sys::Win32::Networking::WinSock::{TCP_INFO_v0, WSAIoctl, SIO_TCP_INFO};

type Error = Box<dyn std::error::Error + Send + Sync>;

#[cfg(test)]
use crate::api::client::staged_body;

// Handles in the registry stay open until Wire::drop removes them under the same lock.
fn bytes_out(socket: usize) -> Option<u64> {
    tcp_info(socket).map(|info| info.BytesOut)
}
fn tcp_info(socket: usize) -> Option<TCP_INFO_v0> {
    let version = 0u32;
    let mut info = std::mem::MaybeUninit::<TCP_INFO_v0>::zeroed();
    let mut got = 0u32;
    // SAFETY: synchronous Winsock call, live socket, buffers match TCP_INFO version 0.
    unsafe {
        let rc = WSAIoctl(
            socket,
            SIO_TCP_INFO,
            (&version as *const u32).cast(),
            size_of::<u32>() as u32,
            info.as_mut_ptr().cast(),
            size_of::<TCP_INFO_v0>() as u32,
            &mut got,
            std::ptr::null_mut(),
            None,
        );
        if rc == 0 && got as usize >= size_of::<TCP_INFO_v0>() {
            Some(info.assume_init())
        } else {
            None
        }
    }
}

#[derive(Default)]
struct Counters {
    closed: u64,
    opened: u64,
    retired: u64,
    retries: u64,
    targets: HashMap<usize, String>,
    live: HashMap<usize, u64>,
}
#[derive(Clone, Default)]
pub(crate) struct Traffic(Arc<Mutex<Counters>>);
impl Traffic {
    pub(crate) fn total(&self) -> u64 {
        let mut c = self.0.lock();
        for (&socket, last) in &mut c.live {
            if let Some(sent) = bytes_out(socket) {
                *last = sent.max(*last);
            }
        }
        c.closed + c.live.values().sum::<u64>()
    }
}

// 同一任务所有连接用同一单调时钟采样；空闲两秒后速度归零。
pub(crate) struct WireRate {
    traffic: Traffic,
    prev: (std::time::Instant, u64, u64),
    samples: std::collections::VecDeque<(std::time::Instant, u64)>,
}
impl WireRate {
    pub(crate) fn new(traffic: Traffic) -> Self {
        let samples =
            std::collections::VecDeque::from([(std::time::Instant::now(), traffic.total())]);
        Self {
            prev: (samples[0].0, samples[0].1, 0),
            traffic,
            samples,
        }
    }
    pub(crate) fn restart(self) -> Self {
        Self::new(self.traffic)
    }
    pub(crate) fn sample(&mut self) -> f64 {
        let now = std::time::Instant::now();
        let bytes = self.traffic.total();
        let dt = now.duration_since(self.prev.0).as_secs_f64();
        if dt >= 1.0 {
            let c = self.traffic.0.lock();
            let mut retry = c.retries;
            let mut flight = 0u64;
            let mut sockets = Vec::new();
            for &socket in c.live.keys() {
                if let Some(i) = tcp_info(socket) {
                    retry += i.BytesRetrans as u64;
                    flight += i.BytesInFlight as u64;
                    sockets.push(format!(
                        "{}#{}:{}/{}/{}/{}/{}",
                        c.targets.get(&socket).map(String::as_str).unwrap_or("-"),
                        socket,
                        i.BytesOut,
                        i.RttUs,
                        i.BytesInFlight,
                        i.Cwnd,
                        i.BytesRetrans
                    ));
                }
            }
            let (opened, retired) = (c.opened, c.retired);
            sockets.sort();
            drop(c);
            crate::logger::info("upload",format!("[tcp] tx_Bps={:.0} inflight_B={} retrans_delta_B={} opened={} closed={} sockets(host#id:tx_B/rtt_us/flight_B/cwnd_B/retrans_B)={}",
                bytes.saturating_sub(self.prev.1) as f64/dt,flight,retry.saturating_sub(self.prev.2),opened,retired,sockets.join(",")));
            self.prev = (now, bytes, retry);
        }
        self.update(now, bytes)
    }
    fn update(&mut self, now: std::time::Instant, bytes: u64) -> f64 {
        self.samples.push_back((now, bytes));
        while self.samples.len() > 2
            && now.duration_since(self.samples[1].0) >= Duration::from_secs(2)
        {
            self.samples.pop_front();
        }
        let (start, base) = self.samples[0];
        let dt = now.duration_since(start).as_secs_f64();
        if dt < 0.25 {
            return 0.0;
        }
        bytes.saturating_sub(base) as f64 / dt
    }
}

struct Wire {
    tcp: TcpStream,
    traffic: Traffic,
    kernel: bool,
    proxy: bool,
}
impl Wire {
    fn new(tcp: TcpStream, traffic: Traffic, proxy: bool, target: String) -> Self {
        let socket = tcp.as_raw_socket() as usize;
        traffic.0.lock().opened += 1;
        let sent = bytes_out(socket);
        if let Some(n) = sent {
            let mut counters = traffic.0.lock();
            counters.live.insert(socket, n);
            counters.targets.insert(socket, target);
        } else {
            crate::logger::warn(
                "upload",
                "TCP_INFO 不可用，按 TCP 套接字实际写入量计速".to_string(),
            );
        }
        Self {
            tcp,
            traffic,
            kernel: sent.is_some(),
            proxy,
        }
    }
}
impl Drop for Wire {
    fn drop(&mut self) {
        self.traffic.0.lock().retired += 1;
        if self.kernel {
            let s = self.tcp.as_raw_socket() as usize;
            let mut c = self.traffic.0.lock();
            c.targets.remove(&s);
            if let Some(last) = c.live.remove(&s) {
                if let Some(i) = tcp_info(s) {
                    c.closed += i.BytesOut.max(last);
                    c.retries += i.BytesRetrans as u64;
                } else {
                    c.closed += last;
                }
            }
        }
    }
}
impl Connection for Wire {
    fn connected(&self) -> Connected {
        Connected::new().proxy(self.proxy)
    }
}
impl AsyncRead for Wire {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_read(cx, buf)
    }
}
impl AsyncWrite for Wire {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.tcp).poll_write(cx, buf);
        if !self.kernel {
            if let Poll::Ready(Ok(n)) = result {
                self.traffic.0.lock().closed += n as u64;
            }
        }
        result
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_shutdown(cx)
    }
}

#[derive(Clone)]
struct Tcp {
    target: String,
    http: HttpConnector,
    traffic: Traffic,
    proxy: bool,
}
impl Service<Uri> for Tcp {
    type Response = TokioIo<Wire>;
    type Error = Error;
    type Future = BoxFuture<'static, Result<Self::Response, Error>>;
    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Error>> {
        Poll::Ready(Ok(()))
    }
    fn call(&mut self, uri: Uri) -> Self::Future {
        let mut c = self.clone();
        Box::pin(async move {
            let tcp = c.http.call(uri).await?.into_inner();
            Ok(TokioIo::new(Wire::new(tcp, c.traffic, c.proxy, c.target)))
        })
    }
}

// Keep the system proxy, NO_PROXY, native TLS and HTTP/1.1 behavior.
#[derive(Clone)]
struct Route {
    tcp: Tcp,
    tls: tokio_native_tls::TlsConnector,
    proxies: Arc<Matcher>,
}
impl Service<Uri> for Route {
    type Response = MaybeHttpsStream<TokioIo<Wire>>;
    type Error = Error;
    type Future = BoxFuture<'static, Result<Self::Response, Error>>;
    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Error>> {
        Poll::Ready(Ok(()))
    }
    fn call(&mut self, dst: Uri) -> Self::Future {
        let mut tcp = self.tcp.clone();
        tcp.target = dst.host().unwrap_or("-").to_owned();
        let tls = self.tls.clone();
        let route = self.proxies.intercept(&dst);
        Box::pin(async move {
            let Some(proxy) = route else {
                return Ok(MaybeHttpsStream::Http(tcp.call(dst).await?));
            };
            let address = proxy.uri().clone();
            if !matches!(address.scheme_str(), Some("http" | "https")) {
                return Err("不支持的上传代理协议".into());
            }
            tcp.proxy = dst.scheme_str() == Some("http");
            let mut connector = HttpsConnector::from((tcp, tls));
            if dst.scheme_str() == Some("http") {
                return connector.call(address).await;
            }
            let mut tunnel = Tunnel::new(address, connector);
            if let Some(auth) = proxy.basic_auth() {
                tunnel = tunnel.with_auth(auth.clone());
            }
            Ok(tunnel.call(dst).await?)
        })
    }
}
#[derive(Clone)]
pub(crate) struct Pool {
    client: Client<HttpsConnector<Route>, reqwest::Body>,
    proxies: Arc<Matcher>,
}
impl Pool {
    pub(crate) fn new(traffic: Traffic) -> Result<Self, String> {
        Self::with_proxy(traffic, Arc::new(Matcher::from_system()))
    }
    fn with_proxy(traffic: Traffic, proxies: Arc<Matcher>) -> Result<Self, String> {
        let mut http = HttpConnector::new();
        http.enforce_http(false);
        http.set_nodelay(true);
        http.set_connect_timeout(Some(Duration::from_secs(15)));
        let tls = tokio_native_tls::TlsConnector::from(
            tokio_native_tls::native_tls::TlsConnector::new().map_err(|e| e.to_string())?,
        );

        let route = Route {
            tcp: Tcp {
                target: String::new(),
                http,
                traffic,
                proxy: false,
            },
            tls: tls.clone(),
            proxies: proxies.clone(),
        };
        let client = Client::builder(TokioExecutor::new())
            .pool_timer(TokioTimer::new())
            .pool_idle_timeout(Duration::from_secs(90))
            .build(HttpsConnector::from((route, tls)));
        Ok(Self { client, proxies })
    }
    pub(crate) async fn send(&self, req: reqwest::Request) -> Result<reqwest::Response, String> {
        let mut request: Request<reqwest::Body> =
            req.try_into().map_err(|e: reqwest::Error| e.to_string())?;
        if request.uri().scheme_str() == Some("http") {
            if let Some(p) = self.proxies.intercept(request.uri()) {
                if let Some(auth) = p.basic_auth() {
                    request
                        .headers_mut()
                        .insert(hyper::header::PROXY_AUTHORIZATION, auth.clone());
                }
            }
        }
        let resp = self
            .client
            .request(request)
            .await
            .map_err(|e| format!("上传连接失败: {e} {:?}", std::error::Error::source(&e)))?;
        Ok(reqwest::Response::from(resp.map(reqwest::Body::wrap)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn tcp_info_before_ack_and_no_cross_task_double_count() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let (release, wait) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                assert!(headers.len() < 8192);
                headers.push(sock.read_u8().await.unwrap());
            }
            assert!(String::from_utf8(headers)
                .unwrap()
                .to_ascii_lowercase()
                .contains("content-length: 1048576"));
            let mut buf = vec![0; 1 << 20];
            sock.read_exact(&mut buf).await.unwrap();
            assert!(buf.iter().all(|b| *b == 1));
            tx.send(()).unwrap();
            wait.await.unwrap();
            sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await
                .unwrap();
        });
        let traffic = Traffic::default();
        let other = Traffic::default();
        let pool = Pool::with_proxy(traffic.clone(), Arc::new(Matcher::builder().build())).unwrap();
        let req = reqwest::Client::new()
            .post(format!("http://{addr}/file/upload/chunk"))
            .body(vec![1u8; 1 << 20])
            .build()
            .unwrap();
        let task = tokio::spawn(async move { pool.send(req).await.unwrap().text().await.unwrap() });
        tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .unwrap()
            .unwrap();
        assert!(!task.is_finished());
        assert_eq!(traffic.0.lock().live.len(), 1);
        let n = traffic.total();
        eprintln!("before HTTP response: {n} TCP bytes");
        assert!(n >= 1 << 20 && n < 2 << 20);
        let socket = *traffic.0.lock().live.keys().next().unwrap();
        assert_eq!(bytes_out(socket), Some(n));
        assert_eq!(other.total(), 0);
        release.send(()).unwrap();
        assert_eq!(task.await.unwrap(), "ok");
        server.await.unwrap();
        let final_count = traffic.total();
        assert!(final_count >= n && final_count < 2 * n);
        assert_eq!(traffic.total(), final_count);
    }
}

#[cfg(test)]
#[test]
fn upload_wire_rate_tracks_send_idle_and_resume() {
    let traffic = Traffic::default();
    let mut meter = WireRate::new(traffic.clone());
    let t = meter.samples[0].0;
    for i in 1..=6 {
        assert_eq!(
            meter.update(t + Duration::from_millis(i * 500), i * 12_000_000),
            24_000_000.0
        );
    }
    assert_eq!(meter.update(t + Duration::from_secs(5), 72_000_000), 0.0);
    traffic.0.lock().closed = 88_000_000;
    let mut resumed = meter.restart();
    assert_eq!(
        resumed.update(resumed.samples[0].0 + Duration::from_secs(1), 89_000_000),
        1_000_000.0
    );
}

#[cfg(test)]
#[tokio::test]
#[ignore = "explicit HTTPS endpoint required"]
async fn upload_wire_tls_reuse() {
    let uri = std::env::var("FILESYNC_TEST_PING").unwrap();
    let traffic = Traffic::default();
    let pool = Pool::new(traffic.clone()).unwrap();
    let client = reqwest::Client::new();
    let mut last = 0;
    for _ in 0..3 {
        let res = tokio::time::timeout(
            Duration::from_secs(12),
            pool.send(client.get(&uri).build().unwrap()),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(res.status(), 200);
        assert_eq!(res.json::<serde_json::Value>().await.unwrap()["code"], 200);
        let n = traffic.total();
        eprintln!("TCP bytes: {n}");
        assert!(n > last);
        assert_eq!(traffic.0.lock().live.len(), 1);
        assert_eq!(traffic.0.lock().closed, 0);
        last = n;
    }
}

#[cfg(test)]
#[tokio::test]
async fn upload_wire_stages_preserve_payload_and_signal_once() {
    use hyper::body::Body;
    for size in [64 << 10, 256 << 10, 8 << 20] {
        let signals = Arc::new(Mutex::new(Vec::new()));
        let copy = signals.clone();
        let mut body = staged_body(vec![17; size], Box::new(move |done| copy.lock().push(done)));
        let mut bytes = 0;
        while let Some(frame) =
            futures_util::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await
        {
            let chunk = frame.unwrap().into_data().unwrap();
            assert!(chunk.iter().all(|b| *b == 17));
            bytes += chunk.len();
            if size > 65536 && bytes == size - (size / 4).min(1 << 20) {
                assert_eq!(*signals.lock(), vec![false]);
            }
        }
        assert_eq!(bytes, size);
        assert_eq!(*signals.lock(), vec![false, true]);
    }
}

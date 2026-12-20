use super::{Endpoint, Result};
use crate::upload::{self, HostFuture, RequestBody, Response, UploadHost, UploadRequest};
use crate::upload_planner::{PersistedState, PlannerNodeConfig};
use bytes::Bytes;
use http_body::{Body, Frame, SizeHint};
use serde_json::Value;
use std::{
    io::Write,
    path::Path,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::Duration,
};

// 等 Hyper 实际读取尾部分片再通知阶段变化，避免刚入队就提前上报。
struct Frames {
    data: Bytes,
    lead: usize,
    stage: Box<dyn Fn(bool) + Send + Sync>,
}
impl Body for Frames {
    type Data = Bytes;
    type Error = std::convert::Infallible;
    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.data.len() as u64)
    }
    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<std::result::Result<Frame<Bytes>, Self::Error>>> {
        if self.data.is_empty() {
            return Poll::Ready(None);
        }
        let n = self.data.len().min(64 * 1024);
        let bytes = self.data.split_to(n);
        if self.lead > 0 && self.data.len() <= self.lead {
            (self.stage)(false);
            self.lead = 0
        }
        if self.data.is_empty() {
            (self.stage)(true)
        }
        Poll::Ready(Some(Ok(Frame::data(bytes))))
    }
}

#[derive(Clone)]
pub(crate) struct Wire {
    pub(super) http: reqwest::Client,
    pub(super) base: String,
    pub(super) token: Arc<Mutex<String>>,
    pub(super) changed: Arc<tokio::sync::Notify>,
    pub(super) expired: Arc<tokio::sync::Notify>,
    pub(super) device: String,
    nodes: Vec<PlannerNodeConfig>,
    state: Arc<Mutex<PersistedState>>,
}
impl Wire {
    pub fn new(
        base: &str,
        token: &str,
        device: &str,
        nodes: Vec<PlannerNodeConfig>,
    ) -> Result<Self> {
        Endpoint::new(base)?;
        if device.is_empty() {
            return Err("缺少会话".into());
        }
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|_| "HTTP 初始化失败")?;
        let mut pool = vec![PlannerNodeConfig {
            id: "active".into(),
            url: base.into(),
            parent: None,
        }];
        for n in nodes {
            if Endpoint::new(&n.url).is_ok() && !pool.iter().any(|p| p.url == n.url || p.id == n.id)
            {
                pool.push(n)
            }
        }
        Ok(Self {
            http,
            base: base.into(),
            device: device.into(),
            changed: Default::default(),
            expired: Default::default(),
            token: Arc::new(Mutex::new(token.into())),
            nodes: pool,
            state: Default::default(),
        })
    }
    pub fn renew(&self, token: &str) -> Result<()> {
        let mut active = self.token.lock().map_err(|_| "会话不可用")?;
        if active.as_str() != token {
            *active = token.to_owned();
            self.changed.notify_one();
        }
        Ok(())
    }
    fn build(&self, node: &str, path: &str, get: bool) -> Result<reqwest::RequestBuilder> {
        if !self
            .nodes
            .iter()
            .any(|p| p.url.trim_end_matches('/') == node.trim_end_matches('/'))
        {
            return Err("未知传输节点".into());
        }
        let url = Endpoint::new(node)?.url(path)?;
        let req = if get {
            self.http.get(url)
        } else {
            self.http.post(url)
        };
        let token = self.token.lock().map_err(|_| "会话不可用")?;
        if token.is_empty() {
            return Err("等待设备登录".into());
        }
        Ok(req
            .header("Token", token.as_str())
            .header("Device-Id", &self.device))
    }
    async fn json(&self, req: reqwest::RequestBuilder) -> Result<Response<Value>> {
        let mut r = crate::client_core::api::debug::send(req).await.map_err(|_| "连接失败或超时")?;
        if r.status() == 401 {
            self.expired.notify_one();
        }
        if !r.status().is_success() {
            return Err(format!("HTTP {}", r.status()));
        }
        let mut data = Vec::new();
        while let Some(b) = r.chunk().await.map_err(|_| "响应中断")? {
            if data.len() + b.len() > 16 * 1024 * 1024 {
                return Err("同步响应过大".into());
            }
            data.extend_from_slice(&b)
        }
        if let Ok(text) = std::str::from_utf8(&data) { crate::client_core::api::debug::log_text("同步", text); }
        let response: Response<Value> =
            serde_json::from_slice(&data).map_err(|_| "同步响应格式错误")?;
        if response.code == 401 {
            self.expired.notify_one();
        }
        Ok(response)
    }
    pub async fn api(&self, path: &str, body: Option<Value>) -> Result<Value> {
        let mut req = self
            .build(&self.base, path, body.is_none())?
            .timeout(Duration::from_secs(90));
        if let Some(v) = body {
            req = req.json(&v)
        } else {
            req = req.query(&[("device_id", &self.device)])
        }
        let v = self.json(req).await?;
        if !v.is_ok() {
            return Err(format!("{} 业务错误 {}", path, v.code));
        }
        Ok(v.data.unwrap_or_default())
    }
    pub async fn download(
        &self,
        dir: &str,
        name: &str,
        tmp: &Path,
        expected: &str,
        size: Option<u64>,
    ) -> Result<()> {
        if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("缺少有效文件哈希".into());
        }
        let mut r = crate::client_core::api::debug::send(self
            .build(&self.base, "file/download", true)?
            .query(&[("path", dir), ("name", name), ("device_id", &self.device)])
            )
            .await
            .map_err(|_| "下载连接失败")?;
        if r.status() != 200 {
            return Err(format!("下载 HTTP {}", r.status()));
        }
        let mut out = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(tmp)
            .map_err(|_| "创建临时文件失败")?;
        let mut hasher = blake3::Hasher::new();
        let mut total = 0u64;
        while let Some(b) = r.chunk().await.map_err(|_| "下载中断")? {
            total += b.len() as u64;
            if size.is_some_and(|s| total > s) {
                return Err("响应超过预期长度".into());
            }
            out.write_all(&b).map_err(|_| "写入失败")?;
            hasher.update(&b);
        }
        if size.is_some_and(|s| s != total)
            || !hasher
                .finalize()
                .to_hex()
                .as_str()
                .eq_ignore_ascii_case(expected)
        {
            return Err("下载校验失败".into());
        }
        out.sync_all().map_err(|_| "落盘失败".into())
    }
    pub(crate) fn settings(&self) -> upload::PlannerSettings {
        upload::PlannerSettings {
            nodes: self.nodes.clone(),
            main_node: "active".into(),
            state: self.state.lock().unwrap().clone(),
        }
    }
    pub async fn upload(
        &self,
        path: &Path,
        dir: &str,
        base: &str,
    ) -> Result<upload::protocol::UploadCompleteData> {
        let settings = self.settings();
        upload::upload(
            &upload::Client::new(Arc::new(self.clone())),
            path,
            dir,
            &upload::UploadOptions::new(self.device.clone()).with_sync_base(base),
            Arc::new(|_, _| {}),
            &settings,
        )
        .await
    }
}
impl UploadHost for Wire {
    fn request(&self, r: UploadRequest) -> HostFuture<'_, Response<Value>> {
        Box::pin(async move {
            let mut req = self
                .build(r.node_url.as_deref().unwrap_or(&self.base), &r.path, false)?
                .query(&r.query)
                .timeout(r.timeout.unwrap_or(Duration::from_secs(120)));
            req = match r.body {
                RequestBody::Json(v) => req.json(&v),
                RequestBody::Bytes(v) => {
                    let req = req.header("Content-Type", "application/octet-stream");
                    if let Some(stage) = r.body_stage {
                        let lead = (v.len() / 4).min(1 << 20);
                        req.body(reqwest::Body::wrap(Frames {
                            data: v.into(),
                            lead,
                            stage,
                        }))
                    } else {
                        req.body(v)
                    }
                }
            };
            self.json(req).await
        })
    }
    fn server_url(&self) -> &str {
        &self.base
    }
    fn for_upload_session(&self) -> Arc<dyn UploadHost> {
        Arc::new(self.clone())
    }
    fn probe_share_url<'a>(&'a self, url: &'a str) -> HostFuture<'a, ()> {
        Box::pin(crate::client_core::transfer::quick::probe(&self.http, &self.nodes, url))
    }
    fn save_planner_state(&self, state: PersistedState) {
        *self.state.lock().unwrap() = state
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requires the Go toolchain for the isolated TLS server"]
    async fn loopback_https() {
        use std::{
            io::{BufRead, BufReader},
            process::{Command, Stdio},
        };
        let mut server = Command::new("go")
            .args(["run", "tests/loopback_tls.go"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(server.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let (url, der) = line.trim().split_once(' ').unwrap();
        let mut wire = Wire::new(&format!("{url}/cloud"), "fixture", "phone", vec![]).unwrap();
        assert!(wire.api("sync/folder", None).await.is_err());
        assert!(!super::super::socket::test_upgrade(&wire).await);
        let cert = reqwest::Certificate::from_der(&hex::decode(der).unwrap()).unwrap();
        wire.http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .add_root_certificate(cert)
            .build()
            .unwrap();
        assert_eq!(wire.api("sync/folder", None).await.unwrap()["id"], 7);
        assert!(super::super::socket::test_upgrade(&wire).await);
        assert!(server.wait().unwrap().success());
    }
}

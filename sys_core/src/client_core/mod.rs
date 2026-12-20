//! 原生客户端入口。每个私有目录只允许一个写入者，默认不记录响应正文。
pub mod api;
mod network;
pub mod node_pool;
mod pairing;
mod storage;
pub mod sync;
pub mod transfer;
#[cfg(feature = "desktop_update")]
pub mod update;

pub use network::{Endpoint, OFFLINE};
use serde_json::Value;
use std::path::Path;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Configured,
    Pending(String),
    Authenticated,
    Stopped,
}

pub struct ClientRuntime {
    store: storage::Store,
    http: reqwest::Client,
    events: broadcast::Sender<Event>,
    stop: CancellationToken,
}

impl ClientRuntime {
    pub fn start(root: &Path) -> Result<Self> {
        Self::with_store(storage::Store::open(root)?)
    }
    fn with_store(store: storage::Store) -> Result<Self> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(12))
            .build()
            .map_err(|_| "HTTP 初始化失败")?;
        Ok(Self {
            store,
            http,
            events: broadcast::channel(64).0,
            stop: CancellationToken::new(),
        })
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }
    pub fn shutdown(&self) {
        if !self.stop.is_cancelled() {
            self.stop.cancel();
            let _ = self.events.send(Event::Stopped);
        }
    }
    pub fn configure(&self, base: &str) -> Result<()> {
        let ep = Endpoint::new(base)?;
        self.store.set("endpoint", &ep.0)?;
        let _ = self.events.send(Event::Configured);
        Ok(())
    }
    pub fn configured(&self) -> Result<Option<String>> {
        self.store.get("endpoint")
    }
    pub async fn get(&self, ep: &Endpoint, path: &str) -> Result<Value> {
        self.send(self.http.get(ep.url(path)?)).await
    }
    pub async fn post(&self, ep: &Endpoint, path: &str, body: &Value) -> Result<Value> {
        self.send(self.http.post(ep.url(path)?).json(body)).await
    }
    pub async fn post_bytes(&self, ep: &Endpoint, path: &str, body: Vec<u8>) -> Result<Value> {
        self.send(
            self.http
                .post(ep.url(path)?)
                .header("Content-Type", "application/octet-stream")
                .body(body),
        )
        .await
    }
}
impl Drop for ClientRuntime {
    fn drop(&mut self) {
        self.shutdown()
    }
}
#[cfg(test)]
mod tests;

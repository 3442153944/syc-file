//! Tauri host adapter. Request construction, DTOs and routes live in sys_core.
use crate::net;
use client::ApiClient;
use futures_util::future::BoxFuture;
pub use sys_core::client_core::api::*;

struct NodeEpoch(u64);

impl client::NodeMonitor for NodeEpoch {
    fn switched(&self) -> BoxFuture<'_, ()> {
        Box::pin(net::wait_switch(self.0))
    }

    fn transport_failure(&self, reason: &str) {
        net::report_transport_failure(reason);
    }
}

pub fn new_client(server_url: &str, token: &str, device_id: &str) -> ApiClient {
    ApiClient::new(server_url, token, device_id).with_node_monitor(NodeEpoch(net::epoch()))
}

#[cfg(windows)]
impl client::UploadPool for crate::upload_wire::Pool {
    fn send(&self, request: reqwest::Request) -> BoxFuture<'_, Result<reqwest::Response, String>> {
        Box::pin(self.send(request))
    }
}

#[cfg(windows)]
pub fn with_wire_meter(client: ApiClient, id: &str) -> Result<ApiClient, String> {
    let traffic = crate::upload_wire::Traffic::default();
    let pool = crate::upload_wire::Pool::new(traffic.clone())?;
    crate::transfers::attach_wire(id, traffic);
    Ok(client.with_upload_pool(pool))
}

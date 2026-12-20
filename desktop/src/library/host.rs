// 将共享上传模块的请求交给桌面端 API 客户端，沿用客户端的认证和设备信息。
use super::ApiClient;
use std::sync::{Arc, Mutex};
use sys_core::upload::PlannerSettings;
use sys_core::upload::{HostFuture, RequestBody, Response, UploadHost, UploadRequest};
use sys_core::upload_planner::{PersistedState, PlannerNodeConfig};
pub(crate) struct DesktopHost {
    pub(crate) client: ApiClient,
    pub(crate) planner: Arc<Mutex<PersistedState>>,
}
impl UploadHost for DesktopHost {
    fn request(&self, request: UploadRequest) -> HostFuture<'_, Response<serde_json::Value>> {
        Box::pin(async move {
            let query: Vec<(&str, &str)> = request
                .query
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            // 指定节点时遵循上传调度结果，未指定时使用当前客户端的默认服务地址。
            let response = match request.body {
                RequestBody::Json(body) => match request.node_url {
                    Some(url) => {
                        self.client
                            .post_json_to_timeout(
                                &url,
                                &request.path,
                                &body,
                                request
                                    .timeout
                                    .unwrap_or(std::time::Duration::from_secs(60)),
                            )
                            .await?
                    }
                    None => self.client.post(&request.path, &body).await?,
                },
                RequestBody::Bytes(body) => match request.node_url {
                    Some(url) => {
                        self.client
                            .post_upload_bytes(
                                &url,
                                &request.path,
                                &query,
                                body,
                                request.timeout,
                                request.body_stage,
                            )
                            .await?
                    }
                    None => {
                        self.client
                            .post_raw_bytes(&request.path, &query, body)
                            .await?
                    }
                },
            };
            Ok(Response {
                code: response.code,
                message: response.message,
                data: response.data,
            })
        })
    }
    fn server_url(&self) -> &str {
        self.client.server_url()
    }
    // 同一次上传沿用创建会话时的客户端，避免全局切换节点打断分片传输。
    fn for_upload_session(&self) -> Arc<dyn UploadHost> {
        Arc::new(Self {
            client: self.client.for_upload_session(),
            planner: self.planner.clone(),
        })
    }
    fn save_planner_state(&self, state: PersistedState) {
        *self.planner.lock().unwrap() = state;
    }
    fn probe_share_url<'a>(&'a self, url: &'a str) -> HostFuture<'a, ()> {
        Box::pin(self.client.probe_share_url(url))
    }
}

/// 以本次任务持有的客户端为准，节点列表和客户端快照不匹配时只走原入口。
/// 保留稳定的节点编号及上游关系，让共享调度器校验后端、复用测速并折算共享带宽。
pub(crate) fn settings(
    base: &str,
    relays: Vec<(String, String, Option<String>)>,
    state: PersistedState,
) -> PlannerSettings {
    let Some((id, _, _)) = relays
        .iter()
        .find(|(_, url, _)| url.trim_end_matches('/') == base)
    else {
        return PlannerSettings {
            main_node: "active".into(),
            nodes: vec![PlannerNodeConfig {
                id: "active".into(),
                url: base.into(),
                parent: None,
            }],
            state: Default::default(),
        };
    };
    PlannerSettings {
        main_node: id.clone(),
        nodes: relays
            .into_iter()
            .map(|(id, url, parent)| PlannerNodeConfig { id, url, parent })
            .collect(),
        state,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switched_entry_preserves_shared_uplink_and_isolates_other_servers() {
        let pool = vec![
            ("main".into(), "https://one.test".into(), None),
            (
                "relay".into(),
                "https://two.test".into(),
                Some("main".into()),
            ),
        ];
        let current = settings("https://two.test", pool.clone(), Default::default());
        assert_eq!(current.main_node, "relay");
        assert_eq!(current.nodes[1].parent.as_deref(), Some("main"));
        let isolated = settings("https://other.test", pool, Default::default());
        assert_eq!(isolated.nodes.len(), 1);
        assert_eq!(isolated.nodes[0].url, "https://other.test");
    }
}

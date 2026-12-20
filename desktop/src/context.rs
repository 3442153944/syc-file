//! 登录会话的共享快照。登录和退出均递增代次，异步结果据此丢弃上一账号的数据。
use std::sync::{Arc, RwLock};
use sys_core::client_core::api::client::ApiClient;

#[derive(Default)]
struct State {
    generation: u64,
    username: String,
    avatar_path: Option<String>,
    api: Option<ApiClient>,
}

#[derive(Clone)]
pub struct Context {
    pub handle: tokio::runtime::Handle,
    state: Arc<RwLock<State>>,
    device: String,
}

impl Context {
    pub fn new(handle: tokio::runtime::Handle, device: String) -> Self {
        Self {
            handle,
            device,
            state: Default::default(),
        }
    }
    pub fn generation(&self) -> u64 {
        self.state.read().unwrap().generation
    }
    pub fn username(&self) -> String {
        self.state.read().unwrap().username.clone()
    }
    pub fn server(&self) -> String {
        self.state
            .read()
            .unwrap()
            .api
            .as_ref()
            .map(|api| api.server_url().to_owned())
            .unwrap_or_default()
    }
    /// 领取任务时一次性核对账号并取得入口，之后切换节点不影响这份快照。
    pub fn transfer_client(&self, generation: u64) -> Result<ApiClient, String> {
        let state = self.state.read().unwrap();
        if state.generation != generation {
            return Err("已取消".into());
        }
        state
            .api
            .as_ref()
            .map(ApiClient::for_upload_session)
            .ok_or_else(|| "请先登录".to_string())
    }
    pub fn device_id(&self) -> String {
        self.device.clone()
    }
    pub fn client(&self) -> Result<ApiClient, String> {
        self.state
            .read()
            .unwrap()
            .api
            .clone()
            .ok_or_else(|| "请先登录".to_string())
    }
    pub fn avatar_path(&self) -> Option<String> {
        self.state.read().unwrap().avatar_path.clone()
    }
    // 修改资料不切换账号，保留正在运行的连接与传输任务。
    pub fn update_profile(&self, generation: u64, username: String, avatar: Option<String>) -> bool {
        let mut state = self.state.write().unwrap();
        if state.generation != generation || state.api.is_none() { return false; }
        state.username = username;
        state.avatar_path = avatar;
        true
    }
    pub fn login(&self, api: ApiClient, username: String, avatar_path: Option<String>) {
        let mut state = self.state.write().unwrap();
        *state = State {
            generation: state.generation + 1,
            api: Some(api),
            username,
            avatar_path,
        };
    }
    /// 只替换新请求的入口。代次属于账号会话，切中转节点不应使正在执行的传输失效。
    pub fn switch_relay(&self, address: &str) -> Result<(), String> {
        let mut state = self.state.write().unwrap();
        if let Some(api) = &state.api {
            state.api = Some(api.with_relay(address)?);
        }
        Ok(())
    }
    pub fn clear(&self) {
        let mut state = self.state.write().unwrap();
        *state = State {
            generation: state.generation + 1,
            ..Default::default()
        };
    }
}

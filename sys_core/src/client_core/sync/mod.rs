//! 每个映射由一个任务串行处理，文件内容与目录列表不经过 Binder。
use super::{Endpoint, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
mod engine;
mod ledger;
mod runtime;
pub(crate) use runtime::saved_nodes;
mod socket;
pub use socket::{Socket, desktop_connect};
#[cfg(test)]
mod tests;
mod tree;
pub(crate) mod wire;

/// 服务器目录与本地路径的绑定，标识变化时同步引擎重新建立基线。
#[derive(Clone, Deserialize, Serialize)]
struct Mapping {
    /// 服务器分配的目录编号。
    folder_id: u64,
    /// 本地同步根目录的绝对路径。
    local_path: String,
    /// 此映射是否参与同步。
    enabled: bool,
    /// 路径变化时更新的基线标识。
    #[serde(default)]
    generation: u64,
}

/// 单个同步工作任务启动所需的配置，配对模式在恢复时重新认证。
#[derive(Deserialize, Serialize)]
struct Config {
    /// 当前实际连接的服务地址。
    base: String,
    /// 用户配置的服务器标识，用于隔离不同服务器的映射。
    server_id: String,
    /// 登录及任务归属使用的设备标识。
    device: String,
    /// 当前访问令牌，配对任务保存前会清空。
    #[serde(default)]
    token: String,
    /// 配对账号，非空时可在冷启动后重新认证。
    #[serde(default)]
    paired_user: String,
    /// 当前服务器的同步目录列表。
    #[serde(default)]
    mappings: Vec<Mapping>,
    /// 同步扫描间隔，单位为毫秒。
    interval: u64,
    /// 握手时原样传递的设备信息，不参与配置决策。
    #[serde(default)]
    ws_info: Option<Value>,
    /// 是否只订阅推送而不执行同步。
    #[serde(default)]
    ws_only: bool,
    /// 推送断线重试间隔，单位为毫秒。
    #[serde(default)]
    ws_retry: Option<u64>,
    /// 上传调度可以使用的候选节点。
    #[serde(default)]
    nodes: Vec<crate::upload_planner::PlannerNodeConfig>,
    /// 使用共享配置生成候选入口。默认保留调用方显式提供的节点，兼容其他宿主。
    #[serde(default)]
    use_saved_nodes: bool,
}
#[derive(Default, Serialize)]
struct Status {
    message: String,
    folder: Value,
    cycles: u64,
    uploads: u64,
    downloads: u64,
    busy: bool,
    failed: bool,
    watching: bool,
    published: Vec<Value>,
    #[serde(skip)]
    rescan: bool,
    #[serde(skip)]
    inbox: socket::Inbox,
}
struct Session {
    key: blake3::Hash,
    ws_only: bool,
    identity: blake3::Hash,
    wire: wire::Wire,
    last_input: blake3::Hash,
    status: Arc<Mutex<Status>>,
    stop: CancellationToken,
    tx: mpsc::Sender<Value>,
    thread: std::thread::JoinHandle<()>,
}
#[derive(Default)]
pub struct SyncHost {
    session: Option<Session>,
}
impl Drop for SyncHost {
    fn drop(&mut self) {
        self.stop()
    }
}
impl SyncHost {
    fn stop(&mut self) {
        if let Some(s) = self.session.take() {
            s.stop.cancel();
            let _ = s.thread.join();
        }
    }

    /// 将宿主命令分派给持久化状态或运行中的同步任务。
    /// 恢复时从私有存储读取任务，避免依赖界面重新发送配置。
    pub fn command(&mut self, home: PathBuf, mut input: Value) -> Result<Value> {
        let mut restored = None;
        match input["op"].as_str().unwrap_or("") {
            "ui_open" | "network" | "network_set" | "snapshot" | "plan" | "settings"
            | "preferences" | "map" | "install" | "control" | "forget" => {
                return runtime::command(&home, input)
            }
            "recover" => {
                let mut config = runtime::recover(&home)?;
                if let Some(t) = input
                    .get("initial_token")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                {
                    if !config.paired_user.is_empty() {
                        config.token = t.to_owned();
                    }
                }
                restored = Some(config);
                input["op"] = json!(if input["scan"] == true {
                    "scan"
                } else {
                    "observe"
                });
            }
            _ => {}
        }
        let op = input["op"].as_str().ok_or("缺少操作")?;
        if op == "stop" {
            self.stop();
            return Ok(json!({"stopped":true}));
        }
        if op == "ws_detach" {
            if self.session.as_ref().is_some_and(|s| s.ws_only) {
                self.stop()
            }
            return Ok(json!({}));
        }
        let poll = op == "ws_poll";
        let config = match restored {
            Some(cfg) => Some(cfg),
            None => input
                .get("config")
                .map(|value| serde_json::from_value(value.clone()))
                .transpose()
                .map_err(|_| "配置格式错误")?,
        };
        if let Some(mut cfg) = config {
            // 配对续期复用现有任务，避免中断上传。
            // 切换账号、地址、映射或使用旧登录方式时重新创建任务。
            let token = if cfg.paired_user.is_empty() {
                cfg.token.clone()
            } else {
                std::mem::take(&mut cfg.token)
            };
            if token.is_empty() && cfg.paired_user.is_empty() {
                return Err("缺少登录会话".into());
            }
            let identity = blake3::hash(
                &serde_json::to_vec(&(&cfg.base, &cfg.device, &cfg.paired_user, &cfg.token))
                    .unwrap(),
            );
            if poll {
                if let Some(s) = self
                    .session
                    .as_ref()
                    .filter(|s| !s.ws_only && !s.thread.is_finished())
                {
                    if s.identity != identity {
                        return Err("等待同步会话切换".into());
                    }
                    return Ok(s.status.lock().unwrap().inbox.poll());
                }
                if input["read_only"] == true {
                    return Ok(json!({"absent":true}));
                }
                cfg.ws_only = true;
            }
            if cfg.use_saved_nodes && !cfg.ws_only && input.get("config").is_some() {
                cfg.nodes = saved_nodes(&home, &cfg.base, &cfg.server_id)?;
            }
            let key = blake3::hash(&serde_json::to_vec(&cfg).map_err(|_| "配置编码失败")?);
            if self
                .session
                .as_ref()
                .map_or(true, |s| s.key != key || s.thread.is_finished())
            {
                self.stop();
                let (tx, rx) = mpsc::channel(1024);
                let stop = CancellationToken::new();
                let status = Arc::new(Mutex::new(Status::default()));
                let engine = engine::Engine {
                    wire: wire::Wire::new(&cfg.base, &token, &cfg.device, cfg.nodes.clone())?,
                    cfg,
                    home,
                    status: status.clone(),
                    watch: tree::Watch::new(),
                    incoming: vec![],
                };
                let wire = engine.wire.clone();
                let ws_only = engine.cfg.ws_only;
                status.lock().unwrap().inbox.read_at = Some(Instant::now());
                let ws = engine.cfg.ws_info.clone().map(|info| {
                    socket::listen(
                        wire.clone(),
                        info,
                        status.clone(),
                        if ws_only { None } else { Some(tx.clone()) },
                        !engine.cfg.paired_user.is_empty(),
                        engine.cfg.ws_retry.unwrap_or(3000),
                    )
                });
                let lease = status.clone();
                let cancel = stop.clone();
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| "调度器创建失败")?;
                let cold = token.is_empty();
                let thread = std::thread::Builder::new()
                    .name("sync-worker".into())
                    .spawn(move || {
                        runtime.block_on(async {
                            let service=async{
                                if !ws_only{return serve(engine,rx,cold).await}
                                loop{
                                    tokio::time::sleep(Duration::from_secs(5)).await;
                                    if lease.lock().unwrap().inbox.read_at.map_or(true,|at|at.elapsed()>Duration::from_secs(15)){return}
                                }
                            };
                            let listener=async{if let Some(f)=ws{f.await}else{std::future::pending::<()>().await}};
                            tokio::select! {biased;_=cancel.cancelled()=>{},_=service=>{},_=listener=>{}}
                        });
                        runtime.shutdown_background();
                    })
                    .map_err(|_| "无法启动同步线程")?;
                self.session = Some(Session {
                    key,
                    identity,
                    ws_only,
                    last_input: blake3::hash(token.as_bytes()),
                    wire,
                    status,
                    stop,
                    tx,
                    thread,
                });
            } else if let Some(s) = &mut self.session {
                // 状态轮询不能用旧凭证覆盖后台自主续期的结果。
                let incoming = blake3::hash(token.as_bytes());
                if !token.is_empty() && incoming != s.last_input {
                    s.wire.renew(&token)?;
                    s.last_input = incoming;
                }
            }
        }
        let s = self.session.as_ref().ok_or("同步未启动")?;
        if op == "event" || op == "scan" {
            s.tx.try_send(input.get("event").cloned().unwrap_or(Value::Null))
                .map_err(|_| "事件队列已满")?;
        }
        let mut status = s.status.lock().map_err(|_| "状态读取失败")?;
        if poll {
            return Ok(status.inbox.poll());
        }
        let mut out = serde_json::to_value(&*status).map_err(|_| "同步状态编码失败")?;
        let connection = match status.inbox.state {
            "connected" => "实时连接正常",
            "unauthorized" => "等待重新认证",
            "offline" => "等待重连",
            _ => "连接中",
        };
        out["notice"] = json!({"title":format!("私有云 · {connection}"),
            "details":format!("{} · 已上传 {} · 已下载 {} · 检查 {} 次",status.message,status.uploads,status.downloads,status.cycles)});
        // 网络监控不能消费待交付给界面的事件。
        if op != "observe" {
            status.published.clear();
        }
        Ok(out)
    }
}

/// 管理单个同步任务的认证与续期，使长时间上传不会推迟凭证更新。
async fn serve(engine: engine::Engine, rx: mpsc::Receiver<Value>, cold: bool) {
    if engine.cfg.paired_user.is_empty() {
        return run(engine, rx).await;
    }
    let home = engine.home.clone();
    let wire = engine.wire.clone();
    let status = engine.status.clone();
    let cfg = &engine.cfg;
    let ep = Endpoint::new(&cfg.base).expect("validated by Wire");
    let user = cfg.paired_user.clone();
    let device = cfg.device.clone();

    let renew = || async {
        let client = super::ClientRuntime::with_store(super::storage::Store::reader(&home)?)?;
        let reply = client
            .authenticate(&ep, &user, &device, false, None)
            .await?;
        let token = reply["data"]["token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("未收到设备会话")?;
        wire.renew(token)
    };
    let refresh = || async {
        let mut retry = 5;
        while let Err(e) = renew().await {
            {
                let mut s = status.lock().unwrap();
                s.failed = true;
                s.message = format!("设备登录待重试 · {e}");
            }
            tokio::time::sleep(Duration::from_secs(retry)).await;
            retry = (retry * 2).min(120);
        }
    };
    if cold {
        refresh().await;
    }
    // 续期计时独立于扫描和上传，避免长任务拖延续期。
    tokio::select! {
        _=run(engine,rx)=>{},
        _=async {
            loop {
                tokio::select! {
                    _=tokio::time::sleep(Duration::from_secs(25*60))=>{},
                    _=wire.expired.notified()=>tokio::time::sleep(Duration::from_secs(1)).await,
                }
                refresh().await;
            }
        }=>{}
    }
}

/// 串行协调扫描、文件变化与远端事件，避免同一映射被多条触发路径同时修改。
async fn run(mut engine: engine::Engine, mut rx: mpsc::Receiver<Value>) {
    let interval = Duration::from_millis(engine.cfg.interval.clamp(60_000, 3_600_000));
    let mut next = Instant::now();
    let mut dirty = None;
    let mut retry = 5;
    loop {
        let now = Instant::now();
        if engine.watch.changed() {
            dirty = Some(now + Duration::from_secs(2))
        }
        let full = now >= next;
        if full || dirty.is_some_and(|at| now >= at) || !engine.incoming.is_empty() && retry == 5 {
            dirty = None;
            {
                let mut s = engine.status.lock().unwrap();
                s.busy = true;
                s.message = "正在同步".into()
            }
            let result = engine.cycle(full).await;
            let mut s = engine.status.lock().unwrap();
            s.busy = false;
            s.cycles += 1;
            s.watching = !engine.watch.degraded && engine.watch.attached;
            s.failed = result.is_err();
            if s.rescan {
                s.rescan = false;
                dirty = Some(Instant::now() + Duration::from_secs(2))
            }
            match result {
                Ok(()) => {
                    s.message = if s.folder.is_null() {
                        "尚无同步文件夹"
                    } else {
                        "同步检查完成"
                    }
                    .into();
                    retry = 5;
                    if full {
                        next = Instant::now() + interval
                    }
                }
                Err(e) => {
                    s.message = format!("同步待重试 · {e}");
                    next = Instant::now() + Duration::from_secs(retry);
                    retry = (retry * 2).min(120)
                }
            }
        }
        tokio::select! {
           msg=rx.recv()=>{
             let Some(v)=msg else{return};
             if v.is_null(){next=Instant::now()}else{engine.incoming.push(v);retry=5;}
             while engine.incoming.len()<1024{
                let Ok(v)=rx.try_recv() else{break};
                if v.is_null(){next=Instant::now()}else{engine.incoming.push(v);retry=5;}
             }
           }
           _=tokio::time::sleep(Duration::from_millis(500))=>{}
        }
    }
}

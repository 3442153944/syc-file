//! 后台按方向限流调度文件。单文件内部的并发、分块和重传由各自的协议执行器处理。
//! IPC 只承载控制信息和分页快照，界面退出不影响传输。
mod download;
pub use download::download_once;
mod mapper;
pub(crate) mod quick;
use super::{sync::wire::Wire, ClientRuntime, Endpoint, Result};
use crate::upload;
use mapper::TransferMapper;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc as channel, watch};
type Progress = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// 传输状态。恢复进程只将中断的运行项转为排队项。
#[derive(Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum State {
    /// 已接受，等待可用并发名额和目标路径。
    #[default]
    Queued,
    /// 正在认证、传输或校验文件。
    Running,
    /// 用户暂停或退出登录，需手动继续。
    Paused,
    /// 已收到协议规定的完成确认。
    Completed,
    /// 执行失败，保留可恢复的暂存和错误说明。
    Failed,
    /// 已主动终止，不能再次继续。
    Cancelled,
}

/// IPC 与数据库均沿用小写字符串，执行器只能收到已知类型。
#[derive(Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    /// 仅查询分享或刷新会话的控制命令可省略类型，入队时拒绝此值。
    #[default]
    Unspecified,
    /// 普通手动上传，按服务端空间规则写入目录。
    Upload,
    /// 手动下载到指定的本地路径。
    Download,
    /// 上传并创建分享链接，占用上传并发名额。
    Quick,
}

/// 单文件任务的完整私有记录。公开快照由 snapshot 单独筛选，禁止直接发给界面。
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct Task {
    /// 界面生成的唯一任务编号，跨进程恢复时不变。
    id: String,
    /// 决定执行器、并发限制和暂存回收策略。
    kind: Kind,
    /// 远程文件名或选择器读取的本地文件名。
    name: String,
    /// 本地绝对路径，上传时指向独立暂存副本，下载时指向最终目标。
    path: String,
    /// 远程目录。快传由服务器决定位置，可留空。
    remote: String,
    /// 下载前已知的 BLAKE3 十六进制摘要，未知时留空。
    hash: String,
    /// 本次实际连接的 HTTP 或 HTTPS 入口。
    base: String,
    /// 用户配置的逻辑服务器标识，不随节点选择切换。
    server_id: String,
    /// 登录账户标识，与服务器和本机设备共同隔离任务。
    account: String,
    /// 当前执行传输的设备标识，区别于下载源设备。
    device: String,
    /// 普通登录的访问令牌，配对任务写入前清空。
    token: String,
    /// 配对用户名，执行时用于设备签名认证。
    paired_user: String,
    /// 本次会话允许使用的多路径节点。
    nodes: Vec<crate::upload_planner::PlannerNodeConfig>,
    /// 使用共享配置生成候选入口。默认保留调用方显式提供的节点，兼容其他宿主。
    #[serde(default)]
    use_saved_nodes: bool,
    /// 可公开的扩展参数。下载使用 source_device_id、created_ms；
    /// 快传使用 owner、realm；分享查询和撤销分别使用 page、share_code。
    extra: Value,
    /// 后台持有的执行状态，忽略入队请求中传递的状态。
    state: State,
    /// 执行器最近一次报告的已完成字节数。
    done: u64,
    /// 预计总字节数，未知时由执行器补齐。
    total: u64,
    /// 普通上传和快传共享的文件数上限，零表示使用默认值。
    max_uploads: u64,
    /// 并行下载文件数上限，零表示使用默认值。
    max_downloads: u64,
    /// 失败原因，手动重试时清空。
    error: String,
    /// 各协议完成后的可公开结果，例如上传路径、下载摘要或分享记录。
    result: Value,
}
impl Task {
    /// 输入只允许指定任务描述。状态、进度和结果由后台持有。
    fn parse(mut input: Value) -> Result<Self> {
        for key in ["state", "done", "error", "result"] {
            input.as_object_mut().ok_or("任务格式错误")?.remove(key);
        }
        let mut t: Self = serde_json::from_value(input).map_err(|_| "任务参数错误")?;
        Endpoint::new(&t.base)?;
        if t.device.is_empty() || t.token.is_empty() && t.paired_user.is_empty() {
            return Err("缺少登录信息".into());
        }
        if t.account.is_empty() {
            t.account = t.paired_user.clone();
        }
        if t.account.is_empty() {
            return Err("缺少账户编号".into());
        }
        if t.server_id.is_empty() {
            t.server_id = t.base.clone();
        }
        Ok(t)
    }
    fn same_owner(&self, other: &Self) -> bool {
        self.account == other.account
            && self.server_id == other.server_id
            && self.device == other.device
    }
    /// UI 只能列出当前主体的任务；未指定筛选条件时供服务侧查询全局队列。
    fn visible(&self, input: &Value) -> bool {
        [
            ("account", &self.account),
            ("device", &self.device),
            ("server_id", &self.server_id),
        ]
        .iter()
        .all(|(key, value)| {
            input
                .get(*key)
                .is_none_or(|q| q.as_str() == Some(value.as_str()))
        })
    }
    fn snapshot(&self) -> Value {
        json!({"id":self.id,"kind":self.kind,"name":self.name,"path":self.path,"remote":self.remote,
            "extra":self.extra,"state":self.state,"done":self.done,"total":self.total,"error":self.error,"result":self.result})
    }
    async fn authenticate(&mut self, home: &Path) -> Result<()> {
        if !self.paired_user.is_empty() {
            let runtime = ClientRuntime::with_store(super::storage::Store::reader(home)?)?;
            let response = runtime
                .authenticate(
                    &Endpoint::new(&self.base)?,
                    &self.paired_user,
                    &self.device,
                    false,
                    None,
                )
                .await?;
            self.token = response["data"]["token"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or("配对登录失败")?
                .to_owned();
        }
        Ok(())
    }
    fn cleanup(&self, home: &Path) {
        match self.kind {
            Kind::Download => download::cleanup(self),
            Kind::Quick => quick::cleanup(self, home),
            Kind::Upload => {
                // 只清理本应用为选择器建立的独立暂存目录，绝不删除用户选择的源文件。
                let path = Path::new(&self.path);
                let Some(dir) = path.parent() else { return };
                let root = home.join("upload-selection");
                if dir.parent() == Some(&root)
                    && dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| uuid::Uuid::parse_str(n).is_ok())
                    && dir.symlink_metadata().is_ok_and(|m| m.is_dir())
                    && root.symlink_metadata().is_ok_and(|m| m.is_dir())
                {
                    let _ = std::fs::remove_file(path);
                    let _ = std::fs::remove_dir(dir);
                }
            }
            _ => {}
        }
    }
}
async fn upload(t: &Task, progress: Progress) -> Result<Value> {
    let path = Path::new(&t.path);
    if !path
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() == t.total)
    {
        return Err("暂存文件缺失或大小已改变".into());
    }
    let wire = Wire::new(&t.base, &t.token, &t.device, t.nodes.clone())?;
    let settings = wire.settings();
    let result = upload::upload(
        &upload::Client::new(Arc::new(wire)),
        path,
        &t.remote,
        &upload::UploadOptions::new(t.device.clone()),
        Arc::new(move |done, total| progress(done.max(0) as u64, total.max(0) as u64)),
        &settings,
    )
    .await?;
    serde_json::to_value(result).map_err(|_| "上传结果编码失败".into())
}
async fn execute(home: PathBuf, mut task: Task, progress: Progress) -> Result<Value> {
    if task.use_saved_nodes {
        task.nodes = super::sync::saved_nodes(&home, &task.base, &task.server_id)?;
    }
    task.authenticate(&home).await?;
    match task.kind {
        Kind::Download => download::run(&task, progress).await,
        Kind::Quick => quick::run(&task, progress).await,
        Kind::Upload => upload(&task, progress).await,
        Kind::Unspecified => Err("未知任务类型".into()),
    }
}
struct Queue {
    mapper: TransferMapper,
    home: PathBuf,
    tasks: Vec<Task>,
    enabled: bool,
    limits: (u64, u64),
}
impl Queue {
    fn open(home: &Path) -> Result<Self> {
        let (mapper, tasks) = TransferMapper::open(home)?;
        Ok(Self {
            home: home.to_owned(),
            mapper,
            limits: tasks
                .iter()
                .rev()
                .find(|t| t.state == State::Queued)
                .map(Task::limits)
                .unwrap_or((3, 3)),
            tasks,
            enabled: false,
        })
    }
    fn replace(&mut self, index: usize, next: Task) -> Result<()> {
        self.mapper.save(&next)?;
        self.tasks[index] = next;
        Ok(())
    }
    fn list(&self, input: &Value) -> Result<Value> {
        let offset = input["offset"].as_u64().unwrap_or_default() as usize;
        let limit = input["limit"].as_u64().unwrap_or(50).clamp(1, 100) as usize;
        let mut tasks = Vec::new();
        let mut bytes = 0;
        let visible = self
            .tasks
            .iter()
            .rev()
            .filter(|t| t.visible(input) && input.get("id").is_none_or(|id| id == &t.id));
        let count = visible.clone().count();
        for t in visible.skip(offset).take(limit) {
            let item = t.snapshot();
            bytes += item.to_string().len() + 1;
            if bytes > 95 * 1024 {
                if tasks.is_empty() {
                    return Err("单个任务快照过大".into());
                }
                break;
            }
            tasks.push(item);
        }
        let next = offset.saturating_add(tasks.len());
        Ok(json!({"tasks":tasks,"count":count,"next":if next>=count{-1}else{next as i64}}))
    }
    fn apply(&mut self, input: Value) -> Result<Value> {
        let op = input["op"].as_str().ok_or("缺少操作")?;
        let id = input["id"].as_str().unwrap_or_default().to_owned();
        match op {
            "transfer_list" => return self.list(&input),
            "transfer_status" => {
                return Ok(
                    json!({"running":self.tasks.iter().filter(|t|t.state==State::Running).count(),
                "queued":self.tasks.iter().filter(|t|t.state==State::Queued).count()}),
                )
            }
            "transfer_restore" => self.enabled = true,
            "transfer_logout" => {
                let mut retained = self.tasks.clone();
                for task in &mut retained {
                    if matches!(task.state, State::Queued | State::Running) {
                        task.state = State::Paused;
                    }
                    task.token.clear();
                    task.paired_user.clear();
                }
                self.mapper.save_batch(&retained)?;
                self.tasks = retained;
                self.enabled = false;
            }
            "transfer_add" => {
                let mut task = Task::parse(input)?;
                if task.kind == Kind::Unspecified
                    || id.is_empty()
                    || id.len() > 128
                    || !Path::new(&task.path).is_absolute()
                    || task.name.is_empty()
                    || task.snapshot().to_string().len() > 32 * 1024
                {
                    return Err("文件任务无效".into());
                }
                if self.tasks.iter().any(|t| {
                    matches!(t.state, State::Running | State::Queued) && !task.same_owner(t)
                }) {
                    return Err("传输账户已变化，请先退出旧账户".into());
                }
                if self.tasks.iter().any(|t| t.id == id) {
                    return Err("任务编号重复".into());
                }
                if !task.paired_user.is_empty() {
                    task.token.clear();
                }
                self.mapper.save(&task)?;
                self.limits = task.limits();
                self.tasks.push(task);
                self.enabled = true;
            }
            "revoked" => {
                for index in 0..self.tasks.len() {
                    let mut t = self.tasks[index].clone();
                    if t.kind == Kind::Quick
                        && t.result["share_code"].is_string()
                        && t.result["share_code"] == input["extra"]["share_code"]
                        && t.same_owner(&Task::parse(input.clone())?)
                    {
                        t.result["status"] = json!(2);
                        self.replace(index, t)?;
                    }
                }
            }
            _ => {
                let i = self
                    .tasks
                    .iter()
                    .position(|t| t.id == id)
                    .ok_or("找不到任务")?;
                let mut next = self.tasks[i].clone();
                if !next.visible(&input) {
                    return Err("传输账户不匹配".into());
                }
                match (op, next.state) {
                    ("transfer_pause", State::Queued | State::Running) => {
                        next.state = State::Paused
                    }
                    ("transfer_resume", State::Paused) | ("transfer_retry", State::Failed) => {
                        if self.tasks.iter().any(|t| {
                            matches!(t.state, State::Running | State::Queued) && !next.same_owner(t)
                        }) {
                            return Err("另一个账户仍有运行任务".into());
                        }
                        if input.get("token").is_some() || input.get("paired_user").is_some() {
                            let fresh = Task::parse(input.clone())?;
                            if !next.same_owner(&fresh) {
                                return Err("传输账户不匹配".into());
                            }
                            next.max_uploads = fresh.max_uploads;
                            next.max_downloads = fresh.max_downloads;
                            next.base = fresh.base;
                            next.nodes = fresh.nodes;
                            next.use_saved_nodes = fresh.use_saved_nodes;
                            next.paired_user = fresh.paired_user;
                            next.token = if next.paired_user.is_empty() {
                                fresh.token
                            } else {
                                String::new()
                            };
                        }
                        if next.token.is_empty() && next.paired_user.is_empty() {
                            return Err("请先重新登录".into());
                        }
                        next.error.clear();
                        next.state = State::Queued;
                        self.limits = next.limits();
                        self.enabled = true;
                    }
                    (
                        "transfer_cancel",
                        State::Queued | State::Running | State::Paused | State::Failed,
                    ) => {
                        next.state = State::Cancelled;
                        next.token.clear();
                        next.error.clear();
                    }
                    ("transfer_remove", State::Cancelled | State::Failed | State::Completed) => {
                        self.mapper.remove(&id)?;
                        self.tasks.remove(i).cleanup(&self.home);
                        return Ok(json!({"ok":true,"id":id}));
                    }
                    _ => return Err("当前状态不支持此操作".into()),
                }
                self.replace(i, next)?;
                if self.tasks[i].state == State::Cancelled {
                    self.tasks[i].cleanup(&self.home);
                }
            }
        }
        Ok(json!({"ok":true,"id":id}))
    }
}

// 每个执行器只在调度线程上轮询。移除执行器时立即丢弃其网络请求，
// 之后才释放目标路径并回收临时文件。
type Message = (Value, mpsc::Sender<Result<Value>>);
use std::{
    collections::BTreeMap,
    future::{poll_fn, Future},
    pin::Pin,
    task::Poll,
};
struct Active {
    future: Pin<Box<dyn Future<Output = Result<Value>>>>,
    progress: watch::Receiver<(u64, u64)>,
}
type Workers = BTreeMap<String, Active>;

async fn completed(workers: &mut Workers) -> (String, Result<Value>) {
    poll_fn(|cx| {
        for (id, active) in workers.iter_mut() {
            if let Poll::Ready(output) = active.future.as_mut().poll(cx) {
                return Poll::Ready((id.clone(), output));
            }
        }
        Poll::Pending
    })
    .await
}

impl Task {
    fn download(&self) -> bool {
        self.kind == Kind::Download
    }
    fn conflicts(&self, other: &Task) -> bool {
        if self.path == other.path {
            return true;
        }
        if self.download() || other.download() {
            return false;
        }
        // 快传由服务器生成独立链接，普通上传的目标由目录和文件名组成。
        self.kind == Kind::Upload
            && other.kind == Kind::Upload
            && self.remote.trim_end_matches(['/', '\\'])
                == other.remote.trim_end_matches(['/', '\\'])
            && self.name == other.name
    }
    fn limits(&self) -> (u64, u64) {
        let bounded = |n: u64| if n == 0 { 3 } else { n.min(8) };
        (bounded(self.max_uploads), bounded(self.max_downloads))
    }
}
impl Queue {
    fn next_ready(&self) -> Option<usize> {
        if !self.enabled {
            return None;
        }
        let running: Vec<_> = self
            .tasks
            .iter()
            .filter(|t| t.state == State::Running)
            .collect();
        let downloads = running.iter().filter(|t| t.download()).count() as u64;
        let uploads = running.len() as u64 - downloads;
        self.tasks.iter().position(|t| {
            t.state == State::Queued
                && (if t.download() {
                    downloads < self.limits.1
                } else {
                    uploads < self.limits.0
                })
                && running.iter().all(|other| !t.conflicts(other))
        })
    }
    fn schedule(&mut self, workers: &mut Workers) {
        while let Some(i) = self.next_ready() {
            let mut next = self.tasks[i].clone();
            next.state = State::Running;
            if let Err(e) = self.replace(i, next.clone()) {
                self.tasks[i].state = State::Failed;
                self.tasks[i].error = e;
                continue;
            }
            let (sender, progress) = watch::channel((next.done, next.total));
            let report: Progress = Arc::new(move |n, total| {
                sender.send_replace((n, total));
            });
            workers.insert(
                next.id.clone(),
                Active {
                    future: Box::pin(execute(self.home.clone(), next, report)),
                    progress,
                },
            );
        }
    }
    fn finish(&mut self, id: &str, output: Result<Value>, sample: (u64, u64)) {
        let Some(i) = self.tasks.iter().position(|t| t.id == id) else {
            return;
        };
        let mut t = self.tasks[i].clone();
        (t.done, t.total) = sample;
        match output {
            Ok(result) => {
                t.state = State::Completed;
                t.done = t.total;
                t.token.clear();
                t.result = result;
            }
            Err(e) => {
                t.state = State::Failed;
                t.error = e.chars().take(512).collect();
            }
        }
        if let Err(e) = self.replace(i, t) {
            self.tasks[i].state = State::Failed;
            self.tasks[i].error = e;
        } else if self.tasks[i].state == State::Completed {
            self.tasks[i].cleanup(&self.home);
        }
    }
    fn sample(&mut self, workers: &mut Workers) {
        workers.retain(|id, active| {
            if !active.progress.has_changed().unwrap_or(false) {
                return true;
            }
            let Some(t) = self.tasks.iter_mut().find(|t| t.id == *id) else {
                return false;
            };
            (t.done, t.total) = *active.progress.borrow_and_update();
            if let Err(e) = self.mapper.save(t) {
                t.state = State::Failed;
                t.error = e;
                return false;
            }
            true
        });
    }
    fn control(&mut self, input: Value, workers: &mut Workers) -> Result<Value> {
        let op = input["op"].as_str().unwrap_or_default();
        if op == "transfer_logout" {
            workers.clear();
        } else if matches!(op, "transfer_cancel" | "transfer_pause") {
            if let Some(t) = self
                .tasks
                .iter_mut()
                .find(|t| t.id == input["id"] && t.visible(&input))
            {
                if let Some(active) = workers.remove(&t.id) {
                    (t.done, t.total) = *active.progress.borrow();
                }
            }
        }
        let result = self.apply(input);
        if let Err(e) = &result {
            for task in &mut self.tasks {
                if task.state == State::Running && !workers.contains_key(&task.id) {
                    task.state = State::Failed;
                    task.error = e.clone();
                }
            }
        }
        result
    }
    /// 宿主关闭命令通道后停止派发，交回执行器和最后的进度采样。
    async fn serve(&mut self, mut rx: channel::UnboundedReceiver<Message>) -> Workers {
        let mut workers = Workers::new();
        let mut tick = tokio::time::interval(Duration::from_millis(750));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        while !rx.is_closed() {
            self.schedule(&mut workers);
            tokio::select! {
                (id,result)=completed(&mut workers)=>{
                    if let Some(active)=workers.remove(&id){
                        self.finish(&id,result,*active.progress.borrow());
                    }
                }
                msg=rx.recv()=>{
                    let Some((input,tx))=msg else{break};
                    let _=tx.send(self.control(input,&mut workers));
                }
                _=tick.tick(),if !workers.is_empty()=>self.sample(&mut workers)
            }
        }
        self.enabled = false;
        workers
    }

    /// 队列本身持有目录锁。先取消请求并等运行时中的分片和阻塞任务退出，
    /// 再保存检查点。调用方在线程退出、目录锁释放后才收到成功响应。
    fn drain(&mut self, workers: Workers, runtime: tokio::runtime::Runtime) -> Result<usize> {
        let samples: BTreeMap<_, _> = workers
            .into_iter()
            .map(|(id, active)| (id, active.progress))
            .collect();
        drop(runtime);
        let mut checkpoint = Vec::new();
        for t in &mut self.tasks {
            if t.state == State::Running {
                if let Some(sample) = samples.get(&t.id) {
                    (t.done, t.total) = *sample.borrow();
                }
                t.state = State::Queued;
                checkpoint.push(&*t);
            }
        }
        if !checkpoint.is_empty() {
            self.mapper.checkpoint(&checkpoint)?;
        }
        Ok(checkpoint.len())
    }
}
struct Host {
    home: PathBuf,
    tx: channel::UnboundedSender<Message>,
    thread: std::thread::JoinHandle<Result<usize>>,
}
impl Host {
    fn start(home: &Path) -> Result<Self> {
        let mut queue = Queue::open(home)?;
        let (tx, rx) = channel::unbounded_channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "无法启动传输调度器")?;
        let thread = std::thread::Builder::new()
            .name("transfer".into())
            .spawn(move || {
                let workers = runtime.block_on(queue.serve(rx));
                queue.drain(workers, runtime)
            })
            .map_err(|_| "无法启动传输线程")?;
        Ok(Self {
            home: home.to_owned(),
            tx,
            thread,
        })
    }
    fn request(&self, input: Value) -> Result<Value> {
        let (tx, rx) = mpsc::channel();
        self.tx.send((input, tx)).map_err(|_| "调度器已停止")?;
        rx.recv().map_err(|_| "传输线程已退出")?
    }
}
/// 交接完成后抑制旧宿主的延迟轮询，直到显式请求重新接管。
struct Slot {
    host: Option<Host>,
    released: Option<PathBuf>,
}
/// 调用方须在 IPC 工作线程执行。查询不会主动恢复上次中断的传输。
pub fn command(home: &Path, mut input: Value) -> Result<Value> {
    static HOST: Mutex<Slot> = Mutex::new(Slot {
        host: None,
        released: None,
    });
    let op = input["op"].as_str().ok_or("缺少传输操作")?;
    let reply = if matches!(op, "quick_list" | "quick_revoke") {
        let mut task = Task::parse(input.clone())?;
        if task.use_saved_nodes {
            task.nodes = super::sync::saved_nodes(home, &task.base, &task.server_id)?;
        }
        let result = std::thread::scope(|s| {
            s.spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| "无法启动分享请求")?
                    .block_on(async {
                        if task.token.is_empty() {
                            task.authenticate(home).await?;
                        }
                        quick::manage(op, &task).await
                    })
            })
            .join()
        })
        .map_err(|_| "分享请求失败")??;
        if op == "quick_list" {
            return Ok(result);
        }
        Some(result)
    } else {
        None
    };
    let mut slot = HOST.lock().map_err(|_| "传输锁异常")?;
    if slot.host.as_ref().is_some_and(|h| h.home != home) {
        return Err("传输私有目录不匹配".into());
    }
    if matches!(op, "transfer_release" | "transfer_shutdown") {
        if op == "transfer_release" {
            slot.released = Some(home.to_owned());
        }
        let requeued = if let Some(h) = slot.host.take() {
            drop(h.tx);
            h.thread.join().map_err(|_| "传输线程退出异常")??
        } else {
            0
        };
        return Ok(json!({"ok":true,"released":true,"requeued":requeued}));
    }
    if slot.released.as_deref() == Some(home) && op != "transfer_restore" {
        return Err("传输执行权已交接".into());
    }
    if slot.host.as_ref().is_none_or(|h| h.thread.is_finished()) {
        slot.host = Some(Host::start(home)?);
    }
    if op == "transfer_restore" {
        slot.released = None;
    }
    if reply.is_some() {
        input["op"] = json!("revoked");
    }
    let result = slot.host.as_ref().ok_or("传输未启动")?.request(input)?;
    Ok(reply.unwrap_or(result))
}

#[cfg(test)]
mod tests;

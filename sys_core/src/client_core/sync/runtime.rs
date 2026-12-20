//! 后台命令与状态转换。仅在 IPC 边界解析命令、生成响应。
mod mapper;
mod model;
mod store;
use super::{Config, Endpoint, Mapping, Result};
use crate::client_core::storage::random;
use model::{Binding, Command, Notice, Preferences, State};
use serde_json::{json, Value};
use std::path::Path;
use store::Decision;

impl State {
    /// 暂停状态优先于后台运行请求。
    fn running(&self) -> bool {
        self.active && !self.paused
    }

    /// 返回用户配置的扫描周期。系统任务调度的时间下限由各宿主自行应用。
    fn plan(&self) -> Value {
        let interval = self
            .job
            .as_ref()
            .map(|job| job.interval)
            .or(self.prefs.auto_sync_interval_ms)
            .unwrap_or(900_000)
            .clamp(60_000, 3_600_000);
        let active = self.running();
        json!({
            "active": active,
            "scheduled": active && self.prefs.auto_sync_enabled != Some(false),
            "paused": self.paused,
            "ready": active && self.job.is_some(),
            "wifi_only": self.wifi_only,
            "job_ms": interval,
            "notice": self.notice,
            "revision": self.revision
        })
    }

    /// 切换服务器时保留各自的映射，旧任务和通知不能跨服务器复用。
    fn update_preferences(&mut self, server: String, prefs: Preferences) -> Result<()> {
        Endpoint::new(&server)?;
        if let Some(previous) = self
            .server_id
            .replace(server.clone())
            .filter(|old| old != &server)
        {
            self.job = None;
            self.notice = None;
            self.saved_mappings
                .insert(previous, std::mem::take(&mut self.mappings));
            self.mappings = self.saved_mappings.remove(&server).unwrap_or_default();
        }
        if prefs.force_keep_alive_enabled != Some(true) {
            self.active = false;
        }
        if prefs.auto_sync_enabled != Some(true) || prefs.force_keep_alive_enabled != Some(true) {
            self.job = None;
        }
        self.wifi_only = prefs.sync_on_wifi_only.unwrap_or_default();
        if let Some(job) = &mut self.job {
            job.interval = prefs
                .auto_sync_interval_ms
                .ok_or("频率错误")?
                .clamp(60_000, 3_600_000);
            job.ws_retry = prefs.ws_reconnect_interval_ms;
        }
        self.prefs = prefs;
        Ok(())
    }

    /// 只有本地路径变化才重新生成基线标识。停用映射后重新启用可继续使用原基线。
    fn update_mapping(&mut self, id: u64, binding: Option<Binding>) -> Result<()> {
        if id == 0 {
            return Err("映射编号错误".into());
        }
        let rows = &mut self.mappings;
        let previous = rows
            .iter()
            .find(|row| row.folder_id == id)
            .map(|row| (row.local_path.clone(), row.generation));
        rows.retain(|row| row.folder_id != id);
        if let Some(binding) = binding {
            let generation = match previous {
                Some((path, generation)) if path == binding.local_path => generation,
                _ => u64::from_le_bytes(random::<8>()?) >> 1,
            };
            rows.push(Mapping {
                folder_id: id,
                local_path: binding.local_path,
                enabled: binding.enabled,
                generation,
            });
        }
        rows.sort_by_key(|row| row.folder_id);
        let mut last = 0;
        for row in rows.iter() {
            let path = Path::new(&row.local_path);
            if row.folder_id <= last
                || !path.is_absolute()
                || path.parent().is_none()
                || path
                    .components()
                    .any(|v| v == std::path::Component::ParentDir)
            {
                return Err("映射无效".into());
            }
            last = row.folder_id;
        }
        if let Some(job) = &mut self.job {
            job.mappings.clone_from(rows);
        }
        Ok(())
    }

    /// 安装时使用后台保存的目录和周期。配对设备冷启动时重新认证，不保存本次令牌。
    fn install_job(&mut self, mut config: Config, wifi_only: bool) -> Result<()> {
        if self.paused {
            return Err("已暂停".into());
        }
        if self
            .server_id
            .as_ref()
            .is_some_and(|id| id != &config.server_id)
        {
            return Err("服务器已切换".into());
        }
        Endpoint::new(&config.base)?;
        if config.device.is_empty()
            || config.ws_only
            || (config.token.is_empty() && config.paired_user.is_empty())
        {
            return Err("无效同步会话".into());
        }
        if !self.active || self.prefs.auto_sync_enabled == Some(false) {
            return Err("后台同步未启用".into());
        }
        config.mappings.clone_from(&self.mappings);
        if let Some(interval) = self.prefs.auto_sync_interval_ms {
            config.interval = interval.clamp(60_000, 3_600_000);
        }
        if !config.paired_user.is_empty() {
            config.token.clear();
        }
        self.job = Some(config);
        self.wifi_only = self.prefs.sync_on_wifi_only.unwrap_or(wifi_only);
        self.notice = Some(Notice {
            title: "私有云后台服务".into(),
            details: "正在恢复同步".into(),
        });
        Ok(())
    }
}

/// 从当前服务器的配置解析备用入口，旧账号任务不得继承新服务器的节点。
fn candidates(
    state: &State,
    base: &str,
    server: &str,
) -> Result<Vec<crate::upload_planner::PlannerNodeConfig>> {
    let backups = state
        .network
        .get("backups")
        .filter(|_| state.server_id.as_deref().is_none_or(|id| id == server))
        .map(String::as_str)
        .unwrap_or_default();
    // 执行器已创建 active，候选列表只传其余节点。
    Ok(crate::client_core::node_pool::build(base, server, backups)?
        .into_iter()
        .skip(1)
        .collect())
}

/// 按任务实际启动时间获取节点，暂停期间变更的入口无需界面重新提交。
pub(crate) fn saved_nodes(
    home: &Path,
    base: &str,
    server: &str,
) -> Result<Vec<crate::upload_planner::PlannerNodeConfig>> {
    candidates(&store::read(home)?, base, server)
}

/// 只允许同步宿主读取任务，暂停期间拒绝恢复，不向设置界面暴露凭证。
pub(super) fn recover(home: &Path) -> Result<Config> {
    let mut state = store::read(home)?;
    if state.running() {
        if let Some(mut job) = state.job.take() {
            if job.use_saved_nodes {
                job.nodes = candidates(&state, &job.base, &job.server_id)?;
            }
            return Ok(job);
        }
    }
    Err("未启用后台同步".into())
}

/// 仅查询命令使用只读事务，新增命令默认在读取前申请写锁。
pub(super) fn command(home: &Path, input: Value) -> Result<Value> {
    let cmd: Command = serde_json::from_value(input).map_err(|_| "后台命令或配置格式错误")?;
    let write = !matches!(cmd, Command::Plan | Command::Settings | Command::Network);
    store::access(home, write, |state| apply(cmd, state))
}

/// 仅使用共享节点池的同步任务需要在备用入口变化时重载。通知与探测结果不推进任务版本。
fn apply(cmd: Command, mut state: State) -> Result<Decision> {
    let advance = match &cmd {
        Command::Snapshot { .. } => false,
        Command::NetworkSet { name, .. } => {
            name == "backups" && state.job.as_ref().is_some_and(|job| job.use_saved_nodes)
        }
        _ => true,
    };
    match cmd {
        Command::Plan => return Ok(Decision::Reply(state.plan())),
        Command::Network => return Ok(Decision::Reply(json!(state.network))),
        Command::Settings => {
            return Ok(Decision::Reply(
                json!({"prefs":state.prefs,"mappings":state.mappings}),
            ))
        }
        Command::NetworkSet { name, value } => {
            match name.as_str() {
                "enabled" => {
                    value.parse::<bool>().map_err(|_| "开关值无效")?;
                }
                "backups" => {
                    if value.lines().count() > 8 {
                        return Err("入口过多".into());
                    }
                    for url in value.lines() {
                        Endpoint::new(url)?;
                    }
                }
                key if key.starts_with("selected:") => {
                    Endpoint::new(&value)?;
                }
                key if key.starts_with("backend:") => {}
                _ => return Err("未知入口字段".into()),
            }
            if state.network.get(&name) == Some(&value) {
                return Ok(Decision::Reply(state.plan()));
            }
            state.network.insert(name, value);
        }
        Command::Snapshot { revision, notice } => {
            // 旧任务的迟到通知不能覆盖切换配置或暂停后的状态。
            if !state.running()
                || state.job.is_none()
                || revision != state.revision
                || state.notice.as_ref() == Some(&notice)
            {
                return Ok(Decision::Reply(state.plan()));
            }
            if serde_json::to_vec(&notice)
                .map_err(|_| "通知格式错误")?
                .len()
                > 4096
            {
                return Err("通知过大".into());
            }
            state.notice = Some(notice);
        }
        Command::Preferences { server_id, prefs } => state.update_preferences(server_id, prefs)?,
        Command::Map { id, mapping } => state.update_mapping(id, mapping)?,
        Command::UiOpen => {
            // 只有主界面进入前台才能通过此命令解除手动暂停。
            if state.prefs.force_keep_alive_enabled != Some(true) || !state.paused {
                return Ok(Decision::Reply(state.plan()));
            }
            state.paused = false;
            state.active = state.job.is_some();
        }
        Command::Control { paused, active } => {
            state.paused = paused;
            state.active = active && !paused;
            if !active && !paused {
                state.job = None;
                state.notice = None;
            }
        }
        Command::Forget => {
            state.job = None;
            state.notice = None;
        }
        Command::Install { config, wifi_only } => state.install_job(config, wifi_only)?,
    }
    if advance {
        state.revision = state.revision.wrapping_add(1);
    }
    Ok(Decision::Save {
        reply: state.plan(),
        state,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 不重发安装命令，恢复时也必须使用新入口。其他服务器的任务不得继承该入口。
    #[test]
    fn recover_refreshes_saved_nodes() {
        let home = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let cmd = |v| command(&home, v).unwrap();
        let base = "http://127.0.0.1:18973";
        cmd(json!({"op":"preferences","server_id":base,"prefs":{
            "autoSyncEnabled":true,"forceKeepAliveEnabled":true,"autoSyncIntervalMs":120000
        }}));
        cmd(json!({"op":"control","active":true}));
        let initial = cmd(json!({"op":"install","config":{
            "server_id":base,"base":base,"device":"test","token":"fixture","interval":120000,
            "use_saved_nodes":true
        }}));
        let backup = "http://127.0.0.1:18974";
        let update = |value: &str| cmd(json!({"op":"network_set","name":"backups","value":value}));
        let changed = update(backup);
        assert_ne!(initial["revision"], changed["revision"]);
        assert_eq!(changed["revision"], update(backup)["revision"]);
        let job = recover(&home).unwrap();
        assert_eq!(job.nodes.len(), 1);
        assert_eq!(job.nodes[0].url, backup);
        assert!(saved_nodes(&home, base, "https://other.test").unwrap().is_empty());
        update("");
        assert!(recover(&home).unwrap().nodes.is_empty());
        std::fs::remove_dir_all(home).unwrap();
    }

    /// 旧版快照采用 Properties 字符串。恢复后业务代码必须直接读到布尔和数字类型。
    #[test]
    fn legacy_snapshot_and_native_preferences() {
        let old = json!({
            "prefs": {
                "server": "localhost", "port": "8891", "isHttps": "false",
                "autoSyncEnabled": "true", "autoSyncIntervalMs": "120000",
                "forceKeepAliveEnabled": "true", "wsReconnectIntervalMs": "3000",
                "loggerLevel": "Debugger", "isUserRoot": "true"
            },
            "mappings": [], "paused": true, "mode": "ROOT",
            "saved_mappings": {"https://example.org": []}
        });
        let state: State = serde_json::from_value(old).unwrap();
        assert_eq!(state.prefs.port, Some(8891));
        assert_eq!(state.prefs.is_https, Some(false));
        assert_eq!(state.prefs.auto_sync_interval_ms, Some(120_000));
        assert_eq!(state.prefs.ws_reconnect_interval_ms, Some(3000));
        assert_eq!(state.prefs.is_user_root, Some(true));
        assert!(state.paused);
        assert!(serde_json::to_value(&state).unwrap().get("mode").is_none());
        let saved = serde_json::to_value(state).unwrap();
        assert_eq!(saved["prefs"]["autoSyncEnabled"], true);
        assert_eq!(saved["prefs"]["port"], 8891);
        let restored: State = serde_json::from_value(saved).unwrap();
        assert!(restored.saved_mappings.contains_key("https://example.org"));
        assert!(serde_json::from_value::<Preferences>(json!({"port":"oops"})).is_err());
    }

    #[test]
    fn invalid_mapping_keeps_previous_state_and_revision() {
        let home = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let mapping = |path: &Path| {
            json!({
                "op": "map", "id": 7, "mapping": {"local_path": path, "enabled": true}
            })
        };
        let before = command(&home, mapping(&home)).unwrap();
        let settings = || command(&home, json!({"op": "settings"})).unwrap();
        let saved = settings();

        // 替换动作发生在整组映射校验之前。校验失败时，旧目录和版本必须同时保留。
        assert!(command(&home, mapping(Path::new("relative"))).is_err());
        assert_eq!(settings(), saved);
        assert_eq!(command(&home, json!({"op": "plan"})).unwrap(), before);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn host_independent_interval() {
        let mut state = State::default();
        state.prefs.auto_sync_interval_ms = Some(120_000);
        assert_eq!(state.plan()["job_ms"], 120_000);
    }

    #[test]
    fn persistence_and_pause() {
        let home = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let cmd = |v| command(&home, v).unwrap();
        let base = "http://127.0.0.1:18973";
        let prefs = json!({"op":"preferences","server_id":base,"prefs":{"autoSyncIntervalMs":"1800000","autoSyncEnabled":"true","forceKeepAliveEnabled":"true","syncOnWifiOnly":"true"}});
        cmd(prefs.clone());
        cmd(json!({"op":"control","active":true}));
        let row = json!({"op":"map","id":7,"mapping":{"local_path":home,"enabled":true}});
        cmd(row.clone());
        let get = || cmd(json!({"op":"settings"}))["mappings"].clone();
        let first = get();
        cmd(row);
        assert_eq!(first, get());
        let mut request = json!({"op":"install","config":{"server_id":base,"base":base,"device":"phone","token":"test-only-secret","interval":17}});
        let plan = cmd(request.clone());
        assert_eq!(plan["job_ms"], 1800000);
        assert_eq!(plan["wifi_only"], true);
        let job = json!(recover(&home).unwrap());
        assert_eq!(job["mappings"], first);
        assert_eq!(job["token"], "test-only-secret");
        assert!(
            !String::from_utf8_lossy(&std::fs::read(home.join("service.db")).unwrap())
                .contains("test-only-secret")
        );
        request["config"]["paired_user"] = json!("user");
        let plan = cmd(request.clone());
        assert_eq!(json!(recover(&home).unwrap())["token"], "");
        cmd(
            json!({"op":"snapshot","revision":plan["revision"],"notice":{"title":"同步","details":"正常"}}),
        );
        assert_eq!(cmd(json!({"op":"plan"}))["notice"]["details"], "正常");
        let stale = cmd(json!({
            "op": "snapshot", "revision": 0,
            "notice": {"title": "过期", "details": "旧任务"}
        }));
        assert_eq!(stale["notice"]["details"], "正常");
        assert_eq!(stale["revision"], plan["revision"]);
        cmd(json!({"op":"network_set","name":"backups","value":base}));
        assert_eq!(cmd(json!({"op":"network"}))["backups"], base);
        cmd(json!({"op":"control","paused":true}));
        assert!(recover(&home).is_err());
        assert!(command(&home, request).is_err());
        assert_eq!(cmd(json!({"op":"plan"}))["paused"], true);
        assert_eq!(cmd(json!({"op":"ui_open"}))["ready"], true);
        assert_eq!(json!(recover(&home).unwrap())["mappings"], first);
        cmd(json!({"op":"control","paused":true}));
        cmd(json!({"op":"forget"}));
        assert_eq!(cmd(json!({"op":"ui_open"}))["ready"], false);
        let mut other = prefs.clone();
        other["server_id"] = json!("https://other.example");
        cmd(other);
        assert_eq!(get(), json!([]));
        cmd(prefs);
        assert_eq!(get(), first);
        std::fs::remove_dir_all(home).unwrap();
    }
}

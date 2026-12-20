//! 下级空间和存储池的启停。用户编号、容量与到期时间始终取原始快照，不能由显示文字反推。
use super::{check, data::size};
use crate::{AppWindow, Context, SpacesBridge, model, table};
use serde_json::{Value, json};
use slint::{ComponentHandle, SharedString};
use std::sync::{Arc, Mutex};
use sys_core::client_core::api::client::ApiClient;

#[derive(Clone, Copy, Default)]
struct Actor {
    id: u64,
    level: i64,
}

impl Actor {
    fn allowed(self, pools: bool) -> bool {
        self.id != 0 && self.level >= if pools { 3 } else { 2 }
    }
}

#[derive(Clone, PartialEq)]
struct Change {
    id: u64,
    title: String,
    pools: bool,
    body: Value,
}

impl Change {
    fn action(&self) -> &'static str {
        if self.body["enabled"] == true { "启用" } else { "停用" }
    }
}

struct Row {
    cells: Vec<String>,
    change: Option<Change>,
}

fn row(actor: Actor, pools: bool, item: &Value) -> Option<Row> {
    if !actor.allowed(pools) { return None; }
    let text = |v: &Value| v.as_str().unwrap_or("—").to_owned();
    if pools {
        let id = item["id"].as_u64().filter(|id| *id > 0)?;
        let title = text(&item["name"]);
        let active = item["enabled"].as_bool()?;
        return Some(Row {
            cells: vec![title.clone(), if active { "已启用" } else { "已停用" }.into()],
            change: Some(Change { id, title, pools, body: json!({"enabled": !active}) }),
        });
    }

    let id = item["user_id"].as_u64()?;
    let level = item["level"].as_i64()?;
    if id == 0 || id == actor.id || level < 0 || level >= actor.level { return None; }
    let title = text(&item["username"]);
    let space = &item["space"];
    let error = item["error"].as_str().filter(|s| !s.is_empty());
    let state = match (space["enabled"].as_bool(), space["frozen"].as_bool()) {
        _ if error.is_some() => "读取失败",
        (Some(false), _) => "已停用",
        (Some(true), Some(true)) => "已冻结",
        (Some(true), _) => "已启用",
        _ => "未分配",
    };
    let change = (|| {
        // Web 的保存接口需要完整配置。字段缺失时只展示，防止意外清空有效期或覆盖额度。
        if error.is_some() || space["user_id"].as_u64() != Some(id) { return None; }
        let enabled = space["enabled"].as_bool()?;
        let pool_id = space["pool_id"].as_u64().filter(|v| *v > 0)?;
        let quota = space["quota_bytes"].as_u64().filter(|v| *v > 0)?;
        let expiry = space.get("expires_at")?;
        if !expiry.is_null() && !expiry.is_string() { return None; }
        Some(Change {
            id, title: title.clone(), pools,
            body: json!({"enabled":!enabled,"pool_id":pool_id,"quota_bytes":quota,"expires_at":expiry}),
        })
    })();
    let capacity = |key: &str| space[key].as_i64().map(size).unwrap_or_else(|| "—".into());
    Some(Row {
        cells: vec![title, if level == 2 { "管理员" } else if level == 1 { "用户" } else { "访客" }.into(),
            text(&space["pool_name"]), capacity("used_bytes"), capacity("quota_bytes"),
            crate::time_format::local(&text(&space["expires_at"])), state.into()],
        change,
    })
}

fn route(pools: bool) -> &'static str {
    if pools { "/admin/storage-pools" } else { "/admin/upload-spaces" }
}

async fn list(api: &ApiClient, actor: Actor, pools: bool) -> Result<Vec<Row>, String> {
    if !actor.allowed(pools) { return Err("无管理权限".into()); }
    let items = check(api.get::<Vec<Value>>(route(pools), None).await?)?.unwrap_or_default();
    Ok(items.iter().filter_map(|v| row(actor, pools, v)).collect())
}

async fn apply(api: &ApiClient, actor: Actor, change: &Change, session: &Context, generation: u64) -> Result<(), String> {
    // 确认前后若其他管理员调整过配置，要求重新加载并核对，不能用旧值直接覆盖。
    let rows = list(api, actor, change.pools).await?;
    if session.generation() != generation { return Err("账号已切换".into()); }
    if !rows.iter().any(|row| row.change.as_ref() == Some(change)) {
        return Err("配置或权限已变化，请刷新后重新确认".into());
    }
    let path = format!("{}/{}", route(change.pools), change.id);
    check(api.put::<Value, _>(&path, &change.body).await?)?;
    Ok(())
}

#[derive(Default)]
struct State {
    actor: Actor,
    targets: Vec<Option<Change>>,
    pending: Option<Change>,
}

type Shared = Arc<Mutex<State>>;

fn clear(ui: &AppWindow) {
    let b = ui.global::<SpacesBridge>();
    b.set_revision(b.get_revision().wrapping_add(1));
    b.set_rows(Default::default());
    b.set_choices(Default::default());
    b.set_selected(-1);
    b.set_prompt("".into());
    b.set_status("".into());
}

pub fn set_actor(ui: &AppWindow, id: u64, level: i64) {
    clear(ui);
    let b = ui.global::<SpacesBridge>();
    b.set_busy(false);
    b.set_pools(false);
    b.set_level(if id == 0 { 0 } else { level.clamp(0, 3) as i32 });
    b.invoke_actor(id.to_string().into(), b.get_level());
}

pub fn install(ui: &AppWindow, ctx: Context) {
    let state = Shared::default();
    let b = ui.global::<SpacesBridge>();
    let actor = state.clone();
    b.on_actor(move |id, level| {
        *actor.lock().unwrap() = State {
            actor: Actor { id: id.parse().unwrap_or_default(), level: level.into() },
            ..Default::default()
        };
    });
    let weak = ui.as_weak();
    let selection = state.clone();
    b.on_prepare(move |index, action| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<SpacesBridge>();
        if b.get_busy() { return; }
        let mut s = selection.lock().unwrap();
        s.pending = None;
        b.set_prompt("".into());
        if index < 0 || index != b.get_selected() { return; }
        let Some(Some(change)) = s.targets.get(index as usize) else { return };
        if action.as_str() != change.action() || change.pools != b.get_pools() { return; }
        let kind = if change.pools { "存储池" } else { "下级空间" };
        let impact = match (action.as_str(), change.pools) {
            ("停用", true) => "关联空间将受影响。",
            ("停用", false) => "文件和额度将保留。",
            _ => "",
        };
        b.set_prompt(format!("确认{action}{kind}「{}」？{impact}", change.title).into());
        let next = change.clone();
        s.pending = Some(next);
    });
    let weak = ui.as_weak();
    b.on_request(move |pools, confirm| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<SpacesBridge>();
        let mut s = state.lock().unwrap();
        if b.get_busy() || !s.actor.allowed(pools) { return; }
        let pending = s.pending.take();
        let change = if confirm {
            if pending.is_none() || b.get_prompt().is_empty() || pools != b.get_pools()
                || s.targets.get(b.get_selected() as usize) != Some(&pending) { return; }
            pending
        } else { None };
        let Ok(api) = ctx.client() else { return };
        s.targets.clear();
        let actor = s.actor;
        drop(s);
        clear(&ui);
        b.set_pools(pools);
        b.set_busy(true);
        let revision = b.get_revision();
        let generation = ctx.generation();
        let weak = ui.as_weak();
        let session = ctx.clone();
        let targets = state.clone();
        // 回调在界面线程重新绑定目标，后台只保留本次请求的不可变快照。
        ctx.handle.spawn(async move {
            let message = if let Some(change) = change {
                match apply(&api, actor, &change, &session, generation).await {
                    Ok(()) => format!("{}成功", change.action()),
                    Err(e) => e,
                }
            } else { String::new() };
            if session.generation() != generation { return; }
            let result = list(&api, actor, pools).await;
            let _ = weak.upgrade_in_event_loop(move |ui| {
                let b = ui.global::<SpacesBridge>();
                if session.generation() != generation || b.get_revision() != revision { return; }
                b.set_busy(false);
                match result {
                    Ok(rows) => {
                        let mut choices = Vec::<SharedString>::new();
                        let mut cells = Vec::new();
                        let mut changes = Vec::new();
                        for row in rows {
                            let action = row.change.as_ref().map_or("", Change::action);
                            choices.push(action.into());
                            changes.push(row.change);
                            cells.push(row.cells);
                        }
                        targets.lock().unwrap().targets = changes;
                        b.set_choices(model(choices));
                        b.set_rows(table::rows(cells));
                        b.set_status(message.into());
                    }
                    Err(e) => b.set_status(format!("{message}  读取列表失败：{e}").into()),
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_only_lower_level_accounts_and_preserves_existing_limits() {
        let actor = Actor { id: 1, level: 2 };
        let mut item = json!({"user_id":2, "level":1, "space":{
            "user_id":2,"pool_id":9,"enabled":true,"quota_bytes":12345,"expires_at":null
        }});
        let change = row(actor, false, &item).unwrap().change.unwrap();
        assert_eq!(change.body, json!({"pool_id":9,"quota_bytes":12345,"expires_at":null,"enabled":false}));
        assert!(row(Actor { id:2, ..actor }, false, &item).is_none());
        assert!(!actor.allowed(true));
        item["level"] = json!(2);
        assert!(row(actor, false, &item).is_none());
    }
}

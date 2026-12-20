//! 管理弹窗只保存草稿。目标 ID 来自列表原始记录，提交通道不接收界面构造的 URL。
use super::{AppWindow, Context, PanelsBridge, RECORDS, data::response, row_access, strings};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, ModelRc};
#[path = "route_editor.rs"]
mod route;

pub(super) fn reset(b: &PanelsBridge<'_>) {
    b.set_editor("".into());
    b.set_editor_error("".into());
    b.set_email("".into());
    b.set_user_level(0);
    b.set_draft("".into());
    b.set_second("".into());
    b.set_hours("24".into());
    b.set_grants(Default::default());
    b.set_guest_pages(Default::default());
    b.set_guest_codes(Default::default());
}

fn row(index: i32) -> Option<Value> {
    RECORDS.with_borrow(|rows| rows.get(index as usize).cloned())
}

enum Request {
    Permissions,
    Create(&'static str, Value),
    Update(String, Value),
}

fn submit(ui: &AppWindow, ctx: &Context, req: Request) {
    let b = ui.global::<PanelsBridge>();
    if b.get_busy() { return; }
    let revision = b.get_revision().wrapping_add(1);
    b.set_revision(revision);
    b.set_busy(true);
    b.set_editor_error("".into());
    let weak = ui.as_weak();
    let generation = ctx.generation();
    let actor = ctx.clone();
    let guest = matches!(&req, Request::Create("/admin/guests", _));
    let permissions = matches!(&req, Request::Permissions);
    ctx.handle.spawn(async move {
        if actor.generation() != generation { return; }
        let result: Result<Value, String> = async {
            let client = actor.client()?;
            response(match req {
                Request::Permissions => client.get("/admin/guest-routes", None).await?,
                Request::Create(path, body) => client.post(path, &body).await?,
                Request::Update(path, body) => client.put(&path, &body).await?,
            })
        }.await;
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let b = ui.global::<PanelsBridge>();
            if actor.generation() != generation || b.get_revision() != revision { return; }
            b.set_busy(false);
            super::log(&b.get_current(), if permissions { "加载授权页面" } else { "保存" }, result.is_ok());
            match result {
                Ok(data) if permissions => {
                    let pages = data.as_array().map(Vec::as_slice).unwrap_or_default();
                    b.set_guest_codes(strings(pages.iter().map(|v| text(v, "code"))));
                    b.set_guest_pages(strings(pages.iter().map(|v| text(v, "title"))));
                    b.set_grants(ModelRc::from(vec![false; pages.len()].as_slice()));
                    if pages.is_empty() { b.set_editor_error("暂无可授权页面".into()); }
                }
                Ok(data) if guest => {
                    // 一次性口令只在弹窗内显示，关闭立即清除，避免落到列表和提示栏。
                    reset(&b);
                    b.set_draft(text(&data, "username").into());
                    b.set_second(text(&data, "password").into());
                    b.set_editor("访客账号".into());
                }
                Ok(_) => {
                    reset(&b);
                    ui.set_notice("已保存".into());
                    super::run(&ui, &actor, "刷新");
                }
                Err(e) if b.get_editor().is_empty() => {
                    ui.set_notice(e.into());
                    // 下拉框有本地选中状态，失败时重新加载真实权限。
                    super::run(&ui, &actor, "刷新");
                }
                Err(e) => b.set_editor_error(e.into()),
            }
        });
    });
}

fn text<'a>(row: &'a Value, field: &str) -> &'a str {
    row[field].as_str().unwrap_or_default()
}

fn request(b: &PanelsBridge<'_>) -> Result<Request, String> {
    let record = row(b.get_selected()).unwrap_or_default();
    match b.get_editor().as_str() {
        "新建用户" => {
            let username = b.get_draft();
            let pwd = b.get_second();
            let level = b.get_user_level() + 1;
            if username.trim().is_empty() || pwd.is_empty() { return Err("请填写用户名和密码".into()); }
            if level != 1 && !(level == 2 && row_access::super_user()) {
                return Err("不可创建该级别的账号".into());
            }
            let mut body = json!({"username":username.trim(),"password":pwd.as_str(),"level":level});
            if !b.get_email().trim().is_empty() { body["email"] = json!(b.get_email().trim()); }
            Ok(Request::Create("/admin/users", body))
        }
        "新建访客" => {
            let hours = b.get_hours().trim().parse::<u32>().ok().filter(|n| (1..=720).contains(n))
                .ok_or("有效期应为 1 至 720 小时")?;
            let grants = b.get_grants();
            let codes = b.get_guest_codes().iter().enumerate()
                .filter(|(i, _)| grants.row_data(*i) == Some(true))
                .map(|(_, code)| code.to_string()).collect::<Vec<_>>();
            if codes.is_empty() { return Err("请至少选择一个授权页面".into()); }
            Ok(Request::Create("/admin/guests", json!({"expire_hours":hours,"route_codes":codes})))
        }
        "修改邮箱" if row_access::allowed("UserManage", &record, "修改邮箱") => {
            let id = record["id"].as_u64().ok_or("记录无效")?;
            if b.get_email().trim().is_empty() { return Err("请输入邮箱".into()); }
            Ok(Request::Update(format!("/admin/users/{id}"), json!({"email":b.get_email().trim()})))
        }
        "新增路由" | "编辑路由" => route::request(b, &record),
        _ => Err("当前操作不可用".into()),
    }
}

pub(super) fn install(ui: &AppWindow, ctx: Context) {
    let bridge = ui.global::<PanelsBridge>();
    bridge.on_set_grant({
        let weak = ui.as_weak();
        move |i, value| {
            let Some(ui) = weak.upgrade() else { return };
            let b = ui.global::<PanelsBridge>();
            let grants = b.get_grants();
            if !b.get_busy() && b.get_editor() == "新建访客" && (i as usize) < grants.row_count() {
                grants.set_row_data(i as usize, value);
            }
        }
    });
    let weak = ui.as_weak();
    let task = ctx.clone();
    bridge.on_edit_admin(move |kind, index| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<PanelsBridge>();
        if b.get_busy() { return; }
        let old = b.get_editor();
        reset(&b);
        b.set_confirm("".into());
        if kind.is_empty() {
            if old == "访客账号" { super::run(&ui, &task, "刷新"); }
            return;
        }
        let record = row(index).unwrap_or_default();
        let page = b.get_current();
        match (page.as_str(), kind.as_str()) {
            ("UserManage", "新建用户") => b.set_editor("新建用户".into()),
            ("GuestManage" | "UserManage", "新建访客") => {
                b.set_editor("新建访客".into());
                submit(&ui, &task, Request::Permissions);
            }
            ("UserManage", "修改邮箱") if row_access::allowed(&page, &record, &kind) => {
                b.set_selected(index);
                b.set_email(text(&record, "email").into());
                b.set_editor("修改邮箱".into());
            }
            ("RouteManage", "编辑" | "新增路由") if row_access::super_user() => {
                let editing = kind == "编辑";
                if editing && !row_access::allowed(&page, &record, &kind) { return; }
                b.set_selected(index);
                route::prepare(&b, &record, editing);
            }
            _ => {}
        }
    });
    let weak = ui.as_weak();
    let task = ctx.clone();
    bridge.on_save_admin(move || {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<PanelsBridge>();
        match request(&b) {
            Ok(req) => submit(&ui, &task, req),
            Err(e) => b.set_editor_error(e.into()),
        }
    });
    let weak = ui.as_weak();
    bridge.on_choose_level(move |index, level| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<PanelsBridge>();
        if b.get_current() != "UserManage" || b.get_busy() || !b.get_editor().is_empty()
            || !matches!(level, 1 | 2) { return; }
        let Some(record) = row(index) else { return };
        if !row_access::allowed("UserManage", &record, "级别") || record["level"] == level { return; }
        let Some(id) = record["id"].as_u64() else { return };
        b.set_confirm("".into());
        submit(&ui, &ctx, Request::Update(format!("/admin/users/{id}/level"), json!({"level":level})));
    });
}

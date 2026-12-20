//! 桌面只按服务端目录控制菜单和快捷入口的可见性，账户操作独立收进头像菜单。
use crate::{AppWindow, Context, Entry, Group, dashboard, library, panels};
use serde::Deserialize;
use slint::ComponentHandle;
use sys_core::client_core::api::client::ApiClient;

#[derive(Deserialize, Default)]
#[serde(default)]
struct Route {
    code: String,
    component: String,
    title: String,
    parent_code: String,
    hidden: bool,
    sort: i64,
}

#[derive(Deserialize)]
struct Catalog {
    logged_in: bool,
    routes: Vec<Route>,
}

// 菜单在后台线程解析，回到界面线程后再构造 Slint 的模型。
type MenuItem = (String, String);

#[derive(Clone)]
struct MenuGroup {
    title: String,
    direct: String,
    items: Vec<MenuItem>,
}

#[derive(Clone)]
pub struct Menu {
    personal: Vec<MenuItem>,
    groups: Vec<MenuGroup>,
    first: String,
}

pub async fn fetch(api: &ApiClient) -> Result<Menu, String> {
    let response = api.get::<Catalog>("/routes", None).await?;
    let mut catalog = response
        .data
        .filter(|c| c.logged_in && response.code == 200)
        .ok_or("未获取到当前用户菜单，请重新登录")?;
    catalog.routes.sort_by_key(|r| r.sort);
    Ok(menu(catalog.routes))
}

fn page(component: &str) -> &str {
    component
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim_end_matches(".vue")
}

fn menu(routes: Vec<Route>) -> Menu {
    let mut groups = Vec::new();
    let mut first = String::new();
    let mut personal = Vec::new();
    for route in &routes {
        let name = page(&route.component);
        if route.hidden {
            if matches!(
                name,
                "PersonalCenter"
                    | "EditProfile"
                    | "ChangePassword"
                    | "QuickShareSettings"
                    | "TransferList"
                    | "ServerSettings"
            ) {
                personal.push((route.title.clone(), name.to_owned()));
            }
            continue;
        }
        if !route.parent_code.is_empty() {
            continue;
        }
        let children: Vec<_> = routes
            .iter()
            .filter(|r| !r.hidden && r.parent_code == route.code && !r.component.is_empty())
            .map(|r| (r.title.clone(), page(&r.component).to_owned()))
            .collect();
        if name.is_empty() && children.is_empty() {
            continue;
        }
        if first.is_empty() {
            first = if name.is_empty() {
                children[0].1.clone()
            } else {
                name.to_owned()
            };
        }
        groups.push(MenuGroup {
            title: route.title.clone(),
            direct: name.to_owned(),
            items: children,
        });
    }
    personal.push(("关于私有云 / 检查更新".into(), "about".into()));
    personal.push(("日志窗口".into(), "LogViewer".into()));
    personal.push(("退出登录".into(), "logout".into()));

    Menu {
        groups,
        first,
        personal,
    }
}

impl Menu {
    pub fn show(self, ui: &AppWindow) {
        let visible = |page: &str| {
            self.groups.iter().any(|group| {
                group.direct == page || group.items.iter().any(|(_, target)| target == page)
            }) || self.personal.iter().any(|(_, target)| target == page)
        };
        let overview = ui.global::<crate::Overview>();
        // 入口可见性只在菜单下发时计算，刷新首页数据不会重新决定权限。
        overview.set_show_network(visible("Network"));
        overview.set_show_sync(visible("SyncManage"));
        overview.set_show_upload(visible("Upload"));
        ui.set_quick_settings(visible("QuickShareSettings"));
        let profile = ui.global::<crate::ProfileBridge>();
        profile.set_can_edit(visible("EditProfile"));
        profile.set_can_password(visible("ChangePassword"));
        profile.set_can_quick(visible("QuickShareSettings"));
        profile.set_can_devices(visible("PersonalCenter"));
        overview.set_show_share(visible("QuickPaste"));
        overview.set_show_monitor(visible("System"));
        overview.set_show_transfers(visible("TransferList"));
        ui.set_account_entries(crate::model(
            self.personal
                .into_iter()
                .filter(|(_, page)| {
                    matches!(
                        page.as_str(),
                        "PersonalCenter" | "about" | "LogViewer" | "logout"
                    )
                })
                .map(|(title, page)| Entry {
                    title: title.into(),
                    page: page.into(),
                })
                .collect(),
        ));
        ui.set_menus(crate::model(
            self.groups
                .into_iter()
                .map(|MenuGroup { title, direct, items }| Group {
                    title: title.into(),
                    direct: direct.into(),
                    items: crate::model(
                        items
                            .into_iter()
                            .map(|(title, page)| Entry {
                                title: title.into(),
                                page: page.into(),
                            })
                            .collect::<Vec<_>>(),
                    ),
                })
                .collect::<Vec<_>>(),
        ));
        ui.set_logged_in(true);
        if self.first.is_empty() {
            ui.set_notice("暂无可用菜单".into())
        } else {
            ui.invoke_navigate(self.first.into())
        }
    }
}

// F5 与设置中的刷新复用当前页面的查询，不能重新调用 navigate 清空目录和筛选。
fn refresh_current(ui: &AppWindow, ctx: &Context) {
    use crate::{LibraryBridge, PanelsBridge, ProfileBridge, ReleaseBridge, SpacesBridge, SystemBridge};
    let page = ui.get_page();
    if page != "PersonalCenter" && ui.get_avatar().size().width == 0 && ctx.avatar_path().is_some() {
        crate::avatar::load(ui, ctx);
    }
    if ui.get_library() {
        let files = ui.global::<LibraryBridge>();
        let spaces = ui.global::<SpacesBridge>();
        let upload = files.get_mode() == "upload-space";
        if files.get_busy() || !files.get_prompt().is_empty()
            || (upload && (spaces.get_busy() || !spaces.get_prompt().is_empty())) {
            return;
        }
        files.invoke_action("refresh".into());
        if upload && spaces.get_level() >= 2 {
            spaces.invoke_request(spaces.get_pools(), false);
        }
        return;
    }
    match page.as_str() {
        "" => return,
        "Dashboard" => { dashboard::refresh(ui, ctx); return; }
        "PersonalCenter" => { ui.global::<ProfileBridge>().invoke_action("refresh".into()); return; }
        _ => {}
    }
    let panel = ui.global::<PanelsBridge>();
    let release = ui.global::<ReleaseBridge>();
    if panel.get_busy() || !panel.get_confirm().is_empty() || !panel.get_editor().is_empty()
        || !panel.get_draft().is_empty() || release.get_editing() || release.get_busy() {
        return;
    }
    if page == "System" {
        let system = ui.global::<SystemBridge>();
        system.invoke_sample();
        if panel.get_current() == "Processes" {
            // 历史快照不能被 F5 静默替换成实时数据。
            if !system.get_snapshot().is_empty() { return; }
            panels::system::processes(ui, ctx, &system.get_process_name());
        }
    }
    panel.invoke_run("刷新".into());
}

pub fn install(ui: &AppWindow, ctx: Context) {
    use slint::Model;
    let weak = ui.as_weak();
    let refresh = ctx.clone();
    ui.on_refresh_page(move || {
        if let Some(ui) = weak.upgrade() { refresh_current(&ui, &refresh); }
    });
    let weak = ui.as_weak();
    let app = ctx.clone();
    ui.on_navigate(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        if !ui.get_logged_in() {
            return;
        }
        // 当前页面决定选中项。用菜单位置区分同名分组，打开下拉菜单不会改变选中页。
        let group = ui
            .get_menus()
            .iter()
            .position(|g| !name.is_empty() && (g.direct == name || g.items.iter().any(|e| e.page == name)));
        ui.set_selected_group(group.map_or(-1, |index| index as i32));
        ui.set_notice("".into());
        let requested = name.as_str();
        let profile = ui.global::<crate::ProfileBridge>();
        let p = match requested {
            "PersonalCenter" | "EditProfile" | "ChangePassword" | "QuickShareSettings" => "PersonalCenter",
            "LoginDevices" if !profile.get_can_devices() => return,
            _ => requested,
        };
        if ui.get_page() == "PersonalCenter" && p != "PersonalCenter" {
            profile.invoke_action("leave".into());
        }
        crate::diagnostics::record("DEBUG", "导航", format!("打开页面 {p}"));
        let is_library = matches!(
            p,
            "List"
                | "ViewCatalog"
                | "Upload"
                | "QuickPaste"
                | "ShareManage"
                | "SyncManage"
                | "SyncWatch"
                | "TransferList"
        );
        if ui.get_library() && !is_library {
            ui.global::<crate::LibraryBridge>().invoke_action("leave-files".into());
        }
        ui.set_library(is_library);
        ui.set_page(p.into());
        crate::websocket::set_monitor(matches!(p, "Dashboard" | "System" | "Network"));
        panels::open(
            &ui,
            &app,
            if is_library || matches!(p, "Dashboard" | "PersonalCenter") {
                ""
            } else {
                p
            },
        );
        if p == "PersonalCenter" {
            profile.set_quick_first(requested == "QuickShareSettings" && profile.get_can_quick());
            profile.set_show_password(requested == "ChangePassword" && profile.get_can_password());
            profile.invoke_action("load".into());
        }
        if is_library {
            library::open(&ui, &app, p)
        }
        if p == "Dashboard" {
            dashboard::refresh(&ui, &app)
        }
    });
    let weak = ui.as_weak();
    ui.on_logout(move || {
        let Some(ui) = weak.upgrade() else { return };
        // 先使旧会话失效，再清理可能被下一位用户看到的头像、任务和菜单。
        crate::websocket::stop();
        crate::update::logout();
        ui.global::<crate::ProfileBridge>().invoke_action("leave".into());
        ctx.clear();
        crate::shell::forget_login();
        crate::hotkey::logout(&ui);
        crate::shell::close_auxiliary();
        panels::clear_logs();
        crate::diagnostics::record("INFO", "会话", "已退出登录");
        panels::set_actor(0, 0);
        library::spaces::set_actor(&ui, 0, 0);
        ui.set_avatar(Default::default());
        ui.set_initials(Default::default());
        ui.set_account_entries(Default::default());
        library::reset(&ui);
        panels::open(&ui, &ctx, "");
        ui.set_logged_in(false);
        ui.set_page("".into());
        ui.set_selected_group(-1);
        ui.set_menus(Default::default());
        ui.set_notice("已退出登录".into());
        #[cfg(windows)]
        crate::auth::remember::logout(&ui);
        dashboard::reset(&ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visible_groups_only() {
        let routes = serde_json::from_str(r#"[
            {"code":"empty"},
            {"code":"file","title":"文件"},
            {"code":"a","parent_code":"file","component":"views/file/List.vue"},
            {"code":"b","parent_code":"file","component":"views/file/Upload.vue","hidden":true}
        ]"#).unwrap();
        let m = menu(routes);
        assert_eq!(m.groups.len(), 1);
        assert_eq!(m.personal.last().unwrap().1, "logout");
        assert_eq!(m.first, "List");
        assert_eq!(m.groups[0].items.len(), 1);
    }
}

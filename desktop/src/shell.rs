//! 进程持有账号和传输服务。窗口只保留弱引用，关闭后由 Slint 释放整棵控件树。
use crate::{
    AppWindow, Context, HotkeyBridge, Overview, QuickWindow, Theme, about, auth, avatar,
    branding, hotkey, library, log_window, menu, nodes, panels, quick_paste, settings,
    shell_menu, table, tray,
};
use slint::{CloseRequestResponse, ComponentHandle, PlatformError, winit_030::WinitWindowAccessor};
use std::cell::{Cell, RefCell};

#[derive(Clone)]
struct Login {
    menus: menu::Menu,
    id: u64,
    level: i64,
    share: bool,
    saved: String,
    active: String,
    saving: bool,
}

thread_local! {
    static HOST: RefCell<Option<Context>> = const { RefCell::new(None) };
    static LOGIN: RefCell<Option<Login>> = const { RefCell::new(None) };
    static RESIDENT: Cell<bool> = const { Cell::new(false) };
    static TRAY: RefCell<Option<tray::Tray>> = const { RefCell::new(None) };
    static DARK: Cell<bool> = const { Cell::new(false) };
    static MAIN: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
    static QUICK: RefCell<Option<slint::Weak<QuickWindow>>> = const { RefCell::new(None) };
}

pub fn remember_login(ui: &AppWindow, menus: menu::Menu, id: u64, level: i64) {
    LOGIN.set(Some(Login {
        menus, id, level, share: ui.global::<Overview>().get_show_share(),
        saved: String::new(), active: String::new(), saving: false,
    }));
}

pub fn forget_login() {
    LOGIN.take();
}

pub fn logged_in() -> bool {
    LOGIN.with_borrow(Option::is_some)
}

pub fn can_share() -> bool {
    LOGIN.with_borrow(|login| login.as_ref().is_some_and(|u| u.share))
}

// 保存热键时可能关闭主窗口，结果仍属于同一登录会话。
pub fn hotkey_saved(saved: &str, active: &str, message: &str) {
    LOGIN.with_borrow_mut(|current| {
        if let Some(login) = current {
            login.saved = saved.to_owned();
            login.active = active.to_owned();
            login.saving = false;
        }
    });
    if let Some(ui) = main_window() {
        let b = ui.global::<HotkeyBridge>();
        b.set_saved(saved.into());
        b.set_active(active.into());
        b.set_busy(false);
        b.set_status(message.into());
    }
}

pub fn main_window() -> Option<AppWindow> {
    MAIN.with_borrow(|slot| slot.as_ref().and_then(|weak| weak.upgrade()))
}

pub(crate) fn quick_window() -> Option<QuickWindow> {
    QUICK.with_borrow(|slot| slot.as_ref().and_then(|weak| weak.upgrade()))
}

fn present(window: &impl ComponentHandle) -> Result<(), PlatformError> {
    window.show()?;
    window.window().set_minimized(false);
    let _ = window.window().with_winit_window(|w| w.focus_window());
    Ok(())
}

fn create_main(ctx: Context) -> Result<(), PlatformError> {
    let ui = AppWindow::new()?;
    branding::install(&ui);
    nodes::install(&ui, ctx.clone());
    about::install(&ui, ctx.clone());
    settings::install(&ui);
    table::install(&ui);
    auth::install(&ui, ctx.clone());
    library::install(&ui, ctx.clone());
    panels::install(&ui, ctx.clone());
    crate::profile::install(&ui, ctx.clone());
    hotkey::install_settings(&ui, ctx.clone());
    menu::install(&ui, ctx.clone());
    quick_paste::install(&ui);
    shell_menu::install(&ui);
    ui.on_show_logs(log_window::show);
    ui.on_show_quick(quick);
    ui.on_quit(quit);
    crate::update::bind(&ui);
    MAIN.set(Some(ui.as_weak()));
    if let Some(login) = LOGIN.with_borrow(Clone::clone) {
        let user = ctx.username();
        ui.set_initials(user.chars().take(1).collect::<String>().to_uppercase().into());
        ui.set_username(user.into());
        library::spaces::set_actor(&ui, login.id, login.level);
        panels::set_actor(login.id, login.level);
        let keys = ui.global::<HotkeyBridge>();
        keys.set_saved(login.saved.into());
        keys.set_active(login.active.into());
        keys.set_busy(login.saving);
        login.menus.show(&ui);
        avatar::load(&ui, &ctx);
    }
    let weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        // 仅取消页面订阅。托盘驻留时保留账号连接与心跳。
        crate::websocket::set_monitor(false);
        crate::diagnostics::record("INFO", "窗口", "关闭主窗口，释放页面资源");
        if let Some(ui) = weak.upgrade() {
            DARK.set(ui.global::<Theme>().get_dark());
            ui.global::<crate::ProfileBridge>().invoke_action("leave".into());
            LOGIN.with_borrow_mut(|current| {
                if let Some(login) = current {
                    let keys = ui.global::<HotkeyBridge>();
                    login.saved = keys.get_saved().to_string();
                    login.active = keys.get_active().to_string();
                    login.saving = keys.get_busy();
                }
            });
            library::detach(&ui);
            panels::detach();
        }
        MAIN.take();
        if !RESIDENT.get() { quit(); }
        // 交还 Slint 的可见窗口引用。此后没有常驻强引用，再次唤起必须创建新实例。
        CloseRequestResponse::HideWindow
    });
    let result = present(&ui);
    panels::log("窗口", "创建主窗口", result.is_ok());
    result
}

pub fn show_main() {
    if let Some(ui) = main_window() {
        let _ = present(&ui);
    } else if let Some(ctx) = HOST.with_borrow(Clone::clone) {
        if create_main(ctx).is_err() { panels::log("主窗口", "重新创建窗口", false); }
    }
}

pub fn close_auxiliary() {
    if let Some(window) = QUICK.take().and_then(|w| w.upgrade()) {
        let _ = window.hide();
    }
    log_window::close();
}

pub fn notice(text: &str) {
    if let Some(ui) = main_window() { ui.set_notice(text.into()); }
    if let Some(window) = quick_window() { window.set_status(text.into()); }
}

fn quick() {
    if crate::update::blocked() {
        crate::update::show();
        return;
    }
    if !can_share() {
        show_main();
        notice("请先登录有快速分享权限的账号");
        return;
    }
    if let Some(window) = quick_window() {
        let _ = present(&window);
        return;
    }
    let Ok(window) = QuickWindow::new() else {
        panels::log("快传", "创建窗口", false);
        return;
    };
    let dark = main_window().map_or_else(|| DARK.get(), |ui| ui.global::<Theme>().get_dark());
    window.global::<Theme>().set_dark(dark);
    quick_paste::bind_float(&window);
    library::quick_tasks::attach(&window);
    let weak = window.as_weak();
    window.on_action(move |action| {
        let Some(window) = weak.upgrade() else { return };
        match action.as_str() {
            "paste" => {
                if !quick_paste::paste() { window.set_status("请先在资源管理器中复制文件".into()); }
            }
            "tasks" => {
                show_main();
                if let Some(ui) = main_window() { ui.invoke_navigate("QuickPaste".into()); }
            }
            _ => {}
        }
    });
    window.window().on_close_requested(|| {
        QUICK.take();
        crate::diagnostics::record("INFO", "窗口", "关闭快传小窗");
        CloseRequestResponse::HideWindow
    });
    QUICK.set(Some(window.as_weak()));
    panels::log("窗口", "打开快传小窗", present(&window).is_ok());
}

pub(crate) fn quit() { let _ = slint::quit_event_loop(); }

// WS 在界面线程校验会话后分发。系统通知与主窗口是否存在无关。
pub(crate) fn notify_background(title: &str, body: &str, warning: bool) {
    #[cfg(windows)]
    TRAY.with_borrow(|tray| {
        if let Some(tray) = tray {
            tray.notify(title, body, warning);
        } else {
            crate::diagnostics::record("WARN", "托盘", "系统通知未发送，托盘不可用");
        }
    });
    #[cfg(not(windows))]
    let _ = (title, body, warning);
}

const TRAY_UNAVAILABLE: &str = "托盘暂不可用，关闭主窗口将退出程序";

pub fn run(ctx: Context, startup: &mut shell_menu::Startup) -> Result<(), PlatformError> {
    HOST.set(Some(ctx.clone()));
    create_main(ctx)?;
    hotkey::install(quick);
    startup.listen(|paths| {
        if paths.is_empty() {
            crate::diagnostics::record("INFO", "窗口", "重复启动，唤起已有实例");
            show_main();
            return;
        }
        crate::diagnostics::record("INFO", "资源管理器", format!("接收 {} 个快传文件", paths.len()));
        library::incoming::stage(paths);
    });
    let tray = tray::install(|action| match action {
        tray::Action::Availability(available) => {
            let previous = RESIDENT.replace(available);
            if !available {
                if previous && main_window().is_none() { show_main(); }
                notice(TRAY_UNAVAILABLE);
            } else if let Some(ui) = main_window() {
                if ui.get_notice().as_str() == TRAY_UNAVAILABLE {
                    ui.set_notice("托盘已恢复".into());
                }
            }
        }
        tray::Action::Main => show_main(),
        tray::Action::Quick => quick(),
        tray::Action::Logs => log_window::show(),
        tray::Action::Quit => quit(),
    });
    if cfg!(windows) && tray.is_none() {
        panels::log("托盘", "创建托盘图标", false);
        notice("托盘不可用，关闭主窗口将退出程序");
    }
    TRAY.set(tray);
    let result = slint::run_event_loop_until_quit();
    drop(TRAY.take());
    result
}

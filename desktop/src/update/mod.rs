//! 更新任务属于当前登录会话，关闭主窗口不会取消正在下载的安装包。
mod installer;
use crate::{AppWindow, Context, UpdateWindow, diagnostics, library, panels, shell};
use serde_json::Value;
use slint::{CloseRequestResponse, ComponentHandle, winit_030::WinitWindowAccessor};
use std::{cell::RefCell, sync::Arc, time::{Duration, Instant}};
use sys_core::client_core::update::{self as core, Package, Release};

pub const VERSION: &str = env!("FILESYNC_DESKTOP_VERSION");
const PUBLIC_KEY: &str = match option_env!("FILESYNC_UPDATE_PUBLIC_KEY") {
    Some(value) => value,
    None => "",
};

#[derive(Default)]
struct State {
    ctx: Option<Context>,
    revision: u64,
    job: Option<tokio::task::AbortHandle>,
    release: Option<Release>,
    package: Option<Arc<Package>>,
    stage: &'static str,
    message: String,
    received: u64,
    pending_check: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static WINDOW: RefCell<Option<slint::Weak<UpdateWindow>>> = const { RefCell::new(None) };
}

pub fn blocked() -> bool {
    STATE.with_borrow(|s| s.stage == "installing" || s.release.as_ref().is_some_and(|r| r.mandatory))
}

pub(crate) fn busy() -> bool {
    STATE.with_borrow(|s| matches!(s.stage, "downloading" | "installing"))
}

pub fn bind(ui: &AppWindow) {
    ui.set_update_required(blocked());
    ui.on_show_update(show);
}

pub fn login(ctx: Context) {
    logout();
    STATE.with_borrow_mut(|s| s.ctx = Some(ctx));
    check(false);
}

pub fn logout() {
    STATE.with_borrow_mut(|s| {
        if let Some(job) = s.job.take() { job.abort(); }
        *s = State { revision: s.revision.wrapping_add(1), ..Default::default() };
    });
    if let Some(w) = WINDOW.take().and_then(|w| w.upgrade()) { let _ = w.hide(); }
    if let Some(ui) = shell::main_window() { ui.set_update_required(false); }
}

// WS 只用于触发检查。不能使用广播中的 URL、签名或强更标记直接执行安装。
pub fn on_release(event: &Value) {
    let Ok((platform, arch, bundle)) = core::target() else { return };
    if event["platform"] != platform || event["arch"] != arch || event["bundle_type"] != bundle {
        return;
    }
    if event["version_code"].as_u64().unwrap_or(0) <= core::version_code(VERSION).unwrap_or(0) {
        return;
    }
    diagnostics::record("INFO", "更新", "收到当前平台的版本发布通知");
    check(false);
}

fn window() -> Option<UpdateWindow> {
    WINDOW.with_borrow(|slot| slot.as_ref().and_then(|w| w.upgrade()))
}

fn refresh() {
    if let Some(ui) = shell::main_window() { ui.set_update_required(blocked()); }
    let Some(w) = window() else { return };
    STATE.with_borrow(|s| {
        let release = s.release.as_ref();
        w.set_version(VERSION.into());
        w.set_stage(s.stage.into());
        w.set_status(s.message.as_str().into());
        w.set_mandatory(release.is_some_and(|r| r.mandatory));
        w.set_next_version(release.map_or("", |r| r.version_name.as_str()).into());
        w.set_notes(release.map_or("", |r| r.notes.as_str()).into());
        w.set_ready(s.package.is_some());
        w.set_available(release.is_some());
        let total = release.map_or(0, |r| r.file_size);
        w.set_percent(if total == 0 { 0.0 } else { s.received as f32 * 100.0 / total as f32 });
        w.set_size_text(format!("{:.2} / {:.2} MiB", s.received as f64 / 1048576., total as f64 / 1048576.).into());
    });
}

pub fn show() {
    let w = match window() {
        Some(w) => w,
        None => {
            let Ok(w) = UpdateWindow::new() else {
                shell::notice("无法打开更新窗口");
                return;
            };
            WINDOW.set(Some(w.as_weak()));
            w.on_action(|action| match action.as_str() {
                "check" => check(true),
                "download" => download(),
                "install" => install(),
                "cancel" => cancel(),
                "quit" => shell::quit(),
                "tasks" => {
                    shell::show_main();
                    if let Some(ui) = shell::main_window() { ui.invoke_navigate("TransferList".into()); }
                }
                "later" if !blocked() => {
                    if let Some(w) = WINDOW.take().and_then(|w| w.upgrade()) { let _ = w.hide(); }
                }
                _ => {}
            });
            w.window().on_close_requested(|| {
                if blocked() { return CloseRequestResponse::KeepWindowShown; }
                WINDOW.take();
                CloseRequestResponse::HideWindow
            });
            w
        }
    };
    refresh();
    if w.show().is_ok() {
        w.window().set_minimized(false);
        let _ = w.window().with_winit_window(|native| native.focus_window());
    }
}

pub fn manual() {
    show();
    if !STATE.with_borrow(|s| s.package.is_some()) { check(true); }
}

fn finish(revision: u64, result: Result<(), String>) {
    let again = STATE.with_borrow_mut(|s| {
        if s.revision != revision { return false; }
        s.job = None;
        if let Err(message) = result {
            diagnostics::record("ERROR", "更新", format!("{} 失败", s.stage));
            s.stage = "failed";
            s.message = message;
        }
        std::mem::take(&mut s.pending_check)
    });
    refresh();
    if again { check(false); }
}

fn check(manual: bool) {
    let request = STATE.with_borrow_mut(|s| {
        if s.job.is_some() {
            if !manual { s.pending_check = true; }
            return None;
        }
        let ctx = s.ctx.clone()?;
        s.revision = s.revision.wrapping_add(1);
        s.stage = "checking";
        s.message = "正在检查更新…".into();
        Some((ctx, s.revision))
    });
    let Some((ctx, revision)) = request else { return };
    refresh();
    let Ok(client) = ctx.client() else { return finish(revision, Err("请先登录".into())) };
    let task = ctx.handle.spawn(async move {
        let result = core::check(&client, VERSION).await;
        let _ = slint::invoke_from_event_loop(move || {
            if !STATE.with_borrow(|s| s.revision == revision) { return; }
            let release = match result {
                Ok(r) => r,
                Err(e) => return finish(revision, Err(e)),
            };
            let found = release.is_some();
            STATE.with_borrow_mut(|s| {
                s.package = None;
                s.received = 0;
                s.release = release;
                s.stage = if found { "available" } else { "current" };
                s.message = if found { "发现新版本" } else { "已是最新版本" }.into();
            });
            finish(revision, Ok(()));
            if found || manual { show(); }
        });
    });
    STATE.with_borrow_mut(|s| s.job = Some(task.abort_handle()));
}

fn cancel() {
    STATE.with_borrow_mut(|s| {
        if s.stage != "downloading" { return; }
        s.revision = s.revision.wrapping_add(1);
        if let Some(job) = s.job.take() { job.abort(); }
        s.received = 0;
        s.stage = "available";
        s.message = "下载已取消".into();
    });
    refresh();
}

fn download() {
    let Some((ctx, release, revision)) = STATE.with_borrow_mut(|s| {
        if s.job.is_some() { return None; }
        let request = (s.ctx.clone()?, s.release.clone()?, s.revision.wrapping_add(1));
        s.revision = request.2;
        s.stage = "downloading";
        s.received = 0;
        s.message = "正在下载安装包…".into();
        Some(request)
    }) else { return };
    refresh();
    if PUBLIC_KEY.is_empty() { return finish(revision, Err("当前构建未配置更新公钥，无法验证安装包".into())); }
    let Ok(api) = ctx.client() else { return finish(revision, Err("登录已失效".into())) };
    let task = ctx.handle.spawn(async move {
        let last = std::sync::Mutex::new(Instant::now());
        let result = core::download(&api, &release, PUBLIC_KEY, move |received, total| {
            let mut last = last.lock().unwrap();
            if received != total && last.elapsed() < Duration::from_millis(120) { return; }
            *last = Instant::now();
            let _ = slint::invoke_from_event_loop(move || {
                STATE.with_borrow_mut(|s| {
                    if s.revision != revision || s.stage != "downloading" { return; }
                    s.received = received;
                    if received == total { s.message = "正在校验文件和签名…".into(); }
                });
                refresh();
            });
        }).await;
        let _ = slint::invoke_from_event_loop(move || {
            if !STATE.with_borrow(|s| s.revision == revision) { return; }
            match result {
                Ok(package) => {
                    STATE.with_borrow_mut(|s| {
                        s.package = Some(Arc::new(package));
                        s.stage = "ready";
                        s.message = "安装包已通过完整性和签名校验".into();
                    });
                    finish(revision, Ok(()));
                }
                Err(e) => finish(revision, Err(e)),
            }
        });
    });
    STATE.with_borrow_mut(|s| s.job = Some(task.abort_handle()));
}

fn install() {
    let Some((ctx, package, revision)) = STATE.with_borrow_mut(|s| {
        if s.job.is_some() { return None; }
        let request = (s.ctx.clone()?, s.package.clone()?, s.revision.wrapping_add(1));
        s.revision = request.2;
        s.stage = "installing";
        s.message = "正在复核签名，请完成系统授权…".into();
        Some(request)
    }) else { return };
    if library::incoming::busy() || panels::release_pending() {
        return finish(revision, Err("请先完成或取消传输和版本发布任务，再安装更新".into()));
    }
    refresh();
    let Ok(api) = ctx.client() else { return finish(revision, Err("登录已失效".into())) };
    let task = ctx.handle.spawn(async move {
        let latest = core::check(&api, VERSION).await;
        let result = match latest {
            Ok(Some(release)) if package.matches(&release) => {
                tokio::task::spawn_blocking(move || installer::launch(&package, PUBLIC_KEY))
                    .await.unwrap_or_else(|_| Err("启动安装器失败".into()))
            }
            Ok(_) => Err("发布版本已下架或变更，请重新检查更新".into()),
            Err(e) => Err(format!("无法复核最新发布版本：{e}")),
        };
        let _ = slint::invoke_from_event_loop(move || {
            if !STATE.with_borrow(|s| s.revision == revision) { return; }
            match result {
                Ok(()) => shell::quit(),
                Err(e) => finish(revision, Err(e)),
            }
        });
    });
    STATE.with_borrow_mut(|s| s.job = Some(task.abort_handle()));
}

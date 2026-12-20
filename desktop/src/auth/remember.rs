//! 保存只在登录成功后进行，自动登录仅在本进程第一次创建登录页时尝试。
use super::vault;
use crate::{AppWindow, LoginPrefs, nodes};
use slint::ComponentHandle;
use std::cell::Cell;

thread_local! {
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Saved {
    server: String,
    pub user: String,
    password: String,
    automatic: bool,
}

fn same_server(saved: &str, active: &str) -> bool {
    saved == active || (nodes::trusted(saved) && nodes::trusted(active))
}

fn failed(ui: &AppWindow, action: &str, error: std::io::Error) {
    let message = format!("无法{action}登录凭据（{error}）");
    crate::diagnostics::record("WARN", "登录", message.clone());
    ui.set_notice(message.into());
}

pub(crate) fn forget(ui: &AppWindow) {
    let prefs = ui.global::<LoginPrefs>();
    prefs.set_automatic(false);
    prefs.set_remember(false);
    prefs.set_password("".into());
    match vault::read() {
        Ok(Some(saved)) if same_server(&saved.server, &ui.get_server()) => {
            if let Err(e) = vault::clear() { failed(ui, "删除", e); }
        }
        Err(e) => failed(ui, "读取", e),
        _ => {}
    }
}

fn disable_auto(ui: &AppWindow) {
    ui.global::<LoginPrefs>().set_automatic(false);
    let result = vault::read().and_then(|saved| {
        if let Some(mut saved) = saved.filter(|s| s.automatic && same_server(&s.server, &ui.get_server())) {
            saved.automatic = false;
            vault::write(&saved)?;
        }
        Ok(())
    });
    if let Err(e) = result { failed(ui, "更新", e); }
}

pub(crate) fn logout(ui: &AppWindow) {
    disable_auto(ui);
    ui.set_username("".into());
    restore(ui, false);
}

/// 仅更新当前账号已有的记住记录，不因改名新建凭据或开启自动登录。
pub(crate) fn rename(ui: &AppWindow, previous: &str, username: &str) {
    let result = vault::read().and_then(|saved| {
        if let Some(mut saved) = saved.filter(|s| s.user == previous && same_server(&s.server, &ui.get_server())) {
            saved.user = username.to_owned();
            vault::write(&saved)?;
        }
        Ok(())
    });
    if let Err(error) = result { failed(ui, "更新", error); }
}

pub(super) fn save(ui: &AppWindow, user: &str, password: &str, server: &str) {
    let prefs = ui.global::<LoginPrefs>();
    prefs.set_password("".into());
    if !prefs.get_remember() { return; }
    let saved = Saved {
        server: server.to_owned(), user: user.trim().to_owned(),
        password: password.to_owned(), automatic: prefs.get_automatic(),
    };
    if let Err(e) = vault::write(&saved) { failed(ui, "保存", e); }
}

pub(crate) fn restore(ui: &AppWindow, startup: bool) {
    let prefs = ui.global::<LoginPrefs>();
    prefs.set_password("".into());
    prefs.set_remember(false);
    prefs.set_automatic(false);
    let server = ui.get_server();
    let saved = match vault::read() {
        Ok(Some(s)) if same_server(&s.server, &server) => s,
        Err(e) => { failed(ui, "读取", e); return; }
        _ => return,
    };
    prefs.set_remember(true);
    prefs.set_automatic(saved.automatic);
    ui.set_username(saved.user.into());
    if startup && saved.automatic {
        ui.invoke_submit("登录".into(), ui.get_username(), saved.password.into(), "".into(), server);
    } else {
        prefs.set_password(saved.password.into());
    }
}

pub(super) fn install(ui: &AppWindow) {
    let prefs = ui.global::<LoginPrefs>();
    prefs.set_supported(true);
    let weak = ui.as_weak();
    prefs.on_forget(move || {
        if let Some(ui) = weak.upgrade() {
            // 取消保存只清除持久化记录，保留本次正在填写的表单。
            let draft = ui.global::<LoginPrefs>().get_password();
            forget(&ui);
            ui.global::<LoginPrefs>().set_password(draft);
        }
    });
    let weak = ui.as_weak();
    prefs.on_disable_auto(move || {
        if let Some(ui) = weak.upgrade() { disable_auto(&ui); }
    });
    if !crate::shell::logged_in() {
        restore(ui, !STARTED.replace(true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_password_is_scoped_to_the_backend() {
        let ddns = "https://ddns.sunyuanling.cn:8443/file";
        assert!(same_server(ddns, "https://hk.sunyuanling.cn:8443/file"));
        assert!(!same_server(ddns, "https://example.org/file"));
        assert!(!same_server("https://example.org/a", "https://example.org/b"));
    }
}

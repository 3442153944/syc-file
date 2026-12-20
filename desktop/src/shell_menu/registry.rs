//! 使用单独的 Shell verb，不能覆盖或删除旧 Tauri 客户端的 FileSyncQuickShare。
use crate::{AppWindow, ShellMenu};
use slint::ComponentHandle;
use std::{ffi::OsString, io};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

const KEY: &str = r"Software\Classes\*\shell\FileSyncNativeQuickShare";

fn command() -> io::Result<(OsString, OsString)> {
    let exe = std::env::current_exe()?.into_os_string();
    let mut command = OsString::from("\"");
    command.push(&exe);
    command.push("\" --quick-share \"%1\"");
    Ok((exe, command))
}

fn active() -> io::Result<bool> {
    let current = RegKey::predef(HKEY_CURRENT_USER);
    let result = current.open_subkey(KEY)
        .and_then(|key| key.open_subkey("command"))
        .and_then(|key| key.get_value::<OsString, _>(""));
    match result {
        Ok(value) => Ok(value == command()?.1),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn set_active(enable: bool) -> io::Result<()> {
    let current = RegKey::predef(HKEY_CURRENT_USER);
    if enable {
        let (exe, command) = command()?;
        let (key, _) = current.create_subkey(KEY)?;
        key.set_value("", &"用私有云快传")?;
        key.set_value("Icon", &exe)?;
        key.set_value("MultiSelectModel", &"Player")?;
        key.create_subkey("command")?.0.set_value("", &command)?;
    } else if active()? {
        current.delete_subkey_all(KEY)?;
    }
    // 安装器遵守显式停用偏好，避免升级又把已取消的菜单加回来。
    current.create_subkey(r"Software\FileSyncNative")?.0
        .set_value("QuickShareDisabled", &u32::from(!enable))?;
    unsafe {
        use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
        SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
    }
    Ok(())
}

fn refresh(ui: &AppWindow, toggle: bool) {
    let bridge = ui.global::<ShellMenu>();
    let result = if toggle {
        set_active(!bridge.get_registered()).and_then(|_| active())
    } else {
        active()
    };
    if toggle || result.is_err() {
        crate::panels::log("资源管理器", if toggle { "更新快传菜单" } else { "检查快传菜单" }, result.is_ok());
    }
    match result {
        Ok(enabled) => {
            bridge.set_registered(enabled);
            bridge.set_status("".into());
        }
        Err(e) => bridge.set_status(format!("右键菜单设置失败：{e}").into()),
    }
}

pub fn install(ui: &AppWindow) {
    let bridge = ui.global::<ShellMenu>();
    bridge.set_supported(true);
    let weak = ui.as_weak();
    bridge.on_refresh(move || {
        if let Some(ui) = weak.upgrade() { refresh(&ui, false); }
    });
    let weak = ui.as_weak();
    bridge.on_toggle(move || {
        if let Some(ui) = weak.upgrade() { refresh(&ui, true); }
    });
}

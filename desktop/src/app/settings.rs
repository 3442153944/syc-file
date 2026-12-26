use crate::AppWindow;
use slint::ComponentHandle;
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;

/// 原生端使用独立配置目录，避免改动旧版客户端的节点和登录状态。
pub(crate) fn folder() -> Option<PathBuf> {
    ensure_folder().ok()
}

#[cfg(windows)]
fn data_root() -> Option<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr::null_mut};
    use windows_sys::Win32::UI::Shell::{CSIDL_LOCAL_APPDATA, SHGetFolderPathW};
    // IDE 可能不继承完整的用户环境。仅回退到 Windows 为当前用户指定的本地数据目录。
    if let Some(path) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p| p.is_absolute()) {
        return Some(path);
    }
    let mut path = [0u16; 260];
    let result = unsafe {
        SHGetFolderPathW(null_mut(), CSIDL_LOCAL_APPDATA as i32, null_mut(), 0, path.as_mut_ptr())
    };
    if result != 0 { return None; }
    let end = path.iter().position(|&c| c == 0)?;
    Some(PathBuf::from(OsString::from_wide(&path[..end])))
}

#[cfg(not(windows))]
fn data_root() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

pub(crate) fn ensure_folder() -> Result<PathBuf, String> {
    let dir = data_root()
        .filter(|p| p.is_absolute())
        .ok_or("找不到用户应用数据目录")?
        .join("FileSyncNative");
    fs::create_dir_all(&dir).map_err(|e| format!("创建应用目录 {} 失败，{e}", dir.display()))?;
    Ok(dir)
}

/// 设备身份跨启动保持稳定，配置目录不可写时只在本进程内使用。
pub fn device_id() -> String {
    let id = Uuid::new_v4().to_string();
    let Some(folder) = folder() else { return id };
    let path = folder.join("device-id");
    if let Ok(s) = fs::read_to_string(&path) {
        if Uuid::parse_str(s.trim()).is_ok() {
            return s.trim().to_string();
        }
    }
    let _ = fs::write(path, &id);
    id
}

pub fn install(ui: &AppWindow) {
    let path = folder().map(|p| p.join("theme"));
    let scheme = path
        .as_ref()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0)
        .clamp(0, 2);
    let weak = ui.as_weak();
    ui.on_change_theme(move |scheme| {
        if let Some(ui) = weak.upgrade() {
            ui.set_scheme(scheme);
            ui.invoke_apply_theme();
            if let Some(p) = &path {
                let _ = fs::write(p, scheme.to_string());
            }
        }
    });
    ui.set_scheme(scheme);
    ui.invoke_apply_theme();
}

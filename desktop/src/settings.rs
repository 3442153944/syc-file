use crate::AppWindow;
use slint::ComponentHandle;
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;

/// 原生端使用独立配置目录，避免改动旧版客户端的节点和登录状态。
pub(crate) fn folder() -> Option<PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?
        .join("FileSyncNative");
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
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

//! Windows 资源管理器右键菜单：给所有文件加「用 FileSync 快传」。
//!
//! 只写 HKCU（当前用户，不需要管理员），启动时幂等安装；命令直接调本程序
//! `--quick-share "<文件>"`，由 `quick_paste::quick_share_paths` 排进快传队列。
//! 非 Windows 平台是空实现（Linux 的 xdg 菜单后续再补）。

use std::path::PathBuf;

/// 命令行参数里 `--quick-share` 后跟的文件路径（支持多选/多参数）。
pub fn quick_share_paths_from_args<I: IntoIterator<Item = String>>(args: I) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut collecting = false;
    for arg in args {
        if arg == "--quick-share" {
            collecting = true;
            continue;
        }
        if collecting {
            if arg.starts_with("--") {
                collecting = false;
                continue;
            }
            paths.push(PathBuf::from(arg));
        }
    }
    paths
}

#[cfg(windows)]
mod windows {
    use std::os::windows::process::CommandExt;

    /// 右键菜单项注册表键（所有文件）。
    const VERB_KEY: &str = r"HKCU\Software\Classes\*\shell\FileSyncQuickShare";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// 安装/刷新右键菜单（幂等；exe 路径变化时下次启动自动更新）。
    pub fn install() {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exe = exe.display().to_string();
        let command = format!("\"{exe}\" --quick-share \"%1\"");
        let command_key = format!("{VERB_KEY}\\command");
        let _ = reg(&["add", VERB_KEY, "/ve", "/d", "用 FileSync 快传", "/f"]);
        let _ = reg(&["add", VERB_KEY, "/v", "Icon", "/d", &exe, "/f"]);
        // Player 模型：多选时把全部路径放进同一次调用，进程只起一个。
        let _ = reg(&["add", VERB_KEY, "/v", "MultiSelectModel", "/d", "Player", "/f"]);
        let _ = reg(&["add", &command_key, "/ve", "/d", &command, "/f"]);
    }

    /// 卸载右键菜单。
    pub fn uninstall() {
        let _ = reg(&["delete", VERB_KEY, "/f"]);
    }

    fn reg(args: &[&str]) -> std::io::Result<std::process::Output> {
        std::process::Command::new("reg.exe")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    }
}

#[cfg(windows)]
pub use windows::{install, uninstall};

#[cfg(not(windows))]
pub fn install() {}

#[cfg(not(windows))]
pub fn uninstall() {}
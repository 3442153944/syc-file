//! 关于页只展示本机版本，所有更新入口共用进程级更新任务。
use crate::{AboutBridge, AppWindow, Context, update};
use slint::ComponentHandle;
use std::env::consts::{ARCH, OS};

const FILING_URL: &str = "https://beian.mps.gov.cn/#/query/webSearch?code=51050302000138";

fn open_filing() -> bool {
    #[cfg(windows)]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        let url: Vec<_> = FILING_URL.encode_utf16().chain([0]).collect();
        let result = unsafe {
            ShellExecuteW(null_mut(), windows_sys::core::w!("open"), url.as_ptr(), null(), null(), SW_SHOWNORMAL)
        };
        (result as isize) > 32
    }
    #[cfg(not(windows))]
    {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        std::process::Command::new(opener).arg(FILING_URL).spawn().is_ok()
    }
}

pub fn install(ui: &AppWindow, _: Context) {
    let panel = ui.global::<AboutBridge>();
    panel.set_version(update::VERSION.into());
    panel.set_platform(format!("桌面客户端  ·  {OS}  ·  {ARCH}").into());
    panel.on_filing(|| {
        if !open_filing() { crate::shell::notice("无法打开公安备案查询页"); }
    });
    let weak = ui.as_weak();
    panel.on_open(move || {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<AboutBridge>();
        b.set_can_check(ui.get_logged_in());
        b.set_showing(true);
    });
    let weak = ui.as_weak();
    panel.on_check(move || {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_logged_in() {
            ui.global::<AboutBridge>().set_showing(false);
            update::manual();
        }
    });
}

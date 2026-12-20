//! 仅响应设置页的手动重启。新进程确认管理员权限后通知旧进程，再等旧实例释放资源。
use crate::{AppWindow, ShellMenu, diagnostics, library, panels, shell, update};
use slint::ComponentHandle;
use std::{io, mem::size_of, os::windows::{ffi::OsStrExt, io::{AsRawHandle, FromRawHandle, OwnedHandle}}, ptr};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::{ERROR_CANCELLED, HANDLE, WAIT_OBJECT_0},
    System::Threading::{CreateEventW, EVENT_MODIFY_STATE, OpenEventW, OpenProcess,
        PROCESS_SYNCHRONIZE, SetEvent, WaitForSingleObject},
    UI::{Shell::{IsUserAnAdmin, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_SHOWNORMAL},
};

const FLAG: &str = "--admin-restart=";

fn event_name(name: &str, id: Uuid) -> Vec<u16> {
    format!(r"Local\{name}-ready-{id}").encode_utf16().chain([0]).collect()
}

fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() { return Err(io::Error::last_os_error()); }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

pub fn handoff(name: &str) -> io::Result<()> {
    let Some(arg) = std::env::args_os().nth(1) else { return Ok(()) };
    let Some(value) = arg.to_str().and_then(|s| s.strip_prefix(FLAG)) else { return Ok(()) };
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    let (pid, id) = value.split_once(':').ok_or_else(invalid)?;
    let pid: u32 = pid.parse().map_err(|_| invalid())?;
    let key = event_name(name, Uuid::parse_str(id).map_err(|_| invalid())?);
    unsafe {
        if IsUserAnAdmin() == 0 { return Err(io::ErrorKind::PermissionDenied.into()); }
        let parent = owned(OpenProcess(PROCESS_SYNCHRONIZE, 0, pid))?;
        let ready = owned(OpenEventW(EVENT_MODIFY_STATE, 0, key.as_ptr()))?;
        if SetEvent(ready.as_raw_handle()) == 0 { return Err(io::Error::last_os_error()); }
        if WaitForSingleObject(parent.as_raw_handle(), 30_000) != WAIT_OBJECT_0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
    }
    Ok(())
}

fn launch() -> io::Result<()> {
    let id = Uuid::new_v4();
    let key = event_name(&super::peer::instance_name()?, id);
    let exe: Vec<_> = std::env::current_exe()?.as_os_str().encode_wide().chain([0]).collect();
    // 只传交接标识，不转发命令行文件、账号或登录状态。
    let args: Vec<_> = format!("{FLAG}{}:{id}", std::process::id()).encode_utf16().chain([0]).collect();
    unsafe {
        let ready = owned(CreateEventW(ptr::null(), 1, 0, key.as_ptr()))?;
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: windows_sys::core::w!("runas"),
            lpFile: exe.as_ptr(),
            lpParameters: args.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        if ShellExecuteExW(&mut info) == 0 { return Err(io::Error::last_os_error()); }
        if WaitForSingleObject(ready.as_raw_handle(), 5000) != WAIT_OBJECT_0 {
            return Err(io::Error::other("未收到同一用户的管理员进程确认"));
        }
    }
    Ok(())
}

pub fn install(ui: &AppWindow) {
    let bridge = ui.global::<ShellMenu>();
    let elevated = unsafe { IsUserAnAdmin() != 0 };
    bridge.set_elevated(elevated);
    let weak = ui.as_weak();
    bridge.on_restart_admin(move || {
        let Some(ui) = weak.upgrade() else { return };
        if elevated { return; }
        let status = if library::incoming::busy() || panels::release_pending() || update::busy() {
            "请先完成或取消传输、发布和更新任务".to_owned()
        } else {
            match launch() {
                Ok(()) => {
                    diagnostics::record("INFO", "窗口", "管理员进程已确认，正在退出当前实例");
                    shell::quit();
                    return;
                }
                Err(e) if e.raw_os_error() == Some(ERROR_CANCELLED as i32) => "已取消重启".to_owned(),
                Err(e) => format!("无法以管理员身份重启，{e}"),
            }
        };
        ui.global::<ShellMenu>().set_restart_status(status.into());
    });
}

use super::Action;
use std::{
    mem::size_of,
    ptr::{null, null_mut},
    sync::{Arc, Mutex, atomic::{AtomicU32, Ordering}, mpsc},
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{GetLastError, SetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW},
        WindowsAndMessaging::*,
    },
};
use windows_sys::core::w;
use crate::diagnostics::record;

const NOTIFY: u32 = WM_APP + 1;
const REBUILD: u32 = WM_APP + 2;
const FORWARDED: u32 = WM_APP + 3;
const BALLOON: u32 = WM_APP + 4;
#[path = "balloon.rs"]
mod balloon;
static TASKBAR: AtomicU32 = AtomicU32::new(0);

// 只查询自身作业的 UI 限制。处于作业中本身很常见，不能据此推断 IDE 禁用了托盘。
fn access_context() -> String {
    use windows_sys::Win32::System::{
        JobObjects::{IsProcessInJob, QueryInformationJobObject, JobObjectBasicUIRestrictions,
            JOBOBJECT_BASIC_UI_RESTRICTIONS, JOB_OBJECT_UILIMIT_HANDLES},
        Threading::GetCurrentProcess,
    };
    unsafe {
        let mut in_job = 0;
        let mut limits = JOBOBJECT_BASIC_UI_RESTRICTIONS::default();
        let job = if IsProcessInJob(GetCurrentProcess(), null_mut(), &mut in_job) == 0 {
            format!("作业查询失败 {}", GetLastError())
        } else if in_job == 0 {
            "未加入作业".to_owned()
        } else if QueryInformationJobObject(null_mut(), JobObjectBasicUIRestrictions,
            (&raw mut limits).cast(), size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32, null_mut()) == 0 {
            format!("作业 UI 限制未知 {}", GetLastError())
        } else if limits.UIRestrictionsClass & JOB_OBJECT_UILIMIT_HANDLES != 0 {
            "作业限制跨进程窗口句柄".to_owned()
        } else {
            format!("作业 UI 限制位 {:#x}", limits.UIRestrictionsClass)
        };
        format!("当前进程管理员权限={}，找到 Shell 窗口={}，找到任务栏窗口={}，{job}",
            windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0,
            !GetShellWindow().is_null(), !FindWindowW(w!("Shell_TrayWnd"), null()).is_null())
    }
}

// Shell_NotifyIconW 失败不保证写入 LastError，调用前清零以免误报其他 API 的错误。
fn failure(stage: &str) {
    let code = unsafe { GetLastError() };
    let detail = if code == 0 {
        "系统未提供错误详情".to_owned()
    } else {
        std::io::Error::from_raw_os_error(code as i32).to_string()
    };
    record("WARN", "托盘", format!("{stage} 失败，Win32={code}，{detail}"));
}

struct TrayIcon {
    handle: HICON,
    owned: bool,
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        // LoadIconW 返回的系统共享句柄不允许主动释放。
        if self.owned {
            unsafe { DestroyIcon(self.handle); }
        }
    }
}

fn load_icon(instance: HINSTANCE) -> Option<TrayIcon> {
    let width = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    let height = unsafe { GetSystemMetrics(SM_CYSMICON) }.max(16);
    let resource = env!("FILESYNC_ICON_ID").parse::<u16>().unwrap_or(1);
    unsafe {
        SetLastError(0);
        let handle = LoadImageW(instance, resource as usize as *const u16, IMAGE_ICON,
            width, height, LR_DEFAULTCOLOR);
        if !handle.is_null() {
            return Some(TrayIcon { handle, owned: true });
        }
        failure("LoadImageW 应用图标");

        // 即使 IDE 链接的可执行文件没有图标资源，仍可直接使用界面中的云图标。
        let png = include_bytes!("../../ui/assets/cloud.png");
        SetLastError(0);
        let handle = CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1,
            0x00030000, width, height, LR_DEFAULTCOLOR);
        if !handle.is_null() {
            record("INFO", "托盘", "使用内置云图标");
            return Some(TrayIcon { handle, owned: true });
        }
        failure("CreateIconFromResourceEx 内置云图标");

        SetLastError(0);
        let handle = LoadIconW(null_mut(), IDI_APPLICATION);
        if handle.is_null() {
            failure("LoadIconW 系统应用图标");
            return None;
        }
        record("WARN", "托盘", "使用系统默认图标");
        Some(TrayIcon { handle, owned: false })
    }
}

pub struct Tray {
    hwnd: isize,
    messages: mpsc::SyncSender<balloon::Notice>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Tray {
    pub fn notify(&self, title: &str, body: &str, warning: bool) {
        if self.messages.try_send(balloon::Notice::new(title, body, warning)).is_err() {
            record("WARN", "托盘", "系统通知队列已满或已关闭");
            return;
        }
        if unsafe { PostMessageW(self.hwnd as HWND, BALLOON, 0, 0) } == 0 {
            failure("PostMessageW 系统通知");
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // 退出时关闭可能仍在跟踪的弹出菜单，等待托盘线程自行移除图标。
        if let Some(worker) = self.worker.take() {
            if !worker.is_finished() {
                unsafe {
                    PostMessageW(self.hwnd as HWND, WM_CANCELMODE, 0, 0);
                    if PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0) == 0 {
                        failure("PostMessageW 关闭托盘");
                        return;
                    }
                }
            }
            if worker.join().is_err() {
                record("ERROR", "托盘", "托盘线程异常退出");
            }
        }
    }
}

pub fn install(callback: impl Fn(Action) + Send + 'static) -> Option<Tray> {
    let (tx, rx) = mpsc::sync_channel(0);
    let (messages, notifications) = mpsc::sync_channel(32);
    let callback = Arc::new(Mutex::new(callback));
    let worker = thread::Builder::new().name("filesync-tray".into()).spawn(move || {
        run(tx, notifications, |action| {
            let callback = callback.clone();
            if let Err(error) = slint::invoke_from_event_loop(move || {
                if let Ok(handler) = callback.lock() {
                    handler(action);
                }
            }) {
                record("WARN", "托盘", format!("无法投递界面事件：{error}"));
            }
        });
    }).map_err(|error| {
        record("ERROR", "托盘", format!("启动托盘线程失败：{error}"));
    }).ok()?;
    // 只等待窗口句柄。通知区的响应可能很慢，不能因此阻塞首屏或丢弃已创建的托盘。
    let hwnd = rx.recv_timeout(Duration::from_secs(6)).map_err(|error| {
        record("ERROR", "托盘", format!("等待托盘初始化失败：{error}"));
    }).ok()?;
    Some(Tray { hwnd, messages, worker: Some(worker) })
}

// Explorer 重启发来的是同步广播，需要隐藏的顶层窗口，不能使用 HWND_MESSAGE。
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg != 0 && msg == TASKBAR.load(Ordering::Relaxed) {
            PostMessageW(hwnd, REBUILD, 0, 0);
            return 0;
        }
        // 同步发送的托盘通知移交外层循环，避免回调重入时在窗口过程内创建菜单。
        if msg == NOTIFY {
            PostMessageW(hwnd, FORWARDED, wp, lp);
            return 0;
        }
        if msg == WM_DESTROY {
            PostQuitMessage(0);
            return 0;
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

fn menu(hwnd: HWND) -> Option<Action> {
    unsafe {
        let mut point = POINT::default();
        if GetCursorPos(&mut point) == 0 {
            failure("GetCursorPos");
            return None;
        }
        let menu = CreatePopupMenu();
        if menu.is_null() {
            failure("CreatePopupMenu");
            return None;
        }
        if AppendMenuW(menu, MF_STRING, 1, w!("显示主窗口")) == 0
            || AppendMenuW(menu, MF_STRING, 2, w!("粘贴快传")) == 0
            || AppendMenuW(menu, MF_STRING, 3, w!("日志窗口")) == 0
            || AppendMenuW(menu, MF_SEPARATOR, 0, null()) == 0
            || AppendMenuW(menu, MF_STRING, 4, w!("退出")) == 0
        {
            failure("AppendMenuW");
            DestroyMenu(menu);
            return None;
        }
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x, point.y, 0, hwnd, null());
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        match command {
            1 => Some(Action::Main),
            2 => Some(Action::Quick),
            3 => Some(Action::Logs),
            4 => Some(Action::Quit),
            _ => None,
        }
    }
}

fn run(ready: mpsc::SyncSender<isize>, notifications: mpsc::Receiver<balloon::Notice>, dispatch: impl Fn(Action)) {
    unsafe {
        SetLastError(0);
        let instance = GetModuleHandleW(null());
        if instance.is_null() {
            failure("GetModuleHandleW");
            return;
        }
        let Some(icon) = load_icon(instance) else { return };
        SetLastError(0);
        let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
        if taskbar == 0 {
            failure("RegisterWindowMessageW TaskbarCreated");
        }
        TASKBAR.store(taskbar, Ordering::Relaxed);
        // 每个托盘线程单独持有窗口类，重建时不会误用上一线程的类或图标句柄。
        let name: Vec<u16> = format!("FileSyncNative.Tray.{}", windows_sys::Win32::System::Threading::GetCurrentThreadId())
            .encode_utf16().chain([0]).collect();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            hInstance: instance,
            lpfnWndProc: Some(window_proc),
            lpszClassName: name.as_ptr(),
            hIcon: icon.handle,
            hIconSm: icon.handle,
            ..Default::default()
        };
        SetLastError(0);
        if RegisterClassExW(&class) == 0 {
            failure("RegisterClassExW");
            return;
        }
        SetLastError(0);
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class.lpszClassName, w!("私有云"), WS_POPUP,
            0, 0, 0, 0, null_mut(), null_mut(), instance, null());
        if hwnd.is_null() {
            failure("CreateWindowExW");
            UnregisterClassW(class.lpszClassName, instance);
            return;
        }
        let mut tip = [0; 128];
        for (dst, ch) in tip.iter_mut().zip("私有云 · 桌面版".encode_utf16()) { *dst = ch; }
        let data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: NOTIFY,
            hIcon: icon.handle,
            szTip: tip,
            ..Default::default()
        };
        // 先启动消息循环，即使首次添加失败也保留窗口接收 TaskbarCreated。
        let mut added = false;
        if PostMessageW(hwnd, REBUILD, 0, 0) == 0 {
            failure("PostMessageW 初始化通知区");
        } else if ready.send(hwnd as isize).is_ok() {
            let mut failures = 0u32;
            let mut message = MSG::default();
            loop {
                let state = GetMessageW(&mut message, null_mut(), 0, 0);
                if state == -1 {
                    failure("GetMessageW");
                    dispatch(Action::Availability(false));
                    break;
                }
                if state == 0 { break; }
                match message.message {
                    NOTIFY | FORWARDED => match message.lParam as u32 {
                        WM_LBUTTONUP | WM_LBUTTONDBLCLK
                        | windows_sys::Win32::UI::Shell::NIN_BALLOONUSERCLICK => dispatch(Action::Main),
                        WM_RBUTTONUP => {
                            if let Some(action) = menu(hwnd) { dispatch(action); }
                        }
                        _ => {}
                    },
                    REBUILD | WM_TIMER if message.hwnd == hwnd && (message.message == REBUILD || message.wParam == 1) => {
                        // 同一窗口和编号可能已经添加成功，但 Explorer 超时未返回，此时尝试更新。
                        SetLastError(0);
                        let created = Shell_NotifyIconW(NIM_ADD, &data) != 0;
                        let add_error = GetLastError();
                        SetLastError(0);
                        if created || Shell_NotifyIconW(NIM_MODIFY, &data) != 0 {
                            KillTimer(hwnd, 1);
                            added = true;
                            failures = 0;
                            dispatch(Action::Availability(true));
                            record("INFO", "托盘", "Windows 通知区域图标已就绪");
                        } else {
                            let modify_error = GetLastError();
                            failures = failures.saturating_add(1);
                            if failures == 1 {
                                dispatch(Action::Availability(false));
                            }
                            let denied = add_error == 5 || modify_error == 5;
                            if failures == 1 || message.message == REBUILD || (!denied && failures.is_power_of_two()) {
                                let reason = if denied { format!("拒绝访问，{}", access_context()) }
                                    else { "错误码 0 表示系统未返回详情".to_owned() };
                                record("WARN", "托盘", format!(
                                    "通知区注册失败，NIM_ADD={add_error}，NIM_MODIFY={modify_error}，{reason}"
                                ));
                            }
                            // 拒绝访问通常不会在几秒内消失。Explorer 重建仍由 TaskbarCreated 立即触发。
                            let delay = if denied { 60_000 } else { 1000 * failures.min(15) };
                            if SetTimer(hwnd, 1, delay, None) == 0 {
                                failure("SetTimer 重试注册");
                            }
                        }
                    }
                    BALLOON => {
                        if let Ok(note) = notifications.try_recv() { note.show(hwnd); }
                    }
                    WM_CLOSE => break,
                    _ => {
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
            }
        }
        if added { Shell_NotifyIconW(NIM_DELETE, &data); }
        if IsWindow(hwnd) != 0 { DestroyWindow(hwnd); }
        UnregisterClassW(class.lpszClassName, instance);
    }
}

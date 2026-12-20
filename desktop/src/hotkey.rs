//! 粘贴快传的账号快捷键。公开方法由 Slint 界面线程调用。
//! 注册只接收指定组合的 WM_HOTKEY，不安装键盘钩子，也不读取剪贴板。

mod settings;
pub use settings::{install_settings, login, logout};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Shortcut {
    modifiers: u8,
    key: u8,
}

// 与 web-view/src/utils/hotkeyCodec.ts 共用编号约定，旧账号依赖这个顺序。
fn decode(encoded: &str) -> Result<Shortcut, String> {
    let value = encoded.trim();
    let digits = value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")).unwrap_or(value);
    let raw = u16::from_str_radix(digits, 16).map_err(|_| "快捷键编码格式错误")?;
    let key = raw as u8;
    let modifiers = (raw >> 8) as u8;
    if !(1..=63).contains(&key) || !(1..=15).contains(&modifiers) {
        return Err("快传快捷键须包含修饰键和一个支持的主键".into());
    }
    Ok(Shortcut { modifiers, key })
}

pub fn label(encoded: &str) -> String {
    if encoded.trim().is_empty() {
        return "未设置".into();
    }
    let Ok(shortcut) = decode(encoded) else { return "无效快捷键".into() };
    let mut parts = Vec::new();
    for (bit, name) in [(1, "Ctrl"), (2, "Shift"), (4, "Alt"), (8, "Win")] {
        if shortcut.modifiers & bit != 0 {
            parts.push(name.to_owned());
        }
    }
    let key = shortcut.key;
    parts.push(match key {
        1..=26 => char::from(b'A' + key - 1).to_string(),
        27..=36 => char::from(b'0' + key - 27).to_string(),
        37..=48 => format!("F{}", key - 36),
        _ => [
            "空格", "Enter", "Esc", "Tab", "Backspace", "Delete", "Insert", "Home",
            "End", "PageUp", "PageDown", "↑", "↓", "←", "→",
        ][usize::from(key - 49)].to_owned(),
    });
    parts.join("+")
}

#[cfg(windows)]
pub use windows::{clear, install, set};

#[cfg(not(windows))]
pub fn install(_: impl Fn() + 'static) {}

#[cfg(not(windows))]
pub fn clear() {}

#[cfg(not(windows))]
pub fn set(encoded: &str) -> Result<(), String> {
    if encoded.trim().is_empty() {
        Ok(())
    } else {
        Err("当前平台暂不支持快传全局快捷键".into())
    }
}

#[cfg(windows)]
mod windows {
    use super::{Shortcut, decode};
    use std::{cell::RefCell, ptr::null_mut, rc::Rc, sync::mpsc, thread};
    use windows_sys::Win32::{
        System::Threading::GetCurrentThreadId,
        UI::{
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::{GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT},
        },
    };

    const ID: i32 = 1;
    thread_local! {
        static ACTIVE: RefCell<Option<Registration>> = const { RefCell::new(None) };
        static ON_PRESS: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
    }

    fn virtual_key(key: u8) -> u32 {
        let code = match key {
            1..=26 => VK_A + u16::from(key - 1),
            27..=36 => VK_0 + u16::from(key - 27),
            37..=48 => VK_F1 + u16::from(key - 37),
            _ => [
                VK_SPACE, VK_RETURN, VK_ESCAPE, VK_TAB, VK_BACK, VK_DELETE, VK_INSERT,
                VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT,
            ][usize::from(key - 49)],
        };
        code.into()
    }

    fn modifiers(bits: u8) -> u32 {
        let mut flags = MOD_NOREPEAT;
        for (bit, flag) in [(1, MOD_CONTROL), (2, MOD_SHIFT), (4, MOD_ALT), (8, MOD_WIN)] {
            if bits & bit != 0 {
                flags |= flag;
            }
        }
        flags
    }

    struct Registration {
        shortcut: Shortcut,
        thread_id: u32,
        worker: Option<thread::JoinHandle<()>>,
    }

    impl Drop for Registration {
        fn drop(&mut self) {
            // RegisterHotKey 绑定调用线程，必须通知同一线程解除注册后再返回。
            if let Some(worker) = self.worker.take() {
                if worker.is_finished() || unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) } != 0 {
                    let _ = worker.join();
                }
            }
        }
    }

    fn register(shortcut: Shortcut) -> Result<Registration, String> {
        let (ready, status) = mpsc::sync_channel(1);
        let worker = thread::Builder::new().name("quick-share-hotkey".into()).spawn(move || {
            let mut msg = MSG::default();
            let sender = thread::current().id();
            // 先创建线程消息队列，再通知界面线程注册成功，避免立刻注销时找不到队列。
            unsafe {
                PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
                if RegisterHotKey(null_mut(), ID, modifiers(shortcut.modifiers), virtual_key(shortcut.key)) == 0 {
                    let error = std::io::Error::last_os_error();
                    let message = if error.raw_os_error() == Some(
                        windows_sys::Win32::Foundation::ERROR_HOTKEY_ALREADY_REGISTERED as i32
                    ) {
                        "快传快捷键已被占用，可在设置中更换组合键（Win32=1409）".to_owned()
                    } else {
                        format!("快传快捷键注册失败：{error}")
                    };
                    let _ = ready.send(Err(message));
                    return;
                }
                if ready.send(Ok(GetCurrentThreadId())).is_ok() {
                    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                        if msg.message != WM_HOTKEY || msg.wParam != ID as usize {
                            continue;
                        }
                        if slint::invoke_from_event_loop(move || {
                            // 已排队的旧快捷键事件不能在注销或换账号后重新打开快传。
                            let current = ACTIVE.with_borrow(|slot| {
                                slot.as_ref().and_then(|r| r.worker.as_ref())
                                    .is_some_and(|handle| handle.thread().id() == sender)
                            });
                            if current {
                                if let Some(handler) = ON_PRESS.with_borrow(Clone::clone) {
                                    handler();
                                }
                            }
                        }).is_err() {
                            break;
                        }
                    }
                }
                UnregisterHotKey(null_mut(), ID);
            }
        }).map_err(|err| format!("无法启动快捷键线程：{err}"))?;
        let thread_id = status.recv().map_err(|_| "快捷键线程已退出")??;
        Ok(Registration { shortcut, thread_id, worker: Some(worker) })
    }

    pub fn install(handler: impl Fn() + 'static) {
        ON_PRESS.set(Some(Rc::new(handler)));
    }

    pub fn clear() {
        drop(ACTIVE.take());
    }

    pub fn set(encoded: &str) -> Result<(), String> {
        if encoded.trim().is_empty() {
            clear();
            return Ok(());
        }
        let shortcut = decode(encoded)?;
        if ACTIVE.with_borrow(|slot| slot.as_ref().is_some_and(|r| {
            r.shortcut == shortcut && r.worker.as_ref().is_some_and(|w| !w.is_finished())
        })) {
            return Ok(());
        }
        // 新组合与其他应用冲突时保留当前账号之前可用的组合。
        let next = register(shortcut)?;
        drop(ACTIVE.replace(Some(next)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_web_key_ids_and_rejects_bare_keys() {
        assert_eq!(label("0x316"), "Ctrl+Shift+V");
        assert_eq!(label("0X11b"), "Ctrl+0");
        assert_eq!(label("430"), "Alt+F12");
        assert_eq!(label("83F"), "Win+→");
        assert_eq!(label(""), "未设置");
        for encoded in ["0x16", "0x100", "0x140", "0x10ff", "xyz"] {
            assert!(decode(encoded).is_err());
        }
    }
}

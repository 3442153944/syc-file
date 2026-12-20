//! 使用已有托盘图标展示 Windows 通知，调用只发生在托盘消息线程。
use windows_sys::Win32::{
    Foundation::{HWND, SetLastError},
    UI::Shell::{NIF_INFO, NIIF_INFO, NIIF_WARNING, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW},
};

pub(super) struct Notice {
    title: [u16; 64],
    body: [u16; 256],
    warning: bool,
}

// Shell 固定缓冲区包含末尾 NUL，截断时不拆开代理对。
fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut out = [0; N];
    let mut used = 0;
    for ch in text.chars().filter(|&c| c != '\0') {
        if used + ch.len_utf16() >= N { break; }
        used += ch.encode_utf16(&mut out[used..]).len();
    }
    out
}

impl Notice {
    pub(super) fn new(title: &str, body: &str, warning: bool) -> Self {
        Self { title: wide(title), body: wide(body), warning }
    }

    pub(super) fn show(self, hwnd: HWND) {
        let data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_INFO,
            szInfoTitle: self.title,
            szInfo: self.body,
            dwInfoFlags: if self.warning { NIIF_WARNING } else { NIIF_INFO },
            ..Default::default()
        };
        unsafe {
            SetLastError(0);
            if Shell_NotifyIconW(NIM_MODIFY, &data) == 0 {
                super::failure("Shell_NotifyIconW 发送系统通知");
            }
        }
    }
}

#[test]
fn utf16_boundary() {
    assert_eq!(wide::<3>("中😀"), [0x4e2d, 0, 0]);
    assert_eq!(wide::<4>("中😀"), [0x4e2d, 0xd83d, 0xde00, 0]);
}

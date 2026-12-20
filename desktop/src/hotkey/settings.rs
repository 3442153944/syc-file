//! 录制仅消费快传设置中获得焦点的按键。全局注册在用户点击保存后进行。
use super::{clear, label, set};
use crate::{AppWindow, Context, HotkeyBridge, Overview};
use slint::{ComponentHandle, platform::Key};

fn encode(text: &str, modifiers: i32) -> Option<String> {
    if !(1..=15).contains(&modifiers) || text.chars().count() != 1 {
        return None;
    }
    let ch = text.chars().next()?.to_ascii_uppercase();
    let key = match ch {
        'A'..='Z' => ch as u32 - 'A' as u32 + 1,
        '0'..='9' => ch as u32 - '0' as u32 + 27,
        ' ' => 49,
        _ => {
            // Shift + 数字在常见键盘上会变为对应符号，账号中保存的是主键编号。
            if let Some(i) = ")!@#$%^&*(".find(ch).filter(|_| modifiers & 2 != 0) {
                27 + i as u32
            } else {
                let keys = [
                    Key::F1, Key::F2, Key::F3, Key::F4, Key::F5, Key::F6,
                    Key::F7, Key::F8, Key::F9, Key::F10, Key::F11, Key::F12,
                    Key::Space, Key::Return, Key::Escape, Key::Tab, Key::Backspace,
                    Key::Delete, Key::Insert, Key::Home, Key::End, Key::PageUp, Key::PageDown,
                    Key::UpArrow, Key::DownArrow, Key::LeftArrow, Key::RightArrow,
                ];
                37 + keys.into_iter().position(|key| char::from(key) == ch)? as u32
            }
        }
    };
    Some(format!("0x{:x}", (modifiers as u32) << 8 | key))
}

pub fn logout(ui: &AppWindow) {
    clear();
    let b = ui.global::<HotkeyBridge>();
    b.set_saved("".into());
    b.set_active("".into());
    b.set_status("".into());
    b.set_busy(false);
}

pub fn login(ui: &AppWindow, encoded: &str) {
    logout(ui);
    if !cfg!(windows) || !ui.global::<Overview>().get_show_share() {
        return;
    }
    let b = ui.global::<HotkeyBridge>();
    b.set_saved(encoded.into());
    match set(encoded) {
        Ok(()) => {
            b.set_active(encoded.into());
            if !encoded.is_empty() { crate::panels::log("快捷键", "注册快传快捷键", true); }
        }
        Err(err) => {
            crate::diagnostics::record("WARN", "快捷键", format!("{} · {err}", label(encoded)));
            b.set_status(err.clone().into());
            ui.set_notice(err.into());
        }
    }
}

pub fn install_settings(ui: &AppWindow, ctx: Context) {
    let b = ui.global::<HotkeyBridge>();
    b.set_supported(cfg!(windows));
    b.on_label(|value| label(value.as_str()).into());
    b.on_encode(|key, modifiers| encode(key.as_str(), modifiers).unwrap_or_default().into());
    let weak = ui.as_weak();
    b.on_disable(move || {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<HotkeyBridge>();
        if b.get_busy() { return; }
        clear();
        b.set_active("".into());
        b.set_status("已在本次登录停用，重新登录后恢复账号设置".into());
    });
    let weak = ui.as_weak();
    b.on_save(move |encoded| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<HotkeyBridge>();
        if b.get_busy() || encoded.is_empty() || !ui.get_logged_in()
            || !ui.global::<Overview>().get_show_share() {
            return;
        }
        let Ok(api) = ctx.client() else { return };
        let previous = b.get_active().to_string();
        if let Err(err) = set(encoded.as_str()) {
            crate::panels::log("快捷键", "切换全局快捷键", false);
            b.set_status(err.into());
            return;
        }
        if encoded == b.get_saved() {
            b.set_active(encoded);
            b.set_status("快传快捷键已启用".into());
            return;
        }
        b.set_busy(true);
        b.set_status("正在保存快捷键…".into());
        let saved = b.get_saved().to_string();
        let encoded = encoded.to_string();
        let generation = ctx.generation();
        let session = ctx.clone();
        ctx.handle.spawn(async move {
            // 服务端按字段更新，只提交热键，保留用户已设置的有效期。
            let result = api.post::<serde_json::Value, _>(
                "/user/quick-share-settings", &serde_json::json!({"hotkey": encoded}),
            ).await;
            let _ = slint::invoke_from_event_loop(move || {
                if generation != session.generation() || !crate::shell::logged_in() { return; }
                if result.is_ok_and(|r| r.is_ok()) {
                    crate::shell::hotkey_saved(&encoded, &encoded, "已保存并启用快传快捷键");
                } else if set(&previous).is_ok() {
                    crate::shell::hotkey_saved(&saved, &previous, "保存失败，已恢复之前的快捷键状态");
                } else {
                    clear();
                    crate::shell::hotkey_saved(&saved, "", "保存失败，原快捷键已被占用，请重新录制");
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_web_shortcut_ids() {
        assert_eq!(encode("v", 3).as_deref(), Some("0x316"));
        assert_eq!(encode("!", 3).as_deref(), Some("0x31c"));
        assert_eq!(encode(&char::from(Key::F1).to_string(), 1).as_deref(), Some("0x125"));
        assert_eq!(encode("v", 0), None);
    }
}

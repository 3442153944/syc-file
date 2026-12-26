//! 主窗口的文件粘贴和外部文件拖放共用快传入口，不注册系统级剪贴板监听。
use crate::{AppWindow, QuickWindow, library::incoming::stage};
use slint::ComponentHandle;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::{
    event::{ElementState, WindowEvent}, keyboard::{Key, ModifiersState, NamedKey},
}};
use std::cell::Cell;
use std::path::PathBuf;

// winit 对一次多选拖放中的每个文件各发送一次 DroppedFile。悬停阶段只显示提示，
// 不读取文件，不通过当前焦点推断目标窗口，也不拦截原有的文本输入事件。
fn bind_drop(
    window: &slint::Window,
    main: Option<slint::Weak<AppWindow>>,
    hover: impl Fn(bool) + 'static,
    upload: impl Fn(PathBuf) + 'static,
) {
    // 每个窗口只有一个原生事件入口。普通 F5 在输入框或表格消费按键前处理，
    // 其余按键和所有组合键仍沿用 Slint 原有焦点链。
    let modifiers = Cell::new(ModifiersState::empty());
    window.on_winit_window_event(move |_, event| {
        match event {
            WindowEvent::ModifiersChanged(value) => modifiers.set(value.state()),
            WindowEvent::Focused(false) => modifiers.set(ModifiersState::empty()),
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. }
                if event.state == ElementState::Pressed && event.logical_key == Key::Named(NamedKey::F5)
                    && modifiers.get().is_empty() => {
                if let Some(ui) = main.as_ref().and_then(|weak| weak.upgrade()) {
                    if !event.repeat { ui.invoke_refresh_current(); }
                    return EventResult::PreventDefault;
                }
            }
            WindowEvent::HoveredFile(_) => hover(true),
            WindowEvent::HoveredFileCancelled => hover(false),
            WindowEvent::DroppedFile(path) => {
                hover(false);
                crate::diagnostics::record("DEBUG", "拖放", "收到文件拖放事件");
                upload(path.clone());
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

pub fn bind_float(ui: &QuickWindow) {
    let weak = ui.as_weak();
    bind_drop(
        ui.window(),
        None,
        move |active| {
            if let Some(ui) = weak.upgrade() {
                ui.set_dragging_files(active);
            }
        },
        |path| stage(vec![path]),
    );
}

/// Windows 只取 CF_HDROP 路径。释放剪贴板后直接加入后台快传队列。
pub fn paste() -> bool {
    let Ok(paths) = arboard::Clipboard::new().and_then(|mut c| c.get().file_list()) else {
        return false;
    };
    if paths.is_empty() {
        return false;
    }
    crate::diagnostics::record("INFO", "快传", format!("粘贴 {} 个文件", paths.len()));
    stage(paths);
    true
}

pub fn install(ui: &AppWindow) {
    let hover = ui.as_weak();
    let target = ui.as_weak();
    bind_drop(
        ui.window(),
        Some(ui.as_weak()),
        move |active| {
            if let Some(ui) = hover.upgrade() {
                ui.set_dragging_files(active && ui.get_can_share_files());
            }
        },
        move |path| {
            if target.upgrade().is_some_and(|ui| ui.get_can_share_files()) {
                stage(vec![path]);
            }
        },
    );
    let weak = ui.as_weak();
    ui.on_paste_files(move || weak.upgrade().is_some_and(|ui| ui.get_can_share_files()) && paste());
}

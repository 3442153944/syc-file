//! 所有顶层窗口在 Slint 事件线程创建和访问。注册表只保留弱引用。
use crate::{AppWindow, LogWindow, QuickWindow, UpdateWindow};
use slint::{ComponentHandle, PlatformError, Weak, winit_030::WinitWindowAccessor};
use std::{cell::RefCell, thread::LocalKey};

pub(crate) struct WindowSlot<T: ComponentHandle + 'static> {
    slot: &'static LocalKey<RefCell<Option<Weak<T>>>>,
    create: fn() -> Result<T, PlatformError>,
    bind: fn(&T),
}

macro_rules! window {
    ($name:ident, $ty:ty, $bind:path) => {
        pub(crate) const $name: WindowSlot<$ty> = {
            thread_local! {
                static SLOT: RefCell<Option<Weak<$ty>>> = const { RefCell::new(None) };
            }
            WindowSlot { slot: &SLOT, create: <$ty>::new, bind: $bind }
        };
    };
}

window!(MAIN, AppWindow, crate::shell::bind_main);
window!(QUICK, QuickWindow, crate::shell::bind_quick);
window!(LOG, LogWindow, crate::log_window::bind);
window!(UPDATE, UpdateWindow, crate::update::bind_window);

impl<T: ComponentHandle + 'static> WindowSlot<T> {
    pub(crate) fn get(&self) -> Option<T> {
        self.slot.with_borrow(|slot| slot.as_ref().and_then(Weak::upgrade))
    }

    /// 首次创建才绑定回调。刷新和显示期间不持有注册表借用，允许回调访问其他窗口。
    pub(crate) fn show(&self, refresh: impl FnOnce(&T)) -> Result<(), PlatformError> {
        let ui = match self.get() {
            Some(ui) => ui,
            None => {
                let ui = (self.create)()?;
                self.slot.set(Some(ui.as_weak()));
                (self.bind)(&ui);
                ui
            }
        };
        refresh(&ui);
        if let Err(error) = ui.show() {
            self.detach();
            return Err(error);
        }
        ui.window().set_minimized(false);
        let _ = ui.window().with_winit_window(|w| w.focus_window());
        Ok(())
    }

    pub(crate) fn detach(&self) {
        self.slot.take();
    }

    pub(crate) fn hide(&self) {
        if let Some(ui) = self.slot.take().and_then(|weak| weak.upgrade()) {
            let _ = ui.hide();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::{Platform, WindowAdapter};
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use std::rc::Rc;

    struct Offscreen;
    impl Platform for Offscreen {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
        }
    }

    #[test]
    fn auxiliary_windows_reuse_and_reopen_without_main() {
        slint::platform::set_platform(Box::new(Offscreen)).unwrap();
        assert!(MAIN.get().is_none());
        QUICK.show(|ui| ui.set_status("first".into())).unwrap();
        let first = QUICK.get().unwrap();
        QUICK.show(|ui| assert_eq!(ui.get_status(), "first")).unwrap();
        UPDATE.show(|_| {}).unwrap();
        QUICK.hide();
        assert!(QUICK.get().is_none());
        assert!(UPDATE.get().is_some());
        QUICK.show(|ui| ui.set_status("second".into())).unwrap();
        assert_eq!(first.get_status(), "first");
        assert_eq!(QUICK.get().unwrap().get_status(), "second");
        assert!(MAIN.get().is_none());
        QUICK.hide();
        UPDATE.hide();
    }
}

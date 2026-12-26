//! 托盘生命周期独立于主窗口；原生消息只转发动作，所有 Slint 操作均在界面线程执行。
#[derive(Clone, Copy)]
pub enum Action {
    Availability(bool),
    Main,
    Quick,
    Logs,
    Quit,
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Tray, install};

#[cfg(not(windows))]
pub struct Tray;

#[cfg(not(windows))]
pub fn install(_: impl Fn(Action) + Send + 'static) -> Option<Tray> {
    None
}

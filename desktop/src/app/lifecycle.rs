//! 进程只初始化一次。后台任务共享应用状态，Slint 窗口始终留在 UI 线程。
use crate::{context::Context, diagnostics, hotkey, settings, shell, shell_menu, update, websocket, windows};
use std::{sync::OnceLock, time::Duration};

static APP: OnceLock<Context> = OnceLock::new();

pub(crate) fn app() -> &'static Context {
    APP.get().expect("应用生命周期尚未启动")
}

/// 主线程只运行 Slint 事件循环，网络和传输共用一个后台运行时。
pub(crate) fn run() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let Some(mut startup) = shell_menu::start(&runtime)? else { return Ok(()) };
    let logs = diagnostics::storage::start();
    diagnostics::install();
    #[cfg(windows)]
    crate::branding::register_app_id();
    if let Err(error) = &logs {
        diagnostics::record("WARN", "日志", format!("{error}，仅使用内存日志"));
    }
    diagnostics::record("INFO", "应用", format!("私有云 {} 启动", update::VERSION));
    APP.set(Context::new(runtime.handle().clone(), settings::device_id()))
        .map_err(|_| "应用生命周期已启动")?;
    let result = shell::run(&mut startup);
    websocket::stop();
    hotkey::clear();
    shell::close_auxiliary();
    windows::UPDATE.hide();
    windows::MAIN.hide();
    runtime.shutdown_timeout(Duration::from_secs(1));
    diagnostics::record("INFO", "应用", "退出事件循环");
    if let Ok(writer) = logs { writer.finish(); }
    result?;
    Ok(())
}

//! 资源管理器请求由进程接收。关闭主窗口不影响首启和二次启动的路径投递。
use crate::AppWindow;
use std::{ffi::OsString, io, path::PathBuf, sync::Arc};
use tokio::runtime::Runtime;

#[cfg(windows)]
mod instance;
#[cfg(windows)]
mod peer;
#[cfg(windows)]
mod registry;
#[cfg(windows)]
mod restart;

pub struct Startup {
    paths: Vec<PathBuf>,
    // 主窗口、快传窗口和管道任务均可独立销毁，实例锁跟随整个事件循环。
    #[cfg(windows)]
    _instance: std::os::windows::io::OwnedHandle,
    #[cfg(windows)]
    listener: Option<instance::Listener>,
}

fn parse_paths(args: impl IntoIterator<Item = OsString>) -> Vec<PathBuf> {
    let mut collecting = false;
    let mut paths = Vec::new();
    for arg in args {
        if arg == "--quick-share" {
            collecting = true;
        } else if arg.as_encoded_bytes().starts_with(b"--") {
            collecting = false;
        } else if collecting && !arg.is_empty() {
            let path = PathBuf::from(arg);
            if let Ok(full) = std::path::absolute(path) {
                paths.push(full);
            }
        }
    }
    paths
}

/// 返回 None 表示已有实例接收了请求，此进程不必再创建 Slint 窗口。
pub fn start(runtime: &Runtime) -> io::Result<Option<Startup>> {
    let paths = parse_paths(std::env::args_os().skip(1));
    #[cfg(windows)]
    let (owner, listener) = {
        let name = peer::instance_name()?;
        restart::handoff(&name)?;
        let Some(owner) = instance::claim(&name)? else {
            runtime.block_on(instance::forward(&name, &paths))?;
            return Ok(None);
        };
        let _guard = runtime.enter();
        (owner, instance::Listener::bind(runtime.handle().clone(), &name)?)
    };
    #[cfg(not(windows))]
    let _ = runtime;
    Ok(Some(Startup {
        paths,
        #[cfg(windows)]
        _instance: owner,
        #[cfg(windows)]
        listener: Some(listener),
    }))
}

impl Startup {
    /// Slint 平台初始化后调用一次，接收方在事件循环中决定是否需要创建窗口。
    pub fn listen(&mut self, receive: impl Fn(Vec<PathBuf>) + Send + Sync + 'static) {
        let receive = Arc::new(receive);
        let dispatch = move |paths: Vec<PathBuf>| {
            let callback = receive.clone();
            slint::invoke_from_event_loop(move || callback(paths))
        };
        if !self.paths.is_empty() {
            let _ = dispatch(std::mem::take(&mut self.paths));
        }
        #[cfg(windows)]
        if let Some(listener) = self.listener.take() {
            listener.listen(dispatch);
        }
    }
}

/// 每次新建主窗口只绑定本窗口的设置控件，不重复注册管道监听。
pub fn install(ui: &AppWindow) {
    #[cfg(windows)]
    registry::install(ui);
    #[cfg(windows)]
    restart::install(ui);
    #[cfg(not(windows))]
    let _ = ui;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_quick_share_file_arguments() {
        let args = ["skip", "--quick-share", "甲 乙.jpg", "two.zip", "--flag", "skip"];
        let files = parse_paths(args.map(OsString::from));
        assert_eq!(files.len(), 2);
        assert!(files[0].ends_with("甲 乙.jpg"));
        assert!(files[1].ends_with("two.zip"));
        assert!(files.iter().all(|p| p.is_absolute()));
    }
}

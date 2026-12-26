//! 主窗口、快传小窗和资源管理器共用进程内队列。仅未登录时暂存待上传路径。
use crate::lifecycle::app;
use super::{Shared, transfer};
use crate::shell;
use std::{cell::RefCell, path::PathBuf};

thread_local! {
    static WAITING: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static QUEUE: Shared = Shared::default();
}

pub(super) fn shared() -> Shared {
    QUEUE.with(Clone::clone)
}

pub fn clear() {
    WAITING.with_borrow_mut(Vec::clear);
}

pub(crate) fn busy() -> bool {
    QUEUE.with(|state| {
        let state = state.lock().unwrap();
        // 包括暂停中、已调起文件选择器但尚未创建任务行的传输。
        state.tasks.iter().any(|task| !task.is_finished())
            || state.jobs.iter().any(|row| matches!(row[3].as_str(), "进行中" | "已暂停" | "正在取消"))
    })
}

pub fn after_login() {
    stage(WAITING.with_borrow_mut(std::mem::take));
}

pub fn pick() {
    submit(None);
}

pub fn stage(paths: Vec<PathBuf>) {
    if paths.is_empty() { return; }
    if !shell::logged_in() {
        WAITING.with_borrow_mut(|waiting| waiting.extend(paths));
        shell::show_main();
        shell::notice("登录后自动开始快传");
        return;
    }
    let files: Vec<_> = paths.into_iter().filter(|p| p.is_absolute() && p.is_file()).collect();
    if files.is_empty() {
        shell::notice("快传仅支持可访问的本地文件");
        return;
    }
    submit(Some(files));
}

fn submit(files: Option<Vec<PathBuf>>) {
    if crate::update::blocked() {
        crate::update::show();
        return;
    }
    if !shell::can_share() {
        shell::notice("当前账号没有快速分享权限");
        return;
    }
    let state = shared();
    let generation = app().generation();
    {
        let mut s = state.lock().unwrap();
        if s.generation != generation {
            s.invalidate();
            s.generation = generation;
        }
    }
    match transfer::start("quick", Default::default(), files) {
        Ok(()) => {}
        Err(e) => shell::notice(&e),
    }
}

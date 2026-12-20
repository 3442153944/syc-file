//! 窗口仅保存过滤后的可见模型，原始环形日志由 diagnostics 统一管理。
use crate::{LogEntry, LogWindow, diagnostics};
use slint::{ComponentHandle, Model, ModelNotify, SharedString, VecModel, winit_030::WinitWindowAccessor};
use std::{cell::RefCell, collections::VecDeque, rc::Rc, time::Duration};

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

// 保留等高虚拟行，环形缓冲淘汰时按批删除头部，避免反复移动整个 Vec。
#[derive(Default)]
struct LogRows {
    rows: RefCell<VecDeque<(u64, LogEntry)>>,
    notify: ModelNotify,
}

impl Model for LogRows {
    type Data = LogEntry;

    fn row_count(&self) -> usize {
        self.rows.borrow().len()
    }

    fn row_data(&self, index: usize) -> Option<LogEntry> {
        self.rows.borrow().get(index).map(|(_, row)| row.clone())
    }

    fn model_tracker(&self) -> &dyn slint::ModelTracker {
        &self.notify
    }
}

struct View {
    window: slint::Weak<LogWindow>,
    lines: Rc<LogRows>,
    sources: Rc<VecModel<SharedString>>,
    last: Option<u64>,
    queued: bool,
}

impl View {
    fn update(&mut self, window: &LogWindow, reset: bool) {
        window.set_debug_enabled(diagnostics::debug_enabled());
        let after = if reset { 0 } else { self.last.unwrap_or(0) };
        let (total, first, records) = diagnostics::snapshot_since(after);
        window.set_total(total as i32);
        let reset = reset || first.is_none() || self.last.is_none() || first > self.last;
        if total == 0 && self.sources.row_count() > 1 {
            self.sources.set_vec(vec!["全部来源".into()]);
            window.set_origin(0);
        }
        if reset {
            window.set_selected(-1);
            self.last = None;
        } else {
            let removed = self.lines.rows.borrow().iter()
                .take_while(|(id, _)| Some(*id) < first).count();
            if removed > 0 {
                self.lines.rows.borrow_mut().drain(..removed);
                self.lines.notify.row_removed(0, removed);
                window.set_selected((window.get_selected() - removed as i32).max(-1));
            }
        }

        let keyword = window.get_keyword().trim().to_lowercase();
        let level = ["", "DEBUG", "INFO", "WARN", "ERROR"]
            .get(window.get_level() as usize).copied().unwrap_or("");
        let source = self.sources.row_data(window.get_origin() as usize);
        let ws_only = window.get_ws_only();
        let mut pending = Vec::new();
        for entry in records {
            self.last = Some(entry.id);
            if !self.sources.iter().any(|s| s.as_str() == entry.source.as_str()) {
                self.sources.push(entry.source.as_str().into());
            }
            if !level.is_empty() && !entry.level.eq_ignore_ascii_case(level) { continue; }
            if ws_only {
                if !entry.source.eq_ignore_ascii_case("WS") { continue; }
            } else if window.get_origin() > 0
                && source.as_ref().is_some_and(|s| s.as_str() != entry.source.as_str()) {
                continue;
            }
            if !keyword.is_empty() && !entry.source.to_lowercase().contains(&keyword)
                && !entry.message.to_lowercase().contains(&keyword) { continue; }
            pending.push((entry.id, LogEntry {
                stamp: entry.stamp.as_str().into(),
                severity: entry.level.as_str().into(),
                origin: entry.source.as_str().into(),
                message: entry.message.as_str().into(),
            }));
        }
        if reset {
            *self.lines.rows.borrow_mut() = pending.into();
            self.lines.notify.reset();
        } else if !pending.is_empty() {
            let start = self.lines.row_count();
            let count = pending.len();
            self.lines.rows.borrow_mut().extend(pending);
            self.lines.notify.row_added(start, count);
        } else {
            return;
        }
        window.invoke_align_view();
    }
}

fn current() -> Option<LogWindow> {
    VIEW.with_borrow(|slot| slot.as_ref()?.window.upgrade())
}

fn populate(reset: bool) {
    VIEW.with_borrow_mut(|slot| {
        if let Some(view) = slot {
            view.queued = false;
            if let Some(window) = view.window.upgrade() {
                view.update(&window, reset);
            }
        }
    });
}

/// 合并同一批到达的日志。关窗后不再读取快照。
pub fn refresh() {
    let schedule = VIEW.with_borrow_mut(|slot| {
        let Some(view) = slot else { return false };
        !std::mem::replace(&mut view.queued, true)
    });
    if schedule {
        slint::Timer::single_shot(Duration::from_millis(50), || populate(false));
    }
}

pub fn show() {
    diagnostics::record("INFO", "日志", "打开日志窗口，加载最近记录");
    let window = match current() {
        Some(window) => window,
        None => {
            let Ok(window) = LogWindow::new() else { return };
            let lines = Rc::new(LogRows::default());
            let sources = Rc::new(VecModel::from(vec![SharedString::from("全部来源")]));
            window.set_entries(lines.clone().into());
            window.set_sources(sources.clone().into());
            window.on_set_debug(diagnostics::set_debug);
            window.on_filter(|| populate(true));
            window.on_clear_logs(|| {
                diagnostics::clear();
                populate(true);
            });
            let weak = window.as_weak();
            let copy = lines.clone();
            window.on_copy_line(move |index| {
                let Some(line) = copy.row_data(index as usize) else { return };
                let text = format!("{} [{}] {} {}", line.stamp, line.severity, line.origin, line.message);
                let ok = arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).is_ok();
                if let Some(window) = weak.upgrade() {
                    window.set_copy_status(if ok { "已复制" } else { "复制失败" }.into());
                }
            });
            // 可见窗口由 Slint 持有，关闭时释放筛选状态和行模型。
            window.window().on_close_requested(|| {
                VIEW.take();
                slint::CloseRequestResponse::HideWindow
            });
            VIEW.set(Some(View {
                window: window.as_weak(),
                lines, sources, last: None, queued: false,
            }));
            window
        }
    };
    populate(false);
    if window.show().is_err() {
        VIEW.take();
        return;
    }
    window.window().set_minimized(false);
    let _ = window.window().with_winit_window(|native| native.focus_window());
}

pub fn close() {
    if let Some(window) = VIEW.take().and_then(|view| view.window.upgrade()) {
        let _ = window.hide();
    }
}

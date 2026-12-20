// 仅在用户主动启动后递归监听本地目录。事件用于显示变更记录，不触发上传或同步。
use super::*;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::VecDeque;
use std::path::Path;

#[derive(Default)]
pub(super) struct Monitor {
    watcher: Option<RecommendedWatcher>,
    folder: String,
    recent: VecDeque<Vec<String>>,
    pending: Arc<Mutex<VecDeque<Vec<String>>>>,
}

impl Monitor {
    pub(super) fn start(&mut self, path: &str) -> Result<(), String> {
        if !Path::new(path).is_dir() {
            return Err("请选择有效的本地目录".into());
        }
        // 先为新目录创建独立队列和监听器，注册成功后再替换旧状态。
        let mut next = Self {
            folder: path.into(),
            ..Default::default()
        };
        let pending = next.pending.clone();
        let start = std::time::Instant::now();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let (kind, path) = match event {
                    Ok(e) => {
                        let kind = match e.kind {
                            EventKind::Create(_) => "新建",
                            EventKind::Remove(_) => "删除",
                            EventKind::Modify(notify::event::ModifyKind::Name(_)) => "重命名",
                            EventKind::Modify(_) => "修改",
                            EventKind::Access(_) => return,
                            _ => "变更",
                        };
                        (
                            kind,
                            e.paths
                                .iter()
                                .map(|p| p.display().to_string())
                                .collect::<Vec<_>>()
                                .join(" → "),
                        )
                    }
                    Err(err) => ("错误", err.to_string()),
                };
                // 后台回调只写入有界队列，切到别的页面时也不会无限积压事件。
                let mut queue = pending.lock().unwrap();
                queue.push_back(vec![
                    format!("{:.2} s", start.elapsed().as_secs_f64()),
                    kind.into(),
                    path,
                ]);
                if queue.len() > 200 {
                    queue.pop_front();
                }
            })
            .map_err(|e| e.to_string())?;
        watcher
            .watch(Path::new(path), RecursiveMode::Recursive)
            .map_err(|e| e.to_string())?;
        next.watcher = Some(watcher);
        *self = next;
        Ok(())
    }

    pub(super) fn render(&mut self, b: &LibraryBridge, action: &str, page: i32) -> Option<Grid> {
        if action == "watch-stop" {
            self.watcher = None;
        }
        let mut queue = self.pending.lock().unwrap();
        // 没有新事件时保留当前表格和选中行，手动刷新等操作仍需重新生成页面。
        if action == "watch-poll" && queue.is_empty() {
            return None;
        }
        for row in queue.drain(..) {
            self.recent.push_front(row);
        }
        self.recent.truncate(200);
        if action == "watch-clear" {
            self.recent.clear();
        }
        b.set_watching(self.watcher.is_some());
        let desc = if self.watcher.is_some() {
            "正在递归监听，保留最近 200 条变更，仅在本地记录"
        } else {
            "选择目录后手动开始监听，退出登录自动停止"
        };
        let mut grid = Grid::new(
            "目录监听",
            desc,
            &[("已运行", 130), ("操作", 120), ("路径", 480)],
        );
        grid.local = if action.starts_with("open:") {
            self.folder.clone()
        } else {
            b.get_folder().to_string()
        };
        grid.total = self.recent.len() as i64;
        grid.rows = self
            .recent
            .iter()
            .skip((page as usize - 1) * 50)
            .take(50)
            .cloned()
            .collect();
        Some(grid)
    }
}

#[test]
fn receives_local_file_events() {
    use std::time::{Duration, Instant};
    let dir = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    let mut monitor = Monitor::default();
    monitor.start(dir.to_str().unwrap()).unwrap();
    let path = dir.join("probe.txt");
    std::fs::write(&path, b"probe").unwrap();
    let start = Instant::now();
    let detected = loop {
        if monitor
            .pending
            .lock()
            .unwrap()
            .iter()
            .flatten()
            .any(|value| value.ends_with("probe.txt"))
        {
            break true;
        }
        if start.elapsed() > Duration::from_secs(5) {
            break false;
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    drop(monitor);
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(&dir).unwrap();
    assert!(detected, "missing file event");
}

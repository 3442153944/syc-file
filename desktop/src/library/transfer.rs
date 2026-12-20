// 负责文件选择、传输控制和进度回传。上传与快传共用 sys_core 的上传流程。
use super::host::DesktopHost;
use super::*;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use sys_core::{client_core::transfer::download_once, upload};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Control {
    Pause,
    Resume,
    Cancel,
}

// 暂停时保留传输任务并停止轮询，仍接收控制信号并定期检查登录状态。
async fn controlled(
    future: impl std::future::Future<Output = Result<String, String>>,
    mut signal: tokio::sync::watch::Receiver<Control>,
    active: impl Fn() -> bool,
) -> Result<String, String> {
    tokio::pin!(future);
    let mut heartbeat = tokio::time::interval(Duration::from_millis(500));
    loop {
        let command = *signal.borrow_and_update();
        if command == Control::Cancel || !active() {
            return Err("已取消".into());
        }
        tokio::select! {
            biased;
            changed=signal.changed()=>{if changed.is_err(){return Err("已取消".into());}},
            _=heartbeat.tick()=>{},
            result=&mut future,if command==Control::Resume=>return result,
        }
    }
}

pub fn start(
    _ui: &AppWindow,
    ctx: &Context,
    state: &Shared,
    action: &str,
    item: Item,
    provided: Option<Vec<std::path::PathBuf>>,
) -> Result<(), String> {
    enqueue(ctx, state, action, item, provided)
}

/// 托盘和资源管理器入口只依赖当前会话和进程内任务列表。
pub(super) fn quick(
    ctx: &Context,
    state: &Shared,
    files: Option<Vec<std::path::PathBuf>>,
) -> Result<(), String> {
    enqueue(ctx, state, "quick", Item::default(), files)
}

fn enqueue(
    ctx: &Context,
    state: &Shared,
    action: &str,
    item: Item,
    provided: Option<Vec<std::path::PathBuf>>,
) -> Result<(), String> {
    if crate::update::blocked() {
        return Err("请先完成客户端更新".into());
    }
    ctx.client()?;
    let generation = ctx.generation();
    let context = ctx.clone();
    let action = action.to_string();
    let state = state.clone();
    // 打开文件选择器前固定上传目录，避免等待期间切换页面改变目标路径。
    let (remote, planner) = {
        let s = state.lock().unwrap();
        (s.q.path.clone(), s.planner.clone())
    };
    let owner = state.clone();
    let task = ctx.handle.spawn(async move {
        let dialog = rfd::AsyncFileDialog::new();
        if action == "pick" {
            if let Some(f) = dialog.pick_folder().await {
                let path = f.path().to_string_lossy().into_owned();
                let _ = slint::invoke_from_event_loop(move || {
                    if context.generation() != generation {
                        return;
                    }
                    if let Some(ui) = crate::shell::main_window() {
                        ui.global::<LibraryBridge>().set_folder(path.into());
                    }
                });
            }
            return;
        }
        let files = if let Some(files) = provided {
            files
        } else if action == "download" {
            let name = Path::new(&item.name)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            dialog
                .set_file_name(name)
                .save_file()
                .await
                .into_iter()
                .map(|f| f.path().to_owned())
                .collect()
        } else {
            dialog
                .pick_files()
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|f| f.path().to_owned())
                .collect()
        };
        for file in files {
            if context.generation() != generation {
                break;
            }
            let path = file.as_path();
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let kind = match action.as_str() {
                "download" => "下载",
                "quick" => "快传",
                _ => "上传",
            };
            let (send, receive) = tokio::sync::watch::channel(Control::Resume);
            let index = {
                let mut s = state.lock().unwrap();
                if s.generation != generation {
                    break;
                }
                s.links.push(String::new());
                s.controls.push(send);
                s.jobs
                    .push(vec![name.clone(), kind.into(), "—".into(), "进行中".into()]);
                s.jobs.len() - 1
            };
            let quick = action == "quick";
            let started = Instant::now();
            let total_bytes = if quick {
                tokio::fs::metadata(path).await.ok().map_or(0, |m| m.len() as i64)
            } else { 0 };
            crate::diagnostics::record("INFO", "传输", format!("任务 #{} · {kind}开始", index + 1));
            if quick {
                let shared = state.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let s = shared.lock().unwrap();
                    if s.generation == generation {
                        quick_tasks::update(&s, index, Some((0, total_bytes, Duration::ZERO)));
                    }
                });
            }
            // 限制发送到界面线程的进度更新频率，最后一次更新不受间隔限制。
            let last = Mutex::new(None::<Instant>);
            let shared = state.clone();
            let session = context.clone();
            let progress: upload::ProgressFn = Arc::new(move |sent, total| {
                let mut last = last.lock().unwrap();
                if sent != total && last.is_some_and(|t| t.elapsed() < Duration::from_millis(200)) {
                    return;
                }
                *last = Some(Instant::now());
                let shared = shared.clone();
                let current = session.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if current.generation() != generation {
                        return;
                    }
                    let mut s = shared.lock().unwrap();
                    if s.generation != generation {
                        return;
                    }
                    let job = &mut s.jobs[index];
                    if job[3] != "进行中" {
                        return;
                    }
                    job[2] = format!("{} / {}", data::size(sent), data::size(total));
                    if quick {
                        quick_tasks::update(&s, index, Some((sent, total, started.elapsed())));
                    }
                    let refresh = s.q.mode == "active";
                    // 刷新会重新进入事件分发并获取状态锁，必须先释放当前锁。
                    drop(s);
                    let Some(ui) = crate::shell::main_window() else { return };
                    if refresh && ui.get_library() {
                        ui.global::<LibraryBridge>().invoke_action("refresh".into());
                    }
                });
            });
            let result = controlled(
                async {
                    // 每个文件开始时取得一次入口快照。切换节点不会中断在途分片，
                    // 但同一批次尚未开始的下一个文件会使用新入口。
                    let client = context.transfer_client(generation)?;
                    // 节点池必须从同一份快照推导，不能在切换窗口期读到另一套线路。
                    let relays = crate::nodes::relays(client.server_url());
                    let settings = host::settings(
                        client.server_url(),
                        relays,
                        planner.lock().unwrap().clone(),
                    );
                    if action == "download" {
                        let nodes = if settings.nodes.len() > 1 {
                            settings.nodes
                        } else {
                            Vec::new()
                        };
                        download_once(&client, path, &item.path, &item.name, nodes, progress)
                            .await?;
                        Ok(String::new())
                    } else {
                        let host = DesktopHost {
                            client,
                            planner: planner.clone(),
                        };
                        upload_file(
                            host,
                            &settings,
                            path,
                            &remote,
                            context.device_id(),
                            quick,
                            progress,
                        )
                        .await
                    }
                },
                receive,
                || context.generation() == generation,
            )
            .await;
            let shared = state.clone();
            let current = context.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if current.generation() != generation {
                    return;
                }
                let mut s = shared.lock().unwrap();
                if s.generation != generation {
                    return;
                }
                if let Ok(url) = &result {
                    s.links[index] = url.clone();
                }
                let job = &mut s.jobs[index];
                match result {
                    Ok(_) => job[3] = "已完成".into(),
                    Err(e) if e == "已取消" => job[3] = e,
                    Err(e) => job[3] = format!("失败 · {e}"),
                }
                let done = job[3] == "已完成";
                let outcome = if done { "完成" } else if job[3] == "已取消" { "取消" } else { "失败" };
                let mut msg = if quick && outcome == "失败" {
                    format!("快传 {name} 上传失败")
                } else if quick {
                    format!("快传 {name} 已{outcome}")
                } else {
                    format!("{} · {}", name, job[3])
                };
                crate::diagnostics::record(if outcome == "失败" { "ERROR" } else { "INFO" },
                    "传输", format!("任务 #{} · {kind}{outcome} · {} ms", index + 1, started.elapsed().as_millis()));
                if quick {
                    quick_tasks::update(&s, index, done.then_some((total_bytes, total_bytes, started.elapsed())));
                }
                let link = s.links[index].clone();
                let refresh = s.q.mode == "active";
                drop(s);
                // 复制链接和更新快传浮窗不能依赖主窗口的生命周期。
                if quick && !link.is_empty() {
                    let copied = super::copy_link(link).is_ok();
                    crate::panels::log("快传", "复制分享链接", copied);
                    msg.push_str(if copied {
                        "，链接已复制"
                    } else {
                        "，可在任务列表复制链接"
                    });
                }
                crate::shell::notice(&msg);
                let Some(ui) = crate::shell::main_window() else { return };
                let b = ui.global::<LibraryBridge>();
                if refresh && ui.get_library() {
                    b.invoke_action("refresh".into());
                }
            });
        }
    });
    owner.lock().unwrap().track(task);
    Ok(())
}

async fn upload_file(
    host: DesktopHost,
    settings: &upload::PlannerSettings,
    path: &Path,
    remote: &str,
    device: String,
    quick: bool,
    progress: upload::ProgressFn,
) -> Result<String, String> {
    let options = upload::UploadOptions {
        device_id: device.into(),
        quick_share: quick,
        ..Default::default()
    };
    let host = upload::Client::new(Arc::new(host));
    if quick {
        let result =
            upload::quick_share_upload(&host, path, "", &options, progress, settings).await?;
        Ok(format!("{}{}", result.entry_url, result.url_path))
    } else {
        upload::upload(&host, path, remote, &options, progress, settings).await?;
        Ok(String::new())
    }
}

#[cfg(test)]
mod tests;

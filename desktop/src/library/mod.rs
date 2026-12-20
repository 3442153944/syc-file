// 文件、分享、传输和同步页面共用一个窗口状态。切页只替换查询，退出登录才清理后台任务。
mod data;
mod file_icon;
pub(crate) mod host;
pub(crate) mod incoming;
pub(crate) mod labels;
mod media;
mod preview;
mod shares;
pub(crate) mod quick_tasks;
pub(crate) mod spaces;
mod thumbnails;
mod transfer;
mod watch;
use crate::{AppWindow, Context, LibraryBridge};
use api::client::{ApiClient, ApiResponse};
use data::{Grid, Item};
use serde_json::{Value, json};
use slint::{ComponentHandle, ModelRc, SharedString};
use std::sync::{Arc, Mutex};
use sys_core::client_core::api;

#[derive(Clone, Default)]
struct Query {
    mode: String,
    page: i32,
    path: String,
}
#[derive(Default)]
struct State {
    q: Query,
    disk_root: String,
    from_upload: bool,
    previews: Option<tokio::task::AbortHandle>,
    monitor: watch::Monitor,
    grid: Grid,
    pending: Option<(String, Item, Vec<u64>)>,
    // serial 区分同一会话中先后发起的查询，generation 区分不同登录会话。
    serial: u64,
    generation: u64,
    // 任务行、快传链接和控制通道按同一索引追加，分页只改变显示范围。
    jobs: Vec<Vec<String>>,
    // 仅在当前登录期间保留线路测量样本，切换账号时由 invalidate 一并释放。
    planner: Arc<Mutex<sys_core::upload_planner::PersistedState>>,
    links: Vec<String>,
    controls: Vec<tokio::sync::watch::Sender<transfer::Control>>,
    tasks: Vec<tokio::task::AbortHandle>,
}
type Shared = Arc<Mutex<State>>;
fn check<T>(r: ApiResponse<T>) -> Result<Option<T>, String> {
    if r.is_ok() {
        Ok(r.data)
    } else {
        Err(format!("{} ({})", r.message, r.code))
    }
}
fn data<T>(r: ApiResponse<T>) -> Result<T, String> {
    check(r)?.ok_or("服务器未返回数据".into())
}

pub fn open(ui: &AppWindow, _: &Context, page: &str) {
    let mode = match page {
        "List" | "ViewCatalog" => "disks",
        "Upload" => "upload-space",
        "QuickPaste" => "quick-share",
        "ShareManage" => "shares",
        "SyncManage" => "sync",
        "SyncWatch" => "watch",
        "TransferList" => "active",
        _ => return,
    };
    ui.global::<LibraryBridge>()
        .invoke_action(format!("open:{mode}").into());
}

fn display(ui: &AppWindow, s: &mut State) {
    let b = ui.global::<LibraryBridge>();
    let g = &mut s.grid;
    b.set_title(g.title.into());
    b.set_current_path(g.current_path.clone().into());
    let folders: Vec<SharedString> = if s.q.mode == "files" && data::private_path(&s.q.path) {
        data::directory_label(&s.q.path).split('/').map(SharedString::from).collect()
    } else { Vec::new() };
    b.set_folders(ModelRc::from(folders.as_slice()));
    b.set_load_failed(false);
    b.set_current(s.q.page);
    b.set_total(g.total.min(i32::MAX as i64) as i32);
    b.set_folder(g.local.clone().into());
    b.set_remote(g.remote.clone().into());
    b.set_direction(g.direction.clone().into());
    b.set_widths(ModelRc::from(g.widths.as_slice()));
    let cols: Vec<SharedString> = g.cols.iter().map(|x| (*x).into()).collect();
    b.set_columns(ModelRc::from(cols.as_slice()));
    // 新目录或新页不得沿用上一份快照的选中行。图标仅对当前文件页分类，不解析显示文字。
    b.set_selected(-1);
    shares::reset(&b, if s.q.mode == "shares" { &g.items } else { &[] });
    let icons = if s.q.mode == "files" {
        g.items
            .iter()
            .map(|item| SharedString::from(file_icon::kind(&item.name, item.dir)))
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    b.set_file_icons(ModelRc::from(icons.as_slice()));
    // 将显示行移交给 Slint，保留原始条目供后续操作按行号查找。
    b.set_rows(crate::table::rows(std::mem::take(&mut g.rows)));
    b.set_busy(false);
}

fn clipboard(value: String) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(value))
        .map_err(|_| "无法写入剪贴板".into())
}
pub(crate) fn copy_link(value: String) -> Result<(), String> {
    if value.is_empty() { return Err("暂无可复制的快传链接".into()); }
    clipboard(value)
}

pub fn install(ui: &AppWindow, ctx: Context) {
    shares::install(ui);
    spaces::install(ui, ctx.clone());
    let state = incoming::shared(ctx.clone());
    quick_tasks::install(ui, state.clone());
    preview::install(ui, ctx.clone(), state.clone());
    let weak = ui.as_weak();
    ui.global::<LibraryBridge>().on_action(move |action| {
        let Some(ui) = weak.upgrade() else { return };
        if let Err(e) = dispatch(&ui, &ctx, &state, &action) {
            ui.set_notice(e.into());
        }
    });
}

pub fn reset(ui: &AppWindow) {
    quick_tasks::reset();
    incoming::clear();
    preview::close(ui);
    ui.global::<LibraryBridge>().invoke_action("reset".into());
}

/// 窗口销毁时释放目录数据和预览，后台传输及同步监听由登录会话继续持有。
pub fn detach(ui: &AppWindow) {
    preview::close(ui);
    ui.global::<LibraryBridge>().invoke_action("detach".into());
}

impl State {
    fn cancel_previews(&mut self) {
        if let Some(task) = self.previews.take() {
            task.abort();
        }
    }

    fn invalidate(&mut self) {
        self.cancel_previews();
        for signal in &self.controls {
            let _ = signal.send(transfer::Control::Cancel);
        }
        for task in self.tasks.drain(..) {
            task.abort();
        }
        // 让登出前已投递到事件循环的回调也失效。
        *self = State {
            generation: u64::MAX,
            serial: self.serial.wrapping_add(1),
            ..Default::default()
        };
    }
    fn track(&mut self, task: tokio::task::JoinHandle<()>) {
        self.tasks.retain(|t| !t.is_finished());
        self.tasks.push(task.abort_handle());
    }
}

fn dispatch(ui: &AppWindow, ctx: &Context, state: &Shared, action: &str) -> Result<(), String> {
    if action == "leave-files" || action.starts_with("open:") {
        preview::close(ui);
    }
    let b = ui.global::<LibraryBridge>();
    let generation = ctx.generation();
    let mut s = state.lock().unwrap();
    if action == "detach" {
        s.cancel_previews();
        s.serial = s.serial.wrapping_add(1);
        s.grid = Grid::default();
        s.q = Query::default();
        s.pending = None;
        return Ok(());
    }
    if action == "leave-files" {
        s.cancel_previews();
        if s.q.mode == "files" {
            s.serial = s.serial.wrapping_add(1);
            b.set_file_icons(Default::default());
        }
        return Ok(());
    }
    if action == "reset" || s.generation != generation {
        s.invalidate();
        display(ui, &mut s);
        b.set_watching(false);
        b.set_mode("".into());
        b.set_path("".into());
        b.set_input("".into());
        b.set_prompt("".into());
        b.set_editing(false);
        b.set_progress("".into());
        b.set_share("".into());
        if action == "reset" {
            return Ok(());
        }
        s.generation = generation;
        if !action.starts_with("open:") {
            return Err("登录状态已变化，请重新打开页面".into());
        }
    }
    if b.get_busy() && !action.starts_with("open:") {
        return Ok(());
    }
    let selected = b.get_selected();
    let mut item = s
        .grid
        .items
        .get(b.get_selected() as usize)
        .cloned()
        .unwrap_or_default();
    let mut command = String::new();
    let mut share_ids = Vec::new();
    let input = b.get_input().to_string();
    let local = b.get_folder().to_string();
    let remote = b.get_remote().to_string();
    let direction = b.get_direction().to_string();
    // 刷新会重新绑定表单，保留尚未写入服务器的同步配置。
    if action == "refresh" && s.q.mode == "sync"
        && (local != s.grid.local || remote != s.grid.remote || direction != s.grid.direction)
    {
        return Err("请先保存同步配置".into());
    }
    b.set_prompt("".into());
    b.set_editing(matches!(action, "create" | "mkdir"));
    b.set_input("".into());
    // 确认操作使用弹出提示时保存的条目。其他操作会使旧提示失效，避免误操作新选中的行。
    let pending = s.pending.take();
    match action {
        "pause" | "resume" | "cancel" if s.q.mode == "active" => {
            let idx =
                usize::try_from(selected).map_err(|_| "请选择任务")? + (s.q.page as usize - 1) * 50;
            quick_tasks::control(&mut s, idx, action)?;
        }
        "job-link" => {
            let idx =
                usize::try_from(selected).map_err(|_| "请选择任务")? + (s.q.page as usize - 1) * 50;
            let url = s
                .links
                .get(idx)
                .filter(|v| !v.is_empty())
                .ok_or("当前任务没有快传链接")?;
            clipboard(url.clone())?;
            ui.set_notice("链接已复制".into());
            return Ok(());
        }
        "paste" => {
            let paths = arboard::Clipboard::new()
                .and_then(|mut c| c.get().file_list())
                .map_err(|_| "请先在资源管理器中复制文件")?;
            if paths.is_empty() || paths.iter().any(|p| !p.is_file()) {
                return Err("仅支持粘贴普通文件".into());
            }
            drop(s);
            incoming::stage(paths);
            return Ok(());
        }
        "dismiss" => return Ok(()),
        "confirm" => {
            (command, item, share_ids) = pending.ok_or("操作已失效")?;
        }
        "share-delete" | "share-delete-checked" if s.q.mode == "shares" => {
            // 在确认之前固定记录 ID，焦点变化不改变删除范围。
            let ids = shares::selection(&b, &s.grid.items, action == "share-delete")?;
            b.set_prompt(format!("确认删除 {} 条过期分享记录？", ids.len()).into());
            s.pending = Some(("share-delete".into(), Item::default(), ids));
            return Ok(());
        }
        "copy" | "copy-result" => {
            let link = if action == "copy-result" {
                b.get_share().to_string()
            } else {
                if item.key.is_empty() {
                    return Err("链接已失效".into());
                }
                format!(
                    "{}/v1/file/share-link/download/{}",
                    ctx.client()?.server_url(),
                    item.key
                )
            };
            clipboard(link)?;
            ui.set_notice("链接已复制".into());
            return Ok(());
        }
        "mkdir" | "create" | "delete" | "revoke" | "save" | "remove" | "forget" | "clear" => {
            let (label, value) = match action {
                "mkdir" => ("新建文件夹名称".into(), ""),
                "create" if !item.dir => (format!("分享 {} · 有效分钟", item.name), "60"),
                "create" => return Err("请选择文件".into()),
                "delete" => (format!("确认删除 {}？", item.name), ""),
                "revoke" if item.key.is_empty() => return Err("链接已失效".into()),
                "revoke" => (format!("确认撤销 {}？", item.name), ""),
                "save" => ("确认保存当前同步映射？".into(), ""),
                "remove" => ("确认删除服务器同步配置？".into(), ""),
                "forget" => (format!("删除下载记录 {}？", item.name), ""),
                _ => ("清理所有已完成及失败任务？".into(), ""),
            };
            b.set_prompt(label.into());
            b.set_input(value.into());
            s.pending = Some((action.into(), item, Vec::new()));
            return Ok(());
        }
        "open-space" if s.q.mode == "upload-space" => {
            if s.q.path.is_empty() { return Err("暂无可用上传空间".into()); }
            s.from_upload = true;
            s.disk_root = data::SPACE.into();
            s.q.mode = "files".into();
            s.q.page = 1;
        }
        "enter" if item.dir => {
            if s.q.mode == "disks" {
                s.from_upload = false;
                s.disk_root = item.path.clone();
            }
            s.q = Query {
                mode: "files".into(),
                path: item.path,
                page: 1,
            }
        }
        "enter" if s.q.mode == "disks" => return Err("此存储空间不可访问".into()),
        "enter" if s.q.mode == "files" && selected >= 0 => {
            drop(s);
            return preview::open(ui, ctx, state, selected as usize);
        }
        "enter" => return Ok(()),
        value if value.starts_with("ancestor:") && s.q.mode == "files" && data::private_path(&s.q.path) => {
            // 界面只提供祖先深度，禁止从显示文案重建或传入任意路径。
            let depth = value["ancestor:".len()..].parse::<usize>().map_err(|_| "目录层级无效")?;
            let mut parent = s.q.path.as_str();
            let mut current = parent.matches('/').count().saturating_sub(1);
            if depth >= current { return Ok(()); }
            while current > depth {
                parent = parent.rsplit_once('/').ok_or("目录层级无效")?.0;
                current -= 1;
            }
            let path = parent.to_owned();
            s.q.path = path;
            s.q.page = 1;
        }
        "disks" | "up" => {
            // 授权目录也可以是磁盘入口，不能从该入口再向上进入宿主机目录。
            let at_root = s.q.path.trim_end_matches(['/', '\\'])
                == s.disk_root.trim_end_matches(['/', '\\']);
            let path = if action == "disks" || at_root || s.grid.parent == s.q.path {
                String::new()
            } else {
                s.grid.parent.clone()
            };
            s.q = Query {
                mode: if !path.is_empty() { "files" } else if s.from_upload { "upload-space" } else { "disks" }.into(),
                path,
                page: 1,
            };
        }
        "next" => s.q.page += 1,
        "prev" => s.q.page = (s.q.page - 1).max(1),
        "watch-start" => {
            s.monitor.start(&local)?;
            s.q.page = 1;
        }
        "watch-clear" => s.q.page = 1,
        "watch-poll" if s.q.mode != "watch" => return Ok(()),
        "watch-poll" | "watch-stop" | "refresh" => {}
        "pick" | "download" | "quick" | "upload" => {
            if action == "upload" && s.q.path.is_empty() {
                return Err("暂无可用上传空间".into());
            }
            if action == "download" && item.dir {
                return Err("请选择文件".into());
            }
            drop(s);
            return transfer::start(ui, ctx, state, action, item, None);
        }
        a => {
            s.q = Query {
                mode: a.trim_start_matches("open:").into(),
                page: 1,
                path: String::new(),
            }
        }
    }
    s.cancel_previews();
    s.serial += 1;
    let serial = s.serial;
    let q = s.q.clone();
    b.set_mode(q.mode.clone().into());
    if action != "refresh" {
        b.set_share("".into());
    }
    if q.mode == "watch" {
        if let Some(g) = s.monitor.render(&b, action, q.page) {
            s.grid = g;
            display(ui, &mut s);
        }
        return Ok(());
    }
    if q.mode == "quick-share" {
        // 释放上一个目录的图片和行快照。任务卡直接订阅进程内模型。
        s.grid = Grid::default();
        b.set_file_icons(Default::default());
        b.set_rows(Default::default());
        b.set_selected(-1);
        b.set_busy(false);
        return Ok(());
    }
    if q.mode == "active" {
        let mut g = Grid::new(
            "传输列表",
            &[("文件", 240), ("类型", 100), ("进度", 140), ("状态", 230)],
        );
        g.total = s.jobs.len() as i64;
        g.rows = s
            .jobs
            .iter()
            .skip((q.page as usize - 1) * 50)
            .take(50)
            .cloned()
            .collect();
        s.grid = g;
        display(ui, &mut s);
        if matches!(action, "pause" | "resume" | "cancel" | "refresh") {
            b.set_selected(selected);
        }
        return Ok(());
    }
    let title = match q.mode.as_str() {
        "upload-space" => "上传管理",
        "disks" => "存储空间节点",
        "files" => "文件管理",
        "shares" => "分享管理",
        "sync" => "同步文件夹",
        _ => "传输列表",
    };
    s.grid = Grid::new(title, &[]);
    if q.mode == "files" {
        if data::private_path(&q.path) { s.grid.title = "个人空间"; }
        s.grid.current_path = data::directory_label(&q.path);
    }
    display(ui, &mut s);
    let client = ctx.client()?;
    b.set_busy(true);
    let weak = ui.as_weak();
    let state = state.clone();
    let context = ctx.clone();
    let task = ctx.handle.spawn(async move {
        let result: Result<String, String> = async {
            use api::{
                file::{api as f, params::*},
                sync::{api as sy, params::SaveFolderParams},
            };
            let mut link = String::new();
            match command.as_str() {
                "mkdir" => {
                    if input.trim().is_empty()
                        || input.contains(['/', '\\'])
                        || matches!(input.trim(), "." | "..")
                    {
                        return Err("请输入有效的目录名".into());
                    }
                    check(
                        client
                            .post::<Value, _>(
                                "/file/create-directory",
                                &json!({"path":q.path,"name":input.trim()}),
                            )
                            .await?,
                    )?;
                }
                "delete" => {
                    check(
                        f::delete_file(
                            &client,
                            DeleteFileParams {
                                path: q.path.clone(),
                                name: item.name,
                            },
                        )
                        .await?,
                    )?;
                }
                "create" => {
                    let minutes = input
                        .parse::<u32>()
                        .ok()
                        .filter(|m| *m > 0)
                        .ok_or("请输入有效分钟数")?;
                    let r: Value = data(
                        client
                            .post(
                                "/file/share-link/create",
                                &json!({"path":q.path,"name":item.name,"expire_minutes":minutes}),
                            )
                            .await?,
                    )?;
                    link = format!(
                        "{}{}",
                        client.server_url(),
                        r["url_path"].as_str().ok_or("未返回链接")?
                    );
                }
                "share-delete" => {
                    check(client.post::<Value, _>("/file/share-link/delete", &json!({"ids": share_ids})).await?)?;
                }
                "revoke" => {
                    check(
                        client
                            .post::<Value, _>(
                                "/file/share-link/revoke",
                                &json!({"share_code":item.key}),
                            )
                            .await?,
                    )?;
                }
                "clear" => {
                    check(sy::clear_tasks(&client, "").await?)?;
                }
                "forget" => {
                    check(
                        f::delete_download_history(
                            &client,
                            DeleteDownloadHistoryParams {
                                ids: vec![item.key.parse().map_err(|_| "记录无效")?],
                            },
                        )
                        .await?,
                    )?;
                }
                "remove" => {
                    check(sy::delete_folder(&client).await?)?;
                }
                "save" => {
                    if !std::path::Path::new(&local).is_dir() || remote.trim().is_empty() {
                        return Err("请选择有效的本地目录及远端路径".into());
                    }
                    let name = std::path::Path::new(&local)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    check(
                        sy::save_folder(
                            &client,
                            SaveFolderParams {
                                name,
                                local_path: local,
                                remote_path: remote,
                                direction: match direction.as_str() {
                                    "仅上传" => "upload_only",
                                    "仅下载" => "download_only",
                                    _ => "two_way",
                                }
                                .into(),
                                owner_device_id: context.device_id(),
                            },
                        )
                        .await?,
                    )?;
                }
                _ => {}
            }
            Ok(link)
        }
        .await;
        let mut query = q;
        let mut grid = data::load(&client, &query).await;
        if query.mode == "shares" && query.page > 1 {
            if let Ok(page) = &grid {
                let last = ((page.total - 1).max(0) / 50 + 1) as i32;
                if query.page > last {
                    query.page = last;
                    grid = data::load(&client, &query).await;
                }
            }
        }
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let mut s = state.lock().unwrap();
            // 请求返回前可能已切页或重新登录，过期结果不能覆盖当前页面。
            if context.generation() != generation
                || s.generation != generation
                || s.serial != serial
            {
                return;
            }
            let b = ui.global::<LibraryBridge>();
            b.set_busy(false);
            match result {
                Err(e) => ui.set_notice(e.into()),
                Ok(link) => {
                    b.set_share(link.into());
                    if !command.is_empty() {
                        ui.set_notice("操作完成".into())
                    }
                }
            }
            match grid {
                Ok(g) => {
                    if query.mode == "shares" { s.q.page = query.page; }
                    crate::diagnostics::record("DEBUG", "文件", format!("{} · 第 {} 页 · {} 行", s.q.mode, s.q.page, g.rows.len()));
                    if s.q.mode == "upload-space" {
                        s.q.path = g.remote.clone();
                    }
                    s.grid = g;
                    display(&ui, &mut s);
                    if s.q.mode == "files" && ui.get_library() {
                        s.previews = thumbnails::start(&ui, &context, &state, &s);
                    }
                }
                Err(e) => {
                    crate::panels::log("文件", "读取页面数据", false);
                    b.set_load_failed(true);
                    ui.set_notice(e.into());
                }
            }
        });
    });
    s.track(task);
    Ok(())
}

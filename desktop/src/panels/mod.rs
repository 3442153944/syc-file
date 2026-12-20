//! 辅助面板的事件入口。界面线程维护选中行和展示模型，网络任务只返回数据快照。
mod actions;
mod node_check;
mod admin;
mod data;
mod schema;
mod row_access;
mod release;
pub(crate) use release::release_pending;
mod speed;
mod stack;
pub(crate) mod plot;
pub(crate) mod system;

use crate::{AppWindow, Context, PanelsBridge};
use data::Snapshot;
use serde_json::{Value, json};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
pub use row_access::set_actor;

// 表格行号对应筛选后的原始记录。单元格文字可能截断，提交操作必须取原记录中的编号。
thread_local! {
    static RECORDS:RefCell<Vec<Value>>= const { RefCell::new(Vec::new()) };
}

fn strings(items: impl IntoIterator<Item = impl Into<SharedString>>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .into_iter()
            .map(Into::into)
            .collect::<Vec<SharedString>>(),
    ))
}

fn row_enabled(page: &str, index: i32, action: &str) -> bool {
    RECORDS.with_borrow(|rows| {
        rows.get(index as usize)
            .is_some_and(|row| row_access::allowed(page, row, action))
    })
}

// 本地日志只记操作名称和结果，不写入表单、剪贴板内容或服务器响应。
pub(crate) fn log(page: &str, action: &str, ok: bool) {
    crate::diagnostics::record(
        if ok { "INFO" } else { "ERROR" },
        page,
        format!("{} · {}", action, if ok { "成功" } else { "失败" }),
    );
}

pub(crate) fn recent_logs() -> Vec<Value> {
    crate::diagnostics::snapshot().into_iter().rev().map(|e| json!({
        "time": e.stamp, "level_name": e.level, "source": e.source, "message": e.message,
    })).collect()
}

pub(crate) fn clear_logs() {
    crate::diagnostics::clear();
}

// 面板记录属于当前窗口。进程常驻时不保留已销毁窗口的列表和剪贴板快照。
pub(crate) fn detach() {
    release::detach();
    RECORDS.with_borrow_mut(Vec::clear);
}

/// 绑定面板回调，弱引用避免回调延长窗口寿命。
pub fn install(ui: &AppWindow, ctx: Context) {
    admin::install(ui, ctx.clone());
    release::install(ui, ctx.clone());
    system::install(ui, ctx.clone());
    ui.global::<PanelsBridge>().on_row_enabled(|page, index, action| {
        row_enabled(page.as_str(), index, action.as_str())
    });
    ui.global::<PanelsBridge>().on_row_label(|index, action| {
        RECORDS.with_borrow(|rows| {
            let Some(row) = rows.get(index as usize) else { return action };
            // 显示即将执行的动作，提交时仍用原始命令和记录编号。
            let label = match action.as_str() {
                "切换启用状态" => match row["enabled"].as_bool()
                    .or_else(|| row["status"].as_i64().map(|status| status == 1)) {
                    Some(true) => "停用",
                    Some(false) => "启用",
                    None => "切换状态",
                },
                "切换强制更新" if row["mandatory"] == true => "取消强制",
                "切换强制更新" => "强制更新",
                "清理选中缓存" => "清理缓存",
                _ => return action,
            };
            label.into()
        })
    });
    let weak = ui.as_weak();
    let tabs = ctx.clone();
    ui.global::<PanelsBridge>().on_show_tab(move |page| {
        if let Some(ui) = weak.upgrade() {
            open(&ui, &tabs, page.as_str());
        }
    });
    let weak = ui.as_weak();
    let requests = ctx.clone();
    ui.global::<PanelsBridge>().on_run(move |action| {
        if let Some(ui) = weak.upgrade() {
            run(&ui, &requests, action.as_str());
        }
    });
    let weak = ui.as_weak();
    ui.global::<PanelsBridge>().on_select_row(move |index| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<PanelsBridge>();
        if !b.get_editor().is_empty() { return; }
        b.set_confirm("".into());
        b.set_selected(index);
        let page = b.get_current();
        let detail = RECORDS.with_borrow(|rows| {
            let Some(record) = rows.get(index as usize) else {
                return String::new();
            };
            if page == "Processes" {
                system::processes(&ui, &ctx, record["name"].as_str().unwrap_or_default());
            }
            if page == "ClipboardSync" {
                if let Some(s) = record["content"].as_str() {
                    b.set_draft(s.into());
                }
            }
            let key = if page == "AppUpdateManage" {
                "notes"
            } else {
                schema::columns(page.as_str())[0].1
            };
            let summary = match page.as_str() {
                "UserManage" => format!(
                    "{} · {}",
                    data::cell(record, "username"),
                    data::cell(record, "level")
                ),
                "AppUpdateManage" => format!(
                    "{} · {}",
                    data::cell(record, "version_name"),
                    data::cell(record, key)
                ),
                "Mesh" => format!(
                    "{} · {}",
                    data::cell(record, "username"),
                    data::cell(record, "address")
                ),
                "CacheManage" => format!(
                    "{} · {}",
                    data::cell(record, "username"),
                    data::cell(record, "file_name")
                ),
                _ => data::cell(record, key),
            };
            summary
        });
        b.set_detail(detail.into());
    });
}

fn clear_form(b: &PanelsBridge) {
    b.set_confirm("".into());
    admin::reset(b);
}

/// 切换或离开页面时作废上一批请求，清除表单、确认状态和选中行。空页面不发请求。
pub fn open(ui: &AppWindow, ctx: &Context, page: &str) {
    if page != "AppUpdateManage" {
        release::leave(ui);
    }
    system::enter(ui, ctx, page);
    let page = if page == "System" { "CpuHistory" } else { page };
    let b = ui.global::<PanelsBridge>();
    b.set_revision(b.get_revision().wrapping_add(1));
    b.set_current(page.into());
    b.set_super_user(row_access::super_user());
    b.set_levels(Default::default());
    b.set_busy(false);
    b.set_selected(-1);
    b.set_number(1);
    b.set_total(0);
    b.set_paged(data::paged(page));
    b.set_keyword("".into());
    b.set_detail("".into());
    b.set_status("".into());
    b.set_platform("android".into());
    b.set_rows(Default::default());
    b.set_metrics(Default::default());
    plot::clear(ui);
    clear_form(&b);
    RECORDS.with_borrow_mut(Vec::clear);
    let cols = schema::columns(page);
    b.set_columns(strings(cols.iter().map(|v| v.0)));
    b.set_widths(ModelRc::new(VecModel::from(
        cols.iter().map(|v| v.2).collect::<Vec<_>>(),
    )));
    let (hint, actions) = schema::actions(page);
    b.set_row_actions(strings(schema::row_actions(page).iter().copied()));
    b.set_actions(strings(actions.iter().copied()));
    b.set_hint(hint.into());
    if !page.is_empty() {
        run(ui, ctx, "刷新");
    }
}

fn run(ui: &AppWindow, ctx: &Context, cmd: &str) {
    let b = ui.global::<PanelsBridge>();
    let page = b.get_current().to_string();
    if page == "Processes" {
        ui.global::<crate::SystemBridge>().set_snapshot("".into());
    }
    if b.get_busy() || page.is_empty() || !b.get_editor().is_empty() {
        return;
    }
    // 登录代次区分账户，页面修订号区分同一账户的多次查询。回到界面线程后须同时匹配。
    let generation = ctx.generation();
    let revision = b.get_revision().wrapping_add(1);
    b.set_revision(revision);
    if page == "VpsNodeManage" && matches!(cmd, "检查节点" | "全部探活") {
        node_check::start(ui, ctx, cmd == "全部探活", revision);
        return;
    }
    // 与确认栏共用操作名，切换选中行会取消尚未提交的确认。服务端仍负责权限校验。
    let write = !matches!(cmd, "查询" | "刷新" | "上一页" | "下一页");
    if write && b.get_confirm().as_str() != cmd {
        return;
    }
    b.set_confirm("".into());
    // 点击和确认之间可能更换选择，必须按当前页原记录再次校验。
    if schema::row_actions(&page).contains(&cmd)
        && !row_enabled(&page, b.get_selected(), cmd)
    {
        b.set_status("当前记录不允许该操作，请检查权限或刷新列表".into());
        return;
    }
    let key = b.get_keyword().trim().to_owned();
    let platform = b.get_platform().to_string();
    let days = ui.global::<crate::PlotBridge>().get_days();
    let number = match cmd {
        "上一页" => (b.get_number() - 1).max(1),
        "下一页" => b.get_number() + 1,
        "查询" => 1,
        _ => b.get_number(),
    };
    if page == "ClipboardSync" && cmd == "复制文本到本机" {
        let value = b.get_draft().to_string();
        if value.is_empty() {
            b.set_status("请先选择或输入文本".into());
            return;
        }
        let copied = arboard::Clipboard::new()
            .and_then(|mut c| c.set_text(value))
            .is_ok();
        log(&page, cmd, copied);
        b.set_status(
            if copied {
                "已复制到本机剪贴板"
            } else {
                "剪贴板不可用"
            }
            .into(),
        );
        return;
    }
    if page == "LogViewer" {
        if cmd == "清空本地日志" {
            clear_logs();
        }
        let records = recent_logs();
        render(
            ui,
            &page,
            1,
            &key,
            Snapshot {
                total: records.len() as i32,
                records,
                metrics: vec![],
            },
        );
        return;
    }
    let edit = write.then(|| actions::Edit {
        action: cmd.into(),
        value: b.get_draft().to_string(),
        record: RECORDS.with_borrow(|rows| rows.get(b.get_selected() as usize).cloned()),
    });
    b.set_busy(true);
    let weak = ui.as_weak();
    let task = ctx.clone();
    let cmd = cmd.to_owned();
    ctx.handle.spawn(async move {
        if task.generation() != generation {
            return;
        }
        let result = match edit {
            Some(e)
                if e.action == "上下行测速（各 1 MiB）"
                    && matches!(page.as_str(), "ServerSettings" | "Speedtest") =>
            {
                speed::measure(&task.server()).await.map(Some)
            }
            Some(e) => actions::apply(&task, &page, e).await.map(|_| None),
            None => data::fetch(&task, &page, number, &key, &platform, days)
                .await
                .map(Some),
        };
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let b = ui.global::<PanelsBridge>();
            if b.get_revision() != revision || task.generation() != generation {
                return;
            }
            b.set_busy(false);
            log(&page, &cmd, result.is_ok());
            if page == "AppUpdateManage" && !write {
                release::authorize(&ui, result.is_ok());
            }
            match result {
                Ok(Some(snapshot)) => render(&ui, &page, number, &key, snapshot),
                Ok(None) => {
                    clear_form(&b);
                    ui.set_notice(format!("{cmd}成功").into());
                    run(&ui, &task, "刷新");
                }
                Err(message) => {
                    if !write || matches!(page.as_str(), "Speedtest" | "ServerSettings") {
                        RECORDS.with_borrow_mut(Vec::clear);
                        b.set_selected(-1);
                        b.set_rows(Default::default());
                        b.set_metrics(Default::default());
                        if page != "Processes" {
                            plot::clear(&ui);
                        }
                        b.set_detail("".into());
                        b.set_total(0);
                    }
                    b.set_status(message.into());
                }
            }
        });
    });
}

/// 跟随监控订阅更新当前可见维度。查看选中进程、历史快照和编辑表单时不替换表格。
pub(crate) fn on_monitor(ui: &AppWindow, content: &Value) {
    let main = ui.get_page();
    if !matches!(main.as_str(), "System" | "Network") { return; }
    let system = ui.global::<crate::SystemBridge>();
    if main == "System" && content["system"]["cpu"].is_object() {
        system::publish(ui, &content["system"]);
        system.set_live(true);
    }
    let b = ui.global::<PanelsBridge>();
    if b.get_busy() || b.get_selected() >= 0 || !system.get_snapshot().is_empty() { return; }
    let page = b.get_current();
    let data = match page.as_str() {
        "Processes" | "DiskIO" => &content["processes"],
        "Ports" => &content["listening_ports"],
        "Connections" => &content["port_connections"],
        "Network" => {
            if content["network"].is_object() {
                b.set_metrics(strings(data::network_metrics(&content["network"])));
            }
            &content["network"]["interfaces"]
        }
        _ => return,
    };
    let Some(rows) = data.as_array() else { return };
    let metrics = if page == "Network" { data::network_metrics(&content["network"]) } else { Vec::new() };
    if b.get_keyword().is_empty() && RECORDS.with_borrow(|old| old == rows) { return; }
    render(ui, &page, 1, &b.get_keyword(), Snapshot {
        total: rows.len() as i32, records: rows.clone(), metrics,
    });
}

// 筛选后按同一顺序构建显示模型和行记录，刷新时取消旧选择，避免把操作应用到新行。
fn render(ui: &AppWindow, page: &str, number: i32, key: &str, mut data: Snapshot) {
    let b = ui.global::<PanelsBridge>();
    if page == "AppUpdateManage" {
        let platform = b.get_platform();
        data.records.retain(|r| release::matches_target(platform.as_str(), r));
    }
    // 历史图只需要采样模型，无需同时为几万行原始点生成表格字符串。
    if matches!(page, "CpuHistory" | "NetHistory") {
        plot::show(ui, &data.records, page == "CpuHistory");
        b.set_status("".into());
        return;
    }
    let columns = schema::columns(page);
    if (!data::paged(page) || matches!(page, "DshTokenManage" | "Alerts")) && !key.is_empty() {
        let key = key.to_lowercase();
        data.records.retain(|r| {
            columns
                .iter()
                .any(|(_, k, _)| data::cell(r, k).to_lowercase().contains(&key))
        });
    }
    let rows = data
        .records
        .iter()
        .map(|r| columns.iter().map(|(_, k, _)| data::cell(r, k)).collect())
        .collect();
    let count = data.records.len();
    if page == "UserManage" {
        b.set_levels(strings(data.records.iter().map(|r| data::cell(r, "level"))));
    }
    RECORDS.with(|rows| rows.replace(data.records));
    b.set_rows(crate::table::rows(rows));
    b.set_total(data.total);
    b.set_number(number);
    b.set_selected(-1);
    b.set_detail("".into());
    b.set_metrics(strings(data.metrics));
    b.set_status(if count == 0 || (b.get_paged() && key.is_empty()) {
        "".into()
    } else {
        format!("{count} 条").into()
    });
}

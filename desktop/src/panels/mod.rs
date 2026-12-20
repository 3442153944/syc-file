//! 辅助面板的事件入口。界面线程维护选中行和展示模型，网络任务只返回数据快照。
mod actions;
mod data;
mod schema;
mod speed;

use crate::{AppWindow, Context, PanelsBridge};
use data::Snapshot;
use serde_json::{Value, json};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, collections::VecDeque};

// 表格行号对应筛选后的原始记录。单元格文字可能截断，提交操作必须取原记录中的编号。
thread_local! {
    static RECORDS:RefCell<Vec<Value>>= const { RefCell::new(Vec::new()) };
    static LOG:RefCell<VecDeque<Value>>=const {RefCell::new(VecDeque::new())};
}

fn strings(items: impl IntoIterator<Item = impl Into<SharedString>>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .into_iter()
            .map(Into::into)
            .collect::<Vec<SharedString>>(),
    ))
}

// 本地日志只记操作名称和结果，不写入表单、剪贴板内容或服务器响应。
fn log(page: &str, action: &str, ok: bool) {
    LOG.with_borrow_mut(|lines|{
        if lines.len()>=300 {lines.pop_back();}
        lines.push_front(json!({"level_name":if ok{"INFO"}else{"ERROR"},"source":page,"message":format!("{} · {}",action,if ok{"成功"}else{"失败"})}));
    });
}

/// 绑定面板回调，弱引用避免回调延长窗口寿命。
pub fn install(ui: &AppWindow, ctx: Context) {
    let weak = ui.as_weak();
    let tabs = ctx.clone();
    ui.global::<PanelsBridge>().on_show_tab(move |page| {
        if let Some(ui) = weak.upgrade() {
            open(&ui, &tabs, page.as_str());
        }
    });
    let weak = ui.as_weak();
    ui.global::<PanelsBridge>().on_run(move |action| {
        if let Some(ui) = weak.upgrade() {
            run(&ui, &ctx, action.as_str());
        }
    });
    let weak = ui.as_weak();
    ui.global::<PanelsBridge>().on_select_row(move |index| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<PanelsBridge>();
        b.set_confirm("".into());
        b.set_selected(index);
        let page = b.get_current();
        let detail = RECORDS.with_borrow(|rows| {
            let Some(record) = rows.get(index as usize) else {
                return String::new();
            };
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
            format!("已选择第 {} 行 · {}", index + 1, summary)
        });
        b.set_detail(detail.into());
    });
}

fn clear_form(b: &PanelsBridge) {
    b.set_confirm("".into());
    b.set_creating(false);
    b.set_draft("".into());
    b.set_second("".into());
    b.set_third("".into());
}

/// 切换或离开页面时作废上一批请求，清除表单、确认状态和选中行。空页面不发请求。
pub fn open(ui: &AppWindow, ctx: &Context, page: &str) {
    let b = ui.global::<PanelsBridge>();
    b.set_revision(b.get_revision().wrapping_add(1));
    b.set_current(page.into());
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
    b.set_samples(Default::default());
    clear_form(&b);
    RECORDS.with_borrow_mut(Vec::clear);
    let cols = schema::columns(page);
    b.set_columns(strings(cols.iter().map(|v| v.0)));
    b.set_widths(ModelRc::new(VecModel::from(
        cols.iter().map(|v| v.2).collect::<Vec<_>>(),
    )));
    let (hint, actions) = schema::actions(page);
    b.set_actions(strings(actions.iter().copied()));
    b.set_hint(hint.into());
    if !matches!(page, "" | "ChangePassword") {
        run(ui, ctx, "刷新");
    }
}

fn run(ui: &AppWindow, ctx: &Context, cmd: &str) {
    let b = ui.global::<PanelsBridge>();
    let page = b.get_current().to_string();
    if b.get_busy() || page.is_empty() {
        return;
    }
    // 登录代次区分账户，页面修订号区分同一账户的多次查询。回到界面线程后须同时匹配。
    let generation = ctx.generation();
    let revision = b.get_revision().wrapping_add(1);
    b.set_revision(revision);
    // 与确认栏共用操作名，切换选中行会取消尚未提交的确认。服务端仍负责权限校验。
    let write = !matches!(cmd, "查询" | "刷新" | "上一页" | "下一页");
    if write && b.get_confirm().as_str() != cmd {
        return;
    }
    b.set_confirm("".into());
    let key = b.get_keyword().trim().to_owned();
    let platform = b.get_platform().to_string();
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
            LOG.with_borrow_mut(VecDeque::clear);
        }
        let records = LOG.with_borrow(|lines| lines.iter().cloned().collect::<Vec<_>>());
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
        second: b.get_second().to_string(),
        third: b.get_third().to_string(),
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
            None => data::fetch(&task, &page, number, &key, &platform)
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
            match result {
                Ok(Some(snapshot)) => render(&ui, &page, number, &key, snapshot),
                Ok(None) => {
                    clear_form(&b);
                    ui.set_notice(format!("{cmd}成功").into());
                    if page == "ChangePassword" {
                        b.set_status("密码已修改，请重新登录".into());
                    } else {
                        run(&ui, &task, "刷新");
                    }
                }
                Err(message) => {
                    if !write || matches!(page.as_str(), "Speedtest" | "ServerSettings") {
                        RECORDS.with_borrow_mut(Vec::clear);
                        b.set_selected(-1);
                        b.set_rows(Default::default());
                        b.set_metrics(Default::default());
                        b.set_samples(Default::default());
                        b.set_detail("".into());
                        b.set_total(0);
                    }
                    b.set_status(message.into());
                }
            }
        });
    });
}

// 筛选后按同一顺序构建显示模型和行记录，刷新时取消旧选择，避免把操作应用到新行。
fn render(ui: &AppWindow, page: &str, number: i32, key: &str, mut data: Snapshot) {
    let b = ui.global::<PanelsBridge>();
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
    if matches!(page, "CpuHistory" | "NetHistory") {
        let cpu = page == "CpuHistory";
        let key = if cpu { "cpu" } else { "recv_rate" };
        let (samples, peak) = data::history(&data.records, key, cpu);
        b.set_samples(ModelRc::new(VecModel::from(samples)));
        b.set_plot_title(
            if cpu {
                format!("CPU 峰值 {peak:.1}% · 最近 24 小时")
            } else {
                format!("下载速率峰值 {}/s · 最近 24 小时", data::bytes(peak))
            }
            .into(),
        );
    }
    b.set_rows(crate::table::rows(rows));
    b.set_total(data.total);
    b.set_number(number);
    b.set_selected(-1);
    b.set_detail("".into());
    b.set_metrics(strings(data.metrics));
    b.set_status(if data.records.is_empty() {
        "暂无数据".into()
    } else {
        format!("当前显示 {} 条", data.records.len()).into()
    });
    RECORDS.with(|rows| rows.replace(data.records));
}

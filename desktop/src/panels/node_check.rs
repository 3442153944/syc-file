//! 与原版节点面板一致，只请求服务端检查当前列表中已启用的节点。
use super::{AppWindow, Context, PanelsBridge, RECORDS, data, row_access};
use slint::ComponentHandle;

pub(super) fn start(ui: &AppWindow, ctx: &Context, all: bool, revision: i32) {
    let b = ui.global::<PanelsBridge>();
    let selected = b.get_selected();
    let ids = RECORDS.with_borrow(|rows| {
        rows.iter().enumerate()
            .filter(|(i, row)| (all || *i as i32 == selected)
                && row_access::allowed("VpsNodeManage", row, "检查节点"))
            .filter_map(|(_, row)| row["id"].as_u64()).collect::<Vec<_>>()
    });
    if ids.is_empty() {
        b.set_status("当前列表没有可检测的节点".into());
        return;
    }
    let Ok(api) = ctx.client() else { b.set_status("请先登录".into()); return };
    let total = ids.len();
    b.set_busy(true);
    b.set_status(format!("正在检测 0 / {total}").into());
    let weak = ui.as_weak();
    let session = ctx.clone();
    let generation = ctx.generation();
    ctx.handle.spawn(async move {
        let mut ok = 0;
        let mut failed = 0;
        let mut errors = 0;
        for (index, id) in ids.into_iter().enumerate() {
            if session.generation() != generation { return; }
            let result = api.post_empty(&format!("/admin/vps/nodes/{id}/check")).await.and_then(data::response);
            let done = index + 1;
            let node = match result {
                Ok(node) if node["id"].as_u64() == Some(id) => {
                    if node["last_status"] == "ok" { ok += 1; } else { failed += 1; }
                    Some(node)
                }
                _ => { errors += 1; None }
            };
            let session = session.clone();
            if weak.upgrade_in_event_loop(move |ui| {
                let b = ui.global::<PanelsBridge>();
                if b.get_revision() != revision || session.generation() != generation
                    || b.get_current().as_str() != "VpsNodeManage" { return; }
                if let Some(node) = node {
                    RECORDS.with_borrow_mut(|rows| {
                        if let Some(row) = rows.iter_mut().find(|row| row["id"].as_u64() == Some(id)) {
                            *row = node;
                        }
                    });
                }
                // 进度单独刷新，整批只替换一次表格快照，避免连续探活反复清空表格。
                if done == total && errors < total {
                    let columns = super::schema::columns("VpsNodeManage");
                    let rows = RECORDS.with_borrow(|items| items.iter()
                        .map(|row| columns.iter().map(|(_, key, _)| data::cell(row, key)).collect())
                        .collect());
                    b.set_rows(crate::table::rows(rows));
                }
                if done == total {
                    b.set_busy(false);
                    b.set_status(format!("正常 {ok}  ·  不通 {failed}  ·  请求失败 {errors}").into());
                } else {
                    b.set_status(format!("正在检测 {done} / {total}").into());
                }
            }).is_err() { return; }
        }
    });
}

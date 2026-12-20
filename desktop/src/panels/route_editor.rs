//! 内置路由只更新展示字段，自定义路由仅提交发生变化的结构字段。
use super::{PanelsBridge, Request, Value, json, text};

pub(super) fn prepare(b: &PanelsBridge<'_>, row: &Value, editing: bool) {
    b.set_editor(if editing { "编辑路由" } else { "新增路由" }.into());
    b.set_route_builtin(row["builtin"] == true);
    b.set_route_kind(i32::from(editing && text(row, "component").is_empty()));
    b.set_route_code(text(row, "code").into());
    b.set_route_title(text(row, "title").into());
    b.set_route_path(text(row, "path").into());
    b.set_route_name(text(row, "name").into());
    b.set_route_component(text(row, "component").into());
    b.set_route_parent(text(row, "parent_code").into());
    b.set_route_icon(text(row, "icon").into());
    b.set_route_sort(row["sort"].as_i64().unwrap_or(100).to_string().into());
    b.set_route_perm(text(row, "perm").into());
    b.set_route_level(row["min_level"].as_i64().unwrap_or(1).clamp(1, 3) as i32 - 1);
    b.set_route_hidden(row["hidden"] == true);
    b.set_route_enabled(!editing || row["enabled"] == true);
}

pub(super) fn request(b: &PanelsBridge<'_>, row: &Value) -> Result<Request, String> {
    if !super::row_access::super_user() { return Err("无权配置路由".into()); }
    let edit = b.get_editor() == "编辑路由";
    let page = b.get_route_kind() == 0;
    let title = b.get_route_title();
    let code = b.get_route_code();
    let sort = b.get_route_sort().trim().parse::<i32>().map_err(|_| "排序应为整数")?;
    if title.trim().is_empty() || code.trim().is_empty() { return Err("请填写标题和编码".into()); }
    if page && (b.get_route_component().trim().is_empty() || b.get_route_path().trim().is_empty()) {
        return Err("请填写页面组件和路径".into());
    }
    let mut body = json!({
        "title":title.trim(), "icon":b.get_route_icon().trim(), "sort":sort,
        "min_level":b.get_route_level()+1, "enabled":b.get_route_enabled(), "hidden":b.get_route_hidden(),
    });
    if !edit || row["builtin"] == false {
        for (k, v) in [
            ("path", b.get_route_path()), ("parent_code", b.get_route_parent()),
            ("component", b.get_route_component()), ("name", b.get_route_name()), ("perm", b.get_route_perm()),
        ] {
            if !page && matches!(k, "name" | "component" | "perm") { continue; }
            if !edit || v.trim() != text(row, k) { body[k] = json!(v.trim()); }
        }
    }
    if edit {
        let id = row["id"].as_u64().ok_or("路由编号无效")?;
        if text(row, "code") != code.as_str() { return Err("路由已变化，请刷新".into()); }
        Ok(Request::Update(format!("/admin/routes/{id}"), body))
    } else {
        body["code"] = json!(code.trim());
        Ok(Request::Create("/admin/routes", body))
    }
}

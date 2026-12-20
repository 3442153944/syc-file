//! 将已确认的面板操作映射到具体接口，区分表单提交和针对所选记录的变更。
use super::data::response;
use crate::Context;
use serde_json::{Value, json};
use sys_core::client_core::api::{
    client::{ApiClient, ApiResponse},
    routes,
};

/// 点击确认时取得的输入与选中记录快照，异步执行时不再回读界面。
pub struct Edit {
    pub action: String,
    pub value: String,
    pub second: String,
    pub third: String,
    pub record: Option<Value>,
}

pub async fn apply(ctx: &Context, page: &str, edit: Edit) -> Result<(), String> {
    let c = ctx.client()?;
    let v = edit.value.trim();
    let action = edit.action.as_str();
    let result: ApiResponse<Value> = match (page, action) {
        ("ClipboardSync", "发送到其他设备") if !v.is_empty() => {
            let body = json!({
                "content": edit.value,
                "content_type": "text",
                "device_id": ctx.device_id(),
                "device_name": "云梯桌面端"
            });
            c.post("/clipboard/push", &body).await?
        }
        ("ClipboardSync", "清空全部历史") => c.delete("/clipboard/history").await?,
        ("UserManage", "创建普通用户") => {
            if v.is_empty() || edit.second.is_empty() {
                return Err("请填写用户名和初始密码".into());
            }
            let body = json!({"username": v, "password": edit.second, "level": 1});
            c.post("/admin/users", &body).await?
        }
        ("ChangePassword", "保存密码") => {
            if edit.second.is_empty() || edit.third != edit.second {
                return Err("两次输入的新密码不一致".into());
            }
            if edit.second == edit.value {
                return Err("新密码与当前密码相同".into());
            }
            let body = json!({"old_password": edit.value, "new_password": edit.second});
            c.post(routes::USER_CHANGE_PASSWORD, &body).await?
        }
        ("EditProfile", "修改邮箱" | "修改手机号") => {
            if v.is_empty() {
                return Err("请填写新值".into());
            }
            let name = if action == "修改邮箱" {
                "email"
            } else {
                "phone"
            };
            let form = reqwest::multipart::Form::new().text(name, v.to_owned());
            c.post_multipart(routes::USER_UPDATE_INFO, form).await?
        }
        ("QuickShareSettings", "保存有效期") => {
            let minutes = v
                .parse::<u32>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or("请输入正整数分钟")?;
            c.post(
                "/user/quick-share-settings",
                &json!({"expire_minutes": minutes}),
            )
            .await?
        }
        _ => {
            let row = edit.record.ok_or("请先选择一行")?;
            update_row(&c, page, action, v, &row).await?
        }
    };
    response(result)?;
    Ok(())
}

// 由记录编号定位目标，状态切换由原始字段推导，缺少必要字段时直接返回错误。
async fn update_row(
    c: &ApiClient,
    page: &str,
    action: &str,
    v: &str,
    row: &Value,
) -> Result<ApiResponse<Value>, String> {
    let id = row["id"]
        .as_u64()
        .filter(|i| *i > 0)
        .ok_or("记录编号无效")?;
    let result: ApiResponse<Value> = match (page, action) {
        ("UserManage", "调整级别") => {
            let level = match row["level"].as_u64() {
                Some(1) => 2,
                Some(2) => 1,
                _ => return Err("只支持普通用户与管理员间调整".into()),
            };
            c.put(&format!("/admin/users/{id}/level"), &json!({"level":level}))
                .await?
        }
        ("UserManage", "修改邮箱") if !v.is_empty() => {
            c.put(&format!("/admin/users/{id}"), &json!({"email":v}))
                .await?
        }
        ("UserManage" | "GuestManage", "切换启用状态") => {
            let resource = if page == "UserManage" {
                "users"
            } else {
                "guests"
            };
            let status = match row["status"].as_i64() {
                Some(1) => 0,
                Some(0) => 1,
                _ => return Err("当前状态无法修改".into()),
            };
            c.put(
                &format!("/admin/{resource}/{id}"),
                &json!({"status":status}),
            )
            .await?
        }
        ("GuestManage", "有效期重设为 24 小时") => {
            c.put(&format!("/admin/guests/{id}"), &json!({"expire_hours":24}))
                .await?
        }
        ("GuestManage", "删除访客") => c.delete(&format!("/admin/guests/{id}")).await?,
        ("RouteManage", "修改标题") if !v.is_empty() => {
            c.put(&format!("/admin/routes/{id}"), &json!({"title":v}))
                .await?
        }
        ("RouteManage", "切换启用状态") => {
            c.put(
                &format!("/admin/routes/{id}"),
                &json!({"enabled":!row["enabled"].as_bool().ok_or("缺少启用状态")?}),
            )
            .await?
        }
        ("VpsNodeManage", "检查节点") => {
            c.post_empty(&format!("/admin/vps/nodes/{id}/check"))
                .await?
        }
        ("DshTokenManage", "撤销令牌") => c.delete(&format!("/admin/dsh/tokens/{id}")).await?,
        ("CacheManage", "清理选中缓存") => {
            let code = row["share_code"]
                .as_str()
                .filter(|s| {
                    !s.is_empty()
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                })
                .ok_or("缓存编号无效")?;
            c.delete(&format!("/admin/quick-share/{code}")).await?
        }
        ("Mesh", "踢下线") => {
            c.post_empty(&format!("/vpn/admin/devices/{id}/kick"))
                .await?
        }
        ("Mesh", "解除封禁") => {
            c.post(
                &format!("/vpn/admin/devices/{id}/ban"),
                &json!({"banned":false}),
            )
            .await?
        }
        ("Mesh", "暂停 15 分钟") => {
            c.post(
                &format!("/vpn/admin/devices/{id}/suspend"),
                &json!({"minutes":15}),
            )
            .await?
        }
        ("PersonalCenter" | "DeviceManage", "重命名") if !v.is_empty() => {
            c.put(&format!("/devices/{id}"), &json!({"device_name":v}))
                .await?
        }
        ("PersonalCenter" | "DeviceManage", "踢下线") => {
            c.post_empty(&format!("/devices/{id}/kick")).await?
        }
        ("PersonalCenter" | "DeviceManage", "解绑设备") => {
            c.delete(&format!("/devices/{id}")).await?
        }
        ("AppUpdateManage", "切换启用状态" | "切换强制更新") => {
            let field = if action == "切换启用状态" {
                "enabled"
            } else {
                "mandatory"
            };
            let next = !row[field].as_bool().ok_or("版本状态无效")?;
            c.put(&format!("/update/releases/{id}"), &json!({(field):next}))
                .await?
        }
        _ => return Err("请填写操作所需的信息".into()),
    };
    Ok(result)
}

//! 行按钮只使用登录响应和原始记录判定可用性。写入接口仍由服务端鉴权。
use serde_json::Value;
use std::cell::Cell;

thread_local! {
    static ACTOR: Cell<(u64, i64)> = const { Cell::new((0, 0)) };
}

/// 在界面线程发布本次登录身份，不保留令牌或完整用户资料。
pub fn set_actor(id: u64, level: i64) {
    ACTOR.set((id, level));
}

pub(super) fn super_user() -> bool {
    let (id, level) = ACTOR.get();
    id > 0 && level >= 3
}

pub(super) fn allowed(page: &str, row: &Value, action: &str) -> bool {
    if page == "CacheManage" {
        return row["share_code"].as_str().is_some_and(|code| !code.is_empty());
    }
    let Some(id) = row["id"].as_u64().filter(|&id| id > 0) else {
        return false;
    };
    match page {
        "UserManage" => {
            let (actor, level) = ACTOR.get();
            let Some(target) = row["level"].as_i64() else { return false };
            if actor == 0 || level < 2 || target == 0 || !matches!(row["status"].as_i64(), Some(0 | 1)) {
                return false;
            }
            let own = id == actor;
            let manageable = level >= 3 || target < 2;
            match action {
                "修改邮箱" => own || manageable,
                "切换启用状态" => !own && manageable,
                "级别" => !own && level >= 3 && matches!(target, 1 | 2),
                _ => false,
            }
        }
        "GuestManage" => action == "删除访客" || matches!(row["status"].as_i64(), Some(0 | 1)),
        "VpsNodeManage" => row["enabled"] == true,
        "Mesh" if row["role"] == "server" || row["device_id"] == "syc-server" => false,
        "Mesh" => match action {
            "踢下线" => row["online"] == true,
            "暂停 15 分钟" => row["status"] == "active",
            "解除封禁" => row["status"] == "banned",
            _ => false,
        },
        "DshTokenManage" => matches!(row["status"].as_str(), Some("active" | "used")),
        "AppUpdateManage" if action == "切换强制更新" => row["mandatory"].is_boolean(),
        "RouteManage" | "AppUpdateManage" => row["enabled"].is_boolean(),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn protect_self_peers_and_pending_cleanup() {
        let other = json!({"id": 1, "level": 2, "status": 1});
        set_actor(1, 3);
        assert!(!allowed("UserManage", &other, "切换启用状态"));
        set_actor(2, 2);
        assert!(!allowed("UserManage", &other, "级别"));
        assert!(!allowed("UserManage", &other, "切换启用状态"));
        set_actor(2, 3);
        assert!(allowed("UserManage", &other, "级别"));
        let guest = json!({"id": 1, "status": -1});
        assert!(!allowed("GuestManage", &guest, "切换启用状态"));
        assert!(allowed("GuestManage", &guest, "删除访客"));
    }
}

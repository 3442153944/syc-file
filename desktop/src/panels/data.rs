//! 将监控、设备和管理接口的不同响应结构归一为面板快照。
use crate::Context;
use serde_json::{Value, json};
use std::collections::HashMap;
use sys_core::client_core::api::{
    client::{ApiClient, ApiResponse},
    ping::ping_url,
};

pub struct Snapshot {
    pub records: Vec<Value>,
    pub total: i32,
    pub metrics: Vec<String>,
}

/// 业务错误保留服务端状态码。写操作成功时允许没有返回数据。
pub fn response(result: ApiResponse<Value>) -> Result<Value, String> {
    if result.is_ok() {
        Ok(result.data.unwrap_or_default())
    } else {
        Err(format!("{} · {}", result.code, result.message))
    }
}

/// 标识由服务端分页的页面，其他列表直接在本地快照中筛选。
pub fn paged(page: &str) -> bool {
    matches!(
        page,
        "UserManage"
            | "DshTokenManage"
            | "VpsNodeManage"
            | "CacheManage"
            | "LoginDevices"
            | "DeviceManage"
            | "OperationLogs"
            | "Alerts"
    )
}

/// 根据页面选择接口和查询参数，网络请求期间不持有任何 Slint 组件。
pub async fn fetch(
    ctx: &Context,
    page: &str,
    number: i32,
    key: &str,
    platform: &str,
    days: i32,
) -> Result<Snapshot, String> {
    let mut params = HashMap::new();
    let mut metrics = Vec::new();
    if paged(page) {
        params.insert("page", number.to_string());
        params.insert("page_size", "20".into());
        if !key.is_empty() && !matches!(page, "DshTokenManage" | "Alerts") {
            params.insert(
                if page == "CacheManage" {
                    "username"
                } else {
                    "keyword"
                },
                key.to_owned(),
            );
        }
    }
    let path = match page {
        "UserManage" => "/admin/users",
        "RouteManage" => "/admin/routes",
        "GuestManage" => "/admin/guests",
        "VpsNodeManage" => "/admin/vps/nodes",
        "DshTokenManage" => "/admin/dsh/tokens",
        "Mesh" => "/vpn/admin/overview",
        "CacheManage" => "/admin/quick-share",
        "Processes" | "DiskIO" => {
            params.insert("latest", "1".into());
            "/monitor/processes"
        }
        "Ports" | "Connections" => {
            params.insert("latest", "1".into());
            "/monitor/ports"
        }
        "Alerts" => {
            params.insert("days", "7".into());
            "/monitor/alerts"
        }
        "CpuHistory" | "NetHistory" => {
            params.insert("days", days.to_string());
            "/monitor/history"
        }
        "Network" => "/monitor/network",
        "OperationLogs" => "/admin/logs",
        "LoginDevices" | "DeviceManage" => "/devices",
        "ClipboardSync" => {
            params.insert("limit", "50".into());
            "/clipboard/history"
        }
        "AppUpdateManage" => {
            params.insert("platform", platform.to_owned());
            "/update/releases"
        }
        "ServerSettings" | "Speedtest" => {
            let server = ctx.server();
            let (ms, info) = ping_url(&server).await?;
            return Ok(Snapshot {
                records: vec![
                    json!({"server":server,"node":info.node,"version":info.version,"ms":ms}),
                ],
                total: 1,
                metrics: vec![
                    format!("往返延迟  {ms} ms"),
                    format!("连接数  {}", info.ws_conns),
                    format!("运行时长  {} h", info.uptime / 3600),
                ],
            });
        }
        _ => return Err("当前客户端暂未接入此页面".into()),
    };
    let client: ApiClient = ctx.client()?;
    let data = response(client.get(path, Some(&params)).await?)?;
    let records = match page {
        "Processes" | "DiskIO" => &data[0]["processes"],
        "Ports" => &data[0]["listening_ports"],
        "Connections" => &data[0]["port_connections"],
        "Alerts" => {
            metrics = vec![
                format!("近七天告警  {}", text(&data["total"])),
                format!("进行中  {}", text(&data["active_count"])),
            ];
            &data["list"]
        }
        "Network" => {
            metrics = network_metrics(&data);
            &data["interfaces"]
        }
        "Mesh" => {
            // 服务端自身也在 devices 中，终端统计不重复计入服务端。
            let devices = data["devices"].as_array().into_iter().flatten()
                .filter(|d| d["role"] != "server" && d["device_id"] != "syc-server" && d["id"].as_u64().is_some_and(|id| id > 0));
            let (mut total, mut online, mut limited) = (0, 0, 0);
            for device in devices {
                total += 1;
                if device["online"] == true { online += 1; }
                if matches!(device["status"].as_str(), Some("banned" | "suspended" | "blocked" | "revoked")) { limited += 1; }
            }
            metrics = vec![text(&data["server_address"]), total.to_string(), online.to_string(),
                (total - online).to_string(), limited.to_string()];
            &data["devices"]
        }
        "LoginDevices" => {
            metrics = vec![
                format!("账号  {}", ctx.username()),
                format!("设备  {}", text(&data["total"])),
            ];
            &data["list"]
        }
        _ if data.is_array() => &data,
        _ => &data["list"],
    };
    let records = records.as_array().cloned().unwrap_or_default();
    let total = data["total"]
        .as_i64()
        .unwrap_or(records.len() as i64)
        .clamp(0, i32::MAX as i64) as i32;
    Ok(Snapshot {
        records,
        total,
        metrics,
    })
}

pub(super) fn network_metrics(data: &Value) -> Vec<String> {
    vec![
        format!(
            "上传  {}/s\n累计  {}",
            bytes(num(&data["send_rate"])),
            bytes(num(&data["bytes_sent"]))
        ),
        format!(
            "下载  {}/s\n累计  {}",
            bytes(num(&data["recv_rate"])),
            bytes(num(&data["bytes_recv"]))
        ),
        format!(
            "在线设备  {}\n活动连接  {}",
            text(&data["online_devices"]),
            text(&data["active_connections"])
        ),
    ]
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_default()
}
pub fn text(v: &Value) -> String {
    match v {
        Value::String(s) if !s.is_empty() => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(true) => "是".into(),
        Value::Bool(false) => "否".into(),
        Value::Array(items) => items.iter().map(text).collect::<Vec<_>>().join("、"),
        _ => "—".into(),
    }
}

pub fn bytes(mut n: f64) -> String {
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if n < 1024.0 || unit == "TiB" {
            return format!("{n:.1} {unit}");
        }
        n /= 1024.0;
    }
    unreachable!()
}

/// 只转换展示值，保留原始布尔、数字及完整文本供后续编辑和状态切换。
pub fn cell(v: &Value, key: &str) -> String {
    let field = &v[key];
    match key {
        "triggered_at" | "resolved_at" | "t" | "last_login" | "last_active" | "expires_at"
        | "expire_time" | "created_at" | "last_seen" | "last_checked_at" => crate::time_format::local(&text(field)),
        "last_status" => match field.as_str() {
            _ if v["enabled"] == false => "停用",
            Some("ok") => "正常",
            Some("fail") => "不通",
            _ => "未检测",
        }.into(),
        "last_latency_ms" if v["last_status"] != "ok" || v["enabled"] == false => "—".into(),
        "status" if v.get("address").is_some() => match field.as_str() {
            Some("active") => "正常".into(),
            Some("banned" | "blocked") => "已封禁".into(),
            Some("revoked") => "已吊销".into(),
            Some("suspended") => "已暂停".into(),
            Some("pending") => "待接入".into(),
            Some("disabled") => "停用".into(),
            _ => text(field),
        },
        "status" if v.get("triggered_at").is_some() => match field.as_str() {
            Some("active") => "进行中".into(),
            Some("resolved") => "已恢复".into(),
            _ => text(field),
        },
        "total" | "free" | "used" | "bytes_sent" | "bytes_recv" | "file_size" | "size" => {
            bytes(num(field))
        }
        "mem_bytes" | "mem_used" | "disk_read_bytes" | "disk_write_bytes" => bytes(num(field)),
        "send_rate" | "recv_rate" => format!("{}/s", bytes(num(field))),
        "cpu" | "mem" | "cpu_percent" | "trigger_cpu_percent" | "used_percent" => {
            format!("{:.1} %", num(field))
        }
        "online" => if field == true { "在线" } else { "离线" }.into(),
        "enabled" => if field == true { "启用" } else { "停用" }.into(),
        "status" if field.is_number() => match field.as_i64() {
            Some(1) => "正常",
            Some(-1) => "清理中",
            _ => "已禁用",
        }
        .into(),
        "level" | "min_level" => match field.as_u64() {
            Some(0) => "访客",
            Some(1) => "用户",
            Some(2) => "管理员",
            Some(3) => "超级管理员",
            _ => "—",
        }
        .into(),
        "content" | "notes" => text(field)
            .replace(['\n', '\r'], " ")
            .chars()
            .take(160)
            .collect(),
        _ => text(field),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn node_labels_distinguish_link_state_and_access() {
        let device = json!({"address":"10.0.0.2", "status":"active", "online":false});
        assert_eq!(cell(&device, "status"), "正常");
        assert_eq!(cell(&device, "online"), "离线");
        let failed = json!({"enabled":true, "last_status":"fail", "last_latency_ms":3000});
        assert_eq!(cell(&failed, "last_status"), "不通");
        assert_eq!(cell(&failed, "last_latency_ms"), "—");
        assert_eq!(cell(&json!({"last_status":"unknown"}), "last_status"), "未检测");
    }

    #[test]
    fn display_units_and_special_status() {
        assert_eq!(bytes(1048576.0), "1.0 MiB");
        assert_eq!(cell(&json!({"status":-1}), "status"), "清理中");
        assert_eq!(cell(&json!({"status":"active"}), "status"), "active");
        let alert = json!({"triggered_at": 1797736812, "status": "resolved", "resolved_at": 0});
        assert_eq!(cell(&alert, "status"), "已恢复");
        assert_eq!(cell(&alert, "resolved_at"), "—");
    }
}

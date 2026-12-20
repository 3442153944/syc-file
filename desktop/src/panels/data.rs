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
            | "PersonalCenter"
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
        "System" => "/monitor/system",
        "Processes" => {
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
            params.insert("days", "1".into());
            "/monitor/history"
        }
        "Network" => "/monitor/network",
        "OperationLogs" => "/admin/logs",
        "PersonalCenter" | "DeviceManage" => "/devices",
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
        "EditProfile" | "QuickShareSettings" => {
            let client = ctx.client()?;
            let profile = response(client.post_empty("/user/verify").await?)?;
            let user = profile.get("user").unwrap_or(&profile);
            if !user.is_object() {
                return Err("未返回用户资料".into());
            }
            return Ok(Snapshot {
                records: vec![user.clone()],
                total: 1,
                metrics: vec![],
            });
        }
        _ => return Err("当前客户端暂未接入此页面".into()),
    };
    let client: ApiClient = ctx.client()?;
    let data = response(client.get(path, Some(&params)).await?)?;
    let records = match page {
        "Processes" => &data[0]["processes"],
        "Ports" => &data[0]["listening_ports"],
        "Connections" => &data[0]["port_connections"],
        "Alerts" => {
            metrics = vec![
                format!("近七天告警  {}", text(&data["total"])),
                format!("进行中  {}", text(&data["active_count"])),
            ];
            &data["list"]
        }
        "System" => {
            metrics = vec![
                format!(
                    "CPU  {:.1} %\n{} 核",
                    num(&data["cpu"]["used_percent"]),
                    text(&data["cpu"]["cores"])
                ),
                format!(
                    "内存  {:.1} %\n{} / {}",
                    num(&data["memory"]["used_percent"]),
                    bytes(num(&data["memory"]["used"])),
                    bytes(num(&data["memory"]["total"]))
                ),
                format!(
                    "{}\n{} 个进程",
                    text(&data["host"]["hostname"]),
                    text(&data["host"]["procs"])
                ),
            ];
            &data["disks"]
        }
        "Network" => {
            metrics = vec![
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
            ];
            &data["interfaces"]
        }
        "Mesh" => {
            metrics = vec![format!("服务地址  {}", text(&data["server_address"]))];
            &data["devices"]
        }
        "PersonalCenter" => {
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

/// 限制图表节点数量，分桶取峰值，保留短时尖峰。
pub fn history(records: &[Value], key: &str, cpu: bool) -> (Vec<f32>, f64) {
    let span = records.len().div_ceil(120).max(1);
    let mut samples: Vec<f64> = records
        .chunks(span)
        .map(|bucket| bucket.iter().map(|r| num(&r[key])).fold(0.0, f64::max))
        .collect();
    let peak = samples.iter().copied().fold(0.0, f64::max);
    let scale = if cpu { 100.0 } else { peak.max(1.0) };
    (
        samples
            .drain(..)
            .map(|v| (v / scale).clamp(0.0, 1.0) as f32)
            .collect(),
        peak,
    )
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
        "total" | "free" | "used" | "bytes_sent" | "bytes_recv" | "file_size" | "size" => {
            bytes(num(field))
        }
        "mem_bytes" | "mem_used" => bytes(num(field)),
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
    fn history_preserves_peaks_and_limits_bars() {
        let mut samples = vec![json!({"cpu":1}); 1500];
        samples[60] = json!({"cpu":99});
        let (bars, peak) = history(&samples, "cpu", true);
        assert!(bars.len() <= 120);
        assert_eq!(peak, 99.0);
        assert!(bars.contains(&0.99));
    }

    #[test]
    fn display_units_and_special_status() {
        assert_eq!(bytes(1048576.0), "1.0 MiB");
        assert_eq!(cell(&json!({"status":-1}), "status"), "清理中");
        assert_eq!(cell(&json!({"status":"active"}), "status"), "active");
    }
}

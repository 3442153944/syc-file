//! 首页并发加载各项指标。单个接口不可用时保留其余结果，不用零值代替未知数据。
use crate::{AppWindow, Context, Disk, Metric, Overview, table};
use serde_json::Value;
use slint::ComponentHandle;
use std::collections::HashMap;
use sys_core::client_core::api::{client::ApiClient, routes};

async fn read(api: &ApiClient, path: &str) -> Value {
    // 同步任务接口只有收到 page 才返回 total；下载历史仍使用 page_num。
    let args = HashMap::from([
        (
            if path == routes::SYNC_TASKS {
                "page"
            } else {
                "page_num"
            },
            "1".into(),
        ),
        ("page_size", "8".into()),
    ]);
    let query = matches!(path, routes::SYNC_TASKS | routes::FILE_DOWNLOAD_HISTORY).then_some(&args);
    let result = api
        .get::<Value>(path, query)
        .await
        .ok()
        .filter(|r| r.is_ok());
    match result {
        // Go 的空切片可能编码为 null，仅在接口明确成功时视为无冲突。
        Some(r) if path == routes::SYNC_CONFLICTS => r.data.unwrap_or(Value::Array(Vec::new())),
        Some(r) => r.data.unwrap_or(Value::Null),
        None => Value::Null,
    }
}
fn bytes(v: &Value) -> String {
    let Some(mut n) = v.as_f64() else {
        return "—".into();
    };
    for suffix in ["B", "KB", "MB", "GB", "TB"] {
        if n < 1024. || suffix == "TB" {
            return if suffix == "B" {
                format!("{n:.0} B")
            } else {
                format!("{n:.1} {suffix}")
            };
        }
        n /= 1024.;
    }
    unreachable!()
}
fn percent(v: &Value) -> String {
    v.as_f64().map(|v| format!("{v:.1}%")).unwrap_or("—".into())
}
fn stat(label: &str, value: String, hint: &str) -> Metric {
    Metric {
        label: label.into(),
        value: value.into(),
        hint: hint.into(),
    }
}
fn number(n: Option<u64>) -> String {
    n.map(|x| x.to_string()).unwrap_or_else(|| "—".into())
}
fn summary(label: &str, count: Option<u64>, active: &str, empty: &str) -> Metric {
    let hint = match count {
        Some(0) => empty,
        Some(_) => active,
        None => "暂无数据",
    };
    stat(label, number(count), hint)
}

fn status(value: &str) -> &str {
    match value {
        "completed" => "已完成",
        "failed" => "失败",
        "syncing" => "同步中",
        "downloading" => "下载中",
        "pending" => "等待中",
        "waiting_unlock" => "待解锁",
        "unconfirmed" => "待确认",
        "cancelled" | "canceled" => "已取消",
        "" => "—",
        other => other,
    }
}

// 服务端时间含年份、秒和时区。按完整时间排序后再截取月日与时分，避免跨年乱序。
fn short_time(value: &str) -> String {
    match (value.get(5..10), value.get(11..16)) {
        (Some(date), Some(time)) if date.contains('-') && time.contains(':') => format!("{date} {time}"),
        _ if value.is_empty() => "—".into(),
        _ => value.to_owned(),
    }
}

fn activity(o: &Overview<'_>, history: &Value, tasks: &Value) {
    let mut rows = Vec::new();
    for (src, op, field) in [
        (history, "下载", "download_status"),
        (tasks, "同步", "sync_status"),
    ] {
        for r in src["list"].as_array().into_iter().flatten() {
            let name = ["file_name", "relative_path", "file_path"]
                .iter()
                .find_map(|key| r[*key].as_str().filter(|name| !name.is_empty()))
                .unwrap_or("—");
            let state = r[field].as_str().or_else(|| r["status"].as_str()).unwrap_or("");
            rows.push(vec![
                name.to_owned(),
                op.to_owned(),
                bytes(&r["file_size"]),
                status(state).to_owned(),
                r["created_at"].as_str().unwrap_or("").to_owned(),
            ]);
        }
    }
    rows.sort_by(|a, b| b[4].cmp(&a[4]));
    for row in &mut rows {
        row[4] = short_time(&row[4]);
    }
    let filtered = |op: &str| {
        table::rows(rows.iter().filter(|r| r[1] == op).cloned().collect())
    };
    o.set_sync_rows(filtered("同步"));
    o.set_download_rows(filtered("下载"));
    o.set_activity(table::rows(rows));
}

pub fn reset(ui: &AppWindow) {
    let o = ui.global::<Overview>();
    o.set_cores("—".into());
    o.set_memory_size("—".into());
    o.set_sync_rows(Default::default());
    o.set_download_rows(Default::default());
    o.set_cpu("—".into());
    o.set_memory("—".into());
    o.set_disks(Default::default());
    o.set_activity(Default::default());
    o.set_metrics(crate::model(
        ["我的存储", "在线设备", "同步任务", "待处理冲突"]
            .map(|k| stat(k, "—".into(), ""))
            .to_vec(),
    ));
    o.set_state("加载中…".into());
}
pub fn refresh(ui: &AppWindow, ctx: &Context) {
    let Ok(api) = ctx.client() else { return };
    reset(ui);
    let weak = ui.as_weak();
    let session = ctx.clone();
    let generation = ctx.generation();
    ctx.handle.spawn(async move {
        let (quota, system, net, tasks, conflicts, history) = tokio::join!(
            read(&api, "/storage/mine"),
            read(&api, "/monitor/system"),
            read(&api, "/monitor/network"),
            read(&api, routes::SYNC_TASKS),
            read(&api, routes::SYNC_CONFLICTS),
            read(&api, routes::FILE_DOWNLOAD_HISTORY)
        );
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if session.generation() != generation || ui.get_page() != "Dashboard" {
                return;
            }
            let o = ui.global::<Overview>();
            let missing = [&quota, &system, &net, &tasks, &conflicts, &history]
                .iter()
                .filter(|v| v.is_null())
                .count();
            o.set_state(if missing == 0 {
                "服务运行正常".into()
            } else {
                format!("有 {missing} 项数据暂不可用").into()
            });
            let cfg = &quota["config"];
            // 与原首页一致，只统计最近任务中正在同步或排队的记录。
            let count = match tasks["list"].as_array() {
                Some(list) => Some(list.iter().filter(|task| {
                    matches!(task["sync_status"].as_str(), Some("syncing" | "pending"))
                }).count() as u64),
                None if tasks["total"] == 0 => Some(0),
                None => None,
            };
            let hint = match cfg["total_quota"].as_u64() {
                Some(0) => "不限配额".to_owned(),
                Some(_) => format!("总配额 {}", bytes(&cfg["total_quota"])),
                None => "暂无配额数据".to_owned(),
            };
            o.set_metrics(crate::model(vec![
                stat("我的存储", bytes(&cfg["used_quota"]), &hint),
                summary("在线设备", net["online_devices"].as_u64(), "设备连接正常", "暂无在线设备"),
                summary("同步任务", count, "任务进行中", "暂无进行中的任务"),
                summary("待处理冲突", conflicts.as_array().map(|a| a.len() as u64), "需要人工选择保留哪一份", "暂无冲突"),
            ]));
            let cores = system["cpu"]["cores"].as_u64()
                .map(|n| format!("{n} 逻辑核心"))
                .unwrap_or_else(|| "—".into());
            o.set_cores(cores.into());
            let memory = &system["memory"];
            if memory["used"].is_number() && memory["total"].is_number() {
                o.set_memory_size(format!("{} / {}", bytes(&memory["used"]), bytes(&memory["total"])).into());
            }
            o.set_cpu(percent(&system["cpu"]["used_percent"]).into());
            o.set_memory(percent(&system["memory"]["used_percent"]).into());
            o.set_disks(crate::model(
                system["disks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(4)
                    .map(|d| Disk {
                        name: d["path"].as_str().unwrap_or("—").into(),
                        caption: format!(
                            "{} / {}  {}",
                            bytes(&d["free"]),
                            bytes(&d["total"]),
                            percent(&d["used_percent"])
                        )
                        .into(),
                        percentage: d["used_percent"].as_f64().unwrap_or_default() as f32,
                    })
                    .collect::<Vec<_>>(),
            ));
            activity(&o, &history, &tasks);
        });
    });
}

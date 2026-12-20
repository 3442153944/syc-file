//! 首页并发加载各项指标。单个接口不可用时保留其余结果，不用零值代替未知数据。
use crate::{AppWindow, Context, Disk, Metric, Overview, table};
use serde_json::Value;
use slint::ComponentHandle;
use std::collections::HashMap;
use sys_core::client_core::api::{
    client::ApiClient,
    file::{api::get_download_history, params::DownloadHistoryParams},
    routes,
};

async fn read(api: &ApiClient, path: &str) -> Value {
    let args = HashMap::from([("page", "1".into()), ("page_size", "8".into())]);
    let query = (path == routes::SYNC_TASKS).then_some(&args);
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

// 下载历史与传输列表共用 POST 接口。首页只需要最近五条记录。
async fn recent_downloads(api: &ApiClient) -> Value {
    get_download_history(
        api,
        DownloadHistoryParams {
            page_num: 1,
            page_size: 5,
        },
    )
    .await
    .ok()
    .filter(|r| r.is_ok())
    .and_then(|r| r.data)
    .and_then(|data| serde_json::to_value(data).ok())
    .unwrap_or(Value::Null)
}

// 监控链路有有效快照即可确认在线，配额、任务和历史的失败只影响各自的区块。
fn service_state(system: &Value, network: &Value) -> &'static str {
    if system.is_object() || network.is_object() {
        "服务运行正常"
    } else {
        "服务未连接"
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
fn summary(label: &str, count: Option<u64>) -> Metric {
    stat(label, number(count), "")
}

// 排序后再缩短时间，概览只保留本地月日与时分。
fn short_time(value: &str) -> String {
    let local = crate::time_format::local(value);
    local.get(5..16).unwrap_or(&local).to_owned()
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
            let state = r[field]
                .as_str()
                .or_else(|| r["status"].as_str())
                .unwrap_or("");
            rows.push(vec![
                name.to_owned(),
                op.to_owned(),
                bytes(&r["file_size"]),
                crate::library::labels::status(state).to_owned(),
                r["created_at"].as_str().unwrap_or("").to_owned(),
            ]);
        }
    }
    rows.sort_by(|a, b| b[4].cmp(&a[4]));
    for row in &mut rows {
        row[4] = short_time(&row[4]);
    }
    let filtered = |op: &str| table::rows(rows.iter().filter(|r| r[1] == op).cloned().collect());
    o.set_sync_rows(filtered("同步"));
    o.set_download_rows(filtered("下载"));
    o.set_activity(table::rows(rows));
}

const MAX_POINTS: usize = 60;

// 历史快照按从旧到新排列，尾部保留最新读数，缺失值跳过。
fn trend(history: &Value, key: &str) -> Vec<f32> {
    let mut values: Vec<_> = history
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .filter_map(|row| row[key].as_f64())
        .take(MAX_POINTS)
        .map(|v| (v / 100.).clamp(0., 1.) as f32)
        .collect();
    values.reverse();
    values
}

fn append(samples: slint::ModelRc<f32>, point: &Value) -> slint::ModelRc<f32> {
    use slint::Model;
    let Some(v) = point.as_f64() else {
        return samples;
    };
    let skip = samples.row_count().saturating_sub(MAX_POINTS - 1);
    let mut tail: Vec<_> = samples.iter().skip(skip).collect();
    tail.push((v / 100.).clamp(0., 1.) as f32);
    crate::model(tail)
}

fn apply_system(o: &Overview<'_>, system: &Value) {
    if system.is_null() {
        return;
    }
    o.set_cpu_trend(append(o.get_cpu_trend(), &system["cpu"]["used_percent"]));
    o.set_memory_trend(append(
        o.get_memory_trend(),
        &system["memory"]["used_percent"],
    ));
    let cores = system["cpu"]["cores"]
        .as_u64()
        .map(|n| format!("{n} 逻辑核心"))
        .unwrap_or_else(|| "—".into());
    o.set_cores(cores.into());
    let memory = &system["memory"];
    if memory["used"].is_number() && memory["total"].is_number() {
        o.set_memory_size(
            format!("{} / {}", bytes(&memory["used"]), bytes(&memory["total"])).into(),
        );
    }
    o.set_cpu(percent(&system["cpu"]["used_percent"]).into());
    o.set_memory(percent(&system["memory"]["used_percent"]).into());
    o.set_disks(crate::model(
        system["disks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| Disk {
                name: d["path"].as_str().unwrap_or("—").into(),
                caption: format!("{} / {}", bytes(&d["free"]), bytes(&d["total"])).into(),
                usage: d["used_percent"]
                    .as_f64()
                    .map(|n| format!("{n:.0}%"))
                    .unwrap_or_else(|| "—".into())
                    .into(),
                percentage: d["used_percent"].as_f64().unwrap_or_default() as f32,
            })
            .collect::<Vec<_>>(),
    ));
}

// 首屏仍读一次 HTTP。推送正常时只消费已订阅的快照，断流后定时器再接管。
pub(crate) fn on_monitor(ui: &AppWindow, content: &Value) {
    use slint::Model;
    if !ui.get_logged_in() { return; }
    if ui.get_page() != "Dashboard" {
        crate::panels::on_monitor(ui, content);
        return;
    }
    let o = ui.global::<Overview>();
    o.set_state("服务运行正常".into());
    if content["system"].is_object() {
        apply_system(&o, &content["system"]);
    }
    if let Some(count) = content["network"]["online_devices"].as_u64() {
        let metrics = o.get_metrics();
        if metrics.row_count() > 1 {
            metrics.set_row_data(1, summary("在线设备", Some(count)));
        }
    }
}

fn sample(ui: &AppWindow, ctx: &Context) {
    if crate::websocket::monitor_live() { return; }
    let Ok(api) = ctx.client() else { return };
    let o = ui.global::<Overview>();
    if o.get_sampling() || ui.get_page() != "Dashboard" {
        return;
    }
    o.set_sampling(true);
    let revision = o.get_revision();
    let weak = ui.as_weak();
    ctx.handle.spawn(async move {
        let system = read(&api, "/monitor/system").await;
        let network = if system.is_object() {
            Value::Null
        } else {
            read(&api, "/monitor/network").await
        };
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let o = ui.global::<Overview>();
            if o.get_revision() == revision && ui.get_page() == "Dashboard" {
                o.set_sampling(false);
                if !crate::websocket::monitor_live() {
                    o.set_state(service_state(&system, &network).into());
                    apply_system(&o, &system);
                }
            }
        });
    });
}

pub fn reset(ui: &AppWindow) {
    let o = ui.global::<Overview>();
    o.set_revision(o.get_revision().wrapping_add(1));
    o.set_sampling(false);
    o.set_cpu_trend(Default::default());
    o.set_memory_trend(Default::default());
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
    let o = ui.global::<Overview>();
    let revision = o.get_revision();
    o.set_sampling(true);
    let weak = ui.as_weak();
    let observer = ctx.clone();
    o.on_sample(move || {
        if let Some(ui) = weak.upgrade() {
            sample(&ui, &observer);
        }
    });
    let weak = ui.as_weak();
    let session = ctx.clone();
    let generation = ctx.generation();
    ctx.handle.spawn(async move {
        let args = HashMap::from([("days", "1".to_string())]);
        let (quota, system, net, tasks, conflicts, history, points) = tokio::join!(
            read(&api, "/storage/mine"),
            read(&api, "/monitor/system"),
            read(&api, "/monitor/network"),
            read(&api, routes::SYNC_TASKS),
            read(&api, routes::SYNC_CONFLICTS),
            recent_downloads(&api),
            api.get::<Value>("/monitor/history", Some(&args))
        );
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if session.generation() != generation || ui.get_page() != "Dashboard" {
                return;
            }
            let o = ui.global::<Overview>();
            if o.get_revision() != revision {
                return;
            }
            o.set_sampling(false);
            if let Some(points) = points.ok().filter(|r| r.is_ok()).and_then(|r| r.data) {
                o.set_cpu_trend(crate::model(trend(&points, "cpu")));
                o.set_memory_trend(crate::model(trend(&points, "mem")));
            }
            o.set_state(if crate::websocket::connected() {
                "服务运行正常".into()
            } else {
                service_state(&system, &net).into()
            });
            if history.is_null() {
                crate::panels::log("概览", "加载下载历史", false);
            }
            let cfg = &quota["config"];
            // 与原首页一致，只统计最近任务中正在同步或排队的记录。
            let count = match tasks["list"].as_array() {
                Some(list) => Some(
                    list.iter()
                        .filter(|task| {
                            matches!(task["sync_status"].as_str(), Some("syncing" | "pending"))
                        })
                        .count() as u64,
                ),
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
                summary("在线设备", net["online_devices"].as_u64()),
                summary("同步任务", count),
                summary("待处理冲突", conflicts.as_array().map(|a| a.len() as u64)),
            ]));
            apply_system(&o, &system);
            activity(&o, &history, &tasks);
        });
    });
}

#[test]
fn service_status_follows_monitor_connectivity() {
    let system = serde_json::json!({"cpu":{"used_percent":16.5}});
    let network = serde_json::json!({"online_devices":1});
    assert_eq!(service_state(&system, &network), "服务运行正常");
    assert_eq!(service_state(&system, &Value::Null), "服务运行正常");
    assert_eq!(service_state(&Value::Null, &network), "服务运行正常");
    assert_eq!(service_state(&Value::Null, &Value::Null), "服务未连接");
}

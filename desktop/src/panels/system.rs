//! 系统状态独立采样。切换维度只更新下半区，避免重复下载整段历史。
use super::{data, plot};
use crate::{AppWindow, Context, PanelsBridge, PlotBridge, SystemBridge, Volume};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model};
use std::collections::HashMap;

pub fn install(ui: &AppWindow, ctx: Context) {
    let weak = ui.as_weak();
    let observer = ctx.clone();
    ui.global::<SystemBridge>().on_sample(move || {
        if let Some(ui) = weak.upgrade() {
            sample(&ui, &observer);
        }
    });
    let weak = ui.as_weak();
    let observer = ctx.clone();
    ui.global::<SystemBridge>().on_all_processes(move || {
        if let Some(ui) = weak.upgrade() {
            ui.global::<PanelsBridge>().set_selected(-1);
            ui.global::<PanelsBridge>().set_detail("".into());
            processes(&ui, &observer, "");
        }
    });
    let weak = ui.as_weak();
    ui.global::<PlotBridge>().on_range_changed(move |days| {
        let Some(ui) = weak.upgrade() else { return };
        if !matches!(days, 1 | 3 | 7 | 30) {
            return;
        }
        let b = ui.global::<PanelsBridge>();
        ui.global::<PlotBridge>().set_days(days);
        match b.get_current().as_str() {
            "Processes" => processes(&ui, &ctx, &ui.global::<SystemBridge>().get_process_name()),
            "CpuHistory" | "NetHistory" => {
                // 允许快速切换区间，run 的修订号负责丢弃先前请求。
                b.set_busy(false);
                plot::clear(&ui);
                super::run(&ui, &ctx, "刷新");
            }
            _ => {}
        }
    });
}

pub fn enter(ui: &AppWindow, ctx: &Context, page: &str) {
    let b = ui.global::<SystemBridge>();
    b.set_process_revision(b.get_process_revision().wrapping_add(1));
    b.set_process_name("".into());
    super::stack::clear(ui);
    b.set_process_status("".into());
    let plot = ui.global::<PlotBridge>();
    plot.set_days(1);
    plot.set_percent(page != "NetHistory");
    if page == "System" || ui.get_page() != "System" || page.is_empty() {
        b.set_revision(b.get_revision().wrapping_add(1));
        b.set_busy(false);
        b.set_host(Default::default());
        b.set_volumes(Default::default());
        b.set_cores(Default::default());
        b.set_status("".into());
    }
    if page == "System" {
        sample(ui, ctx);
    } else if page == "Processes" {
        processes(ui, ctx, "");
    }
}

fn sample(ui: &AppWindow, ctx: &Context) {
    let b = ui.global::<SystemBridge>();
    if crate::websocket::monitor_live() && b.get_host().row_count() > 0 {
        b.set_live(true);
        return;
    }
    b.set_live(false);
    if b.get_busy() || ui.get_page() != "System" {
        return;
    }
    let Ok(api) = ctx.client() else { return };
    b.set_busy(true);
    let revision = b.get_revision();
    let weak = ui.as_weak();
    ctx.handle.spawn(async move {
        let result = api
            .get::<Value>("/monitor/system", None)
            .await
            .and_then(data::response);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let b = ui.global::<SystemBridge>();
            if revision != b.get_revision() || ui.get_page() != "System" {
                return;
            }
            b.set_busy(false);
            if b.get_live() { return; }
            match result {
                Ok(v) if v["cpu"].is_object() => publish(&ui, &v),
                _ => b.set_status("系统状态暂不可用".into()),
            }
        });
    });
}

fn capacity(v: &Value, used: &str, total: &str) -> String {
    let size = |k: &str| v[k].as_f64().map(data::bytes).unwrap_or_else(|| "—".into());
    format!("{} / {}", size(used), size(total))
}

pub fn publish(ui: &AppWindow, value: &Value) {
    let b = ui.global::<SystemBridge>();
    let percent = |v: &Value| {
        v["used_percent"]
            .as_f64()
            .unwrap_or_default()
            .clamp(0., 100.) as f32
    };
    let (cpu, mem, host) = (&value["cpu"], &value["memory"], &value["host"]);
    b.set_cpu(
        format!(
            "{} · {} 核",
            data::text(&cpu["model_name"]),
            data::text(&cpu["cores"])
        )
        .into(),
    );
    b.set_cpu_usage(percent(cpu));
    b.set_cores(crate::model(
        cpu["per_core"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_f64)
            .map(|n| n.clamp(0., 100.) as f32)
            .collect(),
    ));
    let loads = ["load1", "load5", "load15"]
        .iter()
        .filter_map(|k| cpu[*k].as_f64())
        .map(|n| format!("{n:.2}"))
        .collect::<Vec<_>>();
    b.set_load(if loads.is_empty() {
        "".into()
    } else {
        format!("负载 {}", loads.join(" / ")).into()
    });
    b.set_memory_usage(percent(mem));
    b.set_memory(capacity(mem, "used", "total").into());
    b.set_swap(if mem["swap_total"].as_u64().unwrap_or_default() > 0 {
        format!("交换区 {}", capacity(mem, "swap_used", "swap_total")).into()
    } else {
        "".into()
    });
    let platform = host["platform"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| host["os"].as_str())
        .unwrap_or("—");
    let uptime = host["uptime_seconds"]
        .as_u64()
        .map(|s| format!("{} 天 {} 小时", s / 86400, s / 3600 % 24));
    b.set_host(super::strings([
        data::text(&host["hostname"]),
        format!(
            "{} {}",
            platform,
            host["platform_version"].as_str().unwrap_or("")
        ),
        uptime.unwrap_or_else(|| "—".into()),
        data::text(&host["procs"]),
    ]));
    b.set_volumes(crate::model(
        value["disks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| Volume {
                title: format!("{}  {}", data::text(&d["path"]), data::text(&d["fstype"])).into(),
                capacity: capacity(d, "used", "total").into(),
                percent: percent(d),
            })
            .collect(),
    ));
    b.set_status("".into());
}

// 列表按最新一帧刷新；曲线单独拉取，按进程名合并同名实例，跨重启不依赖 PID。
pub fn processes(ui: &AppWindow, ctx: &Context, name: &str) {
    let Ok(api) = ctx.client() else { return };
    let b = ui.global::<SystemBridge>();
    b.set_process_name(name.into());
    if name.is_empty() {
        let historical = !b.get_snapshot().is_empty();
        super::stack::clear(ui);
        if historical {
            super::run(ui, ctx, "刷新");
        }
    }
    b.set_process_status("正在读取进程历史…".into());
    plot::clear(ui);
    let revision = b.get_process_revision().wrapping_add(1);
    b.set_process_revision(revision);
    let days = ui.global::<PlotBridge>().get_days();
    let name = name.to_owned();
    let weak = ui.as_weak();
    ctx.handle.spawn(async move {
        let mut args = HashMap::from([("days", days.to_string())]);
        if !name.is_empty() {
            args.insert("name", name.clone());
        }
        let result = api
            .get::<Value>("/monitor/processes", Some(&args))
            .await
            .and_then(data::response)
            .map(|v| process_points(v, &name));
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let b = ui.global::<SystemBridge>();
            if revision != b.get_process_revision() {
                return;
            }
            match result {
                Ok(points) => {
                    b.set_process_status("".into());
                    plot::show(&ui, &points, true);
                }
                Err(_) => b.set_process_status("进程历史暂不可用".into()),
            }
        });
    });
}

fn process_points(mut frames: Value, name: &str) -> Vec<Value> {
    // 明细比折线本身大得多；在后台按 CPU、内存峰值保留整帧，避免把数万帧带入界面线程。
    let mut points: Vec<Value> = frames
        .as_array_mut()
        .into_iter()
        .flatten()
        .filter_map(|frame| {
            let rows = frame["processes"].as_array()?;
            let mut cpu = 0.;
            let mut mem = 0.;
            for p in rows.iter().filter(|p| name.is_empty() || p["name"] == name) {
                cpu += p["cpu_percent"].as_f64().unwrap_or_default();
                mem += p["mem_percent"].as_f64().unwrap_or_default();
            }
            let mut point = json!({"t":frame["t"], "cpu":cpu, "mem":mem});
            if name.is_empty() {
                point["rows"] = frame["processes"].take();
            }
            Some(point)
        })
        .collect();
    if !name.is_empty() || points.len() <= 960 {
        return points;
    }
    points.sort_unstable_by_key(|p| p["t"].as_i64());
    let span = points.len().div_ceil(479);
    let mut keep = vec![0, points.len() - 1];
    for (index, bucket) in points.chunks(span).enumerate() {
        for key in ["cpu", "mem"] {
            let score = |p: &Value| p[key].as_f64().unwrap_or_default();
            if let Some((j, _)) = bucket
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| score(a).total_cmp(&score(b)))
            {
                keep.push(index * span + j);
            }
        }
    }
    keep.sort_unstable();
    keep.dedup();
    keep.into_iter().map(|i| points[i].take()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_history_groups_instances_by_name() {
        let frames = json!([{"t":100,"processes":[
            {"name":"a","pid":1,"cpu_percent":1.5,"mem_percent":2.0},
            {"name":"a","pid":2,"cpu_percent":2.5,"mem_percent":3.0},
            {"name":"b","pid":3,"cpu_percent":6.0,"mem_percent":4.0}
        ]}]);
        assert_eq!(
            process_points(frames.clone(), "a"),
            vec![json!({"t":100,"cpu":4.0,"mem":5.0})]
        );
        assert_eq!(process_points(frames, "")[0]["cpu"], 10.0);
    }
}

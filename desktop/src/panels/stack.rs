//! 进程趋势与折线共享降采样时间轴，点击图表时取同一时刻的进程快照。
use super::{data::Snapshot, render, strings};
use crate::{AppWindow, PanelsBridge, ProcessLayer, SystemBridge, model};
use serde_json::Value;
use slint::ComponentHandle;
use std::collections::BTreeMap;

pub fn clear(ui: &AppWindow) {
    let b = ui.global::<SystemBridge>();
    b.set_cpu_layers(Default::default());
    b.set_memory_layers(Default::default());
    b.set_snapshot("".into());
    b.on_pick_snapshot(|_| {});
}

pub fn publish(ui: &AppWindow, records: &[Value], times: &[i64], scale: f64) {
    let b = ui.global::<SystemBridge>();
    let frames: BTreeMap<_, _> = records
        .iter()
        .filter_map(|r| Some((r["t"].as_i64()?, r["rows"].as_array()?)))
        .collect();
    let rows: Vec<_> = times
        .iter()
        .filter_map(|t| frames.get(t).copied())
        .collect();
    if rows.is_empty() || rows.len() != times.len() {
        return;
    }
    b.set_cpu_layers(model(layers(&rows, scale, "cpu_percent")));
    b.set_memory_layers(model(layers(&rows, scale, "mem_percent")));
    let snapshots: Vec<_> = times
        .iter()
        .zip(rows)
        .map(|(t, rows)| (*t, rows.clone()))
        .collect();
    let weak = ui.as_weak();
    b.on_pick_snapshot(move |index| {
        let Some(ui) = weak.upgrade() else { return };
        let Some((t, records)) = snapshots.get(index as usize) else {
            return;
        };
        let panel = ui.global::<PanelsBridge>();
        if panel.get_busy() || panel.get_current() != "Processes" {
            return;
        }
        ui.global::<SystemBridge>()
            .set_snapshot(crate::time_format::local(&t.to_string()).into());
        render(
            &ui,
            "Processes",
            1,
            &panel.get_keyword(),
            Snapshot {
                total: records.len() as i32,
                records: records.clone(),
                metrics: vec![],
            },
        );
    });
}

fn layers(rows: &[&Vec<Value>], scale: f64, key: &str) -> Vec<ProcessLayer> {
    let mut peaks = BTreeMap::<&str, f64>::new();
    let frames: Vec<_> = rows
        .iter()
        .map(|frame| {
            let mut values = BTreeMap::<&str, f64>::new();
            for row in frame.iter() {
                let name = row["name"].as_str().unwrap_or("未知进程");
                *values.entry(name).or_default() += row[key].as_f64().unwrap_or_default().max(0.);
            }
            for (&name, &v) in &values {
                let peak = peaks.entry(name).or_default();
                *peak = peak.max(v);
            }
            values
        })
        .collect();
    let mut names: Vec<_> = peaks.into_iter().collect();
    names.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut base = vec![0.; frames.len()];
    (0..names.len().min(7))
        .map(|i| {
            let rest = i == 6 && names.len() > 7;
            let name = if rest { "其他" } else { names[i].0 };
            let mut heights = Vec::with_capacity(frames.len());
            let mut labels = vec![];
            for (j, frame) in frames.iter().enumerate() {
                let v = if rest {
                    frame.values().sum::<f64>() - base[j]
                } else {
                    frame.get(name).copied().unwrap_or_default()
                }
                .max(0.);
                base[j] += v;
                labels.push(format!("{v:.1}%"));
                heights.push((base[j] / scale).clamp(0., 1.) as f32);
            }
            ProcessLayer {
                title: name.into(),
                heights: model(heights),
                labels: strings(labels),
            }
        })
        .collect()
}

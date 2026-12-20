//! 只在数据变化时更新图表模型，悬停时按时间二分查找。
mod raster;
use crate::{AppWindow, PlotBridge, PlotPoint, model};
use chrono::{DateTime, Local, Utc};
use serde_json::Value;
use slint::ComponentHandle;

#[derive(Clone, Copy)]
struct Sample {
    time: i64,
    values: [f64; 2],
}

// 两条曲线使用相同的时间点。每桶保留两个指标各自的高低点，不拼接不同时间的值。
fn simplify(rows: &[Sample]) -> Vec<Sample> {
    if rows.len() <= 960 {
        return rows.to_vec();
    }
    let mut result = Vec::with_capacity(962);
    result.push(rows[0]);
    for bucket in rows[1..rows.len() - 1].chunks(rows.len().div_ceil(240)) {
        let mut index = [0; 4];
        for (i, sample) in bucket.iter().enumerate() {
            for k in 0..2 {
                if sample.values[k] < bucket[index[k]].values[k] {
                    index[k] = i;
                }
                if sample.values[k] > bucket[index[k + 2]].values[k] {
                    index[k + 2] = i;
                }
            }
        }
        index.sort_unstable();
        for i in index {
            if result.last().is_some_and(|v| v.time != bucket[i].time) {
                result.push(bucket[i]);
            }
        }
    }
    result.push(rows[rows.len() - 1]);
    result
}

fn date(time: i64, pattern: &str) -> String {
    DateTime::<Utc>::from_timestamp_secs(time)
        .map(|dt| dt.with_timezone(&Local).format(pattern).to_string())
        .unwrap_or_default()
}

pub(super) fn clear(ui: &AppWindow) {
    let plot = ui.global::<PlotBridge>();
    plot.set_points(Default::default());
    plot.set_times(Default::default());
    plot.set_levels(Default::default());
    plot.on_nearest(|_| 0);
}

pub(crate) fn show(ui: &AppWindow, records: &[Value], cpu: bool) {
    let plot = ui.global::<PlotBridge>();
    plot.set_percent(cpu);
    plot.on_raster(raster::draw);
    let [a, b] = if cpu {
        ["cpu", "mem"]
    } else {
        ["send_rate", "recv_rate"]
    };
    let mut rows: Vec<_> = records
        .iter()
        .filter_map(|r| {
            let time = r["t"].as_i64()?;
            DateTime::<Utc>::from_timestamp_secs(time)?;
            Some(Sample {
                time,
                values: [r[a].as_f64()?.max(0.), r[b].as_f64()?.max(0.)],
            })
        })
        .collect();
    if rows.is_empty() {
        clear(ui);
        return;
    }
    rows.sort_unstable_by_key(|r| r.time);
    rows.dedup_by_key(|r| r.time);
    let rows = simplify(&rows);
    let start = rows[0].time;
    let span = rows[rows.len() - 1].time - start;
    let peak = rows.iter().flat_map(|v| v.values).fold(1.0_f64, f64::max);
    let scale = if cpu {
        100. * (peak / 100.).ceil()
    } else {
        peak
    };
    if records.iter().any(|r| r["rows"].is_array()) {
        let times = rows.iter().map(|r| r.time).collect::<Vec<_>>();
        super::stack::publish(ui, records, &times, scale);
    }
    let label = |v: f64| {
        if cpu {
            format!("{v:.1}%")
        } else {
            format!("{}/s", super::data::bytes(v))
        }
    };
    let mut positions = Vec::with_capacity(rows.len());
    let mut points = Vec::with_capacity(rows.len());
    for r in rows {
        let x = (r.time - start) as f32 / span.max(1) as f32;
        let heights = r.values.map(|v| (v / scale) as f32);
        positions.push(x);
        points.push(PlotPoint {
            x,
            first: heights[0],
            second: heights[1],
            stamp: date(r.time, "%Y-%m-%d %H:%M:%S").into(),
            first_label: label(r.values[0]).into(),
            second_label: label(r.values[1]).into(),
        });
    }
    let pattern = if span >= 86400 {
        "%m-%d %H:%M"
    } else {
        "%H:%M"
    };
    plot.set_times(super::strings(
        (0..=8).map(|i| date(start + span * i / 8, pattern)),
    ));
    plot.set_levels(super::strings((0..=5).map(|i| {
        let v = scale * (5 - i) as f64 / 5.;
        if cpu { format!("{v:.0}%") } else { label(v) }
    })));
    plot.on_nearest(move |x| {
        let i = positions
            .partition_point(|&p| p < x)
            .min(positions.len() - 1);
        if i > 0 && x - positions[i - 1] < positions[i] - x {
            (i - 1) as i32
        } else {
            i as i32
        }
    });
    plot.set_points(model(points));
}

#[test]
fn downsampling_preserves_peak_times_and_pairs() {
    let mut points: Vec<_> = (0..43_200)
        .map(|time| Sample {
            time,
            values: [10., 12.],
        })
        .collect();
    points[602].values[0] = 99.;
    points[603].values[1] = 95.;
    let reduced = simplify(&points);
    assert!(reduced.len() <= 962);
    assert_eq!(reduced.first().unwrap().time, 0);
    assert_eq!(reduced.last().unwrap().time, 43_199);
    assert!(reduced.windows(2).all(|w| w[0].time < w[1].time));
    assert!(
        reduced
            .iter()
            .any(|s| s.time == 602 && s.values == [99., 12.])
    );
    assert!(
        reduced
            .iter()
            .any(|s| s.time == 603 && s.values == [10., 95.])
    );
}

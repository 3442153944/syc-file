use super::Client;
use crate::net_core::upload_planner as planner;
use std::collections::HashMap;
use std::time::Duration;

#[derive(Default)]
pub(super) struct NodeStat {
    pub(super) dispatched: u64,
    pub(super) ok: u64,
    pub(super) failed: u64,
    pub(super) slow: u64,
    pub(super) bytes: u64,
    pub(super) active_ms: u64,
    pub(super) last_error: String,
}

/// 传输结束后的实绩汇总：整体吞吐、每节点成功/失败/慢片/均速、最终离线或未参与的节点。
pub(super) fn log_transfer_summary(
    client: &Client,
    pool: &[planner::PlannerNodeConfig],
    windows: &[(String, usize)],
    stats: &HashMap<String, NodeStat>,
    probe_rtt: &HashMap<String, u64>,
    probe_bps: &HashMap<String, f64>,
    probe_backend: &HashMap<String, String>,
    main_backend: &str,
    elapsed: Duration,
    quick: bool,
) {
    let secs = elapsed.as_secs_f64().max(0.001);
    let sent: u64 = stats.values().map(|s| s.bytes).sum();
    let ok_chunks: u64 = stats.values().map(|s| s.ok).sum();
    let failed: u64 = stats.values().map(|s| s.failed).sum();
    let used = stats.values().filter(|s| s.ok > 0).count();
    client.info(
        "upload",
        format!(
            "[upload] 汇总: 模式={} 传输耗时={:.1}s 实传={} 均速={} 成功={}片 失败={} 使用节点={}/{}",
            if quick { "快传" } else { "同步" },
            secs,
            fmt_bytes(sent),
            fmt_bps(sent as f64 / secs),
            ok_chunks,
            failed,
            used,
            pool.len()
        ),
    );
    let mut offline: Vec<String> = Vec::new();
    let reason_for = |id: &str| -> String {
        if let Some(nb) = probe_backend.get(id) {
            if !main_backend.is_empty() && nb != main_backend {
                format!("后端不一致:{}", nb)
            } else if probe_bps.contains_key(id) {
                "已测未入池".to_string()
            } else {
                "吞吐探测未完成".to_string()
            }
        } else if probe_rtt.contains_key(id) {
            "吞吐探测未完成".to_string()
        } else {
            "未探测".to_string()
        }
    };
    for n in pool {
        let w = windows
            .iter()
            .find(|(id, _)| id == &n.id)
            .map(|(_, w)| *w)
            .unwrap_or(0);
        let Some(s) = stats.get(&n.id) else {
            if w == 0 {
                offline.push(format!("{}({})", n.id, reason_for(&n.id)));
            }
            continue;
        };
        let speed = if s.active_ms > 0 {
            fmt_bps(s.bytes as f64 / (s.active_ms as f64 / 1000.0))
        } else {
            "-".to_string()
        };
        client.info(
            "upload",
            format!(
                "[upload] 节点实绩 node={} 窗口={} 派发={} 成功={}片/{} 失败={} 慢片={} 均速={}{}",
                n.id,
                w,
                s.dispatched,
                s.ok,
                fmt_bytes(s.bytes),
                s.failed,
                s.slow,
                speed,
                if s.last_error.is_empty() {
                    String::new()
                } else {
                    format!(" 最后错误={}", s.last_error)
                }
            ),
        );
        if w == 0 {
            offline.push(format!(
                "{}({})",
                n.id,
                if s.failed > 0 {
                    "失败".to_string()
                } else {
                    reason_for(&n.id)
                }
            ));
        }
    }
    if !offline.is_empty() {
        client.warn(
            "upload",
            format!("[upload] 最终离线/未参与节点: {}", offline.join(", ")),
        );
    }
}

/// 传输开始前的规划日志：节点池、主节点、段长策略及复用的新鲜样本。
pub(super) fn log_plan_start(
    client: &Client,
    pool: &[planner::PlannerNodeConfig],
    state: &planner::PersistedState,
    main_node: &str,
    total: u64,
    quick: bool,
) {
    let now = now_ms();
    let fresh_ids: Vec<String> = state
        .nodes
        .iter()
        .filter(|n| now - n.measured_at_ms <= planner::STATE_FRESH_MS)
        .map(|n| n.id.clone())
        .collect();
    let pool_desc: Vec<String> = pool
        .iter()
        .map(|n| match &n.parent {
            Some(p) => format!("{}({}←{})", n.id, n.url, p),
            None => format!("{}({})", n.id, n.url),
        })
        .collect();
    client.info(
        "upload",
        format!(
            "[upload] 规划: 模式={} 主节点={} 段长=64KB~8MB（按链路自适应） 大小={} 节点池[{}] 新鲜样本[{}]",
            if quick { "快传" } else { "同步" },
            main_node,
            fmt_bytes(total),
            if pool_desc.is_empty() {
                "-".to_string()
            } else {
                pool_desc.join(", ")
            },
            if fresh_ids.is_empty() {
                "-".to_string()
            } else {
                fresh_ids.join(",")
            },
        ),
    );
    if pool.len() < 2 {
        client.warn(
            "upload",
            format!(
                "[upload] 节点池只有 {} 个节点，本次上传为单链路（多路径需 ≥2 个节点）",
                pool.len()
            ),
        );
    }
}

pub(super) fn log_initial_windows(client: &Client, p: &planner::Planner) {
    let w: Vec<String> = p
        .windows()
        .into_iter()
        .map(|(id, n)| format!("{}={}", id, n))
        .collect();
    client.info("upload", format!("[upload] 初始窗口: {}", w.join(" ")));
}

pub(super) fn persist_planner_state(client: &Client, p: &planner::Planner) {
    client.host().save_planner_state(p.export_state());
}

pub(super) fn fmt_bps(bps: f64) -> String {
    if bps >= 1_000_000.0 {
        format!("{:.1}MB/s", bps / 1_000_000.0)
    } else if bps >= 1_000.0 {
        format!("{:.0}KB/s", bps / 1_000.0)
    } else {
        format!("{:.0}B/s", bps)
    }
}

pub(super) fn fmt_bytes(n: u64) -> String {
    let f = n as f64;
    if f >= 1e9 {
        format!("{:.1}GB", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.1}MB", f / 1e6)
    } else if f >= 1e3 {
        format!("{:.0}KB", f / 1e3)
    } else {
        format!("{}B", n)
    }
}

pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

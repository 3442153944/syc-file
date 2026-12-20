//! 探测编排：新链路测速、断链后的重连探测、弱网下界样本。
//!
//! 弱网下的两个关键点：
//! - 吞吐探针先用 256KiB 小样本（0.2Mbps 也能在 10s 内返回），证明链路够快才补 2MiB
//!   精确样本；不再用 2MiB 一把梭，避免慢链路「测不完 → 判死 → 永不入池」。
//! - 断链不再永久出池：按 1s→2s→4s→8s→16s→30s 退避重新探测，即使其它链路还健康，
//!   恢复的链路也会自己回到 DRR 池里。

use std::time::{Duration, Instant};

use super::super::{
    ProbeKind, ProbeTask, PROBE_REFINE_MAX_MS, PROBE_SMALL_BYTES, PROBE_THROUGHPUT_BYTES,
};
use super::Planner;

/// 吞吐探测失败、又拿不到样本字节数时的保守下界（旧平台只回 node/kind）。
const FAILURE_FLOOR_BPS: f64 = 32.0 * 1024.0;

impl Planner {
    /// 到期的断链节点重新排 Tiny 探测（不依赖「全节点都挂」这个前提）。
    pub(super) fn queue_rejoin_probes_if_due(&mut self) {
        let now = Instant::now();
        let due: Vec<String> = self
            .nodes
            .iter()
            .filter(|n| n.is_dead() && n.rejoin_at.map_or(true, |at| now >= at))
            .map(|n| n.cfg.id.clone())
            .collect();
        for node in due {
            if let Some(n) = self.node_mut(&node) {
                n.rejoin_at = None;
            }
            self.recovering.insert(node.clone());
            self.queue_probe(&node, ProbeKind::Tiny);
        }
    }

    pub(super) fn take_probe_task(&mut self) -> Option<ProbeTask> {
        // 并发派发但有上限：慢节点/超时不再阻塞其它节点的测量（见 MAX_CONCURRENT_PROBES）
        if self.probing.len() >= super::super::MAX_CONCURRENT_PROBES {
            return None;
        }
        let (node, kind) = self.probe_queue.pop_front()?;
        let url = match self.node_id_url(&node) {
            Some(url) => url,
            None => return None,
        };
        let bytes = match kind {
            ProbeKind::Tiny => 0,
            ProbeKind::Throughput if self.phase == super::Phase::Transfer => PROBE_SMALL_BYTES,
            ProbeKind::Throughput => self
                .nodes
                .iter()
                .find(|n| n.cfg.id == node)
                .map(|n| n.next_probe_bytes())
                .unwrap_or(PROBE_SMALL_BYTES),
        };
        self.seq += 1;
        self.probing.insert((node.clone(), kind));
        Some(ProbeTask {
            seq: self.seq,
            node,
            url,
            kind,
            bytes,
        })
    }

    fn queue_probe(&mut self, node: &str, kind: ProbeKind) {
        let key = (node.to_string(), kind);
        if self.probing.contains(&key) || self.probe_queue.contains(&key) {
            return;
        }
        self.probe_queue.push_back(key);
    }

    pub(super) fn on_probe_ok(
        &mut self,
        node: &str,
        kind: ProbeKind,
        bytes: u64,
        elapsed_ms: u64,
        backend_node: &str,
    ) {
        if !self.probing.remove(&(node.to_string(), kind)) {
            return; // 乱序/过期探测结果，忽略
        }
        let now_ms = self.now_ms;
        let recovering = self.recovering.contains(node);
        let elapsed = Duration::from_millis(elapsed_ms.max(1));
        let mut refine = false;
        {
            let n = match self.node_mut(node) {
                Some(n) => n,
                None => return,
            };
            n.backend_node = Some(backend_node.to_string());
            if backend_node.is_empty() {
                n.probe_dead = true;
                n.window = 0;
                n.schedule_rejoin(Instant::now());
            } else {
                match kind {
                    ProbeKind::Tiny => {
                        n.rtt = Some(elapsed);
                        // 恢复连通性后先解除出池标记；主节点可 bootstrap，副节点仍须吞吐样本。
                        n.clear_dead();
                    }
                    ProbeKind::Throughput => {
                        if bytes > 0 {
                            n.bps = Some(bytes as f64 / elapsed.as_secs_f64());
                            n.measured_at_ms = Some(now_ms);
                            n.weak = false;
                        }
                        if bytes >= PROBE_THROUGHPUT_BYTES {
                            n.refined = true;
                        } else {
                            // 小样本够快才值得再花流量补一个精确样本。
                            refine = elapsed_ms <= PROBE_REFINE_MAX_MS;
                        }
                    }
                }
            }
        }
        if kind == ProbeKind::Tiny && recovering && !backend_node.is_empty() {
            self.queue_probe(node, ProbeKind::Throughput);
        }
        if kind == ProbeKind::Throughput {
            self.recovering.remove(node);
            if refine && self.phase != super::Phase::Transfer {
                self.queue_probe(node, ProbeKind::Throughput);
            }
        }
        // 样本变化即时并入调度：传输期新测出的节点借此进入 DRR 池、窗口按实测调整
        self.recompute_windows();
    }

    pub(super) fn on_probe_failed(
        &mut self,
        node: &str,
        kind: ProbeKind,
        elapsed_ms: u64,
        bytes: u64,
    ) {
        if !self.probing.remove(&(node.to_string(), kind)) {
            return;
        }
        let recovering = self.recovering.remove(node);
        let now = Instant::now();
        let now_ms = self.now_ms;
        match kind {
            // tiny 失败说明节点不可达：后续探测也没意义，清空队列里它的任务
            ProbeKind::Tiny => {
                self.probe_queue.retain(|(id, _)| id != node);
                if let Some(n) = self.node_mut(node) {
                    n.probe_dead = true;
                    n.window = 0;
                    n.schedule_rejoin(now);
                }
            }
            ProbeKind::Throughput => {
                if recovering {
                    // 恢复后的副节点没有有效吞吐样本不能入池，下一轮重新从 Tiny 探测。
                    if let Some(n) = self.node_mut(node) {
                        n.probe_dead = true;
                        n.window = 0;
                        n.schedule_rejoin(now);
                    }
                } else if let Some(n) = self.node_mut(node) {
                    // 普通吞吐探测失败/超时：按等待时长折算下界带宽入池。
                    // 「网络通、但是慢」的链路靠这条留在池里，而不是被当成故障踢掉。
                    let sent = bytes.max(PROBE_SMALL_BYTES);
                    let floor = if elapsed_ms > 0 {
                        sent as f64 / (elapsed_ms as f64 / 1000.0)
                    } else {
                        FAILURE_FLOOR_BPS
                    };
                    n.bps = Some(floor.max(FAILURE_FLOOR_BPS));
                    n.measured_at_ms = Some(now_ms);
                    n.weak = true;
                    n.refined = true;
                }
            }
        }
        self.recompute_windows();
    }
}

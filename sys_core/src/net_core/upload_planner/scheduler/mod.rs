//! 调度器主体：会话生命周期、任务/结果分发、状态导出。

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use super::*;

mod adaptive;
mod coordination;
mod dispatch;
mod node;
mod probe;

use node::NodeRuntime;

/// 全节点不可用时宿主至少等这么久再回来探测。
const RECOVERY_DELAY: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Idle,
    Transfer,
    NeedReinit,
    Finished,
}

/// 在途的一段上传。
struct Inflight {
    trial: bool,
    base: u64,
    started: Instant,
    full: bool,
    refill: bool,
    queued: bool,
    advanced: bool,
    slow_after: f64,
    sent_window: usize,
    node: String,
    offset: u64,
    len: u64,
}

pub struct Planner {
    coord: coordination::Coordination,
    total_size: u64,
    adjust_cooldown: Duration,
    now_ms: i64,
    main_node: String,
    /// DRR 权重指数（见 PlannerInput.weight_exponent），已 clamp [0,1]。
    weight_exponent: f64,
    phase: Phase,
    nodes: Vec<NodeRuntime>,
    /// 探测队列：node id + kind，按测序顺序。
    probe_queue: VecDeque<(String, ProbeKind)>,
    /// 在途探测集合（node, kind）：并发派发时按 (node,kind) 匹配回报。
    probing: HashSet<(String, ProbeKind)>,
    /// 从恢复 Tiny 到吞吐探测结束的节点。
    recovering: HashSet<String>,
    seq: u64,
    upload_id: String,
    /// 待传字节区间（合并、有序；队首优先）。
    ranges: VecDeque<(u64, u64)>,
    /// 起始 offset -> 剩余尝试次数。
    retries: HashMap<u64, u32>,
    /// 起始 offset -> 连续慢超时次数。
    slow_strikes: HashMap<u64, u32>,
    inflight: HashMap<u64, Inflight>,
    reinit_notified: bool,
    fail_reason: Option<String>,
}

impl Planner {
    pub fn new(input: PlannerInput) -> Result<Self, String> {
        if input.nodes.is_empty() {
            return Err("节点池为空".into());
        }
        let ids: HashSet<_> = input.nodes.iter().map(|n| n.id.as_str()).collect();
        if ids.len() != input.nodes.len() || !ids.contains(input.main_node.as_str()) {
            return Err("节点 ID 重复或主节点不在节点池中".into());
        }
        let main = input.main_node.clone();
        let cooldown = Duration::from_millis(input.adjust_cooldown_ms);
        let fresh = fresh_states(&input);
        let order = probe_order(&input.nodes, &main);
        let mut nodes: Vec<NodeRuntime> = Vec::with_capacity(input.nodes.len());
        let mut probe_queue: VecDeque<(String, ProbeKind)> = VecDeque::new();
        for id in &order {
            let cfg = input
                .nodes
                .iter()
                .find(|n| &n.id == id)
                .cloned()
                .ok_or_else(|| format!("节点 {} 配置缺失", id))?;
            let state = fresh.get(id);
            if state.is_none() {
                probe_queue.push_back((id.clone(), ProbeKind::Tiny));
                probe_queue.push_back((id.clone(), ProbeKind::Throughput));
            }
            nodes.push(NodeRuntime::new(cfg, state));
        }
        Ok(Planner {
            coord: Default::default(),
            total_size: input.total_size,
            adjust_cooldown: cooldown,
            now_ms: input.now_ms,
            main_node: main,
            weight_exponent: input.weight_exponent.clamp(0.0, 1.0),
            phase: Phase::Idle,
            nodes,
            probe_queue,
            probing: HashSet::new(),
            recovering: HashSet::new(),
            seq: 0,
            upload_id: String::new(),
            ranges: VecDeque::new(),
            retries: HashMap::new(),
            slow_strikes: HashMap::new(),
            inflight: HashMap::new(),
            reinit_notified: false,
            fail_reason: None,
        })
    }

    /// 每个节点的初始窗口（日志/调试用）。
    pub fn windows(&self) -> Vec<(String, usize)> {
        self.nodes
            .iter()
            .map(|n| (n.cfg.id.clone(), n.window))
            .collect()
    }

    /// 待传字节数（不含在途）。
    pub fn remaining_bytes(&self) -> u64 {
        self.ranges.iter().map(|(s, e)| e - s).sum()
    }

    /// 平台 init 完成，开始传数据。`ranges` 是 init 返回的缺失字节区间。
    pub fn begin_transfer(&mut self, upload_id: &str, ranges: &[(u64, u64)]) {
        self.recompute_windows();
        self.upload_id = upload_id.to_string();
        self.reset_work(ranges);
        self.phase = Phase::Transfer;
        self.reinit_notified = false;
    }

    /// 会话过期后重新接入：平台重新 init 拿到新的缺失区间再调这里。
    pub fn resume(&mut self, upload_id: &str, ranges: &[(u64, u64)]) {
        for (node, kind) in self.probing.drain() {
            self.probe_queue.push_back((node, kind));
        }
        self.recompute_windows();
        self.upload_id = upload_id.to_string();
        self.reset_work(ranges);
        self.phase = Phase::Transfer;
        self.reinit_notified = false;
    }

    fn reset_work(&mut self, ranges: &[(u64, u64)]) {
        self.ranges = normalize_ranges(self.total_size, ranges);
        self.retries.clear();
        self.slow_strikes.clear();
        self.inflight.clear();
        self.coord.begin();
    }

    pub fn request_reinit(&mut self) {
        self.phase = Phase::NeedReinit;
        self.reinit_notified = false;
    }

    pub fn next_task(&mut self) -> Task {
        match self.phase {
            Phase::Finished => {
                return match &self.fail_reason {
                    Some(r) => Task::Failed { reason: r.clone() },
                    None => Task::Done,
                };
            }
            Phase::NeedReinit => {
                if !self.reinit_notified {
                    self.reinit_notified = true;
                    return Task::Reinit;
                }
                if let Some(t) = self.take_probe_task() {
                    return Task::Probe(t);
                }
                return Task::Wait;
            }
            _ => {}
        }

        if self.phase == Phase::Transfer {
            if self.ranges.is_empty() && self.inflight.is_empty() {
                self.phase = Phase::Finished;
                return Task::Done;
            }
            self.queue_rejoin_probes_if_due();
            if let Some(t) = self.take_probe_task() {
                return Task::Probe(t);
            }
            if let Some(t) = self.take_chunk_task() {
                return Task::Chunk(t);
            }
            if !self.ranges.is_empty()
                && self.inflight.is_empty()
                && self.probing.is_empty()
                && self.nodes.iter().all(|n| !n.in_pool())
            {
                return self.recover_or_fail();
            }
            return Task::Wait;
        }
        if let Some(t) = self.take_probe_task() {
            return Task::Probe(t);
        }
        Task::Wait
    }

    fn recover_or_fail(&mut self) -> Task {
        if self.nodes.iter().any(|n| n.is_dead()) {
            let now = Instant::now();
            let after = self
                .nodes
                .iter()
                .filter_map(|n| n.rejoin_at)
                .min()
                .map(|t| t.saturating_duration_since(now))
                .unwrap_or(RECOVERY_DELAY);
            return Task::Recover {
                after_ms: after.as_micros().div_ceil(1_000).max(1) as u64,
            };
        }
        let reason = "所有上传节点均不可用，未确认区间无法重传".to_string();
        self.phase = Phase::Finished;
        self.fail_reason = Some(reason.clone());
        Task::Failed { reason }
    }

    pub fn phase_name(&self) -> &'static str {
        match self.phase {
            Phase::Idle => "idle",
            Phase::Transfer => "transfer",
            Phase::NeedReinit => "need_reinit",
            Phase::Finished => "finished",
        }
    }

    pub fn report(&mut self, r: Report) {
        match r {
            Report::ProbeOk {
                node,
                kind,
                bytes,
                elapsed_ms,
                backend_node,
            } => self.on_probe_ok(&node, kind, bytes, elapsed_ms, &backend_node),
            Report::ProbeFailed {
                node,
                kind,
                elapsed_ms,
                bytes,
            } => self.on_probe_failed(&node, kind, elapsed_ms, bytes),
            Report::ChunkOk {
                seq,
                bytes,
                elapsed_ms,
            } => self.on_chunk_done(seq, true, bytes, elapsed_ms, false),
            Report::ChunkCongested { seq } => self.on_chunk_done(seq, false, 0, 0, true),
            Report::ChunkSlow { seq, elapsed_ms } => self.on_chunk_slow(seq, elapsed_ms),
            Report::ChunkUnavailable { seq } => self.on_node_unavailable(seq),
            Report::ChunkDataError { seq } => self.on_chunk_done(seq, false, 0, 0, false),
            Report::ChunkSessionGone { seq } => self.on_session_gone(seq),
        }
    }

    pub fn export_state(&self) -> PersistedState {
        PersistedState {
            nodes: self
                .nodes
                .iter()
                .filter(|n| !n.is_dead())
                .filter_map(|n| {
                    let rtt = n.rtt?;
                    let bps = n.bps?;
                    Some(PersistedNodeState {
                        id: n.cfg.id.clone(),
                        rtt_ms: rtt.as_secs_f64() * 1000.0,
                        bps,
                        measured_at_ms: n.measured_at_ms?,
                        url: n.cfg.url.clone(),
                        backend_node: n.backend_node.clone()?,
                    })
                })
                .collect(),
        }
    }

    // ---- 工具 ----

    pub(super) fn main_id(&self) -> String {
        self.main_node.clone()
    }

    fn node_id_url(&self, id: &str) -> Option<String> {
        self.nodes
            .iter()
            .find(|n| n.cfg.id == id)
            .map(|n| n.cfg.url.clone())
    }

    fn node_mut(&mut self, id: &str) -> Option<&mut NodeRuntime> {
        self.nodes.iter_mut().find(|n| n.cfg.id == id)
    }

    pub fn fail_reason(&self) -> Option<&str> {
        self.fail_reason.as_deref()
    }

    /// 把失败的一段放回队首（与队首相邻时合并）。
    pub(super) fn requeue(&mut self, start: u64, end: u64) {
        if start >= end {
            return;
        }
        if let Some(front) = self.ranges.front_mut() {
            if front.0 == end {
                front.0 = start;
                return;
            }
        }
        self.ranges.push_front((start, end));
    }

    pub(super) fn fail(&mut self, offset: u64, reason: String) {
        self.phase = Phase::Finished;
        self.fail_reason = Some(format!("区间 {} 上传失败：{}", offset, reason));
    }

    #[cfg(test)]
    pub(super) fn expire_rejoin_for_test(&mut self, node: &str) {
        if let Some(n) = self.node_mut(node) {
            n.rejoin_at = Some(Instant::now());
            n.degraded_until = None;
        }
    }
}

/// 规范化区间：裁剪到 [0,total)、丢弃空段、按起点排序并合并相邻/重叠段。
fn normalize_ranges(total: u64, ranges: &[(u64, u64)]) -> VecDeque<(u64, u64)> {
    let mut items: Vec<(u64, u64)> = ranges
        .iter()
        .filter_map(|&(s, e)| {
            let s = s.min(total);
            let e = e.min(total);
            (s < e).then_some((s, e))
        })
        .collect();
    items.sort_unstable();
    let mut merged: VecDeque<(u64, u64)> = VecDeque::with_capacity(items.len());
    for (s, e) in items {
        if let Some(last) = merged.back_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push_back((s, e));
    }
    merged
}

fn fresh_states(input: &PlannerInput) -> HashMap<String, PersistedNodeState> {
    input
        .state
        .nodes
        .iter()
        .filter(|n| {
            let age = input.now_ms.checked_sub(n.measured_at_ms);
            matches!(age, Some(0..=STATE_FRESH_MS))
                && n.rtt_ms.is_finite()
                && n.rtt_ms > 0.0
                && n.rtt_ms <= 120_000.0
                && n.bps.is_finite()
                && n.bps > 0.0
                && !n.backend_node.is_empty()
                && input
                    .nodes
                    .iter()
                    .any(|cfg| cfg.id == n.id && cfg.url == n.url)
        })
        .map(|n| (n.id.clone(), n.clone()))
        .collect()
}

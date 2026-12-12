//! 段派发：DRR 选路、尾段模式、失败/慢段重排、断链处理。
//!
//! 每次任务是一个字节区间 `[offset, offset+bytes)`。段长按链路实时测速决定：
//! 目标约 1.5 秒传完，夹在 64KiB~8MiB；未知链路先发 64KiB（慢启动）。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::super::{
    part_timeout, ChunkTask, CHUNK_ATTEMPTS, MAX_PART, MAX_SLOW_STRIKES, MIN_PART,
    PART_TARGET_SECONDS,
};
use super::{Inflight, NodeRuntime, Phase, Planner};

/// 本段预期速率：取「单流带宽/(并发+1)」与「实际段 EMA」中更保守的一个。
/// 宁可期限偏长，也别把健康链路误判成慢链路。
fn expected_rate(n: &NodeRuntime, inflight: usize) -> Option<f64> {
    let share = inflight.max(1) as f64 + 1.0;
    let from_bps = n
        .bps
        .map(|b| b / share)
        .filter(|b| b.is_finite() && *b > 0.0);
    let from_ema = n.ema_bps.filter(|b| b.is_finite() && *b > 0.0);
    match (from_bps, from_ema) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

impl Planner {
    pub(super) fn take_chunk_task(&mut self) -> Option<ChunkTask> {
        let (start, end) = self.ranges.pop_front()?;
        let now = Instant::now();
        let counts = self.inflight_counts();
        let lanes: usize = self
            .nodes
            .iter()
            .filter(|n| n.in_service(now))
            .map(|n| {
                n.window
                    .saturating_sub(counts.get(&n.cfg.id).copied().unwrap_or(0))
            })
            .sum();
        // 尾段：剩余区间数 ≤ 空闲槽位，此时公平性没有意义，快点收尾更重要。
        let tail = self.ranges.len() <= lanes.max(1);
        let Some(ni) = self.pick_node(&counts, tail, now) else {
            self.ranges.push_front((start, end));
            return None;
        };

        let inflight_n = counts.get(&self.nodes[ni].cfg.id).copied().unwrap_or(0);
        let len = part_len(&self.nodes[ni], inflight_n, end - start);
        if start + len < end {
            self.ranges.push_front((start + len, end));
        }

        let total_weight = self.total_weight();
        {
            let n = &mut self.nodes[ni];
            let weight = n.effective_bps().max(1.0).powf(self.weight_exponent);
            n.deficit += weight - total_weight;
        }
        self.seq += 1;
        let seq = self.seq;
        let n = &self.nodes[ni];
        let timeout = part_timeout(
            n.rtt.unwrap_or(Duration::from_secs(1)),
            expected_rate(n, inflight_n),
            len,
        );
        let node = n.cfg.id.clone();
        let url = n.cfg.url.clone();
        self.inflight.insert(
            seq,
            Inflight {
                node: node.clone(),
                offset: start,
                len,
            },
        );
        Some(ChunkTask {
            seq,
            node,
            url,
            offset: start,
            bytes: len,
            timeout_ms: timeout.as_millis() as u64,
        })
    }

    /// 平台据此取消已被重排的请求，并忽略其迟到回报（包括进度计数）。
    pub fn is_chunk_inflight(&self, seq: u64) -> bool {
        self.inflight.contains_key(&seq)
    }

    fn inflight_counts(&self) -> HashMap<String, usize> {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for v in self.inflight.values() {
            *counts.entry(v.node.clone()).or_insert(0) += 1;
        }
        counts
    }

    fn total_weight(&self) -> f64 {
        self.nodes
            .iter()
            .filter(|n| n.window > 0)
            .map(|n| n.effective_bps().max(1.0).powf(self.weight_exponent))
            .sum()
    }

    fn pick_node(
        &self,
        counts: &HashMap<String, usize>,
        tail: bool,
        now: Instant,
    ) -> Option<usize> {
        let has_slot = |n: &NodeRuntime| counts.get(&n.cfg.id).copied().unwrap_or(0) < n.window;
        let mut best: Option<usize> = None;
        if tail {
            let score = |n: &NodeRuntime| n.eff_bps.max(n.ema_bps.unwrap_or(0.0));
            let best_score = self
                .nodes
                .iter()
                .filter(|n| n.in_service(now) && has_slot(n))
                .map(score)
                .fold(f64::NEG_INFINITY, f64::max);
            let floor = best_score * 0.5;
            let mut best_deficit = f64::NEG_INFINITY;
            for (i, n) in self.nodes.iter().enumerate() {
                if !n.in_service(now) || !has_slot(n) || score(n) < floor {
                    continue;
                }
                if n.deficit > best_deficit {
                    best_deficit = n.deficit;
                    best = Some(i);
                }
            }
        } else {
            let mut best_deficit = f64::NEG_INFINITY;
            for (i, n) in self.nodes.iter().enumerate() {
                if !n.in_service(now) || !has_slot(n) {
                    continue;
                }
                if n.deficit > best_deficit {
                    best_deficit = n.deficit;
                    best = Some(i);
                }
            }
        }
        if best.is_some() {
            return best;
        }
        // 兜底：所有链路都在慢段退避。仍按窗口派发，否则会一直 Wait 到宿主停滞超时。
        let mut fallback = None;
        let mut fallback_bps = f64::NEG_INFINITY;
        for (i, n) in self.nodes.iter().enumerate() {
            if !n.in_pool() || !has_slot(n) {
                continue;
            }
            let bps = n.effective_bps();
            if fallback.is_none() || bps > fallback_bps {
                fallback = Some(i);
                fallback_bps = bps;
            }
        }
        fallback
    }

    pub(super) fn on_chunk_done(
        &mut self,
        seq: u64,
        ok: bool,
        _bytes: u64,
        elapsed_ms: u64,
        congested: bool,
    ) {
        let Some(part) = self.inflight.remove(&seq) else {
            return;
        };
        if ok {
            self.retries.remove(&part.offset);
            self.slow_strikes.remove(&part.offset);
            self.note_success(&part.node, part.len, elapsed_ms);
            return;
        }
        if congested {
            self.note_congestion(&part.node);
        } else if let Some(n) = self.node_mut(&part.node) {
            n.streak = 0;
        }
        self.consume_retry_or_fail(part, if congested { "拥塞" } else { "数据校验" });
    }

    /// 慢段：链路仍是通的，只降窗、退避、重排；连续慢超时才消耗一次重试预算。
    pub(super) fn on_chunk_slow(&mut self, seq: u64, elapsed_ms: u64) {
        let Some(part) = self.inflight.remove(&seq) else {
            return;
        };
        self.note_slow(&part.node, part.len, elapsed_ms);
        let strikes = self.slow_strikes.entry(part.offset).or_insert(0);
        *strikes += 1;
        let exhausted = *strikes >= MAX_SLOW_STRIKES;
        if exhausted {
            self.slow_strikes.remove(&part.offset);
            self.consume_retry_or_fail(part, "弱网持续拥塞");
        } else {
            self.requeue(part.offset, part.offset + part.len);
        }
        self.recompute_windows();
    }

    /// 消耗一次重试预算；预算耗尽则整趟失败，否则把这一段放回队首。
    fn consume_retry_or_fail(&mut self, part: Inflight, reason: &str) {
        let left = self.retries.entry(part.offset).or_insert(CHUNK_ATTEMPTS);
        if *left <= 1 {
            self.retries.remove(&part.offset);
            self.fail(part.offset, format!("重试耗尽（{reason}）"));
            return;
        }
        *left -= 1;
        self.requeue(part.offset, part.offset + part.len);
    }

    pub(super) fn on_node_unavailable(&mut self, seq: u64) {
        let node = match self.inflight.get(&seq) {
            Some(v) => v.node.clone(),
            None => return,
        };
        let now = Instant::now();
        if let Some(n) = self.node_mut(&node) {
            n.mark_unavailable(now);
        }
        self.probe_queue.retain(|(id, _)| id != &node);
        self.probing.retain(|(id, _)| id != &node);
        self.recovering.remove(&node);
        // 未确认的区间仍必须在健康节点上传：按原始 offset 重排。
        let mut retry = Vec::new();
        self.inflight.retain(|_, v| {
            if v.node == node {
                retry.push((v.offset, v.len));
                false
            } else {
                true
            }
        });
        retry.sort_unstable();
        for (off, len) in retry.into_iter().rev() {
            self.requeue(off, off + len);
        }
        self.recompute_windows();
    }

    pub(super) fn on_session_gone(&mut self, seq: u64) {
        if self.inflight.remove(&seq).is_none() {
            return;
        }
        if self.phase == Phase::Transfer {
            self.phase = Phase::NeedReinit;
            self.reinit_notified = false;
        }
    }
}

/// 本段长度：按链路预期速率取约 `PART_TARGET_SECONDS` 秒的数据量，按 2 的幂分档。
fn part_len(n: &NodeRuntime, inflight: usize, remaining: u64) -> u64 {
    let target = expected_rate(n, inflight)
        .map(|r| r * PART_TARGET_SECONDS)
        .unwrap_or(MIN_PART as f64);
    let tier = (target.max(1.0) as u64)
        .next_power_of_two()
        .clamp(MIN_PART, MAX_PART);
    tier.min(remaining)
}

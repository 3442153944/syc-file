//! 段派发：DRR 选路、尾段模式、失败/慢段重排、断链处理。
//!
//! 每次任务是一个字节区间 `[offset, offset+bytes)`。段长按链路实时测速决定：
//! 目标约 1.5 秒传完，夹在 64KiB~8MiB；未知链路先发 64KiB（慢启动）。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::super::{
    part_timeout, ChunkTask, CHUNK_ATTEMPTS, MAX_PART, MAX_PER_NODE_CONCURRENCY, MAX_SLOW_STRIKES,
    MEM_BUDGET_PER_NODE, MIN_PART, PART_TARGET_SECONDS,
};
use super::{Inflight, NodeRuntime, Phase, Planner};

/// 本段预期速率：取「单流带宽/(并发+1)」与「实际段 EMA」中更保守的一个。
/// 宁可期限偏长，也别把健康链路误判成慢链路。
fn expected_rate(n: &NodeRuntime, inflight: usize) -> Option<f64> {
    let share = (inflight + 1) as f64;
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

fn tail_rate(n: &NodeRuntime) -> f64 {
    n.ema_bps.unwrap_or(n.eff_bps)
}

fn eta(n: &NodeRuntime, len: u64) -> f64 {
    n.rtt.unwrap_or(Duration::from_secs(1)).as_secs_f64() + len as f64 / tail_rate(n).max(1.0)
}

/// 成功片的降档线在派发时冻结，避免把本片的低速样本当成新基线。
/// 允许大分片与并发分享带宽，限制失真探测值带来的额外等待。
fn slow_after(n: &NodeRuntime, bytes: u64) -> f64 {
    let mib = bytes as f64 / (1 << 20) as f64;
    let rtt = n.rtt.unwrap_or_default().as_secs_f64().min(0.75);
    let transfer =
        expected_rate(n, n.window.saturating_sub(1)).map_or(0.0, |rate| bytes as f64 / rate);
    (1.5 * transfer + rtt).clamp(2.0 + mib * 0.2, 3.0 + mib * 0.5)
}

impl Planner {
    /// 只为有实测替代链路的尾片设闹钟。重排后同一偏移保留原有慢段预算。
    pub(crate) fn tail_alarm(&self, now: Instant) -> Option<(Duration, u64, u64)> {
        if self.phase != Phase::Transfer || !self.ranges.is_empty() || self.inflight.is_empty() {
            return None;
        }
        let counts = self.inflight_counts();
        self.inflight
            .iter()
            .filter_map(|(&seq, p)| {
                if self.slow_strikes.contains_key(&p.offset) {
                    return None;
                }
                let src = self.nodes.iter().find(|n| n.id() == p.node)?;
                let alt = self
                    .nodes
                    .iter()
                    .filter(|n| {
                        n.id() != p.node
                            && n.in_service(now)
                            && n.ema_bps.is_some()
                            && counts.get(n.id()).copied().unwrap_or(0) < n.window
                            && tail_rate(n) >= 1.5 * tail_rate(src)
                    })
                    .map(|n| eta(n, p.len))
                    .fold(f64::INFINITY, f64::min);
                if alt > 2.0 {
                    return None;
                }
                let deadline = Duration::from_secs_f64((2.0 * alt + 0.5).max(2.5));
                let age = now.saturating_duration_since(p.started);
                Some((
                    deadline.saturating_sub(age),
                    seq,
                    age.max(deadline).as_millis() as u64,
                ))
            })
            .min()
    }

    /// 仅代表 HTTP 请求体的消费进度；不是 TCP 确认，也不推进可靠文件进度。
    pub(crate) fn body_stage(&mut self, seq: u64, queued: bool) {
        if let Some(p) = self.inflight.get_mut(&seq) {
            if !p.queued && !queued {
                p.refill = true;
            }
            p.queued |= queued;
        }
    }

    /// 同节点响应集中返回时，错开后续请求。只预订本任务的启动时刻，
    /// 不阻塞调度主循环，已预订任务仍占用原窗口及内存预算。
    pub(crate) fn reserve_start(&mut self, seq: u64, now: Instant) -> Instant {
        let Some(p) = self.inflight.get(&seq) else {
            return now;
        };
        if !p.full
            || self.retries.contains_key(&p.offset)
            || self.slow_strikes.contains_key(&p.offset)
            || self.ranges.front().map_or(true, |(a, b)| b - a <= MAX_PART)
        {
            return now;
        }
        let Some(n) = self
            .nodes
            .iter()
            .find(|n| n.id() == p.node && n.in_service(now))
        else {
            return now;
        };
        let Some(rate) = n.ema_bps.filter(|b| b.is_finite() && *b > 0.0) else {
            return now;
        };
        let Some(last) = self
            .inflight
            .iter()
            .filter(|(id, other)| **id != seq && other.node == p.node)
            .map(|(_, other)| other.started)
            .max()
        else {
            return now;
        };
        // 目标间隔为实测单流耗时除以最大并行数的约一半，小片只允许很短的错峰。
        let max_gap = 0.18 * (p.len as f64 / MAX_PART as f64).sqrt();
        let gap = Duration::from_secs_f64(
            (0.5 * p.len as f64 / rate / (n.window + 1) as f64).min(max_gap),
        );
        let start = (last + gap).max(now).min(now + Duration::from_millis(480));
        if let Some(p) = self.inflight.get_mut(&seq) {
            p.started = start;
        }
        start
    }

    pub(crate) fn pipeline_stats(
        &self,
    ) -> Vec<(String, usize, u64, usize, usize, usize, u64, String)> {
        self.nodes
            .iter()
            .filter(|n| n.window > 0)
            .map(|n| {
                let mut active = 0;
                let mut queued = 0;
                let mut extra = 0;
                let mut bytes = 0;
                for p in self.inflight.values().filter(|p| p.node == n.cfg.id) {
                    active += 1;
                    queued += usize::from(p.queued);
                    extra += usize::from(p.advanced);
                    bytes += p.len;
                }
                (
                    n.cfg.id.clone(),
                    n.window,
                    n.part_bytes.unwrap_or_default(),
                    active,
                    queued,
                    extra,
                    bytes,
                    format!(
                        "grow_samples={}/{},grow_cap={},last_adjust_ms={},budget_bytes={},park_ms={},burst_wins={}/{},burst_active={}",
                        n.streak,
                        2 * n.window,
                        n.grow_cap,
                        n.last_adjust
                            .map_or(-1, |at| at.elapsed().as_millis() as i64),self.coord.budget(),n.policy.until.map_or(0,|t|t.saturating_duration_since(Instant::now()).as_millis()),n.policy.wins,n.policy.attempts,self.inflight.values().any(|p|p.node==n.cfg.id && p.trial)
                    ),
                )
            })
            .collect()
    }

    pub(super) fn take_chunk_task(&mut self) -> Option<ChunkTask> {
        let (start, end) = self.ranges.pop_front()?;
        let now = Instant::now();
        let mut counts = self.inflight_counts();
        // 一个连续区间也可能有数百 MiB，按最快链路约一秒的字节量判断。
        let best = self
            .nodes
            .iter()
            .filter(|n| n.in_service(now))
            .map(tail_rate)
            .fold(0.0, f64::max);
        let budget = (best as u64).clamp(1 << 20, MAX_PART);
        let tail = end - start <= budget && self.remaining_bytes() <= budget - (end - start);
        // 每条健康链路最多借一个槽。保留最后一个尾段预算，不给重试片额外开窗。
        let mut credits = HashMap::new();
        if !tail
            && end - start > budget
            && !self.retries.contains_key(&start)
            && !self.slow_strikes.contains_key(&start)
        {
            for n in &self.nodes {
                let Some(count) = counts.get_mut(n.id()) else {
                    continue;
                };
                if !n.in_service(now)
                    || n.policy.until.is_some()
                    || *count != n.window
                    || *count >= n.window_cap.min(n.grow_cap)
                    || n.ema_bps.is_none()
                    || n.part_bytes.is_none()
                {
                    continue;
                }
                let size = n.part_bytes.unwrap();
                if end - start < budget + size {
                    continue;
                }
                let mut used = 0;
                let mut credit = None;
                for (&seq, p) in self.inflight.iter().filter(|(_, p)| p.node == n.cfg.id) {
                    used += p.len;
                    if p.full
                        && p.refill
                        && p.len == size
                        && now.saturating_duration_since(p.started).as_secs_f64() < p.slow_after
                    {
                        credit = Some(seq);
                    }
                }
                if let Some(seq) = credit.filter(|_| used + size <= MEM_BUDGET_PER_NODE) {
                    credits.insert(n.cfg.id.clone(), seq);
                    *count -= 1;
                }
            }
        }
        let Some(ni) = self.pick_node(&counts, tail, now) else {
            self.ranges.push_front((start, end));
            return None;
        };

        let credit = credits.get(&self.nodes[ni].cfg.id);
        if let Some(p) = credit.and_then(|seq| self.inflight.get_mut(seq)) {
            p.refill = false;
        }
        let inflight_n = counts.get(&self.nodes[ni].cfg.id).copied().unwrap_or(0)
            + usize::from(credit.is_some());
        // 窗口和段长变化时，旧段可能仍在途，按实际占用兜底。
        let used: u64 = self
            .inflight
            .values()
            .filter(|p| p.node == self.nodes[ni].cfg.id)
            .map(|p| p.len)
            .sum();
        let free = MEM_BUDGET_PER_NODE.saturating_sub(used);
        let n = &self.nodes[ni];
        let target = part_len(n, inflight_n, MAX_PART);
        let cap = if tail {
            ((tail_rate(n) * 0.5 / n.window.max(1) as f64) as u64).clamp(MIN_PART, 1 << 20)
        } else {
            MAX_PART
        };
        let trial = if credit.is_none()
            && end - start >= (32 << 20).max(self.coord.budget().saturating_mul(2))
            && !self.retries.contains_key(&start)
            && !self.slow_strikes.contains_key(&start)
        {
            self.trial_size(n, target, now).filter(|&size| size <= free)
        } else {
            None
        };
        let len = trial.unwrap_or(target).min(end - start).min(free).min(cap);
        if start + len < end {
            self.ranges.push_front((start + len, end));
        }

        let total_weight = self.total_weight();
        {
            let n = &mut self.nodes[ni];
            let weight = n.effective_bps().max(1.0).powf(self.weight_exponent);
            n.deficit += weight - total_weight;
            if trial.is_some() {
                n.policy.tried(now);
                self.coord.tried(now);
            }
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
                started: now,
                trial: trial.is_some(),
                base: target,
                slow_after: slow_after(n, len),
                sent_window: n.window,
                full: len == target && !tail,
                queued: false,
                refill: false,
                advanced: credit.is_some(),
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
        let mut bytes = HashMap::new();
        for v in self.inflight.values() {
            let used = bytes.entry(&v.node).or_insert(0u64);
            *used += v.len;
            let count = counts.entry(v.node.clone()).or_insert(0);
            *count = if *used >= MEM_BUDGET_PER_NODE {
                MAX_PER_NODE_CONCURRENCY
            } else {
                count.saturating_add(1)
            };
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
            let fastest = self
                .nodes
                .iter()
                .filter(|n| n.in_service(now))
                .map(tail_rate)
                .fold(0.0, f64::max);
            if fastest > 0.0 {
                // 快链路满载时等待空位，避免把最后一片塞给慢链路。
                return self
                    .nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| {
                        n.in_service(now) && has_slot(n) && tail_rate(n) >= fastest * 0.5
                    })
                    .min_by(|(_, a), (_, b)| eta(a, MIN_PART).total_cmp(&eta(b, MIN_PART)))
                    .map(|(i, _)| i);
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
        let serving = self.nodes.iter().any(|n| n.in_service(now));
        let mut fallback = None;
        let mut fallback_bps = f64::NEG_INFINITY;
        for (i, n) in self.nodes.iter().enumerate() {
            if !n.in_pool() || !has_slot(n) || (serving && n.policy.asleep(now)) {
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
            let now = Instant::now();
            self.coord.ack(part.len, now);
            self.retries.remove(&part.offset);
            self.slow_strikes.remove(&part.offset);
            if part.trial {
                self.finish_trial(&part, elapsed_ms, now);
            } else if part.full {
                self.minimum_feedback(&part, elapsed_ms >= 5000, now);
                self.note_success(
                    &part.node,
                    part.len,
                    elapsed_ms,
                    part.slow_after,
                    part.sent_window,
                );
            }
            return;
        }
        if congested && !part.trial {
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
        if !part.trial {
            self.minimum_feedback(&part, true, Instant::now());
            self.note_slow(&part.node, part.len, elapsed_ms);
        }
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
    if let Some(size) = n.part_bytes {
        return size.min(remaining);
    }
    let target = expected_rate(n, inflight)
        .map(|r| r * PART_TARGET_SECONDS)
        .unwrap_or(MIN_PART as f64);
    let tier = (target.max(1.0) as u64)
        .next_power_of_two()
        .clamp(MIN_PART, MAX_PART);
    tier.min(remaining)
}

//! 同一上传内共享扩容预算。只限制新增压力，不截断正常窗口。
use super::super::{MAX_PART, MIN_PART};
use super::{Inflight, NodeRuntime, Planner};
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Coordination {
    origin: Option<Instant>,
    start: Option<Instant>,
    bytes: u64,
    rate: Option<f64>,
    growth: Option<Instant>,
    trial: Option<Instant>,
    dice: RandomState,
}
impl Coordination {
    pub(super) fn begin(&mut self) {
        *self = Self {
            origin: Some(Instant::now()),
            start: Some(Instant::now()),
            ..Self::default()
        };
    }
    pub(super) fn ack(&mut self, len: u64, now: Instant) {
        let elapsed = now
            .duration_since(*self.start.get_or_insert(now))
            .as_secs_f64();
        self.bytes += len;
        if elapsed >= 1.0 {
            let rate = self.bytes as f64 / elapsed;
            self.rate = Some(self.rate.map_or(rate, |r| 0.75 * r + 0.25 * rate));
            self.start = Some(now);
            self.bytes = 0;
        }
    }
    pub(super) fn budget(&self) -> u64 {
        self.rate
            .map_or(24 << 20, |r| ((r * 1.4) as u64).max(16 << 20))
    }
    pub(super) fn grew(&mut self, now: Instant) {
        self.growth = Some(now);
    }
    pub(super) fn tried(&mut self, now: Instant) {
        self.trial = Some(now);
    }
}

#[derive(Default)]
pub(super) struct LinkPolicy {
    pub(super) until: Option<Instant>,
    level: u8,
    misses: u8,
    last: Option<Instant>,
    pub(super) attempts: u32,
    pub(super) wins: u32,
}
impl LinkPolicy {
    pub(super) fn asleep(&self, now: Instant) -> bool {
        self.until.is_some_and(|t| t > now)
    }
    pub(super) fn tried(&mut self, now: Instant) {
        self.last = Some(now);
        self.attempts += 1;
    }
}
impl Planner {
    pub(super) fn room(&self, now: Instant) -> u64 {
        if self.inflight.values().any(|p| p.trial) {
            return 0;
        }
        let mut live = 0;
        let mut reserved = 0;
        for n in self.nodes.iter().filter(|n| n.in_service(now)) {
            live += 1;
            reserved += n.part_bytes.unwrap_or(MIN_PART) * n.window as u64;
        }
        if live <= 1 {
            return u64::MAX;
        }
        if self
            .coord
            .growth
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(1))
        {
            return 0;
        }
        let actual = self.inflight.values().map(|p| p.len).sum::<u64>();
        self.coord.budget().saturating_sub(reserved.max(actual))
    }

    // 每条链路独立抽签。只替换正常槽中的一片，新片按实长计算超时。
    pub(super) fn trial_size(&self, n: &NodeRuntime, normal: u64, now: Instant) -> Option<u64> {
        if normal >= MAX_PART
            || n.part_bytes.is_none()
            || n.ema_bps.is_none()
            || !n.in_service(now)
            || n.policy.until.is_some()
            || n.policy.misses > 0
            || now.duration_since(self.coord.origin?) < Duration::from_secs(3)
            || n.policy
                .last
                .is_some_and(|t| now.duration_since(t) < Duration::from_secs(12))
            || self
                .coord
                .trial
                .is_some_and(|t| now.duration_since(t) < Duration::from_secs(2))
            || self.coord.dice.hash_one(self.seq) % 8 != 0
        {
            return None;
        }
        let size = (normal * 2).max(512 << 10).min(MAX_PART);
        // 主力链路已占满常规预算时，仍保留一次小额试探，不能叠加或绕过升档间隔。
        let spare = size - normal <= 1 << 20
            && !self.inflight.values().any(|p| p.trial)
            && !self
                .coord
                .growth
                .is_some_and(|t| now.duration_since(t) < Duration::from_secs(1));
        (spare || self.room(now) >= size - normal).then_some(size)
    }

    pub(super) fn finish_trial(&mut self, p: &Inflight, ms: u64, now: Instant) {
        let room = self.room(now);
        let Some(n) = self.node_mut(&p.node) else {
            return;
        };
        let base = n.part_bytes.unwrap_or(MIN_PART);
        let next = (base * 2).min(p.len);
        if !n.in_service(now)
            || n.policy.until.is_some()
            || n.window != p.sent_window
            || base != p.base
            || next <= base
            || ms == 0
            || ms > 1500
            || (next >= 4 << 20 && (next - base) * n.window as u64 > room)
            || p.len as f64 * 1000.0 / (ms as f64) < 1.2 * n.ema_bps.unwrap_or_default()
        {
            return;
        }
        n.part_bytes = Some(next);
        n.streak = 0;
        n.fast_streak = 0;
        n.policy.wins += 1;
        self.coord.grew(now);
        self.recompute_windows();
    }

    pub(super) fn minimum_feedback(&mut self, p: &Inflight, slow: bool, now: Instant) {
        if !p.full || p.len != MIN_PART {
            return;
        }
        let other = self
            .nodes
            .iter()
            .any(|n| n.id() != p.node && n.in_service(now) && n.policy.until.is_none());
        let Some(n) = self.node_mut(&p.node) else {
            return;
        };
        if n.policy.asleep(now) || n.part_bytes.is_some_and(|b| b > MIN_PART) {
            return;
        }
        if !slow {
            n.policy.until = None;
            n.policy.misses = 0;
            n.policy.level = n.policy.level.saturating_sub(1);
            return;
        }
        n.policy.misses = n.policy.misses.saturating_add(1);
        if other && (n.policy.until.is_some() || n.policy.misses >= 2) {
            n.policy.until = Some(now + Duration::from_secs(15 << n.policy.level));
            n.policy.level = (n.policy.level + 1).min(2);
            n.window = 1;
            n.part_bytes = Some(MIN_PART);
            n.streak = 0;
            n.fast_streak = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{ChunkTask, PlannerInput, PlannerNodeConfig, Report, Task};
    use super::*;

    fn pair() -> Planner {
        let nodes = ["a", "b"]
            .iter()
            .map(|id| PlannerNodeConfig {
                id: id.to_string(),
                url: id.to_string(),
                parent: None,
            })
            .collect();
        let mut p = Planner::new(PlannerInput {
            nodes,
            total_size: 512 << 20,
            main_node: "a".into(),
            now_ms: 0,
            state: Default::default(),
            adjust_cooldown_ms: 0,
            weight_exponent: 0.5,
        })
        .unwrap();
        for n in &mut p.nodes {
            n.backend_node = Some("home".into());
            n.rtt = Some(Duration::from_millis(30));
            n.bps = Some(350000.);
            n.ema_bps = n.bps;
            n.part_bytes = Some(MIN_PART);
        }
        p.probe_queue.clear();
        p.begin_transfer("test", &[(0, 512 << 20)]);
        for n in &mut p.nodes {
            n.window = 1;
        }
        p
    }
    fn draw(p: &mut Planner, id: &str) -> ChunkTask {
        p.node_mut(id).unwrap().deficit = 1e12;
        p.coord.origin = Some(Instant::now() - Duration::from_secs(5));
        while p.coord.dice.hash_one(p.seq) % 8 != 0 {
            p.seq += 1;
        }
        p.take_chunk_task().unwrap()
    }
    fn ok(p: &mut Planner, c: ChunkTask, elapsed_ms: u64) {
        p.report(Report::ChunkOk {
            seq: c.seq,
            bytes: c.bytes,
            elapsed_ms,
        });
    }
    #[test]
    fn budget_scales_with_confirmed_rate_without_fixed_ceiling() {
        for (mbps, expected) in [
            (10, 16 << 20),
            (200, 35_000_000),
            (400, 70_000_000),
            (2000, 350_000_000),
            (4000, 700_000_000),
        ] {
            let mut c = Coordination::default();
            let start = Instant::now();
            c.start = Some(start);
            assert_eq!(c.budget(), 24 << 20);
            c.ack(mbps * 125_000, start + Duration::from_secs(1));
            assert_eq!(c.budget(), expected);
        }
    }

    #[test]
    fn any_link_can_win_one_trial_without_parallel_gambles() {
        for id in ["a", "b"] {
            let mut p = pair();
            let c = draw(&mut p, id);
            assert_eq!(c.node, id);
            assert_eq!(c.bytes, 512 << 10);
            let other = draw(&mut p, if id == "a" { "b" } else { "a" });
            assert_eq!(other.bytes, MIN_PART);
            ok(&mut p, c, 500);
            assert_eq!(p.node_mut(id).unwrap().part_bytes, Some(2 * MIN_PART));
        }
    }
    #[test]
    fn failed_trial_requeues_without_downgrade_and_tail_skips_draw() {
        let mut p = pair();
        let c = draw(&mut p, "a");
        p.report(Report::ChunkSlow {
            seq: c.seq,
            elapsed_ms: 7000,
        });
        assert_eq!(p.nodes[0].window, 1);
        assert!(!p.nodes[0].degraded(Instant::now()));
        p.coord.trial = None;
        let again = draw(&mut p, "a");
        assert_eq!((again.offset, again.bytes), (0, MIN_PART));
        p.resume("tail", &[(0, 8 << 20)]);
        assert_eq!(draw(&mut p, "b").bytes, MIN_PART);
    }
    #[test]
    fn park_only_when_an_alternative_exists_and_recover_small() {
        let mut p = pair();
        for _ in 0..2 {
            p.nodes[0].deficit = 1e12;
            let c = p.take_chunk_task().unwrap();
            assert_eq!(c.node, "a");
            ok(&mut p, c, 5200);
        }
        assert!(p.nodes[0].policy.asleep(Instant::now()));
        let b = p.take_chunk_task().unwrap();
        assert_eq!(b.node, "b");
        assert!(matches!(p.next_task(), Task::Wait));
        p.nodes[1].excluded = true;
        let fallback = p.take_chunk_task().unwrap();
        assert_eq!(fallback.node, "a");
        ok(&mut p, fallback, 200);
        p.nodes[0].policy.until = Some(Instant::now());
        p.nodes[0].deficit = 1e12;
        let c = draw(&mut p, "a");
        assert_eq!(c.bytes, MIN_PART);
        ok(&mut p, c, 400);
        assert!(p.nodes[0].policy.until.is_none());
    }
    #[test]
    fn growth_reserves_other_windows_and_waits_for_feedback() {
        let mut p = pair();
        for n in &mut p.nodes {
            n.window = 3;
            n.part_bytes = Some(4 << 20);
        }
        let now = Instant::now();
        assert_eq!(p.room(now), 0);
        p.coord.rate = Some(32. * 1048576.);
        assert!(p.room(now) >= 12 << 20);
        p.coord.grew(now);
        assert_eq!(p.room(now), 0);
    }

    #[test]
    fn busy_main_link_does_not_starve_small_trials() {
        let mut p = pair();
        p.nodes[0].part_bytes = Some(8 << 20);
        p.nodes[0].window = 4;
        assert_eq!(p.room(Instant::now()), 0);
        let c = draw(&mut p, "b");
        assert_eq!(c.bytes, 512 << 10);
        ok(&mut p, c, 2100);
        assert_eq!(p.nodes[1].part_bytes, Some(MIN_PART));
        assert_eq!(p.nodes[1].policy.wins, 0);
    }
}

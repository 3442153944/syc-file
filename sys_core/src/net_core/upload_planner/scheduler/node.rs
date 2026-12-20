//! 单链路运行态：探测样本、窗口、降级/重连状态。
//!
//! 只存状态和状态迁移，不做调度决策；窗口怎么涨/降见 `adaptive.rs`，
//! 什么时候派发/重排见 `dispatch.rs`，什么时候重新探测见 `probe.rs`。

use std::time::{Duration, Instant};

use crate::net_core::upload_planner::{
    growth_cap, initial_window, PersistedNodeState, PlannerNodeConfig, PROBE_SMALL_BYTES,
    PROBE_THROUGHPUT_BYTES, REJOIN_BACKOFF_MS, SLOW_COOLDOWN_MS,
};

pub(super) struct NodeRuntime {
    pub(super) policy: super::coordination::LinkPolicy,
    pub(super) cfg: PlannerNodeConfig,
    /// 本次会话实测（探针）或新鲜持久化样本。
    pub(super) rtt: Option<Duration>,
    /// 最近一次可用吞吐（B/s）。弱网探测超时时存的是下界估计，不是 0。
    pub(super) bps: Option<f64>,
    /// 主节点测速响应里的后端节点名（同后端校验用）。
    pub(super) backend_node: Option<String>,
    pub(super) measured_at_ms: Option<i64>,
    /// 连通性探测失败：真不可达，等退避重连。
    pub(super) probe_dead: bool,
    /// 传输期断链：等退避重连，不代表入口永久失效。
    pub(super) transfer_dead: bool,
    /// 只有下界样本（吞吐探测超时/失败），调度时保守对待。
    pub(super) weak: bool,
    /// 是否已经补过 2MiB 精确样本。
    pub(super) refined: bool,
    /// 本节内被排除出池（断链 / 同后端不符 / 主节点身份未实测）。
    pub(super) excluded: bool,
    /// 是否已经按实测样本落过初始窗口；之后只由 AIMD 调整。
    pub(super) window_initialized: bool,
    pub(super) window: usize,
    /// 内存预算钳制的窗口上限（按预估段长算好）。
    pub(super) window_cap: usize,
    /// 按实测带宽收敛的加窗上限。
    pub(super) grow_cap: usize,
    pub(super) deficit: f64,
    /// 由完整分片的实际耗时调节，独立于启动探针。
    pub(super) part_bytes: Option<u64>,
    pub(super) fast_streak: u32,
    pub(super) late_streak: u8,
    pub(super) streak: u32,
    pub(super) last_adjust: Option<Instant>,
    /// 慢段后的退避截止时刻：期间不派新段，但保留在池里。
    pub(super) degraded_until: Option<Instant>,
    /// 传输期 EMA（bytes/s），由成功段持续更新。
    pub(super) ema_bps: Option<f64>,
    /// 父链折算后的有效带宽（DRR 权重/窗口依据）；0 = 出池。
    pub(super) eff_bps: f64,
    /// 断链后的重连探测时刻；None = 没在等重连。
    pub(super) rejoin_at: Option<Instant>,
    /// 重连退避档位（REJOIN_BACKOFF_MS 下标）。
    pub(super) rejoin_step: u32,
}

impl NodeRuntime {
    pub(super) fn new(cfg: PlannerNodeConfig, fresh: Option<&PersistedNodeState>) -> Self {
        Self {
            policy: Default::default(),
            cfg,
            rtt: fresh.map(|s| Duration::from_secs_f64(s.rtt_ms / 1000.0)),
            bps: fresh.map(|s| s.bps),
            backend_node: fresh.map(|s| s.backend_node.clone()),
            measured_at_ms: fresh.map(|s| s.measured_at_ms),
            probe_dead: false,
            transfer_dead: false,
            weak: false,
            refined: false,
            excluded: false,
            window_initialized: false,
            window: 0,
            window_cap: 1,
            grow_cap: 1,
            deficit: 0.0,
            part_bytes: None,
            fast_streak: 0,
            late_streak: 0,
            streak: 0,
            last_adjust: None,
            degraded_until: None,
            ema_bps: None,
            eff_bps: 0.0,
            rejoin_at: None,
            rejoin_step: 0,
        }
    }

    pub(super) fn id(&self) -> &str {
        &self.cfg.id
    }

    pub(super) fn effective_bps(&self) -> f64 {
        self.eff_bps
    }

    pub(super) fn is_dead(&self) -> bool {
        self.probe_dead || self.transfer_dead
    }

    /// 在池里（可派发）。`excluded` 由调度器按断链/同后端/身份未测统一裁决；
    /// 主节点在 init 成功后即使探测入口失败也会被重新放回池里。
    pub(super) fn in_pool(&self) -> bool {
        !self.excluded && self.window > 0
    }

    pub(super) fn degraded(&self, now: Instant) -> bool {
        self.degraded_until.map_or(false, |until| now < until)
    }

    pub(super) fn in_service(&self, now: Instant) -> bool {
        self.in_pool() && !self.degraded(now) && !self.policy.asleep(now)
    }

    /// 下一次吞吐探针的字节数：未知链路先用小样本，够快再补大样本。
    pub(super) fn next_probe_bytes(&self) -> u64 {
        match (&self.bps, self.refined, self.weak) {
            (Some(_), false, false) => PROBE_THROUGHPUT_BYTES,
            _ => PROBE_SMALL_BYTES,
        }
    }

    /// 断链：退出池、记下重连时刻。样本保留（用于画像/日志），但不再参与权重。
    pub(super) fn mark_unavailable(&mut self, now: Instant) {
        self.part_bytes = None;
        self.ema_bps = None;
        self.transfer_dead = true;
        self.window = 0;
        self.window_initialized = false;
        self.eff_bps = 0.0;
        self.streak = 0;
        self.late_streak = 0;
        self.degraded_until = None;
        self.schedule_rejoin(now);
    }

    /// 慢段：链路还是通的，只降并发并短暂退避；样本按「期限内没传完」压成下界。
    pub(super) fn mark_slow(&mut self, now: Instant, part: u64, elapsed_ms: u64) {
        self.window = (self.window / 2).max(1);
        self.streak = 0;
        self.late_streak = 0;
        self.part_bytes = Some((part / 2).max(super::super::MIN_PART));
        self.last_adjust = Some(now);
        self.degraded_until = Some(now + Duration::from_millis(SLOW_COOLDOWN_MS));
        let observed = part as f64 / (elapsed_ms.max(1) as f64 / 1000.0);
        self.bps = Some(self.bps.map_or(observed, |b| b.min(observed)));
        self.weak = true;
    }

    pub(super) fn schedule_rejoin(&mut self, now: Instant) {
        let step = (self.rejoin_step as usize).min(REJOIN_BACKOFF_MS.len() - 1);
        self.rejoin_at = Some(now + Duration::from_millis(REJOIN_BACKOFF_MS[step]));
        self.rejoin_step = (self.rejoin_step + 1).min(REJOIN_BACKOFF_MS.len() as u32 - 1);
    }

    /// 连通性恢复：清掉断链/重连状态，窗口在 recompute_windows 里按样本重建。
    pub(super) fn clear_dead(&mut self) {
        self.probe_dead = false;
        self.transfer_dead = false;
        self.rejoin_at = None;
        self.rejoin_step = 0;
    }

    /// 按当前样本重算窗口上限与初始窗口。
    ///
    /// 初始窗口只在「还没落过窗口」时按实测 hint 设一次；之后窗口完全由 AIMD 加减，
    /// 减窗不会被下一次样本刷新悄悄抬回去。副节点「连通但还没测出吞吐」不能提前入池。
    pub(super) fn apply_capacity(&mut self, window_cap: usize) {
        self.window_cap = window_cap;
        self.window = self.window.min(window_cap);
        let bps = self.eff_bps.max(self.bps.unwrap_or(0.0));
        self.grow_cap = growth_cap(bps, window_cap);
        if bps <= 0.0 || self.window_initialized {
            return;
        }
        let hint = initial_window(bps, self.rtt.unwrap_or(Duration::from_secs(1)), 0);
        self.window = self.window.max(hint).min(window_cap);
        self.window_initialized = true;
    }
}

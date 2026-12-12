//! 窗口/带宽自适应：样本折算、慢启动加窗、拥塞减窗、慢段降级。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::super::{
    combine_effective, BOOTSTRAP_WINDOW, INCREASE_COOLDOWN_MS, MAX_PART, MAX_PER_NODE_CONCURRENCY,
    MEM_BUDGET_PER_NODE, MIN_PART, PART_TARGET_SECONDS,
};
use super::Planner;

impl Planner {
    /// 依据当前已知样本重算每节点有效带宽/窗口/上限，并做出池判定。
    pub(super) fn recompute_windows(&mut self) {
        let main_id = self.main_id();
        let main_backend = self
            .nodes
            .iter()
            .find(|n| n.id() == main_id)
            .and_then(|n| n.backend_node.clone())
            .unwrap_or_default();

        for n in &mut self.nodes {
            n.eff_bps = 0.0;
            let mismatch = n
                .backend_node
                .as_deref()
                .map(|b| b.is_empty() || (!main_backend.is_empty() && b != main_backend))
                .unwrap_or(false);
            let unverified =
                n.id() != main_id && (main_backend.is_empty() || n.backend_node.is_none());
            let mut excluded = n.is_dead() || mismatch || unverified;
            // 主节点是 init 锚点：init 成功说明上传入口可达，探测入口失败不该把主链路饿死。
            if excluded && n.id() == main_id && !n.transfer_dead {
                excluded = false;
            }
            n.excluded = excluded;
            if excluded {
                n.window = 0;
                n.window_initialized = false;
            }
        }

        let measured: HashMap<String, f64> = self
            .nodes
            .iter()
            .filter(|n| {
                n.rtt.is_some()
                    && !n.is_dead()
                    && !main_backend.is_empty()
                    && n.backend_node.as_deref() == Some(main_backend.as_str())
            })
            .map(|n| (n.cfg.id.clone(), n.bps.unwrap_or(0.0)))
            .collect();
        let cfgs: Vec<_> = self.nodes.iter().map(|n| n.cfg.clone()).collect();
        let eff = combine_effective(&cfgs, &measured);

        for n in &mut self.nodes {
            if n.excluded {
                continue;
            }
            if let Some(&e) = eff.get(&n.cfg.id) {
                if e > 0.0 {
                    n.eff_bps = e;
                }
            }
            // 窗口上限按「该链路约 1.5 秒的段长」折算，避免 32×8MiB 打爆内存。
            let bps = n.eff_bps.max(n.bps.unwrap_or(0.0));
            let part_est = (bps * PART_TARGET_SECONDS).clamp(MIN_PART as f64, MAX_PART as f64);
            let window_cap = ((MEM_BUDGET_PER_NODE as f64 / part_est) as usize)
                .clamp(1, MAX_PER_NODE_CONCURRENCY);
            n.apply_capacity(window_cap);
        }

        // 主节点是 init 锚点（已证明可达）：没有实测先验时也给启动窗口，先发第一段。
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id() == main_id) {
            if n.window == 0 && !n.transfer_dead {
                n.window = BOOTSTRAP_WINDOW.min(n.window_cap);
            }
        }
    }

    /// 成功段：更新 EMA，弱链路按实测聚合吞吐抬升带宽估计，然后尝试加窗。
    pub(super) fn note_success(&mut self, node_id: &str, bytes: u64, elapsed_ms: u64) {
        let bps = bytes as f64 / Duration::from_millis(elapsed_ms.max(1)).as_secs_f64();
        let mut lifted = false;
        if let Some(n) = self.node_mut(node_id) {
            n.streak += 1;
            n.ema_bps = Some(match n.ema_bps {
                Some(e) => 0.7 * e + 0.3 * bps,
                None => bps,
            });
            // 只有下界样本 / 没测出样本的链路：用「段速度×并发」自校准。
            let needs_calibration = n.weak || n.bps.is_none();
            if n.window >= 2 && needs_calibration {
                let aggregate = bps * n.window as f64;
                let known = n.bps.unwrap_or(0.0);
                if aggregate > known * 1.5 {
                    n.bps = Some(aggregate);
                    n.eff_bps = n.eff_bps.max(aggregate);
                    lifted = true;
                }
            }
        }
        if lifted {
            self.recompute_windows();
        }
        self.maybe_increase_window(node_id);
    }

    /// 拥塞类失败：按冷却减半窗口（数据错误不算拥塞）。
    pub(super) fn note_congestion(&mut self, node_id: &str) {
        let now = Instant::now();
        let cooldown = self.adjust_cooldown;
        if let Some(n) = self.node_mut(node_id) {
            n.streak = 0;
            let cooldown_ok = n
                .last_adjust
                .map(|t| now.duration_since(t) >= cooldown)
                .unwrap_or(true);
            if cooldown_ok {
                n.window = (n.window / 2).max(1);
                n.last_adjust = Some(now);
            }
        }
    }

    /// 慢段：链路通但没在期限内传完 → 降窗 + 退避 + 样本压下界，但留在池里。
    pub(super) fn note_slow(&mut self, node_id: &str, part: u64, elapsed_ms: u64) {
        let now = Instant::now();
        if let Some(n) = self.node_mut(node_id) {
            n.mark_slow(now, part, elapsed_ms);
        }
    }

    /// 加窗：每段成功即可 +1（冷却 300ms），上限 `grow_cap`。
    fn maybe_increase_window(&mut self, node_id: &str) {
        let now = Instant::now();
        let cooldown = Duration::from_millis(INCREASE_COOLDOWN_MS);
        let Some(n) = self.node_mut(node_id) else {
            return;
        };
        if n.window == 0 || n.window >= n.grow_cap || n.degraded(now) {
            return;
        }
        if n.last_adjust
            .map(|t| now.duration_since(t) < cooldown)
            .unwrap_or(false)
        {
            return;
        }
        n.window += 1;
        n.streak = 0;
        n.last_adjust = Some(now);
    }
}

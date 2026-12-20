//! 窗口/带宽自适应：样本折算、慢启动加窗、拥塞减窗、慢段降级。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::super::{
    combine_effective, BOOTSTRAP_WINDOW, INCREASE_COOLDOWN_MS, MAX_PART, MAX_PER_NODE_CONCURRENCY,
    MEM_BUDGET_PER_NODE, MIN_PART, PART_TARGET_SECONDS,
};
use super::Planner;

impl Planner {
    #[cfg(test)]
    pub(crate) fn test_slow_threshold_ms(&self, seq: u64) -> u64 {
        (self.inflight[&seq].slow_after * 1000.0).ceil() as u64
    }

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
            let size = n.part_bytes.unwrap_or(part_est as u64);
            let window_cap =
                ((MEM_BUDGET_PER_NODE / size) as usize).clamp(1, MAX_PER_NODE_CONCURRENCY);
            n.apply_capacity(window_cap);
        }

        // 主节点是 init 锚点（已证明可达）：没有实测先验时也给启动窗口，先发第一段。
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id() == main_id) {
            if n.window == 0 && !n.transfer_dead {
                n.window = BOOTSTRAP_WINDOW.min(n.window_cap);
            }
        }
    }

    /// 仅用完整段调节段长。迟到的小段和尾片不能反复放大或压低当前档位。
    pub(super) fn note_success(
        &mut self,
        node_id: &str,
        bytes: u64,
        elapsed_ms: u64,
        slow_after: f64,
        sent_window: usize,
    ) {
        let now = Instant::now();
        let room = self.room(now);
        let active = 1 + self.inflight.values().filter(|p| p.node == node_id).count();
        let Some(n) = self.node_mut(node_id) else {
            return;
        };
        if n.policy.asleep(now) || bytes < MIN_PART || n.degraded(now) || n.window == 0 {
            return;
        }
        let seconds = elapsed_ms.max(1) as f64 / 1000.0;
        let rate = bytes as f64 / seconds;
        let stable = n
            .ema_bps
            .is_some_and(|old| rate >= old * 0.8 && rate <= old * 1.25);
        n.ema_bps = Some(n.ema_bps.map_or(rate, |old| 0.7 * old + 0.3 * rate));
        let size = n.part_bytes.unwrap_or(bytes);
        if bytes != size {
            return;
        }
        n.part_bytes = Some(size);
        let aggregate = rate * active.min(n.window) as f64;
        let old = n.bps.unwrap_or(aggregate);
        n.bps = Some(old * 0.7 + aggregate * 0.3);
        n.weak = false;
        // 同档成功片一次轻微迟到不能直接把整条链路的在途字节预算减半。
        if seconds <= slow_after {
            n.late_streak = 0;
        }
        if seconds > slow_after {
            n.streak = 0;
            n.late_streak = n.late_streak.saturating_add(1);
            if size >= 1 << 20 && n.window >= 3 && seconds < slow_after * 1.5 && n.late_streak < 2 {
                self.recompute_windows();
                return;
            }
            n.late_streak = 0;
            n.part_bytes = Some((size / 2).max(MIN_PART));
            if seconds >= slow_after * 1.5
                && n.last_adjust.map_or(true, |at| {
                    now.duration_since(at) >= Duration::from_millis(INCREASE_COOLDOWN_MS)
                })
            {
                n.window = (n.window / 2).max(1);
                n.last_adjust = Some(now);
            }
        } else if size >= 4 << 20 && sent_window != n.window {
            // 旧窗口的回执可更新速率和触发降档，但不能给新窗口累计扩容样本。
            self.recompute_windows();
            return;
        } else if seconds <= 1.1
            // 计入下一次加窗和提前补发的一个槽。4 MiB 片可稳定试到五路，
            // 8 MiB 保留原先的三路试探；超过此范围仍需满足快速完成条件。
            || (size >= 4 << 20 && stable && seconds <= 1.65
                && (n.window < 3 || size * (n.window as u64 + 2) <= 24 << 20))
            || (stable
                && n.window == 1
                && n.rtt.is_some_and(|rtt| rtt <= Duration::from_millis(120))
                && seconds <= 2.5)
        {
            // 低延迟单流稳定但受限时，仅试探第二路；后续仍按常规速度门槛加窗。
            if n.streak == 0 || seconds > 0.65 {
                n.fast_streak = 0;
            }
            if seconds <= 0.65 {
                n.fast_streak += 1;
            }
            n.streak += 1;
            // 多路大分片翻倍前，在当前窗口验证两轮；未满两轮仍可按原策略逐路加窗。
            let rounds = if size >= 4 << 20 && n.window >= 3 {
                2
            } else {
                1
            };
            if size < MAX_PART && n.fast_streak >= rounds * n.window as u32 {
                let next = (size * 2).min(MAX_PART);
                if next < 4 << 20 || (next - size) * n.window as u64 <= room {
                    n.part_bytes = Some(next);
                    n.streak = 0;
                    if next >= 4 << 20 {
                        self.coord.grew(now);
                    }
                }
            }
        } else {
            n.streak = 0;
        }
        self.recompute_windows();
        self.maybe_increase_window(node_id);
    }

    pub(super) fn note_congestion(&mut self, node_id: &str) {
        let now = Instant::now();
        let cooldown = self.adjust_cooldown;
        if let Some(n) = self.node_mut(node_id) {
            n.streak = 0;
            n.late_streak = 0;
            let cooldown_ok = n
                .last_adjust
                .map(|t| now.duration_since(t) >= cooldown)
                .unwrap_or(true);
            if cooldown_ok {
                n.part_bytes = n.part_bytes.map(|b| (b / 2).max(MIN_PART));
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

    /// 加窗：连续快速完成后试探更多并发，上限 `grow_cap`。
    fn maybe_increase_window(&mut self, node_id: &str) {
        let now = Instant::now();
        let room = self.room(now);
        let Some(n) = self.node_mut(node_id) else {
            return;
        };
        // 多路传输时，给新请求留出一轮反馈时间再试探加窗。
        let cooldown = if n.window >= 4 && n.part_bytes.unwrap_or_default() >= 1 << 20 {
            Duration::from_secs(3)
        } else {
            Duration::from_millis(INCREASE_COOLDOWN_MS)
        };
        if n.streak < (2 * n.window) as u32 || n.window >= n.grow_cap || !n.in_service(now) {
            return;
        }
        if n.last_adjust
            .map(|t| now.duration_since(t) < cooldown)
            .unwrap_or(false)
        {
            return;
        }
        let size = n.part_bytes.unwrap_or(MIN_PART);
        if size >= 1 << 20 && size > room {
            return;
        }
        n.window = n.window + 1;
        n.streak = 0;
        n.last_adjust = Some(now);
        if size >= 1 << 20 {
            self.coord.grew(now);
        }
    }
}

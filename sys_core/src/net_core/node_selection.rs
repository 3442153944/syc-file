//! 入口选择决策：平台负责探测和连接，核心只决定「继续用当前入口还是换一个」。
//!
//! 弱网下的关键约束是**稳定优先**：
//! - 当前入口只要可达就不换，哪怕其它入口延迟更低——按延迟抢人气只会让链路来回抖；
//! - 当前入口不可达也不立刻换，要连续失败到阈值（默认 1 次，平台可调高）才认为真故障；
//! - 两次自动切换之间有冷却，避免 A 抖一下切到 B、B 抖一下又切回 A；
//! - 全部入口都慢但都可达时保持当前入口（select 返回 active），不制造无意义切换。
//!
//! 入口延迟只用于「当前入口已判定故障」时从备份里挑一个，不参与健康入口的排名。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeHealth {
    pub id: String,
    pub reachable: bool,
    pub latency_ms: u64,
    #[serde(default)]
    pub backend: String,
    /// 平台维护的连续探测失败次数。可达时平台应清零。
    #[serde(default)]
    pub failures: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SelectionInput {
    pub active: String,
    pub auto_failover: bool,
    /// 非空时只允许同后端入口接管，上传会话不能跨后端迁移。
    #[serde(default)]
    pub required_backend: Option<String>,
    pub nodes: Vec<NodeHealth>,
    /// 判定「当前入口故障」所需的连续失败次数；0/缺省 = 1（保持旧行为）。
    #[serde(default)]
    pub min_failures: u32,
    /// 两次自动切换的最小间隔（毫秒）；0/缺省 = 不限制。
    #[serde(default)]
    pub switch_cooldown_ms: u64,
    /// 上一次自动切换的时刻（毫秒时间戳），配合 switch_cooldown_ms 使用。
    #[serde(default)]
    pub last_switch_ms: i64,
    /// 当前时刻（毫秒时间戳），0 表示调用方不做时间判断。
    #[serde(default)]
    pub now_ms: i64,
}

/// 选择结果。`Keep` 与 `Switch` 的区别对平台有意义：前者不要动在途连接。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision<'a> {
    /// 保持当前入口（可达，或还没坏到阈值，或切换冷却中）。
    Keep(&'a str),
    /// 当前入口已判定故障，切到该入口。
    Switch(&'a str),
    /// 没有可用入口；保持现状等网络恢复。
    NoCandidate,
}

impl<'a> Decision<'a> {
    /// 兼容旧接口：需要「当前该用哪个入口」时用它。
    pub fn destination(self) -> Option<&'a str> {
        match self {
            Decision::Keep(id) | Decision::Switch(id) => Some(id),
            Decision::NoCandidate => None,
        }
    }
}

fn backend_ok(node: &NodeHealth, required: Option<&str>) -> bool {
    match required {
        // 旧语义：required_backend = Some("") 表示「必须同后端但未知」，此时任何入口都不可信。
        Some(expected) if expected.is_empty() => false,
        Some(expected) => node.backend == expected,
        None => true,
    }
}

fn usable(node: &NodeHealth, required: Option<&str>) -> bool {
    node.reachable && backend_ok(node, required)
}

/// 连续失败次数：可达视作 0；不可达至少算 1，兼容只上报 reachable 的旧平台。
fn failure_streak(node: &NodeHealth) -> u32 {
    if node.reachable {
        0
    } else {
        node.failures.max(1)
    }
}

fn cooldown_active(input: &SelectionInput) -> bool {
    input.switch_cooldown_ms > 0
        && input.now_ms > 0
        && input.last_switch_ms > 0
        && input.now_ms.saturating_sub(input.last_switch_ms) < input.switch_cooldown_ms as i64
}

/// 决策主函数。平台按 `Decision` 区分「保持」与「切换」；只用 `select()` 的老平台仍能工作。
pub fn decide(input: &SelectionInput) -> Decision<'_> {
    let required = input.required_backend.as_deref();
    let active = input.nodes.iter().find(|n| n.id == input.active);
    let threshold = input.min_failures.max(1);

    if let Some(active) = active {
        if usable(active, required) {
            return Decision::Keep(&active.id);
        }
        // 还没连续失败到阈值：先保持，别被一次抖动带着换路。
        if failure_streak(active) < threshold {
            return Decision::Keep(&active.id);
        }
    }

    if !input.auto_failover {
        return Decision::NoCandidate;
    }
    // 刚切过：冷却期内不追加切换。当前入口确实故障时这里也只是延后，不是永远不切。
    if cooldown_active(input) {
        return active.map_or(Decision::NoCandidate, |n| Decision::Keep(&n.id));
    }

    input
        .nodes
        .iter()
        .filter(|n| n.id != input.active && usable(n, required))
        .min_by(|a, b| {
            a.latency_ms
                .cmp(&b.latency_ms)
                .then_with(|| a.id.cmp(&b.id))
        })
        .map_or(Decision::NoCandidate, |n| Decision::Switch(&n.id))
}

/// 兼容入口：返回「当前应该使用的入口 id」。
///
/// 保持当前入口时返回 active（哪怕它正不可达——平台据此知道「先别换」）；
/// 没有任何候选时返回 None。
pub fn select(input: &SelectionInput) -> Option<&str> {
    decide(input).destination()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn health(id: &str, reachable: bool, latency_ms: u64, backend: &str) -> NodeHealth {
        NodeHealth {
            id: id.into(),
            reachable,
            latency_ms,
            backend: backend.into(),
            failures: if reachable { 0 } else { 1 },
        }
    }

    fn input() -> SelectionInput {
        SelectionInput {
            active: "main".into(),
            auto_failover: true,
            required_backend: None,
            nodes: vec![
                health("main", true, 100, "a"),
                health("fast", true, 1, "b"),
                health("backup", true, 20, "a"),
            ],
            min_failures: 0,
            switch_cooldown_ms: 0,
            last_switch_ms: 0,
            now_ms: 0,
        }
    }

    #[test]
    fn healthy_current_is_stable() {
        assert_eq!(select(&input()), Some("main"));
        assert_eq!(decide(&input()), Decision::Keep("main"));
    }

    #[test]
    fn slower_healthy_current_is_never_replaced_by_a_faster_one() {
        let mut data = input();
        data.nodes[0].latency_ms = 5_000;
        // 所有入口都慢但可达：保持当前，不按延迟抢。
        assert_eq!(decide(&data), Decision::Keep("main"));
    }

    #[test]
    fn failure_chooses_fastest() {
        let mut data = input();
        data.nodes[0].reachable = false;
        assert_eq!(select(&data), Some("fast"));
        data.required_backend = Some("a".into());
        assert_eq!(select(&data), Some("backup"));
    }

    #[test]
    fn single_blip_does_not_switch_when_threshold_is_two() {
        let mut data = input();
        data.min_failures = 2;
        data.nodes[0].reachable = false;
        data.nodes[0].failures = 1;
        assert_eq!(decide(&data), Decision::Keep("main"));
        data.nodes[0].failures = 2;
        assert_eq!(decide(&data), Decision::Switch("fast"));
    }

    #[test]
    fn cooldown_holds_even_after_threshold() {
        let mut data = input();
        data.min_failures = 2;
        data.switch_cooldown_ms = 60_000;
        data.last_switch_ms = 1_000;
        data.now_ms = 30_000;
        data.nodes[0].reachable = false;
        data.nodes[0].failures = 5;
        // 冷却期内保持（不切到 fast），冷却结束后才允许。
        assert_eq!(decide(&data), Decision::Keep("main"));
        data.now_ms = 70_000;
        assert_eq!(decide(&data), Decision::Switch("fast"));
    }

    #[test]
    fn disabled_unknown_and_all_offline_do_not_switch() {
        let mut data = input();
        data.nodes[0].reachable = false;
        data.auto_failover = false;
        assert_eq!(select(&data), None);
        data.auto_failover = true;
        data.required_backend = Some(String::new());
        assert_eq!(select(&data), None);
        data.required_backend = None;
        data.nodes.iter_mut().for_each(|n| n.reachable = false);
        assert_eq!(select(&data), None);
    }

    #[test]
    fn legacy_payload_without_new_fields_still_switches_on_first_failure() {
        let legacy = serde_json::json!({
            "active": "main",
            "auto_failover": true,
            "required_backend": null,
            "nodes": [
                {"id": "main", "reachable": false, "latency_ms": 6000, "backend": "a"},
                {"id": "backup", "reachable": true, "latency_ms": 30, "backend": "a"}
            ]
        });
        let data: SelectionInput = serde_json::from_value(legacy).unwrap();
        assert_eq!(select(&data), Some("backup"));
    }

    #[test]
    fn missing_active_entry_is_treated_as_failed() {
        let mut data = input();
        data.active = "removed".into();
        assert_eq!(decide(&data), Decision::Switch("fast"));
    }
}

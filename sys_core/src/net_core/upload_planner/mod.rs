//! 多路径上传决策核心（上传协议 v2：任意字节区间，没有分片网格）。
//!
//! 职责划分：本模块只做决策，不发任何网络请求。平台（桌面进程内 / Android JNI /
//! 鸿蒙 NAPI）循环 `next_task()` 拿到任务、执行 HTTP 发送、把结果喂回 `report()`：
//!
//! ```text
//! let mut p = Planner::new(input)?;                 // 节点池 + 上次持久化样本
//! p.begin_transfer(upload_id, &missing_ranges);     // init 返回的缺失字节区间
//! loop {
//!     match p.next_task() {
//!         Task::Probe{t} => { p.report(platform_probe(t)); }
//!         Task::Chunk{t} => { p.report(platform_send_range(t)); }
//!         Task::Reinit   => { /* 会话过期：重新 init 后 p.resume(id, missing) */ }
//!         Task::Wait     => { /* 等某个在途段的结果 */ }
//!         Task::Recover{after_ms} => { /* 全链路暂时不可用：睡一会儿再 next_task */ }
//!         Task::Done | Task::Failed(_) => break,
//!     }
//! }
//! ```
//!
//! 设计要点：
//! - **传输单位是字节区间**：每次任务带 `offset + bytes`，长度按该链路实时测速决定
//!   （[`MIN_PART`, `MAX_PART`]，目标约 [`PART_TARGET_SECONDS`] 秒传完），弱网自动变短、
//!   快链路自动变长；服务端只按 offset 落盘，不再有 chunk/叶子/Merkle 树。
//! - **失败只重排该段**：段落在服务端已接收区间之外，offset 不变；换链路从断点继续。
//! - **慢链路降级不踢出池**：段超过期限 → 窗口减半 + 链路短暂退避 + 该段重排；只有连不上/
//!   网关错误才判断链，按 1s→30s 指数退避重连，其它链路健康时也会自动归池。
//! - **探测样本分级**：256KiB 小样本起步（弱网也测得出），够快再补 2MiB；吞吐探测超时按
//!   下界带宽入池。
//! - **调度**：DRR 赤字轮询；剩余区间少于空闲槽位时切尾段模式优先喂最快链路。
//! - **加窗**：每段成功即可加窗（300ms 冷却），上限随实测带宽收敛。

use std::collections::HashMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

mod scheduler;
#[cfg(test)]
mod tests;

pub use scheduler::Planner;

/// 单次请求的最小/最大字节数。
pub const MIN_PART: u64 = 64 << 10;
pub const MAX_PART: u64 = 8 << 20;
/// 段长目标：按该链路实测速率约 1.5 秒的字节数。
pub const PART_TARGET_SECONDS: f64 = 1.5;

pub const MAX_PER_NODE_CONCURRENCY: usize = 32;
/// 单片派发总预算（平台不应再对同一段做内部重试，调度器就是重试机制）。
pub const CHUNK_ATTEMPTS: u32 = 3;
/// 同一起始 offset 连续慢超时次数达到该值才消耗一次重试预算，避免弱网永远传不完。
pub const MAX_SLOW_STRIKES: u32 = 3;

/// 减窗冷却，防振荡。
pub const ADJUST_COOLDOWN_MS: u64 = 2_000;
/// 加窗冷却：比减窗短得多，慢启动阶段要尽快爬到链路容量。
pub const INCREASE_COOLDOWN_MS: u64 = 300;
/// 慢片后该链路的退避时长：期间不再派新片，但不移出池。
pub const SLOW_COOLDOWN_MS: u64 = 3_000;
/// 断链后的重连探测退避（毫秒）：1s,2s,4s,8s,16s,30s 封顶。
pub const REJOIN_BACKOFF_MS: [u64; 6] = [1_000, 2_000, 4_000, 8_000, 16_000, 30_000];

pub const TIMEOUT_MIN: Duration = Duration::from_secs(20);
pub const TIMEOUT_MAX: Duration = Duration::from_secs(180);
/// 没有任何带宽样本时首段的期限。
pub const TIMEOUT_UNKNOWN: Duration = Duration::from_secs(60);
/// 持久化样本的保鲜期。
pub const STATE_FRESH_MS: i64 = 600_000;

/// 单节点在途缓冲预算（字节）：窗口上限按预估段长折算，避免 32×8MiB 打爆内存。
pub const MEM_BUDGET_PER_NODE: u64 = 64 << 20;

/// 主节点在无实测样本时的启动窗口。
pub const BOOTSTRAP_WINDOW: usize = 2;
/// 传输期后台探测的并发上限。
pub const MAX_CONCURRENT_PROBES: usize = 8;
/// DRR 权重指数默认值：按带宽平方根加权。
pub const DEFAULT_WEIGHT_EXPONENT: f64 = 0.5;
/// 每流目标吞吐：一条健康 HTTPS 流到 VPS 中继的典型可承载量。
pub const PER_STREAM_BPS: f64 = 8_000_000.0;

/// 初始吞吐探针：256KiB（弱网也测得出，超时按等待时长折算下界）。
pub const PROBE_SMALL_BYTES: u64 = 256 << 10;
/// 精确吞吐探针：小样本证明链路够快后再补一次。
pub const PROBE_THROUGHPUT_BYTES: u64 = 2 << 20;
/// 小样本耗时低于该值才值得补大样本。
pub const PROBE_REFINE_MAX_MS: u64 = 1_500;
/// 探测整体期限（平台侧 HTTP 超时）。
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------- 输入输出类型

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlannerNodeConfig {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub parent: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersistedNodeState {
    pub id: String,
    pub rtt_ms: f64,
    pub bps: f64,
    pub measured_at_ms: i64,
    /// 样本必须绑定入口与后端；旧缓存缺字段时重新实测。
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub backend_node: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PersistedState {
    #[serde(default)]
    pub nodes: Vec<PersistedNodeState>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlannerInput {
    pub total_size: u64,
    /// 主节点 id（通常 = 当前激活节点）。测速从它开始，同后端校验以它为准。
    pub main_node: String,
    pub now_ms: i64,
    pub nodes: Vec<PlannerNodeConfig>,
    #[serde(default)]
    pub state: PersistedState,
    /// 窗口调整冷却（测试可设为 0）。
    #[serde(default = "default_adjust_cooldown")]
    pub adjust_cooldown_ms: u64,
    /// DRR 权重指数：节点权重 = eff_bps^exponent，clamp 到 [0,1]。
    #[serde(default = "default_weight_exponent")]
    pub weight_exponent: f64,
}

fn default_adjust_cooldown() -> u64 {
    ADJUST_COOLDOWN_MS
}

fn default_weight_exponent() -> f64 {
    DEFAULT_WEIGHT_EXPONENT
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeKind {
    /// 微样本（bytes=0 或极小体），测 RTT。
    Tiny,
    /// 吞吐样本，测带宽（大小由调度器按节点状态决定）。
    Throughput,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProbeTask {
    pub seq: u64,
    pub node: String,
    pub url: String,
    pub kind: ProbeKind,
    pub bytes: u64,
}

/// 一次上传请求：把文件 `[offset, offset+bytes)` 发给该节点。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChunkTask {
    pub seq: u64,
    pub node: String,
    pub url: String,
    pub offset: u64,
    pub bytes: u64,
    /// 本段期限（平台用它当整个请求的硬期限）。
    pub timeout_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Task {
    Probe(ProbeTask),
    Chunk(ChunkTask),
    /// 会话过期：平台重新 init 后调 resume()。
    Reinit,
    /// 无任务可分派（全部窗口占满）：等在途段的结果驱动。
    Wait,
    /// 所有节点暂时不可用：宿主等待 after_ms 后再次调用 next_task()。
    Recover {
        after_ms: u64,
    },
    Done,
    Failed {
        reason: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Report {
    ProbeOk {
        node: String,
        kind: ProbeKind,
        bytes: u64,
        elapsed_ms: u64,
        /// 测速响应里的后端节点名（同后端校验依据）。
        backend_node: String,
    },
    ProbeFailed {
        node: String,
        kind: ProbeKind,
        #[serde(default)]
        elapsed_ms: u64,
        #[serde(default)]
        bytes: u64,
    },
    ChunkOk {
        seq: u64,
        bytes: u64,
        elapsed_ms: u64,
    },
    /// 超时/传输层错误：拥塞信号。
    ChunkCongested { seq: u64 },
    /// 链路通但段在期限内没传完（弱网/拥塞）：减窗、链路短暂退避、该段重排，但不踢出池。
    ChunkSlow {
        seq: u64,
        #[serde(default)]
        elapsed_ms: u64,
    },
    /// 节点断链或网关错误：移出本次传输，并重排其全部在途段。
    ChunkUnavailable { seq: u64 },
    /// 4xx 数据错误：不是拥塞，消耗一次重试预算。
    ChunkDataError { seq: u64 },
    /// 404：会话没了，需要平台重新 init 后 resume。
    ChunkSessionGone { seq: u64 },
}

// ---------------------------------------------------------------- 纯函数（可测）

/// 初始窗口 = ceil(有效带宽 / 每流目标吞吐)。
pub fn initial_window(bps: f64, _rtt: Duration, _chunk: u64) -> usize {
    if bps <= 0.0 {
        return 1;
    }
    ((bps / PER_STREAM_BPS).ceil() as usize).clamp(1, MAX_PER_NODE_CONCURRENCY)
}

/// 加窗上限：允许低估的链路逐步试到 12 路，仍受每节点内存预算约束。
pub fn growth_cap(bps: f64, window_cap: usize) -> usize {
    let base = initial_window(bps, Duration::ZERO, 0);
    (base.saturating_mul(3)).max(12).min(window_cap)
}

/// 一段数据的期限 = RTT + 2.5×(bytes/带宽)，clamp [20s,180s]。
pub fn part_timeout(rtt: Duration, bps: Option<f64>, bytes: u64) -> Duration {
    match bps.filter(|b| b.is_finite() && *b > 0.0) {
        Some(b) => {
            let transfer = Duration::from_secs_f64(bytes as f64 / b);
            (rtt + transfer.mul_f64(2.5)).clamp(TIMEOUT_MIN, TIMEOUT_MAX)
        }
        None => TIMEOUT_UNKNOWN.clamp(TIMEOUT_MIN, TIMEOUT_MAX),
    }
}

/// 父链折算：子节点有效带宽 = min(自身, 父节点有效)。父测不出则不加约束。
pub fn combine_effective(
    nodes: &[PlannerNodeConfig],
    measured: &HashMap<String, f64>,
) -> HashMap<String, f64> {
    let mut eff: HashMap<String, f64> = HashMap::new();
    for _ in 0..nodes.len().max(1) {
        let mut changed = false;
        for n in nodes {
            if eff.contains_key(&n.id) {
                continue;
            }
            let self_m = match measured.get(&n.id) {
                Some(&m) if m > 0.0 => m,
                _ => continue,
            };
            let v = match &n.parent {
                Some(p) => match eff.get(p) {
                    Some(&pe) => self_m.min(pe),
                    None => match measured.get(p) {
                        Some(_) => continue,
                        None => self_m,
                    },
                },
                None => self_m,
            };
            eff.insert(n.id.clone(), v);
            changed = true;
        }
        if !changed {
            break;
        }
    }
    eff
}

/// 测序：主节点最先，其余父先于子（拓扑排序，环退化为配置序）。
fn probe_order(nodes: &[PlannerNodeConfig], main: &str) -> Vec<String> {
    let mut order: Vec<String> = Vec::with_capacity(nodes.len());
    if nodes.iter().any(|n| n.id == main) {
        order.push(main.to_string());
    }
    let mut remaining: Vec<&PlannerNodeConfig> = nodes.iter().filter(|n| n.id != main).collect();
    for _ in 0..nodes.len() {
        let mut progressed = false;
        remaining.retain(|n| {
            let parent_ready = match &n.parent {
                Some(p) => order.iter().any(|id| id == p),
                None => true,
            };
            if parent_ready {
                order.push(n.id.clone());
                progressed = true;
                false
            } else {
                true
            }
        });
        if remaining.is_empty() || !progressed {
            break;
        }
    }
    for n in remaining {
        order.push(n.id.clone());
    }
    order
}

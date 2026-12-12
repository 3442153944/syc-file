//! 范围调度器测试：区间规范化、按链路切段、失败重排、慢段/断链、尾段优选。

use super::*;

mod ranges;

fn node(id: &str, parent: Option<&str>) -> PlannerNodeConfig {
    PlannerNodeConfig {
        id: id.into(),
        url: format!("https://{id}.example/file"),
        parent: parent.map(|p| p.into()),
    }
}

fn input(nodes: Vec<PlannerNodeConfig>, main: &str, now: i64) -> PlannerInput {
    PlannerInput {
        total_size: 8 << 20,
        main_node: main.into(),
        now_ms: now,
        nodes,
        state: PersistedState::default(),
        adjust_cooldown_ms: 0,
        weight_exponent: DEFAULT_WEIGHT_EXPONENT,
    }
}

fn window(p: &Planner, id: &str) -> usize {
    p.windows()
        .into_iter()
        .find(|(node, _)| node == id)
        .map(|(_, w)| w)
        .unwrap_or(0)
}

fn report_probe_ok(p: &mut Planner, node: &str, kind: ProbeKind, bytes: u64, elapsed_ms: u64) {
    p.report(Report::ProbeOk {
        node: node.into(),
        kind,
        bytes,
        elapsed_ms,
        backend_node: "backend-1".into(),
    });
}

/// 跑完探测阶段。throughput_elapsed 控制吞吐样本耗时（决定测出的带宽档位）。
fn run_probes_with(mut p: Planner, fail: &[&str], throughput_elapsed: u64) -> Planner {
    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 100, "探测阶段死循环");
        match p.next_task() {
            Task::Probe(t) => {
                if fail.contains(&t.node.as_str()) {
                    p.report(Report::ProbeFailed {
                        node: t.node.clone(),
                        kind: t.kind,
                        elapsed_ms: 0,
                        bytes: t.bytes,
                    });
                } else {
                    let (elapsed, bytes) = match t.kind {
                        ProbeKind::Tiny => (20, 0u64),
                        ProbeKind::Throughput => (throughput_elapsed, PROBE_THROUGHPUT_BYTES),
                    };
                    report_probe_ok(&mut p, &t.node, t.kind, bytes, elapsed);
                }
            }
            Task::Wait => break,
            other => panic!("探测阶段意外任务: {:?}", other),
        }
    }
    p
}

fn run_probes(p: Planner, fail: &[&str]) -> Planner {
    run_probes_with(p, fail, 1_600)
}

fn chunk_or_panic(t: Task) -> ChunkTask {
    match t {
        Task::Chunk(t) => t,
        other => panic!("应派段，got {:?}", other),
    }
}

fn probe_or_panic(t: Task) -> ProbeTask {
    match t {
        Task::Probe(t) => t,
        other => panic!("应派探测，got {:?}", other),
    }
}

fn report_ok(p: &mut Planner, t: &ChunkTask) {
    p.report(Report::ChunkOk {
        seq: t.seq,
        bytes: t.bytes,
        elapsed_ms: 100,
    });
}

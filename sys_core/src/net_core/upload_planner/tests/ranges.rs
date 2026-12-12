use super::*;

#[test]
fn ranges_are_normalized_clamped_and_merged() {
    let p = Planner::new(input(vec![node("main", None)], "main", 1_000_000)).unwrap();
    let mut p = run_probes(p, &[]);
    // 乱序 + 重叠 + 越界（total = 8MiB）
    p.begin_transfer(
        "u1",
        &[
            (5 << 20, 6 << 20),
            (0, 2 << 20),
            (1 << 20, 3 << 20),
            (7 << 20, 9 << 20),
        ],
    );
    // 合并后：(0,3MiB) + (5,6MiB) + (7,8MiB) = 5MiB
    assert_eq!(p.remaining_bytes(), 5 << 20);
    let t = chunk_or_panic(p.next_task());
    assert_eq!(t.offset, 0);
}

#[test]
fn unknown_link_starts_with_min_part() {
    let mut p = Planner::new(input(vec![node("main", None)], "main", 1_000_000)).unwrap();
    p.begin_transfer("u1", &[(0, 1 << 20)]);
    let t = loop {
        match p.next_task() {
            Task::Probe(t) => p.report(Report::ProbeFailed {
                node: t.node.clone(),
                kind: t.kind,
                elapsed_ms: 0,
                bytes: t.bytes,
            }),
            Task::Chunk(t) => break t,
            other => panic!("意外任务: {:?}", other),
        }
    };
    assert_eq!(t.offset, 0);
    assert_eq!(t.bytes, MIN_PART, "无样本时应从小段慢启动");
}

#[test]
fn fast_link_uses_large_parts() {
    let mut inp = input(vec![node("main", None)], "main", 1_000_000);
    inp.total_size = 64 << 20;
    let mut p = run_probes_with(Planner::new(inp).unwrap(), &[], 100);
    p.begin_transfer("u1", &[(0, 20 << 20)]);
    let t = chunk_or_panic(p.next_task());
    assert_eq!(t.bytes, MAX_PART, "20MB/s 链路应按最大段发");
}

#[test]
fn failed_part_retries_same_offset_then_fails() {
    let mut p = run_probes(
        Planner::new(input(vec![node("main", None)], "main", 1_000_000)).unwrap(),
        &[],
    );
    p.begin_transfer("u1", &[(0, 1 << 20)]);
    let mut t = chunk_or_panic(p.next_task());
    for i in 0..CHUNK_ATTEMPTS {
        if i > 0 {
            t = chunk_or_panic(p.next_task());
            assert_eq!(t.offset, 0, "重试必须从同一 offset 继续");
        }
        p.report(Report::ChunkCongested { seq: t.seq });
    }
    assert!(matches!(p.next_task(), Task::Failed { .. }));
}

#[test]
fn slow_part_demotes_link_but_keeps_pool() {
    let mut p = run_probes(
        Planner::new(input(vec![node("main", None)], "main", 1_000_000)).unwrap(),
        &[],
    );
    p.begin_transfer("u1", &[(0, 1 << 20)]);
    let t = chunk_or_panic(p.next_task());
    p.report(Report::ChunkSlow {
        seq: t.seq,
        elapsed_ms: t.timeout_ms,
    });
    assert!(window(&p, "main") >= 1, "慢段只降级，不出池");
    let retry = chunk_or_panic(p.next_task());
    assert_eq!(retry.offset, 0);
}

#[test]
fn unavailable_part_requeues_and_link_rejoins() {
    let mut inp = input(
        vec![node("main", None), node("hk", Some("main"))],
        "main",
        1_000_000,
    );
    inp.total_size = 32 << 20;
    let mut p = run_probes(Planner::new(inp).unwrap(), &[]);
    p.begin_transfer("u1", &[(0, 16 << 20)]);
    let before = p.remaining_bytes();
    let mut parts = Vec::new();
    while let Task::Chunk(t) = p.next_task() {
        parts.push(t);
    }
    let dead = parts
        .iter()
        .find(|t| t.node == "hk")
        .cloned()
        .expect("hk 应参与");
    p.report(Report::ChunkUnavailable { seq: dead.seq });
    assert_eq!(window(&p, "hk"), 0);
    let inflight: u64 = parts.iter().map(|t| t.bytes).sum();
    assert_eq!(
        p.remaining_bytes(),
        before - inflight + dead.bytes,
        "失败段必须整段重排，且不能重复计数"
    );
    for t in parts.iter().filter(|t| t.seq != dead.seq) {
        report_ok(&mut p, t);
    }

    p.expire_rejoin_for_test("hk");
    let tiny = probe_or_panic(p.next_task());
    assert_eq!(tiny.node, "hk");
    assert_eq!(tiny.kind, ProbeKind::Tiny);
    report_probe_ok(&mut p, "hk", ProbeKind::Tiny, 0, 30);
    let bw = probe_or_panic(p.next_task());
    assert_eq!(bw.kind, ProbeKind::Throughput);
    report_probe_ok(&mut p, "hk", ProbeKind::Throughput, bw.bytes, 1_600);
    assert!(window(&p, "hk") >= 1, "重连成功后应重新入池");

    // 重排的那段最终要派出去（hk 或主节点均可），并且能收尾。
    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 50);
        match p.next_task() {
            Task::Chunk(t) => report_ok(&mut p, &t),
            Task::Done => break,
            Task::Wait => panic!("应能继续派发重排段"),
            other => panic!("意外任务: {:?}", other),
        }
    }
}

#[test]
fn tail_prefers_fastest_link() {
    let mut p = Planner::new(input(
        vec![node("fast", None), node("slow", None)],
        "fast",
        1_000_000,
    ))
    .unwrap();
    loop {
        match p.next_task() {
            Task::Probe(t) => {
                let (elapsed, bytes) = match (t.kind, t.node.as_str()) {
                    (ProbeKind::Throughput, "fast") => (100, PROBE_THROUGHPUT_BYTES),
                    (ProbeKind::Throughput, _) => (4_000, PROBE_THROUGHPUT_BYTES),
                    (ProbeKind::Tiny, _) => (20, 0u64),
                };
                report_probe_ok(&mut p, &t.node, t.kind, bytes, elapsed);
            }
            Task::Wait => break,
            other => panic!("探测阶段意外: {:?}", other),
        }
    }
    p.begin_transfer("u1", &[(0, 1 << 20), (2 << 20, 3 << 20)]);
    let first = chunk_or_panic(p.next_task());
    let second = chunk_or_panic(p.next_task());
    assert_eq!(first.node, "fast");
    assert_eq!(second.node, "fast");
}

#[test]
fn completed_ranges_finish_and_report_done() {
    let mut p = run_probes(
        Planner::new(input(vec![node("main", None)], "main", 1_000_000)).unwrap(),
        &[],
    );
    p.begin_transfer("u1", &[(0, 256 << 10), (1 << 20, (1 << 20) + (256 << 10))]);
    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 100);
        match p.next_task() {
            Task::Chunk(t) => report_ok(&mut p, &t),
            Task::Done => break,
            Task::Wait => panic!("按序回报不应 Wait"),
            other => panic!("意外: {:?}", other),
        }
    }
    assert_eq!(p.remaining_bytes(), 0);
}

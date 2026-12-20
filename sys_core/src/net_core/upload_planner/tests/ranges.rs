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

#[test]
fn low_probe_does_not_lock_fast_transfers() {
    let mut inp = input(vec![node("main", None)], "main", 1_000_000);
    inp.total_size = 256 << 20;
    let mut p = run_probes_with(Planner::new(inp).unwrap(), &[], 4_000);
    p.begin_transfer("grow", &[(0, 256 << 20)]);
    let mut t = chunk_or_panic(p.next_task());
    for _ in 0..4 {
        let prev = t.bytes;
        let lanes = window(&p, "main");
        for i in 0..lanes {
            report_ok(&mut p, &t);
            t = chunk_or_panic(p.next_task());
            if i + 1 < lanes {
                assert_eq!(t.bytes, prev, "不满一轮不能翻倍");
            }
        }
        assert_eq!(t.bytes, (prev * 2).min(MAX_PART));
    }
    let large = t.bytes;
    p.report(Report::ChunkOk {
        seq: t.seq,
        bytes: large,
        elapsed_ms: 4000,
    });
    assert_eq!(chunk_or_panic(p.next_task()).bytes, large / 2);
    assert!(growth_cap(124_062.0, 32) > 3);
    assert_eq!(growth_cap(124_062.0, 8), 8);
}

#[test]
fn healthy_batches_raise_concurrency_and_respect_memory_limit() {
    let mut inp = input(vec![node("main", None)], "main", 1_000_000);
    inp.total_size = 512 << 20;
    let mut p = run_probes_with(Planner::new(inp).unwrap(), &[], 4_000);
    p.begin_transfer("batch", &[(0, 512 << 20)]);
    let mut peak = 0;
    for _ in 0..10 {
        let mut batch = Vec::new();
        while let Task::Chunk(t) = p.next_task() {
            batch.push(t);
        }
        let bytes: u64 = batch.iter().map(|t| t.bytes).sum();
        assert!(bytes <= MEM_BUDGET_PER_NODE);
        assert!(!batch.is_empty());
        eprintln!("batch={} bytes={}", batch.len(), bytes);
        assert!(batch.len() <= peak + 1 || peak == 0);
        peak = peak.max(batch.len());
        std::thread::sleep(std::time::Duration::from_millis(INCREASE_COOLDOWN_MS + 10));
        for t in batch {
            p.report(Report::ChunkOk {
                seq: t.seq,
                bytes: t.bytes,
                elapsed_ms: 850,
            });
        }
    }
    assert!(peak > 3);
    // 保留已增长的窗口，用小于 32 MiB 的区间单独验证普通慢片降窗。
    // 大区间运行超过三秒可能抽到试探片，试探超时按设计不惩罚正常窗口。
    p.begin_transfer("ordinary-slow", &[(0, 8 << 20)]);
    let before = window(&p, "main");
    let t = chunk_or_panic(p.next_task());
    p.report(Report::ChunkSlow {
        seq: t.seq,
        elapsed_ms: 20000,
    });
    assert!(window(&p, "main") < before);
}

#[test]
fn contiguous_bulk_uses_both_links_and_stalled_tail_moves_once() {
    let mut inp = input(
        vec![node("fast", None), node("slow", None)],
        "fast",
        1_000_000,
    );
    inp.total_size = 128 << 20;
    let mut p = run_probes_with(Planner::new(inp).unwrap(), &[], 4000);
    p.begin_transfer("bulk", &[(0, 128 << 20)]);
    let a = chunk_or_panic(p.next_task());
    let b = chunk_or_panic(p.next_task());
    assert_ne!(a.node, b.node);
    let (fast, slow) = if a.node == "fast" { (a, b) } else { (b, a) };
    report_ok(&mut p, &fast);
    p.report(Report::ChunkOk {
        seq: slow.seq,
        bytes: slow.bytes,
        elapsed_ms: 1800,
    });
    let mut pending = vec![];
    while let Task::Chunk(t) = p.next_task() {
        pending.push(t);
    }
    let stuck = pending.iter().find(|t| t.node == "slow").unwrap().seq;
    assert!(p.tail_alarm(std::time::Instant::now()).is_none());
    for t in pending {
        if t.seq != stuck {
            report_ok(&mut p, &t);
        }
    }
    while let Task::Chunk(t) = p.next_task() {
        report_ok(&mut p, &t);
    }
    let now = std::time::Instant::now();
    let (delay, seq, elapsed_ms) = p.tail_alarm(now).unwrap();
    assert_eq!(seq, stuck);
    assert!(delay.as_secs_f64() <= 4.5);
    assert!(p
        .tail_alarm(now + std::time::Duration::from_secs(5))
        .unwrap()
        .0
        .is_zero());
    p.report(Report::ChunkSlow { seq, elapsed_ms });
    assert!(!p.is_chunk_inflight(stuck));
    let retry = chunk_or_panic(p.next_task());
    assert_eq!(retry.node, "fast");
    assert!(p.tail_alarm(now).is_none());
    report_ok(&mut p, &retry);
    while let Task::Chunk(t) = p.next_task() {
        report_ok(&mut p, &t);
    }
    assert!(matches!(p.next_task(), Task::Done));
}

#[test]
fn transfer_uses_payload_instead_of_large_refinement() {
    let mut p = Planner::new(input(vec![node("main", None)], "main", 1_000_000)).unwrap();
    p.begin_transfer("probe", &[(0, 8 << 20)]);
    let mut probes = 0;
    loop {
        match p.next_task() {
            Task::Probe(t) => {
                assert!(t.bytes <= PROBE_SMALL_BYTES);
                probes += 1;
                assert!(probes <= 2);
                report_probe_ok(&mut p, &t.node, t.kind, t.bytes, 30);
            }
            Task::Chunk(_) => break,
            other => panic!("{:?}", other),
        }
    }
    assert_eq!(probes, 2);
}

#[test]
fn large_part_tolerates_queueing_but_not_stalls() {
    let mut inp = input(vec![node("fast", None)], "fast", 1_000_000);
    inp.total_size = 256 << 20;
    let mut p = run_probes_with(Planner::new(inp).unwrap(), &[], 100);
    p.begin_transfer("large", &[(0, 256 << 20)]);
    let a = chunk_or_panic(p.next_task());
    assert_eq!(a.bytes, MAX_PART);
    let before = window(&p, "fast");
    p.report(Report::ChunkOk {
        seq: a.seq,
        bytes: a.bytes,
        elapsed_ms: 3200,
    });
    assert_eq!(window(&p, "fast"), before);
    let b = chunk_or_panic(p.next_task());
    assert_eq!(b.bytes, MAX_PART);
    p.report(Report::ChunkOk {
        seq: b.seq,
        bytes: b.bytes,
        elapsed_ms: 12000,
    });
    assert_eq!(chunk_or_panic(p.next_task()).bytes, MAX_PART / 2);
}

#[test]
fn stable_low_rtt_link_can_try_a_second_stream() {
    let mut inp = input(
        vec![node("main", None), node("near", None)],
        "main",
        1_000_000,
    );
    inp.total_size = 128 << 20;
    let mut p = run_probes_with(Planner::new(inp).unwrap(), &[], 16000);
    p.begin_transfer("stable", &[(0, 128 << 20)]);
    let mut count = 0;
    for _ in 0..30 {
        let a = chunk_or_panic(p.next_task());
        if a.node == "near" {
            count += 1;
            assert_eq!(a.bytes, 256 << 10);
            p.report(Report::ChunkOk {
                seq: a.seq,
                bytes: a.bytes,
                elapsed_ms: 2100,
            });
            if count == 4 {
                break;
            }
        } else {
            p.report(Report::ChunkOk {
                seq: a.seq,
                bytes: a.bytes,
                elapsed_ms: 1500,
            });
        }
    }
    assert_eq!(count, 4);
    assert_eq!(window(&p, "near"), 2);
}

#[test]
fn pipeline_borrows_only_one_slot_and_ignores_stale_signals() {
    for elapsed in [100, 16000] {
        let mut inp = input(vec![node("main", None)], "main", 1_000_000);
        inp.total_size = 256 << 20;
        let mut p = run_probes_with(Planner::new(inp).unwrap(), &[], elapsed);
        p.begin_transfer("pipeline", &[(0, 256 << 20)]);
        let warm = chunk_or_panic(p.next_task());
        p.report(Report::ChunkOk {
            seq: warm.seq,
            bytes: warm.bytes,
            elapsed_ms: 1200,
        });
        let mut batch = vec![];
        while let Task::Chunk(t) = p.next_task() {
            batch.push(t);
        }
        assert_eq!(batch.len(), window(&p, "main"));
        p.body_stage(warm.seq, false);
        assert!(matches!(p.next_task(), Task::Wait));
        for t in &batch {
            p.body_stage(t.seq, false);
            p.body_stage(t.seq, true);
        }
        let extra = chunk_or_panic(p.next_task());
        assert_eq!(
            extra.offset,
            batch.last().unwrap().offset + batch.last().unwrap().bytes
        );
        assert!(matches!(p.next_task(), Task::Wait));
        assert_eq!(batch.len(), window(&p, "main"));
        assert!(p.pipeline_stats()[0].6 <= MEM_BUDGET_PER_NODE);
        assert_eq!(p.pipeline_stats()[0].5, 1);
    }
}

#[test]
fn each_node_can_refill_but_tail_cannot() {
    let mut inp = input(vec![node("one", None), node("two", None)], "one", 1_000_000);
    inp.total_size = 128 << 20;
    let mut p = run_probes_with(Planner::new(inp).unwrap(), &[], 16000);
    p.begin_transfer("two-links", &[(0, 128 << 20)]);
    let mut batch = vec![];
    while let Task::Chunk(t) = p.next_task() {
        batch.push(t);
    }
    for t in batch {
        p.report(Report::ChunkOk {
            seq: t.seq,
            bytes: t.bytes,
            elapsed_ms: 1200,
        });
    }
    let mut slots = vec![];
    while let Task::Chunk(t) = p.next_task() {
        slots.push(t);
    }
    for t in &slots {
        p.body_stage(t.seq, false);
    }
    let first = chunk_or_panic(p.next_task());
    let second = chunk_or_panic(p.next_task());
    assert_ne!(first.node, second.node);
    assert!(matches!(p.next_task(), Task::Wait));
    for t in slots.iter().chain([&first, &second]) {
        p.report(Report::ChunkOk {
            seq: t.seq,
            bytes: t.bytes,
            elapsed_ms: 1200,
        });
    }
    p.begin_transfer("tail", &[(0, 1 << 20)]);
    let mut tail = vec![];
    while let Task::Chunk(t) = p.next_task() {
        tail.push(t);
    }
    assert!(!tail.is_empty());
    assert!(p.remaining_bytes() > 0);
    for t in tail {
        p.body_stage(t.seq, false);
    }
    assert!(matches!(p.next_task(), Task::Wait));
}

#[test]
fn burst_starts_are_spread_only_inside_the_same_busy_link() {
    let mut inp = input(vec![node("main", None)], "main", 1_000_000);
    inp.total_size = 512 << 20;
    let mut p = run_probes_with(Planner::new(inp).unwrap(), &[], 100);
    p.begin_transfer("pace", &[(0, 512 << 20)]);
    let warm = chunk_or_panic(p.next_task());
    p.report(Report::ChunkOk {
        seq: warm.seq,
        bytes: warm.bytes,
        elapsed_ms: 1200,
    });
    let first = chunk_or_panic(p.next_task());
    let now = std::time::Instant::now();
    assert_eq!(p.reserve_start(first.seq, now), now);
    let second = chunk_or_panic(p.next_task());
    let t2 = p.reserve_start(second.seq, now);
    assert!(t2 > now && t2 <= now + std::time::Duration::from_millis(180));
    let third = chunk_or_panic(p.next_task());
    let t3 = p.reserve_start(third.seq, now);
    assert!(t3 > t2 && t3 <= now + std::time::Duration::from_millis(480));
    for part in [first, second, third] {
        p.report(Report::ChunkOk {
            seq: part.seq,
            bytes: part.bytes,
            elapsed_ms: 1200,
        });
    }
    p.begin_transfer("tail", &[(0, 4 << 20)]);
    let a = chunk_or_panic(p.next_task());
    let b = chunk_or_panic(p.next_task());
    assert_eq!(p.reserve_start(a.seq, now), now);
    assert_eq!(p.reserve_start(b.seq, now), now);
}

#[test]
fn large_parallel_upload_filters_isolated_late_successes() {
    let mut inp = input(vec![node("main", None)], "main", 1_000_000);
    inp.total_size = 512 << 20;
    let mut p = run_probes_with(Planner::new(inp).unwrap(), &[], 100);
    p.begin_transfer("late", &[(0, 512 << 20)]);
    assert!(window(&p, "main") >= 3);
    let mut batch: Vec<_> = (0..3).map(|_| chunk_or_panic(p.next_task())).collect();
    let size = batch[0].bytes;
    assert_eq!(size, 8 << 20);
    // 按每片派发时的动态门限构造迟到样本，中间一次正常成功应清零计数。
    for (i, late) in [true, false, true, true].into_iter().enumerate() {
        let t = batch.remove(0);
        let limit = p.test_slow_threshold_ms(t.seq);
        let ms = if late { limit + 100 } else { 1200 };
        p.report(Report::ChunkOk {
            seq: t.seq,
            bytes: size,
            elapsed_ms: ms,
        });
        let next = chunk_or_panic(p.next_task());
        assert_eq!(next.bytes, if i == 3 { size / 2 } else { size });
        batch.push(next);
    }
}

#[test]
fn stable_four_mib_chunks_can_grow_past_three_without_doubling_part() {
    let mut inp = input(vec![node("main", None)], "main", 1_000_000);
    inp.total_size = 512 << 20;
    let mut p = run_probes_with(Planner::new(inp).unwrap(), &[], 100);
    p.begin_transfer("ramp", &[(0, 512 << 20)]);
    for _ in 0..2 {
        let t = chunk_or_panic(p.next_task());
        let ms = p.test_slow_threshold_ms(t.seq) + 100;
        p.report(Report::ChunkOk {
            seq: t.seq,
            bytes: t.bytes,
            elapsed_ms: ms,
        });
    }
    assert_eq!(window(&p, "main"), 3);
    for _ in 0..16 {
        let t = chunk_or_panic(p.next_task());
        assert_eq!(t.bytes, 4 << 20);
        p.report(Report::ChunkOk {
            seq: t.seq,
            bytes: t.bytes,
            elapsed_ms: 1350,
        });
        if window(&p, "main") == 4 {
            break;
        }
    }
    assert_eq!(window(&p, "main"), 4);
}

#[test]
fn stale_fast_chunk_cannot_double_a_new_large_window() {
    let mut inp = input(vec![node("main", None)], "main", 1_000_000);
    inp.total_size = 512 << 20;
    let mut p = run_probes_with(Planner::new(inp).unwrap(), &[], 100);
    p.begin_transfer("growth", &[(0, 512 << 20)]);
    for _ in 0..2 {
        let t = chunk_or_panic(p.next_task());
        let ms = p.test_slow_threshold_ms(t.seq) + 100;
        p.report(Report::ChunkOk {
            seq: t.seq,
            bytes: t.bytes,
            elapsed_ms: ms,
        });
    }
    let old = chunk_or_panic(p.next_task());
    assert_eq!(old.bytes, 4 << 20);
    for _ in 0..6 {
        let t = chunk_or_panic(p.next_task());
        p.report(Report::ChunkOk {
            seq: t.seq,
            bytes: t.bytes,
            elapsed_ms: 950,
        });
    }
    assert_eq!(window(&p, "main"), 4);
    p.report(Report::ChunkOk {
        seq: old.seq,
        bytes: old.bytes,
        elapsed_ms: 500,
    });
    for _ in 0..8 {
        let t = chunk_or_panic(p.next_task());
        assert_eq!(t.bytes, 4 << 20);
        p.report(Report::ChunkOk {
            seq: t.seq,
            bytes: t.bytes,
            elapsed_ms: 500,
        });
    }
    assert_eq!(chunk_or_panic(p.next_task()).bytes, 8 << 20);
}

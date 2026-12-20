//! 上传协议 v2 的平台侧主循环：算整文件哈希 → 流式 init → 多路径按区间传输 →
//! complete；整文件校验失败时按块修复，只重传坏区间。
//!
//! 调度器（`upload_planner`）只做决策；这里负责把 `Task` 变成 tokio 任务、把结果喂回去，
//! 并处理会话过期（404 → Reinit → 重新 init 后 resume）。

use super::executor::{self, Outcome};
use super::logging::{self, NodeStat};
use super::protocol::UploadCompleteData;
use super::session;
use super::stream_session;
use super::Client;
use super::{PlannerSettings, ProgressFn, UploadOptions};
use crate::file_core::file;
use crate::net_core::upload_planner as planner;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};

/// 传输循环在 channel 与在途任务都无进展时的停滞保护。Recover 是 planner 的显式恢复
/// 等待，不走这个超时。
const STALL_TIMEOUT: Duration = Duration::from_secs(240);

/// 修复校验的块大小与单页块数（与后端 /upload/verify 的上限一致）。
const VERIFY_BLOCK: u64 = 1 << 20;
const VERIFY_PAGE_BLOCKS: usize = 4096;
const MAX_REPAIR_ROUNDS: usize = 3;

/// 一次上传的总编排。
pub(super) async fn run(
    client: &Client,
    file_path: &Path,
    remote_dir: &str,
    options: &UploadOptions,
    on_progress: ProgressFn,
    settings: &PlannerSettings,
) -> Result<serde_json::Value, String> {
    let total = std::fs::metadata(file_path)
        .map_err(|e| format!("读取文件信息失败: {e}"))?
        .len() as i64;
    if total <= 0 {
        return Err("不支持上传空文件".into());
    }
    let file_name = file_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let file_hash_hex = file_hash_hex(file_path).await?;
    on_progress(0, total);

    let (nodes, main_node) = effective_nodes(client, settings);
    logging::log_plan_start(
        client,
        &nodes,
        &settings.state,
        &main_node,
        total as u64,
        options.quick_share,
    );
    let mut planner = planner::Planner::new(planner::PlannerInput {
        total_size: total as u64,
        main_node: main_node.clone(),
        now_ms: logging::now_ms(),
        nodes: nodes.clone(),
        state: settings.state.clone(),
        adjust_cooldown_ms: planner::ADJUST_COOLDOWN_MS,
        weight_exponent: planner::DEFAULT_WEIGHT_EXPONENT,
    })?;

    let init = match stream_session::stream_init(
        client,
        &file_name,
        remote_dir,
        total,
        &file_hash_hex,
        &options.device_id,
        &options.on_conflict,
        options.sync_base.as_deref(),
        options.quick_share,
    )
    .await
    {
        Ok(i) => i,
        Err(e) => {
            logging::persist_planner_state(client, &planner);
            return Err(e);
        }
    };

    // 秒传没有建会话，不能调 complete；文件名和路径以服务端返回值为准。
    if init.instant {
        if options.quick_share {
            return Err("快传收到意外的秒传响应".into());
        }
        on_progress(total, total);
        let name = if init.file_name.is_empty() {
            file_name
        } else {
            init.file_name.clone()
        };
        let path = if init.storage_path.is_empty() {
            format!("{}/{}", remote_dir.trim_end_matches(['/', '\\']), name)
        } else {
            init.storage_path.clone()
        };
        logging::persist_planner_state(client, &planner);
        let data = UploadCompleteData {
            file_id: 0,
            file_name: name,
            storage_path: path,
            file_size: total,
            file_hash: file_hash_hex,
            synced: true,
        };
        return serde_json::to_value(&data).map_err(|e| format!("序列化上传结果失败: {}", e));
    }

    let mut upload_id = init.upload_id.clone();
    let committed = Arc::new(AtomicI64::new(init.received_bytes.max(0)));
    on_progress(init.received_bytes.max(0), total);
    planner.begin_transfer(&upload_id, &init.missing_ranges());
    logging::log_initial_windows(client, &planner);

    let mut stats: HashMap<String, NodeStat> = HashMap::new();
    let mut dispatch_bytes: HashMap<String, (u64, u64)> = HashMap::new();
    let transfer_started = Instant::now();

    // 第一轮：把 init 返回的缺失区间传完。
    let mut transfer = transfer_until_done(
        client,
        file_path,
        &mut planner,
        &mut upload_id,
        total,
        &file_name,
        remote_dir,
        options,
        &file_hash_hex,
        &on_progress,
        &committed,
        &mut stats,
        &mut dispatch_bytes,
    )
    .await;

    // 修复轮：complete 整文件校验失败 → 按块定位坏区间 → 只重传这些区间 → 再 complete。
    let mut repair_round = 0usize;
    let result: Result<serde_json::Value, String> = loop {
        if let Err(e) = &transfer {
            break Err(e.clone());
        }
        let candidates = complete_candidates(client, &nodes);
        let complete = if options.quick_share {
            session::complete_quick_share(client, &upload_id, &options.device_id, candidates).await
        } else {
            session::complete_upload_recovering(client, &upload_id, &options.device_id, candidates)
                .await
        };
        match complete {
            Ok(v) => {
                on_progress(total, total);
                break Ok(v);
            }
            Err(e) if e.verify_failed() && repair_round < MAX_REPAIR_ROUNDS => {
                repair_round += 1;
                client.warn(
                    "upload",
                    format!(
                        "[upload] 整文件校验失败，第 {} 轮按块修复: {}",
                        repair_round,
                        e.into_message()
                    ),
                );
                let bad = match repair_blocks(
                    client,
                    file_path,
                    &upload_id,
                    total,
                    &on_progress,
                    &committed,
                )
                .await
                {
                    Ok(v) => v,
                    Err(err) => break Err(err),
                };
                if bad.is_empty() {
                    // 后端校验失败但逐块都对：可能上一轮 complete 的写盘未完全可见，重试一次即可。
                    if repair_round >= MAX_REPAIR_ROUNDS {
                        break Err("整文件校验失败且未定位到坏块".into());
                    }
                    continue;
                }
                client.warn(
                    "upload",
                    format!(
                        "[upload] 定位到 {} 个坏区间（共 {}B），只重传这些范围",
                        bad.len(),
                        bad.iter().map(|(s, e)| e - s).sum::<u64>()
                    ),
                );
                planner.begin_transfer(&upload_id, &bad);
                transfer = transfer_until_done(
                    client,
                    file_path,
                    &mut planner,
                    &mut upload_id,
                    total,
                    &file_name,
                    remote_dir,
                    options,
                    &file_hash_hex,
                    &on_progress,
                    &committed,
                    &mut stats,
                    &mut dispatch_bytes,
                )
                .await;
            }
            Err(e) => break Err(e.into_message()),
        }
    };

    logging::persist_planner_state(client, &planner);
    logging::log_transfer_summary(
        client,
        &nodes,
        &planner.windows(),
        &stats,
        &HashMap::new(),
        &HashMap::new(),
        &HashMap::new(),
        "",
        transfer_started.elapsed(),
        options.quick_share,
    );
    result
}

async fn file_hash_hex(path: &Path) -> Result<String, String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || file::file_blake3_hex(&path))
        .await
        .map_err(|e| format!("哈希任务失败: {e}"))?
        .map_err(|e| format!("计算文件哈希失败: {e}"))
}

/// complete 的后端候选：所有配置入口 + 当前激活入口（同后端，优先 https，去重由会话层做）。
fn complete_candidates(client: &Client, nodes: &[planner::PlannerNodeConfig]) -> Vec<String> {
    let mut urls: Vec<String> = nodes.iter().map(|n| n.url.clone()).collect();
    urls.push(client.server_url().to_string());
    urls
}

/// 节点池为空时退化为「当前激活入口」单链路（Android/鸿蒙宿主可以只给 base_url）。
fn effective_nodes(
    client: &Client,
    settings: &PlannerSettings,
) -> (Vec<planner::PlannerNodeConfig>, String) {
    if settings.nodes.is_empty() {
        let url = client.server_url().trim_end_matches('/').to_string();
        (
            vec![planner::PlannerNodeConfig {
                id: "active".to_string(),
                url,
                parent: None,
            }],
            "active".to_string(),
        )
    } else {
        (settings.nodes.clone(), settings.main_node.clone())
    }
}

/// 按块把客户端期望哈希发给后端逐块比对，返回需要重传的坏区间并更新已确认进度。
async fn repair_blocks(
    client: &Client,
    file_path: &Path,
    upload_id: &str,
    total: i64,
    on_progress: &ProgressFn,
    committed: &AtomicI64,
) -> Result<Vec<(u64, u64)>, String> {
    let total_u = total as u64;
    let blocks = total_u.div_ceil(VERIFY_BLOCK);
    let mut bad: Vec<(u64, u64)> = Vec::new();
    let mut start = 0u64;
    while start < blocks {
        let count = ((blocks - start) as usize).min(VERIFY_PAGE_BLOCKS);
        let path = file_path.to_path_buf();
        let hashes = tokio::task::spawn_blocking(move || {
            file::block_hashes(&path, VERIFY_BLOCK, start, count, total_u)
        })
        .await
        .map_err(|e| format!("块哈希任务失败: {e}"))?
        .map_err(|e| format!("计算块哈希失败: {e}"))?;
        let data =
            stream_session::verify_blocks(client, upload_id, VERIFY_BLOCK, start, &hashes).await?;
        let received = data.received_bytes.max(0);
        committed.store(received, Ordering::Relaxed);
        on_progress(received, total);
        bad.extend(data.bad_ranges());
        start += count as u64;
    }
    // 合并相邻坏区间，减少重传轮次。
    bad.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(bad.len());
    for (s, e) in bad {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }
    Ok(merged)
}

struct PartMeta {
    node: String,
    bytes: u64,
}

/// 传输到 planner 报告 Done。会话过期会自动重新 init 并 resume，返回值只代表本次区间传完
/// 或不可恢复的失败。
#[allow(clippy::too_many_arguments)]
async fn transfer_until_done(
    client: &Client,
    file_path: &Path,
    planner: &mut planner::Planner,
    upload_id: &mut String,
    total: i64,
    file_name: &str,
    remote_dir: &str,
    options: &UploadOptions,
    file_hash_hex: &str,
    on_progress: &ProgressFn,
    committed: &AtomicI64,
    stats: &mut HashMap<String, NodeStat>,
    dispatch_bytes: &mut HashMap<String, (u64, u64)>,
) -> Result<(), String> {
    let (tx, mut rx) = mpsc::channel::<Outcome>(64);
    let mut tasks: JoinSet<()> = JoinSet::new();
    let mut handles: HashMap<u64, (String, AbortHandle)> = HashMap::new();
    let mut metas: HashMap<u64, PartMeta> = HashMap::new();
    // 每片最多两个通知，完成/取消后按 seq 忽略迟到通知。
    let (stage_tx, mut stage_rx) = mpsc::unbounded_channel::<(u64, bool)>();
    let mut last_trace = Instant::now();
    let mut last_bytes = committed.load(Ordering::Relaxed);
    let mut last_state = HashMap::new();
    let mut pacing: HashMap<String, (u32, u128)> = HashMap::new();
    let mut stall_at = tokio::time::Instant::now() + STALL_TIMEOUT;

    loop {
        if last_trace.elapsed() >= Duration::from_secs(1) {
            let elapsed = last_trace.elapsed().as_secs_f64();
            let now_bytes = committed.load(Ordering::Relaxed);
            let mut entries = Vec::new();
            for (id, w, size, active, queued, extra, bytes, growth) in planner.pipeline_stats() {
                let ok = stats.get(&id).map_or(0, |st| st.bytes);
                let prev = last_state
                    .insert(id.clone(), (w, size, ok))
                    .unwrap_or((w, size, 0));
                let reason = if w < prev.0 || size < prev.1 {
                    "down"
                } else if w > prev.0 {
                    "window_up"
                } else if size > prev.1 {
                    "part_up"
                } else {
                    "hold"
                };
                let (delayed, max_ms) = pacing.remove(&id).unwrap_or_default();
                entries.push(format!("{id}:w={w},part={size},active={active},body_done={queued},early={extra},inflight_B={bytes},ok_Bps={:.0},adjust={reason},staggered={delayed},max_delay_ms={max_ms},{growth}",ok.saturating_sub(prev.2) as f64/elapsed));
            }
            client.info(
                "upload",
                format!(
                    "[pipeline] ack_Bps={:.0} remaining_B={} {}",
                    (now_bytes - last_bytes).max(0) as f64 / elapsed,
                    planner.remaining_bytes(),
                    entries.join(" ")
                ),
            );
            last_trace = Instant::now();
            last_bytes = now_bytes;
        }
        match planner.next_task() {
            planner::Task::Chunk(t) => {
                let meta = PartMeta {
                    node: t.node.clone(),
                    bytes: t.bytes,
                };
                stats.entry(t.node.clone()).or_default().dispatched += 1;
                let dispatch = dispatch_bytes.entry(t.node.clone()).or_insert((0, 0));
                dispatch.0 += 1;
                dispatch.1 += t.bytes;

                let tx = tx.clone();
                let client = client.clone();
                let path = file_path.to_path_buf();
                let uid = upload_id.clone();
                let seq = t.seq;
                let now = Instant::now();
                let start = planner.reserve_start(seq, now);
                if start > now {
                    let entry = pacing.entry(t.node.clone()).or_default();
                    entry.0 += 1;
                    entry.1 = entry.1.max((start - now).as_millis());
                }
                let sender = stage_tx.clone();
                let stage = Box::new(move |done: bool| {
                    let _ = sender.send((seq, done));
                });
                stall_at = tokio::time::Instant::now() + STALL_TIMEOUT;
                let handle = tasks.spawn(async move {
                    if start > now {
                        tokio::time::sleep_until(tokio::time::Instant::from_std(start)).await;
                    }
                    let outcome =
                        executor::execute_chunk(&client, &path, &uid, total, &t, Some(stage)).await;
                    let _ = tx.send(outcome).await;
                });
                handles.insert(seq, (meta.node.clone(), handle));
                metas.insert(seq, meta);
            }
            planner::Task::Probe(t) => {
                let tx = tx.clone();
                let client = client.clone();
                tasks.spawn(async move {
                    let outcome = executor::run_probe(&client, &t).await;
                    let _ = tx.send(outcome).await;
                });
            }
            planner::Task::Recover { after_ms } => {
                tokio::time::sleep(Duration::from_millis(after_ms)).await;
            }
            planner::Task::Reinit => {
                // 旧会话的在途结果不能污染新会话：全部取消并清空。
                tasks.abort_all();
                handles.clear();
                metas.clear();
                while tasks.join_next().await.is_some() {}
                while rx.try_recv().is_ok() {}
                client.warn(
                    "upload",
                    format!("[upload] 会话过期，重新 init 后续传: {file_name}"),
                );
                let init = stream_session::stream_init(
                    client,
                    file_name,
                    remote_dir,
                    total,
                    file_hash_hex,
                    &options.device_id,
                    &options.on_conflict,
                    options.sync_base.as_deref(),
                    options.quick_share,
                )
                .await?;
                if init.instant {
                    return Err("上传中途收到秒传响应".into());
                }
                *upload_id = init.upload_id.clone();
                let received = init.received_bytes.max(0);
                committed.store(received, Ordering::Relaxed);
                on_progress(received, total);
                planner.resume(upload_id, &init.missing_ranges());
                last_bytes = received;
                stall_at = tokio::time::Instant::now() + STALL_TIMEOUT;
            }
            planner::Task::Wait => {
                let alarm = planner.tail_alarm(Instant::now());
                let wake = if tasks.is_empty() {
                    tokio::select! {
                        o = rx.recv() => o.map(Wake::Outcome),
                        _ = tokio::time::sleep(STALL_TIMEOUT) => Some(Wake::Stalled),
                    }
                } else {
                    tokio::select! {
                        biased;
                        o = rx.recv() => o.map(Wake::Outcome),
                        _ = tokio::time::sleep(alarm.map_or(STALL_TIMEOUT, |v| v.0)), if alarm.is_some() => {
                            let (_,seq,elapsed_ms) = alarm.unwrap();
                            Some(Wake::Outcome(Outcome::Report(planner::Report::ChunkSlow { seq, elapsed_ms })))
                        }
                        _ = tokio::time::sleep_until(stall_at) => Some(Wake::Stalled),
                        Some((seq,queued)) = stage_rx.recv() => {
                            planner.body_stage(seq,queued);
                            continue;
                        }
                        _ = tokio::time::sleep(Duration::from_secs(1).saturating_sub(last_trace.elapsed())) => continue,
                        j = tasks.join_next() => Some(Wake::TaskDone(j)),
                    }
                };
                stall_at = tokio::time::Instant::now() + STALL_TIMEOUT;
                match wake {
                    Some(Wake::Outcome(Outcome::Report(r))) => {
                        if let planner::Report::ChunkOk { seq, bytes, .. } = &r {
                            if !planner.is_chunk_inflight(*seq) {
                                continue;
                            }
                            let got = committed.fetch_add(*bytes as i64, Ordering::Relaxed)
                                + *bytes as i64;
                            on_progress(got.min(total), total);
                            if let Some(meta) = metas.get(seq) {
                                let st = stats.entry(meta.node.clone()).or_default();
                                st.ok += 1;
                                st.bytes += meta.bytes;
                                if let planner::Report::ChunkOk { elapsed_ms, .. } = &r {
                                    st.active_ms += *elapsed_ms;
                                }
                            }
                        }
                        if let planner::Report::ChunkUnavailable { seq } = &r {
                            if let Some((_, handle)) = handles.get(seq) {
                                handle.abort();
                            }
                        }
                        record_failure(&r, &metas, stats);
                        planner.report(r);
                        handles.retain(|seq, (_, handle)| {
                            if planner.is_chunk_inflight(*seq) {
                                return true;
                            }
                            handle.abort();
                            false
                        });
                        metas.retain(|seq, _| planner.is_chunk_inflight(*seq));
                    }
                    Some(Wake::Outcome(Outcome::Fatal(e))) => return Err(e),
                    Some(Wake::TaskDone(Some(Ok(())))) => {}
                    Some(Wake::TaskDone(Some(Err(e)))) => {
                        if e.is_cancelled() {
                            continue;
                        }
                        return Err(format!("上传任务异常: {}", e));
                    }
                    Some(Wake::TaskDone(None)) => {}
                    None | Some(Wake::Stalled) => {
                        return Err("上传调度停滞：在途段长时间无响应".into())
                    }
                }
            }
            planner::Task::Done => return Ok(()),
            planner::Task::Failed { reason } => return Err(reason),
        }
    }
}

fn record_failure(
    r: &planner::Report,
    metas: &HashMap<u64, PartMeta>,
    stats: &mut HashMap<String, NodeStat>,
) {
    let (seq, reason) = match r {
        planner::Report::ChunkCongested { seq } => (*seq, "拥塞"),
        planner::Report::ChunkSlow { seq, .. } => (*seq, "慢段"),
        planner::Report::ChunkUnavailable { seq } => (*seq, "断链"),
        planner::Report::ChunkDataError { seq } => (*seq, "数据错误"),
        _ => return,
    };
    let Some(meta) = metas.get(&seq) else {
        return;
    };
    let st = stats.entry(meta.node.clone()).or_default();
    if reason == "慢段" {
        st.slow += 1;
    } else {
        st.failed += 1;
        st.last_error = reason.to_string();
    }
}

enum Wake {
    Outcome(Outcome),
    TaskDone(Option<Result<(), tokio::task::JoinError>>),
    Stalled,
}

use super::logging::fmt_bps;
use super::session::is_temporary_error;
use super::{Client, Response};
use crate::net_core::upload_planner as planner;
use std::path::Path;
use std::time::{Duration, Instant};

/// 平台侧执行结果：正常 Report 喂回 planner；Fatal 是平台级失败（取消 / 读文件失败），
/// 没法也不应交给 planner 重排，整趟上传直接失败。
pub(super) enum Outcome {
    Report(planner::Report),
    Fatal(String),
}

/// 段期限：planner 按链路带宽算好（20s~180s），平台只负责在到期时把它当慢段回报。
/// 不再有旧的 10 秒硬期限——那会把弱网上的大段全部判死，是节点出池的主因。
fn part_deadline(t: &planner::ChunkTask) -> Duration {
    let from_task = Duration::from_millis(t.timeout_ms);
    if from_task.is_zero() {
        planner::TIMEOUT_UNKNOWN
    } else {
        from_task.clamp(planner::TIMEOUT_MIN, planner::TIMEOUT_MAX)
    }
}

/// 测速接口响应 data 段（/v1/net/speedtest/upload）。
#[derive(Debug, serde::Deserialize, Default)]
#[allow(dead_code)]
struct SpeedtestData {
    /// 服务端自报节点名：planner 的同后端校验依据。
    #[serde(default)]
    node: String,
    #[serde(default)]
    bytes: u64,
    #[serde(default)]
    server_ms: i64,
}

/// 执行一个探测任务：POST planner 指定节点的测速接口，把响应当 RTT/带宽样本回报。
pub(super) async fn run_probe(client: &Client, t: &planner::ProbeTask) -> Outcome {
    let kind = if t.kind == planner::ProbeKind::Tiny {
        "rtt"
    } else {
        "bw"
    };
    let body = vec![0u8; t.bytes as usize];
    let bytes_q = t.bytes.to_string();
    let params = [("bytes", bytes_q.as_str())];
    let started = Instant::now();
    let resp: Result<Response<SpeedtestData>, String> = client
        .post_bytes_to(
            &t.url,
            "/net/speedtest/upload",
            &params,
            body,
            Some(planner::PROBE_TIMEOUT),
        )
        .await;
    match resp {
        Err(e) if client.host().is_cancelled_error(&e) => Outcome::Fatal(e),
        Err(e) => {
            client.warn(
                "upload",
                format!("[upload] 探测失败 node={} kind={}: {}", t.node, kind, e),
            );
            Outcome::Report(planner::Report::ProbeFailed {
                node: t.node.clone(),
                kind: t.kind,
                elapsed_ms: started.elapsed().as_millis().max(1) as u64,
                bytes: t.bytes,
            })
        }
        Ok(r) => {
            if r.is_ok() {
                let data = r.data.unwrap_or_default();
                let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
                if t.kind == planner::ProbeKind::Throughput {
                    let bps = t.bytes as f64 / (elapsed_ms as f64 / 1000.0);
                    client.info(
                        "upload",
                        format!(
                            "[upload] 探测 node={} bw={}/s ({}ms) backend={}",
                            t.node,
                            fmt_bps(bps),
                            elapsed_ms,
                            if data.node.is_empty() {
                                "?"
                            } else {
                                &data.node
                            }
                        ),
                    );
                } else {
                    client.info(
                        "upload",
                        format!(
                            "[upload] 探测 node={} rtt={}ms backend={}",
                            t.node,
                            elapsed_ms,
                            if data.node.is_empty() {
                                "?"
                            } else {
                                &data.node
                            }
                        ),
                    );
                }
                Outcome::Report(planner::Report::ProbeOk {
                    node: t.node.clone(),
                    kind: t.kind,
                    bytes: t.bytes,
                    elapsed_ms,
                    backend_node: data.node,
                })
            } else {
                client.warn(
                    "upload",
                    format!(
                        "[upload] 探测失败 node={} kind={}: [{}] {}",
                        t.node, kind, r.code, r.message
                    ),
                );
                Outcome::Report(planner::Report::ProbeFailed {
                    node: t.node.clone(),
                    kind: t.kind,
                    elapsed_ms: started.elapsed().as_millis().max(1) as u64,
                    bytes: t.bytes,
                })
            }
        }
    }
}

/// 执行一个段任务：读取 `[offset, offset+bytes)` → POST 到 planner 指定的节点 URL → 分类成 Report。
/// 2xx→ChunkOk；400/422→ChunkDataError；404→ChunkSessionGone；连不上/5xx→ChunkUnavailable；
/// 超过 planner 给的段期限→ChunkSlow（链路通但慢，降级而非出池）。
/// 平台级取消/读文件失败→Fatal。
pub(super) async fn execute_chunk(
    client: &Client,
    file: &Path,
    upload_id: &str,
    total_size: i64,
    t: &planner::ChunkTask,
    body_stage: Option<Box<dyn Fn(bool) + Send + Sync>>,
) -> Outcome {
    let data = match crate::file_core::file::read_range(
        file,
        t.offset,
        t.bytes as usize,
        total_size as u64,
    ) {
        Ok(data) => data,
        Err(e) => return Outcome::Fatal(format!("读取字节区间失败: {e}")),
    };
    let len = data.len();
    let deadline = part_deadline(t);
    let started = Instant::now();
    // 宿主请求超时给得比我们自己的期限长一点：让「到期」由这里判定成慢段，
    // 而不是被底层 HTTP 超时误判成链路故障。
    let host_timeout = deadline + Duration::from_secs(5);
    let resp = tokio::time::timeout(
        deadline,
        client.upload_range(
            Some(&t.url),
            upload_id,
            t.offset,
            data,
            Some(host_timeout),
            body_stage,
        ),
    )
    .await;
    let resp = match resp {
        Ok(resp) => resp,
        Err(_) => {
            let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
            client.warn(
                "upload",
                format!(
                    "[upload] node={} offset={} 超过期限 {:.0}s 未完成（{}B），按慢段降级并重排",
                    t.node,
                    t.offset,
                    deadline.as_secs_f64(),
                    len
                ),
            );
            return Outcome::Report(planner::Report::ChunkSlow {
                seq: t.seq,
                elapsed_ms,
            });
        }
    };
    let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
    match resp {
        Err(e) if client.host().is_cancelled_error(&e) => Outcome::Fatal(e),
        Err(e) if is_temporary_error(client, &e) => {
            client.warn(
                "upload",
                format!(
                    "[upload] node={} offset={} 链路失败 {}ms {}B，切换节点: {}",
                    t.node, t.offset, elapsed_ms, len, e
                ),
            );
            Outcome::Report(planner::Report::ChunkUnavailable { seq: t.seq })
        }
        Err(e) => {
            client.warn(
                "upload",
                format!(
                    "[upload] node={} offset={} HTTP/解析错误 {}ms {}B，按拥塞处理: {}",
                    t.node, t.offset, elapsed_ms, len, e
                ),
            );
            Outcome::Report(planner::Report::ChunkCongested { seq: t.seq })
        }
        Ok(resp) => {
            if resp.is_ok() {
                if elapsed_ms > 5_000 {
                    client.warn(
                        "upload",
                        format!(
                            "[upload] node={} offset={} 慢段 {}ms {}B（>5s，可能链路拥塞）",
                            t.node, t.offset, elapsed_ms, len
                        ),
                    );
                }
                Outcome::Report(planner::Report::ChunkOk {
                    seq: t.seq,
                    bytes: len as u64,
                    elapsed_ms,
                })
            } else {
                match resp.code {
                    422 => Outcome::Report(planner::Report::ChunkDataError { seq: t.seq }),
                    404 => Outcome::Report(planner::Report::ChunkSessionGone { seq: t.seq }),
                    502 | 503 | 504 => {
                        Outcome::Report(planner::Report::ChunkUnavailable { seq: t.seq })
                    }
                    _ => {
                        client.warn(
                            "upload",
                            format!(
                                "[upload] node={} offset={} 业务码={} 按拥塞处理: {}",
                                t.node, t.offset, resp.code, resp.message
                            ),
                        );
                        Outcome::Report(planner::Report::ChunkCongested { seq: t.seq })
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod execution_tests {
    use super::*;
    use crate::net_core::upload::{HostFuture, UploadHost, UploadRequest};
    use std::sync::Arc;

    struct Hanging;

    impl UploadHost for Hanging {
        fn request(&self, _: UploadRequest) -> HostFuture<'_, Response<serde_json::Value>> {
            Box::pin(std::future::pending())
        }

        fn server_url(&self) -> &str {
            "http://unit.invalid"
        }

        fn for_upload_session(&self) -> Arc<dyn UploadHost> {
            Arc::new(Self)
        }

        fn probe_share_url<'a>(&'a self, _: &'a str) -> HostFuture<'a, ()> {
            Box::pin(std::future::pending())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn request_stall_becomes_slow_part_at_planner_deadline() {
        let file = std::env::temp_dir().join(format!("sys-core-stall-{}", uuid::Uuid::new_v4()));
        std::fs::write(&file, b"chunk").unwrap();
        let client = Client::new(Arc::new(Hanging));
        let task = planner::ChunkTask {
            seq: 7,
            node: "stalled".into(),
            url: "http://unit.invalid".into(),
            offset: 0,
            timeout_ms: 120_000,
            bytes: 5,
        };
        let started = tokio::time::Instant::now();
        let result = execute_chunk(&client, &file, "session", 5, &task, None).await;
        std::fs::remove_file(file).unwrap();
        // 到期只说明「链路慢」，不再是「链路死」：回报 ChunkSlow，由调度器降窗重排。
        assert!(matches!(
            result,
            Outcome::Report(planner::Report::ChunkSlow { seq: 7, .. })
        ));
        assert_eq!(started.elapsed(), Duration::from_secs(120));
    }
}

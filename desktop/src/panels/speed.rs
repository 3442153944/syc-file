//! 单节点上下行测速。仅在用户主动确认后发起，按实际收发耗时计算速率。
use super::data::{Snapshot, bytes};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use sys_core::client_core::api::ping::ping_url;

// 测速接口是公开接口，不带会话头，上传仅发送固定大小的零缓冲。
pub async fn measure(server: &str) -> Result<Snapshot, String> {
    let (ms, info) = ping_url(server).await?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .http1_only()
        .build()
        .map_err(|_| "无法建立测速客户端")?;
    const SIZE: usize = 1 << 20;
    let url = |op: &str| {
        format!(
            "{}/v1/net/speedtest/{op}?bytes={SIZE}",
            server.trim_end_matches('/')
        )
    };
    let start = Instant::now();
    let result = crate::diagnostics::send("POST 上传测速", client.post(url("upload")).body(vec![0u8; SIZE]))
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| "上传测速请求失败")?;
    let text = result.text().await.map_err(|_| "上传测速响应读取失败")?;
    if crate::diagnostics::debug_enabled() {
        crate::diagnostics::record("DEBUG", "HTTP", format!("← 上传测速 body={text}"));
    }
    let data: Value = serde_json::from_str(&text).map_err(|_| "上传测速响应格式错误")?;
    if data["code"] != 200 || data["data"]["bytes"] != SIZE {
        return Err("上传样本大小与响应不符".into());
    }
    let upload = SIZE as f64 / start.elapsed().as_secs_f64().max(0.000001);
    let start = Instant::now();
    let mut result = crate::diagnostics::send("GET 下载测速", client.get(url("download")))
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| "下载测速请求失败")?;
    if result.content_length() != Some(SIZE as u64) {
        return Err("下载样本长度错误".into());
    }
    let mut count = 0;
    while let Some(chunk) = result.chunk().await.map_err(|_| "下载测速中断")? {
        count += chunk.len();
        if count > SIZE {
            return Err("下载样本超出预期".into());
        }
    }
    if count != SIZE {
        return Err("下载样本不完整".into());
    }
    let download = SIZE as f64 / start.elapsed().as_secs_f64().max(0.000001);
    Ok(Snapshot {
        records: vec![json!({"server":server,"node":info.node,"version":info.version,"ms":ms})],
        total: 1,
        metrics: vec![
            format!("延迟  {ms} ms"),
            format!("上传  {}/s", bytes(upload)),
            format!("下载  {}/s", bytes(download)),
        ],
    })
}

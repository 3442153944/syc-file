//! 上传通用网络语义：暂时错误识别、complete 的同后端入口恢复重试。

use super::protocol::UploadCompleteParams;
use super::{Client, Response};
use std::collections::HashSet;
use std::time::Duration;

const RECOVERY_RETRY_DELAY: Duration = Duration::from_millis(300);

/// 网关暂时不可用；其它 HTTP/业务码必须交回调用方失败，不能无限重试。
pub(super) fn is_temporary_status(code: i32) -> bool {
    matches!(code, 502 | 503 | 504)
}

/// 统一识别网络/网关暂时错误。取消、HTTP 业务错误和响应解析错误都不是暂时网络故障。
pub(super) fn is_temporary_error(client: &Client, error: &str) -> bool {
    if client.host().is_cancelled_error(error) || error.starts_with("JSON 解析失败") {
        return false;
    }
    match error.strip_prefix("HTTP ") {
        Some(rest) => rest
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|code| code.parse::<i32>().ok())
            .is_some_and(is_temporary_status),
        None => true,
    }
}

/// 只等待，不创建额外任务；取消上传 future 会立即取消这里的 sleep。
async fn wait_for_retry() {
    tokio::time::sleep(RECOVERY_RETRY_DELAY).await;
}

#[derive(Debug)]
pub(super) struct CompleteError {
    message: String,
    /// 422 verify_failed：整文件校验没过，需要走按块修复流程，而不是当普通业务失败。
    verify_failed: bool,
}

impl CompleteError {
    fn new(message: String) -> Self {
        Self {
            message,
            verify_failed: false,
        }
    }

    pub(super) fn verify_failed(&self) -> bool {
        self.verify_failed
    }

    pub(super) fn into_message(self) -> String {
        self.message
    }
}

/// 普通上传收尾：可在同后端入口间恢复重试（complete 幂等，网络断开后重试返回同一结果）。
pub(super) async fn complete_upload_recovering(
    client: &Client,
    upload_id: &str,
    device_id: &str,
    candidates: Vec<String>,
) -> Result<serde_json::Value, CompleteError> {
    complete_with_candidates(client, upload_id, device_id, candidates, false).await
}

/// 快传 complete 也可跨同后端入口重试。后端保留完成结果，响应丢失不会生成第二个分享。
pub(super) async fn complete_quick_share(
    client: &Client,
    upload_id: &str,
    device_id: &str,
    candidates: Vec<String>,
) -> Result<serde_json::Value, CompleteError> {
    complete_with_candidates(client, upload_id, device_id, candidates, true).await
}

async fn complete_with_candidates(
    client: &Client,
    upload_id: &str,
    device_id: &str,
    mut candidates: Vec<String>,
    quick_share: bool,
) -> Result<serde_json::Value, CompleteError> {
    candidates.sort_by_key(|url| !url.starts_with("https://"));
    let mut seen = HashSet::new();
    candidates.retain(|url| seen.insert(url.clone()));
    if candidates.is_empty() {
        return Err(CompleteError::new("没有同后端的可用上传收尾节点".into()));
    }
    let params = UploadCompleteParams {
        upload_id: upload_id.into(),
        device_id: device_id.into(),
    };
    loop {
        let mut last_error = String::new();
        for base in &candidates {
            match client
                .post_json_to_timeout::<serde_json::Value, _>(
                    base,
                    "/file/upload/complete",
                    &params,
                    Duration::from_secs(10),
                )
                .await
            {
                Ok(resp) if resp.is_ok() => {
                    let mut data = resp
                        .data
                        .ok_or_else(|| CompleteError::new("complete 响应为空".into()))?;
                    if quick_share {
                        data["entry_url"] = serde_json::json!(base.trim_end_matches('/'));
                        data["entry_candidates"] = serde_json::json!(candidates);
                    }
                    return Ok(data);
                }
                Ok(resp) if is_temporary_status(resp.code) => {
                    last_error = format!("[{}] {}", resp.code, resp.message);
                }
                Ok(resp) => {
                    return Err(CompleteError {
                        message: format!("complete 失败: [{}] {}", resp.code, resp.message),
                        verify_failed: resp.code == 422,
                    });
                }
                Err(error) if is_temporary_error(client, &error) => last_error = error,
                Err(error) => return Err(CompleteError::new(format!("complete 失败: {error}"))),
            }
        }
        client.warn(
            "upload",
            format!("[upload] complete 暂时失败，300ms 后重试: {last_error}"),
        );
        wait_for_retry().await;
    }
}

/// 读响应时必须区分「成功但 data 为空」与「业务失败」。
#[allow(dead_code)]
pub(super) fn require_data<T>(resp: Response<T>) -> Result<T, String> {
    resp.data.ok_or_else(|| "响应 data 为空".into())
}

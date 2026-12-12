//! 上传协议 v2 的会话接口：流式 init、按块修复校验。

use super::protocol::{StreamInitData, StreamInitParams, VerifyData, VerifyParams};
use super::session::{is_temporary_error, is_temporary_status};
use super::{Client, Response, SYNC_CONFLICT};
use std::time::Duration;

const RECOVERY_DELAY: Duration = Duration::from_millis(300);

fn init_params(
    name: &str,
    remote_dir: &str,
    total_size: i64,
    file_hash: &str,
    device_id: &str,
    on_conflict: &str,
    sync_base: Option<&str>,
    quick_share: bool,
) -> StreamInitParams {
    StreamInitParams {
        path: if quick_share {
            String::new()
        } else {
            remote_dir.to_string()
        },
        name: name.to_string(),
        total_size,
        file_hash: file_hash.to_string(),
        device_id: device_id.to_string(),
        on_conflict: on_conflict.to_string(),
        sync: sync_base.is_some(),
        base_hash: sync_base.unwrap_or("").to_string(),
        quick_share,
        streaming: true,
    }
}

fn parse_init(resp: Response<StreamInitData>, total_size: i64) -> Result<StreamInitData, String> {
    if resp.is_ok() {
        let data = resp.data.ok_or("init 响应为空")?;
        if data.instant {
            return Ok(data);
        }
        if data.upload_id.is_empty() {
            return Err("init 未返回 upload_id".into());
        }
        if data.total_size != 0 && data.total_size != total_size {
            return Err("init 返回的文件大小与本地不一致".into());
        }
        let mut last_end = 0u64;
        for (s, e) in data.missing_ranges() {
            if s >= e || e > total_size as u64 || s < last_end {
                return Err("init 返回的缺失区间无效".into());
            }
            last_end = e;
        }
        Ok(data)
    } else if resp.code == 409 {
        Err(format!("{}: {}", SYNC_CONFLICT, resp.message))
    } else {
        Err(format!("init 失败: {}", resp.message))
    }
}

/// 流式 init；网络/网关暂时错误按 300ms 重试（取消上传时直接结束）。
#[allow(clippy::too_many_arguments)]
pub(super) async fn stream_init(
    client: &Client,
    name: &str,
    remote_dir: &str,
    total_size: i64,
    file_hash: &str,
    device_id: &str,
    on_conflict: &str,
    sync_base: Option<&str>,
    quick_share: bool,
) -> Result<StreamInitData, String> {
    let params = init_params(
        name,
        remote_dir,
        total_size,
        file_hash,
        device_id,
        on_conflict,
        sync_base,
        quick_share,
    );
    loop {
        match client
            .post::<StreamInitData, _>("/file/upload/init", &params)
            .await
        {
            Err(error) if is_temporary_error(client, &error) => {
                client.warn(
                    "upload",
                    format!("[upload] init 暂时失败，300ms 后重试: {error}"),
                );
                tokio::time::sleep(RECOVERY_DELAY).await;
            }
            Err(error) => return Err(error),
            Ok(resp) if is_temporary_status(resp.code) => {
                client.warn(
                    "upload",
                    format!(
                        "[upload] init 暂时失败（{}），300ms 后重试: {}",
                        resp.code, resp.message
                    ),
                );
                tokio::time::sleep(RECOVERY_DELAY).await;
            }
            Ok(resp) => return parse_init(resp, total_size),
        }
    }
}

/// 修复阶段：一页块的期望哈希（hex 拼接）发给服务端逐块比对。
pub(super) async fn verify_blocks(
    client: &Client,
    upload_id: &str,
    block_size: u64,
    start_block: u64,
    hashes: &[[u8; 32]],
) -> Result<VerifyData, String> {
    let mut text = String::with_capacity(hashes.len() * 64);
    for h in hashes {
        text.push_str(&hex::encode(h));
    }
    let params = VerifyParams {
        upload_id: upload_id.to_string(),
        block_size,
        start_block,
        hashes: text,
    };
    loop {
        match client
            .post::<VerifyData, _>("/file/upload/verify", &params)
            .await
        {
            Err(error) if is_temporary_error(client, &error) => {
                client.warn(
                    "upload",
                    format!("[upload] verify 暂时失败，300ms 后重试: {error}"),
                );
                tokio::time::sleep(RECOVERY_DELAY).await;
            }
            Err(error) => return Err(error),
            Ok(resp) if is_temporary_status(resp.code) => {
                client.warn(
                    "upload",
                    format!(
                        "[upload] verify 暂时失败（{}），300ms 后重试: {}",
                        resp.code, resp.message
                    ),
                );
                tokio::time::sleep(RECOVERY_DELAY).await;
            }
            Ok(resp) if resp.is_ok() => return resp.data.ok_or_else(|| "verify 响应为空".into()),
            Ok(resp) => return Err(format!("verify 失败: [{}] {}", resp.code, resp.message)),
        }
    }
}

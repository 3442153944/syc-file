//! 快传使用普通上传的调度器和会话。只发布验证过的匿名下载入口。
use super::{Progress, Task};
use crate::{
    client_core::{sync::wire::Wire, Result},
    upload,
    upload_planner::PlannerNodeConfig,
};
use serde_json::{json, Value};
use std::{path::Path, sync::Arc, time::Duration};

const DOWNLOAD: &str = "/v1/file/share-link/download/";
fn valid(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 256
        && code
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'-' | b'_'))
}
fn trusted(nodes: &[PlannerNodeConfig], url: &str) -> bool {
    nodes.iter().any(|n| {
        url.strip_prefix(n.url.trim_end_matches('/'))
            .and_then(|p| p.strip_prefix(DOWNLOAD))
            .is_some_and(valid)
    })
}

/// 快传链接交给匿名接收方，不能带登录头或跟随跳转。
pub(crate) async fn probe(
    http: &reqwest::Client,
    nodes: &[PlannerNodeConfig],
    url: &str,
) -> Result<()> {
    if !trusted(nodes, url) {
        return Err("分享入口不属于当前服务器".into());
    }
    let mut response = crate::client_core::api::debug::send(http
        .get(url)
        .timeout(Duration::from_secs(15))
        .header("Range", "bytes=0-0"))
        .await
        .map_err(|_| "分享入口连接失败")?;
    let headers = response.headers();
    let attached = headers
        .get("Content-Disposition")
        // 服务端可能直接附加 UTF-8 文件名，只解析首段的 ASCII 类型。
        .and_then(|v| v.as_bytes().split(|b| *b == b';').next())
        .is_some_and(|v| v.trim_ascii().eq_ignore_ascii_case(b"attachment"));
    let range = headers
        .get("Content-Range")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes 0-0/"))
        .and_then(|v| v.parse::<u64>().ok());
    if response.status() != 206
        || !attached
        || range.unwrap_or(0) == 0
        || response
            .chunk()
            .await
            .ok()
            .flatten()
            .is_none_or(|v| v.len() != 1)
    {
        return Err("分享入口无法下载".into());
    }
    Ok(())
}

fn wire(task: &Task) -> Result<Wire> {
    Wire::new(&task.base, &task.token, &task.device, task.nodes.clone())
}

pub(super) async fn run(task: &Task, progress: Progress) -> Result<Value> {
    let file = Path::new(&task.path);
    if task.total == 0
        || !file
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() == task.total)
    {
        return Err("暂存文件不存在、为空或大小已改变".into());
    }
    let host = wire(task)?;
    let settings = host.settings();
    let data = upload::quick_share_upload(
        &upload::Client::new(Arc::new(host)),
        file,
        "",
        &upload::UploadOptions::new(task.device.clone()).with_quick_share(),
        Arc::new(move |done, total| progress(done.max(0) as u64, total.max(0) as u64)),
        &settings,
    )
    .await?;
    if !valid(&data.share_code)
        || data.url_path != format!("{DOWNLOAD}{}", data.share_code)
        || data.file_size != task.total as i64
    {
        return Err("分享结果与上传文件不符".into());
    }
    Ok(
        json!({"share_code":data.share_code,"file_name":data.file_name,"file_size":data.file_size,
        "expire_time":data.expire_time,"is_quick_share":true,"status":1,"url_path":data.url_path,
        "entry_url":data.entry_url,"entry_candidates":data.entry_candidates}),
    )
}

pub(super) async fn manage(op: &str, task: &Task) -> Result<Value> {
    let host = wire(task)?;
    match op {
        "quick_list" => {
            let page = task.extra["page"].as_u64().unwrap_or(1).clamp(1, 1_000_000);
            host.api(
                "/file/share-link/list",
                Some(json!({"pageNum":page,"pageSize":20})),
            )
            .await
        }
        "quick_revoke" => {
            let code = task.extra["share_code"]
                .as_str()
                .filter(|v| valid(v))
                .ok_or("分享码无效")?;
            host.api("/file/share-link/revoke", Some(json!({"share_code":code})))
                .await?;
            Ok(json!({"revoked":true}))
        }
        _ => Err("未知分享操作".into()),
    }
}

/// 仅回收由 Android UploadStaging 分配的快传缓存，不删除普通上传源或目录树。
pub(super) fn cleanup(task: &Task, home: &Path) {
    if task.kind != super::Kind::Quick {
        return;
    }
    let root = home.join("quick-share");
    let path = Path::new(&task.path);
    let Some(parent) = path.parent() else { return };
    if parent
        .file_name()
        .and_then(|v| v.to_str())
        .and_then(|v| uuid::Uuid::parse_str(v).ok())
        .is_none()
        || parent.parent() != Some(root.as_path())
        || !parent.symlink_metadata().is_ok_and(|m| m.is_dir())
        || !root.symlink_metadata().is_ok_and(|m| m.is_dir())
    {
        return;
    }
    if std::fs::remove_file(path).is_ok() {
        let _ = std::fs::remove_dir(parent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn anonymous_probe_requires_download_headers() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let nodes = [PlannerNodeConfig {
            id: "test".into(),
            url: base.clone(),
            parent: None,
        }];
        let worker = std::thread::spawn(move || {
            for kind in ["inline", "attachment"] {
                let (mut stream, _) = listener.accept().unwrap();
                let request: Vec<_> = BufReader::new(&stream)
                    .lines()
                    .map(|l| l.unwrap().to_ascii_lowercase())
                    .take_while(|l| !l.is_empty())
                    .collect();
                assert!(request.iter().any(|l| l == "range: bytes=0-0"));
                assert!(!request
                    .iter()
                    .any(|l| l.starts_with("token:") || l.starts_with("device-id:")));
                write!(stream,"HTTP/1.1 206 Partial Content\r\nConnection: close\r\nContent-Length: 1\r\nContent-Range: bytes 0-0/10\r\nContent-Disposition: {kind}; filename=中文.txt\r\n\r\na").unwrap();
            }
        });
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!("{base}{DOWNLOAD}code");
        assert!(probe(&http, &nodes, &url).await.is_err());
        probe(&http, &nodes, &url).await.unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn cleanup_is_confined_to_staged_files() {
        let home = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let cache = home
            .join("quick-share")
            .join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&cache).unwrap();
        let file = cache.join("file");
        std::fs::write(&file, b"abc").unwrap();
        let task = Task {
            kind: crate::client_core::transfer::Kind::Quick,
            path: file.to_string_lossy().into_owned(),
            ..Task::default()
        };
        cleanup(&task, &home.join("elsewhere"));
        assert!(file.is_file());
        cleanup(&task, &home);
        assert!(!cache.exists());
        std::fs::remove_dir(home.join("quick-share")).unwrap();
        std::fs::remove_dir(home).unwrap();
    }
    #[test]
    fn only_current_download_route() {
        let nodes = [PlannerNodeConfig {
            id: "main".into(),
            url: "https://example.org/proxy/".into(),
            parent: None,
        }];
        let url = "https://example.org/proxy/v1/file/share-link/download/A_-19";
        assert!(trusted(&nodes, url));
        for suffix in ["?query", "/path", "#x", "%2e"] {
            assert!(!trusted(&nodes, &format!("{url}{suffix}")))
        }
        assert!(!trusted(
            &nodes,
            &url.replace("example.org", "example.org.other")
        ));
    }
}

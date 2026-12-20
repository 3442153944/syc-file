use super::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn pauses_before_first_poll_and_can_resume_or_cancel() {
    let (send, receive) = tokio::sync::watch::channel(Control::Pause);
    let task = tokio::spawn(controlled(async { Ok("done".into()) }, receive, || true));
    tokio::task::yield_now().await;
    assert!(!task.is_finished());
    send.send(Control::Resume).unwrap();
    assert_eq!(task.await.unwrap().unwrap(), "done");
    let (_tx, rx) = tokio::sync::watch::channel(Control::Cancel);
    assert!(
        controlled(std::future::pending(), rx, || true)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn download_rejects_fake_success_and_preserves_existing_file() {
    // Windows 沙箱的系统临时目录可能不可写，测试文件仅放在本工程构建目录中。
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("library-tests");
    std::fs::create_dir_all(&dir).expect("create test output directory");
    let path = dir.join(format!("download-{}.bin", uuid::Uuid::new_v4()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = ApiClient::new(
        &format!("http://{}", listener.local_addr().unwrap()),
        "",
        "test",
    );
    let mock = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut lines = tokio::io::BufReader::new(&mut stream).lines();
        while !lines.next_line().await.unwrap().unwrap().is_empty() {}
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
            .await
            .unwrap();
    });
    let attempt = || download_once(&client, &path, "/demo", "demo", vec![], Arc::new(|_, _| {}));
    assert!(attempt().await.is_err());
    assert!(!path.exists());
    std::fs::write(&path, b"1x").unwrap();
    assert!(attempt().await.is_err());
    mock.await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"1x");
    std::fs::remove_file(path).unwrap();
}

/// 模拟正常的 Range 探测、正文与两次回执。验证时可模拟其他程序抢先创建目标文件。
async fn serve_download(listener: TcpListener, target: Option<std::path::PathBuf>) {
    use tokio::io::{AsyncReadExt, BufReader};
    loop {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            if reader.read_line(&mut headers).await.unwrap() == 0 {
                break;
            }
        }
        let headers = headers.to_lowercase();
        let mut done = false;
        let response = if headers.starts_with("post /v1/file/download/receipt") {
            let len: usize = headers
                .lines()
                .find_map(|s| s.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            let mut body = vec![0; len];
            reader.read_exact(&mut body).await.unwrap();
            let data: Value = serde_json::from_slice(&body).unwrap();
            if data["event"] == "verify" {
                assert_eq!(data["hash"].as_str().unwrap().len(), 64);
                if let Some(path) = &target {
                    std::fs::write(path, b"keep").unwrap();
                }
            } else {
                assert_eq!(
                    data["event"],
                    if target.is_some() {
                        "failed"
                    } else {
                        "completed"
                    }
                );
                done = true;
            }
            "200 OK\r\nContent-Length: 12\r\n\r\n{\"code\":200}"
        } else if headers.contains("x-download-init: 1") {
            "206 Partial Content\r\nX-History-ID: 1\r\nContent-Range: bytes 0-0/2\r\nContent-Length: 1\r\n\r\no"
        } else if headers.contains("range: bytes=0-1") {
            "206 Partial Content\r\nContent-Range: bytes 0-1/2\r\nContent-Length: 2\r\n\r\nok"
        } else {
            // 文件只有两个字节，调度器可能在首段完成时取消并行探测。
            "503 Service Unavailable\r\nContent-Length: 0\r\n\r\n"
        };
        let (status, body) = response.split_once("\r\n").unwrap();
        let _ = stream
            .write_all(format!("HTTP/1.1 {status}\r\nConnection: close\r\n{body}").as_bytes())
            .await;
        if done {
            break;
        }
    }
}

#[tokio::test]
async fn range_receipts_and_publish_race() {
    for race in [false, true] {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.bin");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = ApiClient::new(
            &format!("http://{}", listener.local_addr().unwrap()),
            "mock",
            "test",
        );
        let server = tokio::spawn(serve_download(listener, race.then(|| path.clone())));
        let attempt = download_once(&client, &path, "/demo", "demo", vec![], Arc::new(|_, _| {}));
        let result = tokio::time::timeout(Duration::from_secs(10), attempt)
            .await
            .unwrap();
        assert_eq!(result.is_err(), race, "{result:?}");
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            if race { &b"keep"[..] } else { &b"ok"[..] }
        );
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}

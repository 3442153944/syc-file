use super::*;
use ring::signature::KeyPair;

#[test]
fn routes() {
    for base in [
        "http://127.0.0.1:8991/prefix",
        "http://[::1]",
        "http://192.168.1.3",
        "https://example.com",
    ] {
        assert_eq!(
            Endpoint::new(base).unwrap().url("/v1/ping").unwrap(),
            format!("{base}/v1/ping")
        );
    }
    for base in [
        "http://example.com",
        "http://8.8.8.8",
        "https://user:pass@example.com",
        "https://example.com/?token=test",
    ] {
        assert!(Endpoint::new(base).is_err());
    }
    assert!(Endpoint::new("https://example.com")
        .unwrap()
        .url("../admin")
        .is_err());
}
#[tokio::test]
async fn restart_and_copy() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let rt = ClientRuntime::start(&root).unwrap();
    let public = rt.store.key.public_key().as_ref().to_vec();
    assert!(ClientRuntime::start(&root).is_err());
    let mut events = rt.subscribe();
    rt.configure("http://127.0.0.1:18991").unwrap();
    assert_eq!(events.recv().await.unwrap(), Event::Configured);
    rt.shutdown();
    assert_eq!(events.recv().await.unwrap(), Event::Stopped);
    let ep = Endpoint::new("http://127.0.0.1").unwrap();
    assert!(rt.get(&ep, "ping").await.is_err());
    drop(rt);
    let rt = ClientRuntime::start(&root).unwrap();
    assert_eq!(rt.configured().unwrap().unwrap(), "http://127.0.0.1:18991");
    assert_eq!(rt.store.key.public_key().as_ref(), public);
    drop(rt);
    let copy = root.join("copy");
    std::fs::create_dir(&copy).unwrap();
    std::fs::copy(root.join("filesync.db"), copy.join("filesync.db")).unwrap();
    assert!(ClientRuntime::start(&copy).is_err());
    std::fs::remove_dir_all(root).unwrap();
}
#[tokio::test]
async fn business_error() {
    use std::io::{Read, Write};
    let sock = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let ep = Endpoint::new(&format!("http://{}", sock.local_addr().unwrap())).unwrap();
    let thread = std::thread::spawn(move || {
        let (mut s, _) = sock.accept().unwrap();
        let mut buf = [0; 1024];
        let n = s.read(&mut buf).unwrap();
        assert!(buf[..n].starts_with(b"GET /v1/ping "));
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\n{\"code\":401}")
            .unwrap();
    });
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let rt = ClientRuntime::start(&root).unwrap();
    assert_eq!(rt.get(&ep, "ping").await.unwrap_err(), "业务错误 401");
    thread.join().unwrap();
    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}
#[tokio::test]
#[ignore = "Requires the disposable loopback pairing fixture"]
async fn fixture() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let ep = Endpoint::new("http://127.0.0.1:18991").unwrap();
    let mut confirmed = None;
    for pair in [true, false, false] {
        let rt = ClientRuntime::start(&root).unwrap();
        let v = rt
            .authenticate(
                &ep,
                "pair_test",
                "emulator-5557-test",
                pair,
                confirmed.as_deref(),
            )
            .await
            .unwrap();
        assert_eq!(v["code"], if pair { 202 } else { 200 });
        confirmed = v["data"]["code"].as_str().map(str::to_owned);
        if pair {
            assert!(rt
                .authenticate(&ep, "pair_test", "emulator-5557-test", false, None)
                .await
                .is_err());
            tokio::time::sleep(std::time::Duration::from_secs(1)).await
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

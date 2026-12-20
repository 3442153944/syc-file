use super::{
    ledger::Ledger,
    tree::{self, Stamp},
};
use serde_json::json;
use std::fs;
use uuid::Uuid;
#[test]
fn confined_snapshot_and_ledger_scope() {
    let home = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let dir = home.join("tree");
    fs::create_dir_all(dir.join("sub")).unwrap();
    fs::create_dir_all(dir.join(".syncpending")).unwrap();
    fs::write(dir.join("sub/a"), "original").unwrap();
    fs::write(dir.join(".syncpending/private"), "skip").unwrap();
    fs::write(dir.join("staging.part"), "skip").unwrap();
    assert_eq!(tree::scan(&dir, |_| {}).unwrap().len(), 2);
    for rel in ["", "/file", "../a", "x/./a", "a\\b", "C:/a", "a//b"] {
        assert!(tree::resolve(&dir, rel).is_err())
    }
    let h = blake3::hash(b"original").to_hex().to_string();
    let mut db = Ledger::open(&home, "server/device/root".into()).unwrap();
    assert!(db.entries.is_empty());
    db.set(
        "sub/a",
        &h,
        Stamp {
            size: 8,
            ns: 1,
            dir: false,
        },
    )
    .unwrap();
    db.enqueue("t9", &json!({"id":9})).unwrap();
    db.mark(9, &h).unwrap();
    drop(db);
    let mut db = Ledger::open(&home, "server/device/root".into()).unwrap();
    assert_eq!(db.entries["sub/a"].hash, h);
    assert_eq!(db.entries["sub/a"].stat.size, 8);
    db.remove("sub/a").unwrap();
    assert!(!db.entries.contains_key("sub/a"));
    assert_eq!(db.applied(9).unwrap(), Some(h));
    assert_eq!(db.events().unwrap().len(), 1);
    db.done("t9").unwrap();
    assert!(db.events().unwrap().is_empty());
    drop(db);
    let db = Ledger::open(&home, "server/device/root".into()).unwrap();
    assert!(db.entries.is_empty());
    drop(db);
    let db = Ledger::open(&home, "server/other/root".into()).unwrap();
    assert!(db.entries.is_empty());
    assert!(db.applied(9).unwrap().is_none());
    drop(db);
    fs::remove_dir_all(home).unwrap();
}

/// 保留写连接，验证其他进程可通过 WAL 读取已提交的数据。
/// 两次登录均不依赖界面令牌，也不重复下发配置。
#[test]
fn paired_worker_cold_start_and_401_renewal() {
    use super::super::ClientRuntime;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        time::{Duration, Instant},
    };
    let home = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let writer = ClientRuntime::start(&home).unwrap();
    let server = Ed25519KeyPair::from_seed_unchecked(&[17; 32]).unwrap();
    let public = hex::encode(server.public_key());
    let sock = TcpListener::bind("127.0.0.1:0").unwrap();
    sock.set_nonblocking(true).unwrap();
    let base = format!("http://{}", sock.local_addr().unwrap());
    writer
        .store
        .set(&format!("server:{base}\nuser"), &public)
        .unwrap();
    let mut host = super::SyncHost::default();
    host.command(
        home.clone(),
        json!({"op":"start","config":{"base":base,"server_id":base,
        "device":"phone","paired_user":"user","interval":60000,"mappings":[]}}),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    let exchange =
        |route: &str, respond: &mut dyn FnMut(String, serde_json::Value) -> serde_json::Value| {
            let mut socket = loop {
                if let Ok((s, _)) = sock.accept() {
                    break s;
                }
                assert!(Instant::now() < deadline, "timed out waiting for {route}");
                std::thread::sleep(Duration::from_millis(10));
            };
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut input = BufReader::new(&socket);
            let mut headers = String::new();
            let mut length = 0usize;
            while !headers.ends_with("\r\n\r\n") {
                let mut line = String::new();
                assert!(input.read_line(&mut line).unwrap() > 0);
                if let Some(n) = line.to_lowercase().strip_prefix("content-length: ") {
                    length = n.trim().parse().unwrap();
                }
                headers.push_str(&line);
            }
            assert!(headers.starts_with(route));
            let mut payload = vec![0; length];
            input.read_exact(&mut payload).unwrap();
            let reply = respond(
                headers.to_lowercase(),
                serde_json::from_slice(&payload).unwrap_or_default(),
            )
            .to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.len(),
                reply
            )
            .unwrap();
        };
    for token in ["first", "renewed"] {
        let mut binding = String::new();
        let sign = |s: String| hex::encode(server.sign(s.as_bytes()));
        exchange("POST /v1/pair/challenge ", &mut |_, v| {
            assert_eq!(v["pair"], false);
            let ticket = "42".repeat(32);
            binding = format!(
                "filesync-pair-v1\n{public}\n{}\nuser\nphone\nlogin\n{}\n{ticket}",
                hex::encode(writer.store.key.public_key()),
                v["nonce"].as_str().unwrap()
            );
            json!({"code":200,"data":{"public":public,"ticket":ticket,"signature":sign(format!("server\n{binding}"))}})
        });
        exchange("POST /v1/pair/finish ", &mut |_, v| {
            assert_eq!(
                v["signature"],
                hex::encode(
                    writer
                        .store
                        .key
                        .sign(format!("client\n{binding}").as_bytes())
                )
            );
            json!({"code":200,"data":{"user":{"username":"user"},"token":token,"signature":sign(format!("session\n{binding}\n{token}"))}})
        });
        exchange("GET /v1/sync/folder?", &mut |headers, _| {
            assert!(headers.contains(&format!("\r\ntoken: {token}\r\n")));
            json!({"code":if token=="first"{401}else{200},"message":"fixture","data":null})
        });
    }
    drop(host);
    drop(writer);
    fs::remove_dir_all(home).unwrap();
}

use super::*;

#[test]
fn encrypted_restart_controls_and_owner_isolation() {
    let home = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut q = Queue::open(&home).unwrap();
    assert!(Queue::open(&home).is_err());
    let add = |id: &str, account: &str| {
        json!({"op":"transfer_add","id":id,"kind":"upload","path":home.join("f"),
        "base":"http://127.0.0.1","device":"test","token":"test-secret-1234","account":account,"name":"f","total":99})
    };
    for id in ["a", "b", "c", "d"] {
        q.apply(add(id, "one")).unwrap();
    }
    assert!(q.apply(add("a", "one")).is_err());
    assert!(q.apply(add("e", "two")).is_err());
    q.apply(json!({"op":"transfer_pause","id":"a"})).unwrap();
    q.apply(json!({"op":"transfer_cancel","id":"b"})).unwrap();
    for (i, state) in [(2, State::Running), (3, State::Failed)] {
        let mut next = q.tasks[i].clone();
        next.state = state;
        next.done = 51;
        q.replace(i, next).unwrap();
    }
    drop(q);
    let bytes = std::fs::read(home.join("transfer.db")).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("test-secret-1234"));
    let mut q = Queue::open(&home).unwrap();
    q.apply(json!({"op":"transfer_restore"})).unwrap();
    let page = q.apply(json!({"op":"transfer_list","limit":2})).unwrap();
    assert_eq!(page["next"], 2);
    assert_eq!(page["tasks"][0]["state"], "failed");
    assert_eq!(page["tasks"][1]["state"], "queued");
    assert_eq!(page["tasks"][1]["done"], 51);
    assert!(!page.to_string().contains("test-secret-1234"));
    let page = q.apply(json!({"op":"transfer_list","offset":2})).unwrap();
    assert_eq!(page["tasks"][0]["state"], "cancelled");
    assert_eq!(page["tasks"][1]["state"], "paused");
    assert_eq!(page["next"], -1);
    assert!(q.apply(json!({"op":"transfer_resume","id":"b"})).is_err());
    q.apply(json!({"op":"transfer_resume","id":"a"})).unwrap();
    q.apply(json!({"op":"transfer_retry","id":"d"})).unwrap();
    q.apply(json!({"op":"transfer_remove","id":"b"})).unwrap();
    assert_eq!(
        q.apply(json!({"op":"transfer_status"})).unwrap()["queued"],
        3
    );
    q.apply(json!({"op":"transfer_logout"})).unwrap();
    drop(q);
    let mut q = Queue::open(&home).unwrap();
    assert!(q
        .tasks
        .iter()
        .all(|t| t.token.is_empty() && t.state == State::Paused));
    assert!(q.apply(json!({"op":"transfer_resume","id":"a"})).is_err());
    q.apply(add("e", "two")).unwrap();
    let other=q.apply(json!({"op":"transfer_list","account":"two","server_id":"http://127.0.0.1","device":"test"})).unwrap();
    assert_eq!(other["count"], 1);
    assert_eq!(other["tasks"][0]["id"], "e");
    assert!(q
        .apply(json!({"op":"transfer_cancel","account":"one","id":"e"}))
        .is_err());
    q.apply(json!({"op":"transfer_cancel","account":"two","id":"e"}))
        .unwrap();
    let mut resume = add("a", "one");
    resume["op"] = json!("transfer_resume");
    q.apply(resume).unwrap();
    assert_eq!(
        q.apply(json!({"op":"transfer_list","account":"one"}))
            .unwrap()["count"],
        3
    );
    drop(q);
    std::fs::write(home.join("transfer.key"), [0; 32]).unwrap();
    assert!(Queue::open(&home).is_err());
    std::fs::remove_dir_all(home).unwrap();
}

/// 用真实 HTTP 校验在途任务暂停、服务重建、业务失败和秒传，确保终态不会重复上传。
#[test]
fn worker_pause_restart_retry() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        time::Instant,
    };
    let home = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&home).unwrap();
    let path = home.join("fixture.txt");
    std::fs::write(&path, b"abc").unwrap();
    let sock = TcpListener::bind("127.0.0.1:0").unwrap();
    sock.set_nonblocking(true).unwrap();
    let base = format!("http://{}", sock.local_addr().unwrap());
    let deadline = std::cell::Cell::new(Instant::now() + Duration::from_secs(15));
    let accept = || {
        let mut s = loop {
            if let Ok((s, _)) = sock.accept() {
                break s;
            }
            assert!(Instant::now() < deadline.get());
            std::thread::sleep(Duration::from_millis(10));
        };
        s.set_nonblocking(false).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut buf = Vec::new();
        while !buf.ends_with(b"}") {
            let mut chunk = [0; 2048];
            let n = s.read(&mut chunk).unwrap();
            assert!(n > 0);
            buf.extend_from_slice(&chunk[..n]);
        }
        assert!(buf.starts_with(b"POST /v1/file/upload/init "));
        s
    };
    let reply = |body: Value| {
        let mut s = accept();
        let data = body.to_string();
        write!(
            s,
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
            data.len(),
            data
        )
        .unwrap();
    };
    let call = |op: &str| command(&home, json!({"op":op,"id":"job"})).unwrap();
    let wait = |state: &str| loop {
        let row = call("transfer_list");
        if row["tasks"][0]["state"] == state {
            break;
        }
        assert!(Instant::now() < deadline.get(), "未进入目标状态 {state}");
        std::thread::sleep(Duration::from_millis(15));
    };
    command(&home,json!({"op":"transfer_add","kind":"upload","name":"fixture.txt","id":"job","total":3,"path":path,
        "token":"fixture","device":"phone","account":"one","base":base,"remote":"folder","use_saved_nodes":true})).unwrap();
    let socket = accept();
    call("transfer_pause");
    drop(socket);
    call("transfer_shutdown");
    call("transfer_restore");
    wait("paused");
    call("transfer_resume");
    let socket = accept();
    let released = call("transfer_release");
    assert_eq!(released["requeued"], 1);
    assert_eq!(call("transfer_release")["requeued"], 0);
    assert!(command(&home, json!({"op":"transfer_status"})).is_err());
    drop(socket);
    // 进程 B 重新获得独占锁并恢复，进程 A 的延迟轮询不能抢锁。
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "client_core::transfer::tests::restore_child"])
        .env("FILESYNC_TRANSFER_TEST_UUID", home.file_name().unwrap())
        .spawn()
        .unwrap();
    // 将宿主创建子进程的耗时与网络超时分开，子进程仍须在原有时限内恢复任务。
    let startup = Instant::now() + Duration::from_secs(120);
    while !home.join("child-ready").exists() {
        assert!(child.try_wait().unwrap().is_none(), "测试子进程提前退出");
        assert!(Instant::now() < startup, "测试子进程启动超时");
        std::thread::sleep(Duration::from_millis(15));
    }
    deadline.set(Instant::now() + Duration::from_secs(15));
    let mut socket = accept();
    assert!(command(&home, json!({"op":"transfer_restore"})).is_err());
    let data = json!({"code":403,"message":"fixture","data":null}).to_string();
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
        data.len(),
        data
    )
    .unwrap();
    drop(socket);
    assert!(child.wait().unwrap().success());
    call("transfer_restore");
    wait("failed");
    call("transfer_retry");
    reply(json!({"code":200,"message":"ok","data":{"instant":true}}));
    wait("completed");
    call("transfer_shutdown");
    call("transfer_restore");
    let list = call("transfer_list");
    assert_eq!(list["tasks"][0]["done"], 3);
    assert_eq!(list["tasks"][0]["state"], "completed");
    assert!(path.exists());
    call("transfer_shutdown");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn limits_share_upload_slots_and_serialize_targets() {
    let home = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut queue = Queue::open(&home).unwrap();
    let mut workers = Workers::new();
    for (id, kind, name) in [
        ("a", "upload", "a"),
        ("b", "upload", "a"),
        ("c", "quick", "c"),
        ("d", "upload", "d"),
        ("e", "download", "e"),
        ("f", "download", "f"),
    ] {
        queue.apply(json!({"op":"transfer_add","id":id,"kind":kind,"path":home.join(id),"remote":"folder",
            "base":"http://127.0.0.1","device":"test","token":"test","account":"one","name":name,"total":99,
            "max_uploads":2,"max_downloads":1})).unwrap();
    }
    queue.schedule(&mut workers);
    let keys = |workers: &Workers| workers.keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&workers), ["a", "c", "e"]);
    queue
        .control(json!({"op":"transfer_pause","id":"c"}), &mut workers)
        .unwrap();
    queue.schedule(&mut workers);
    assert_eq!(keys(&workers), ["a", "d", "e"]);
    queue
        .control(json!({"op":"transfer_cancel","id":"a"}), &mut workers)
        .unwrap();
    queue.schedule(&mut workers);
    assert_eq!(keys(&workers), ["b", "d", "e"]);
    queue
        .control(json!({"op":"transfer_logout"}), &mut workers)
        .unwrap();
    queue.schedule(&mut workers);
    assert!(workers.is_empty());
    assert!(queue
        .tasks
        .iter()
        .all(|t| t.state == State::Paused || t.state == State::Cancelled));
    let invalid = json!({"op":"transfer_resume","id":"b","base":"http://127.0.0.1","device":"test","token":"test","account":"two"});
    assert!(queue.control(invalid, &mut workers).is_err());
    drop(queue);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn restore_child() {
    let Ok(id) = std::env::var("FILESYNC_TRANSFER_TEST_UUID") else {
        return;
    };
    let home = std::env::temp_dir().join(uuid::Uuid::parse_str(&id).unwrap().to_string());
    std::fs::write(home.join("child-ready"), b"ready").unwrap();
    command(&home, json!({"op":"transfer_restore"})).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(12);
    loop {
        let state = command(&home, json!({"op":"transfer_list"})).unwrap();
        if state["tasks"][0]["state"] == "failed" {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(
        command(&home, json!({"op":"transfer_release"})).unwrap()["requeued"],
        0
    );
}

#[test]
fn handoff_waits_for_blocking_io_and_checkpoints_only_running() {
    let home = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut q = Queue::open(&home).unwrap();
    for (id, state) in [
        ("live", State::Running),
        ("manual", State::Paused),
        ("failure", State::Failed),
    ] {
        let task = Task {
            id: id.into(),
            kind: Kind::Upload,
            state,
            ..Default::default()
        };
        q.mapper.save(&task).unwrap();
        q.tasks.push(task);
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (send, progress) = watch::channel((0, 100));
    let (finished, receiver) = mpsc::channel();
    let other = home.clone();
    rt.spawn_blocking(move || {
        std::thread::sleep(Duration::from_millis(80));
        assert!(Queue::open(&other).is_err());
        send.send_replace((77, 100));
        finished.send(()).unwrap();
    });
    let mut workers = Workers::new();
    workers.insert(
        "live".into(),
        Active {
            future: Box::pin(std::future::pending()),
            progress,
        },
    );
    assert_eq!(q.drain(workers, rt).unwrap(), 1);
    receiver.try_recv().unwrap();
    drop(q);
    let q = Queue::open(&home).unwrap();
    assert_eq!(q.tasks[0].done, 77);
    assert!(q.tasks[0].state == State::Queued);
    assert!(q.tasks[1].state == State::Paused);
    assert!(q.tasks[2].state == State::Failed);
    drop(q);
    std::fs::remove_dir_all(home).unwrap();
}

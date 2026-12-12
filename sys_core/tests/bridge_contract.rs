#![cfg(feature = "upload")]
//! 桥接协议（JNI/NAPI 共用）的端到端契约：平台只执行 HTTP、返回未改动的信封。
//! 上传协议 v2：init 带整文件哈希并返回缺失字节区间，chunk 用 offset，complete 校验整文件。

use serde_json::{json, Value};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use sys_core::upload::{bridge, Response};

struct Job {
    id: u64,
    file: PathBuf,
}

impl Drop for Job {
    fn drop(&mut self) {
        bridge::cancel(self.id);
        let _ = std::fs::remove_file(&self.file);
    }
}

fn job(resume: Option<Value>) -> Job {
    let file = std::env::temp_dir().join(format!("sys-core-bridge-{}", uuid::Uuid::new_v4()));
    std::fs::write(&file, b"abcdefghij").unwrap();
    let mut input = json!({
        "file": file,
        "remote_dir": "/test",
        "base_url": "http://unit.invalid",
    });
    if let Some(resume) = resume {
        input["resume"] = resume;
    }
    let input = serde_json::from_value(input).unwrap();
    Job {
        id: bridge::start(input).unwrap(),
        file,
    }
}

fn reply(id: u64, request: u64, data: Value, code: i32) {
    bridge::reply(
        id,
        request,
        Ok(Response {
            code,
            message: String::new(),
            data: Some(data),
        }),
    )
    .unwrap();
}

fn events(job: &Job) -> Vec<Value> {
    bridge::poll(job.id).unwrap().as_array().unwrap().clone()
}

/// 等待并处理事件，直到 `on_done` 返回 true；超时则失败。
fn pump(job: &Job, deadline: Instant, mut handle: impl FnMut(Value) -> bool) {
    loop {
        assert!(Instant::now() < deadline, "bridge did not finish");
        for event in events(job) {
            if handle(event.clone()) {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn offset_of(event: &Value) -> u64 {
    event["query"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p[0] == "offset")
        .unwrap()[1]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn streaming_upload_completes_and_recovers_expired_session() {
    let job = job(None);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut init = 0;
    let mut sent = 0u64;
    let mut expired = false;

    pump(&job, deadline, |event| {
        match event["type"].as_str().unwrap() {
            "request" => {
                let req = event["id"].as_u64().unwrap();
                match event["path"].as_str().unwrap() {
                    "/net/speedtest/upload" => reply(job.id, req, json!({"node":"backend-1"}), 200),
                    "/file/upload/init" => {
                        init += 1;
                        let resumed = init > 1;
                        reply(
                            job.id,
                            req,
                            json!({
                                "upload_id": format!("session-{init}"),
                                "streaming": true,
                                "total_size": 10,
                                "received_bytes": if resumed { 4 } else { 0 },
                                "missing": if resumed { json!([[4, 10]]) } else { json!([[0, 10]]) },
                            }),
                            200,
                        );
                    }
                    "/file/upload/chunk" => {
                        let offset = offset_of(&event);
                        let data = match bridge::take_body(job.id, req) {
                            Ok(data) => data,
                            Err(_) => return false,
                        };
                        assert_eq!(&data[..], &b"abcdefghij"[offset as usize..]);
                        if init == 1 && !expired {
                            expired = true;
                            reply(job.id, req, Value::Null, 404);
                        } else {
                            sent += data.len() as u64;
                            reply(
                                job.id,
                                req,
                                json!({"offset": offset, "length": data.len(), "received_bytes": offset + data.len() as u64}),
                                200,
                            );
                        }
                    }
                    "/file/upload/complete" => {
                        assert_eq!(sent, 6, "会话过期后只应重传 4..10 的 6 字节");
                        reply(
                            job.id,
                            req,
                            json!({"file_name":"file","storage_path":"/test/file","file_size":10,"synced":false}),
                            200,
                        );
                    }
                    path => panic!("unexpected request {path}"),
                }
                false
            }
            "done" => {
                assert_eq!(init, 2, "会话过期应重新 init 一次");
                assert_eq!(event["data"]["file_size"], 10);
                true
            }
            "failed" => panic!("upload failed: {event}"),
            _ => false,
        }
    });
}

#[test]
fn resumed_session_short_circuits_init_and_sends_only_missing() {
    let job = job(Some(json!({
        "upload_id": "resumed",
        "streaming": true,
        "total_size": 10,
        "received_bytes": 7,
        "missing": [[7, 10]],
    })));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_session = false;
    let mut progress_base = false;

    pump(&job, deadline, |event| {
        match event["type"].as_str().unwrap() {
            "session" => {
                assert_eq!(event["upload_id"], "resumed");
                saw_session = true;
                false
            }
            "request" => {
                let req = event["id"].as_u64().unwrap();
                match event["path"].as_str().unwrap() {
                    "/net/speedtest/upload" => reply(job.id, req, json!({"node":"backend-1"}), 200),
                    "/file/upload/init" => panic!("resume 不应再 init"),
                    "/file/upload/chunk" => {
                        let offset = offset_of(&event);
                        assert_eq!(offset, 7);
                        let data = bridge::take_body(job.id, req).unwrap();
                        assert_eq!(&data[..], b"hij");
                        reply(
                            job.id,
                            req,
                            json!({"offset":7,"length":3,"received_bytes":10}),
                            200,
                        );
                    }
                    "/file/upload/complete" => reply(
                        job.id,
                        req,
                        json!({"file_name":"file","storage_path":"/test/file","file_size":10}),
                        200,
                    ),
                    path => panic!("unexpected request {path}"),
                }
                false
            }
            "progress" => {
                if event["sent"].as_i64() == Some(7) && event["total"].as_i64() == Some(10) {
                    progress_base = true;
                }
                false
            }
            "done" => {
                assert!(saw_session, "resume 必须发出 session 事件");
                assert!(progress_base, "进度基线应是服务端已收到的 7 字节");
                true
            }
            "failed" => panic!("upload failed: {event}"),
            _ => false,
        }
    });
}

#[test]
fn cancel_terminates_job() {
    let job = job(None);
    let deadline = Instant::now() + Duration::from_secs(5);
    // 先让上传跑到 init，再取消，模拟用户点「取消」。
    let mut cancelled = false;
    loop {
        assert!(Instant::now() < deadline, "cancel 后任务未终止");
        match bridge::poll(job.id) {
            // 取消已把任务移除：poll 返回 unknown job 即视为终止。
            Err(_) if cancelled => return,
            Err(e) => panic!("poll 失败: {e}"),
            Ok(value) => {
                for event in value.as_array().cloned().unwrap_or_default() {
                    if event["type"] == "request"
                        && event["path"] == "/file/upload/init"
                        && !cancelled
                    {
                        bridge::cancel(job.id);
                        cancelled = true;
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

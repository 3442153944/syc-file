#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

// 保持独立的图形窗口，调试运行也不额外弹出控制台。
#[cfg(test)]
use slint::ComponentHandle;
use std::time::Duration;
use sys_core::client_core::{Endpoint, api::ping::ping_url};

mod about;
mod auth;
mod avatar;
mod branding;
mod context;
mod dashboard;
mod diagnostics;
mod hotkey;
mod library;
mod log_window;
mod menu;
mod nodes;
mod panels;
mod profile;
mod quick_paste;
mod settings;
mod shell_menu;
mod shell;
mod table;
mod time_format;
mod tray;
mod update;
mod websocket;
#[cfg(test)]
mod ui_test;
use context::Context;
slint::include_modules!();

fn model<T: Clone + 'static>(rows: Vec<T>) -> slint::ModelRc<T> {
    slint::ModelRc::new(slint::VecModel::from(rows))
}

struct Health {
    node: String,
    version: String,
    elapsed: u64,
}

/// 与旧服务端兼容的连接检测，返回节点标识、版本和本次往返耗时。
async fn probe(address: &str) -> Result<Health, String> {
    let base = address.trim().trim_end_matches('/');
    Endpoint::new(base)?;
    let result = ping_url(base.strip_suffix("/v1").unwrap_or(base)).await;
    match &result {
        Ok((ms, _)) => diagnostics::record("INFO", "节点", format!("连通性检测 · {ms} ms")),
        Err(_) => diagnostics::record("WARN", "节点", "连通性检测失败"),
    }
    let (elapsed, data) = result?;
    Ok(Health {
        node: data.node,
        version: data.version,
        elapsed,
    })
}

/// 主线程只运行 Slint 事件循环，网络和传输共用一个后台运行时。
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let Some(mut startup) = shell_menu::start(&runtime)? else { return Ok(()) };
    let logs = diagnostics::storage::start();
    diagnostics::install();
    #[cfg(windows)]
    branding::register_app_id();
    if let Err(error) = &logs {
        diagnostics::record("WARN", "日志", format!("{error}，仅使用内存日志"));
    }
    diagnostics::record("INFO", "应用", format!("私有云 {} 启动", update::VERSION));
    let ctx = Context::new(runtime.handle().clone(), settings::device_id());
    let result = shell::run(ctx, &mut startup);
    websocket::stop();
    hotkey::clear();
    shell::close_auxiliary();
    runtime.shutdown_timeout(Duration::from_secs(1));
    diagnostics::record("INFO", "应用", "退出事件循环");
    if let Ok(writer) = logs { writer.finish(); }
    result?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    async fn simulate(replies: &[(&str, u16, &str)]) -> Result<Health, String> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/v1/", listener.local_addr().unwrap());
        let serve = async {
            for (method, code, body) in replies {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut lines = BufReader::new(&mut stream).lines();
                let path = lines.next_line().await.unwrap().unwrap();
                assert_eq!(path, format!("{method} /v1/ping HTTP/1.1"));
                while !lines.next_line().await.unwrap().unwrap().is_empty() {}
                let response = format!(
                    "HTTP/1.1 {code} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).await.unwrap();
            }
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(serve, probe(&address)).1
        })
        .await
        .expect("local probe timed out")
    }

    #[tokio::test]
    /// 与旧服务端兼容的连接检测，返回节点标识、版本和本次往返耗时。
    async fn probe_reads_service_metadata() {
        let body =
            r#"{"code":200,"message":"pong","data":{"status":"ok","node":"test","version":"1.2"}}"#;
        let health = simulate(&[("GET", 200, body)]).await.unwrap();
        assert_eq!(
            (health.node.as_str(), health.version.as_str()),
            ("test", "1.2")
        );
    }

    #[tokio::test]
    /// 与旧服务端兼容的连接检测，返回节点标识、版本和本次往返耗时。
    async fn probe_retries_old_post_only_servers() {
        simulate(&[("GET", 405, ""), ("POST", 200, r#"{"message":"pong"}"#)])
            .await
            .unwrap();
    }

    #[tokio::test]
    /// 与旧服务端兼容的连接检测，返回节点标识、版本和本次往返耗时。
    async fn probe_rejects_portal_html_and_business_errors() {
        assert!(
            simulate(&[("GET", 200, "<html>pong</html>")])
                .await
                .is_err()
        );
        assert!(
            simulate(&[("GET", 200, r#"{"code":403,"message":"pong"}"#)])
                .await
                .is_err()
        );
    }
}

use crate::diagnostics;
use sys_core::client_core::{Endpoint, api::ping::ping_url};

pub(super) struct Health {
    pub(super) node: String,
    pub(super) version: String,
    pub(super) elapsed: u64,
}

/// 与旧服务端兼容的连接检测，返回节点标识、版本和本次往返耗时。
pub(super) async fn probe(address: &str) -> Result<Health, String> {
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
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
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

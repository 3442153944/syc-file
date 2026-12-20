use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// 单次探测的超时。比业务请求的 15s 连接超时短得多：探测的目的是「快速判断死活」，
/// 一个要等 15 秒才回话的节点，对用户来说和挂了没区别。
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(6);

/// 服务端 /v1/ping 的 data 段。字段全 default，老服务端少几个也能解析。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PingData {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub node: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub server_time: i64,
    #[serde(default)]
    pub uptime: i64,
    #[serde(default)]
    pub ws_conns: i64,
}

/// 探测专用的共享 client，进程内只建一次。
///
/// 之前每次探测都现建一个 reqwest::Client：Windows 上 Client::build() 会去查一遍系统
/// 代理设置（注册表/WinHTTP），这一步经常要花几十毫秒——测出来的"延迟"里混进了这段
/// 建连开销，本机/局域网节点明明 1~2ms 能到，报出来却是 50+ms。复用同一个 client 就
/// 只在首次探测时付这个成本，后面都是纯网络往返。
fn probe_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(PROBE_TIMEOUT)
            .timeout(PROBE_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// 返回响应头往返毫秒和节点信息。兼容仅支持 POST 或只返回 pong 消息的旧服务器。
pub async fn ping_url(server_url: &str) -> Result<(u64, PingData), String> {
    let client = probe_client();
    let url = format!(
        "{}/v1{}",
        server_url.trim_end_matches('/'),
        super::routes::PING
    );
    let started = Instant::now();

    let mut resp = send_probe(client, reqwest::Method::GET, &url).await?;
    if matches!(resp.status().as_u16(), 404 | 405) {
        resp = send_probe(client, reqwest::Method::POST, &url).await?;
    }

    let status = resp.status();
    let elapsed = started.elapsed().as_millis() as u64;
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    let text = resp.text().await.unwrap_or_default();
    super::debug::log_text("ping", &text);
    #[derive(Deserialize)]
    struct Envelope {
        code: i32,
        #[serde(default)]
        message: String,
        #[serde(default)]
        data: Option<PingData>,
    }
    match serde_json::from_str::<Envelope>(&text) {
        Ok(env) if env.code == 200 => Ok((elapsed, env.data.unwrap_or_default())),
        Ok(env) => Err(format!("[{}] {}", env.code, env.message)),
        // 老服务端只回 {"message":"pong"}，没有 code 字段。认 "pong" 而不是「只要 200 就算通」：
        // 有些中转/门户会对任意路径回一个 200 的 HTML，那种节点切过去只会更糟。
        Err(_)
            if serde_json::from_str::<serde_json::Value>(&text)
                .is_ok_and(|v| v.get("code").is_none() && v["message"] == "pong") =>
        {
            Ok((elapsed, PingData::default()))
        }
        Err(_) => Err("响应不是本服务的 ping 接口".to_string()),
    }
}

/// 发一次探测请求，把 reqwest 的错误翻译成给用户看的短句。
async fn send_probe(
    client: &reqwest::Client,
    method: reqwest::Method,
    url: &str,
) -> Result<reqwest::Response, String> {
    super::debug::send(client.request(method, url)).await.map_err(|e| {
        if e.is_timeout() {
            "探测超时".to_string()
        } else if e.is_connect() {
            format!("连接失败: {}", short_err(&e.without_url().to_string()))
        } else {
            short_err(&e.without_url().to_string())
        }
    })
}

fn short_err(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() > 120 {
        s.chars().take(120).collect::<String>() + "…"
    } else {
        s.to_string()
    }
}

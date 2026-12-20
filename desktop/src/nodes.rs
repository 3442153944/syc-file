//! 登录前后共用同一份入口列表。选中的入口只决定普通请求的默认地址，
//! 上传调度仍能使用同一后端的全部内置中转。开发服和自定义地址独立隔离。
use crate::{AppWindow, Context, NodeEntry, Nodes, auth, model, probe, settings};
use slint::{ComponentHandle, Model};
use std::{fs, time::Duration};
use sys_core::client_core::api::client::ApiClient;

const LOCAL: &str = "http://127.0.0.1:8991";
// 与 web-view/src-tauri/src/config.rs 保持一致。香港与主节点共享上游，不能重复计算带宽。
const BUILTIN: [(&str, &str, &str, Option<&str>); 3] = [
    (
        "ddns",
        "主节点 · ddns",
        "https://ddns.sunyuanling.cn:8443/file",
        None,
    ),
    (
        "jp",
        "备用节点 · 东京",
        "https://jp.sunyuanling.cn:8443/file",
        None,
    ),
    (
        "hk",
        "备用节点 · 香港",
        "https://hk.sunyuanling.cn:8443/file",
        Some("ddns"),
    ),
];

pub(crate) fn trusted(address: &str) -> bool {
    BUILTIN.iter().any(|node| node.2 == address)
}

pub fn relays(address: &str) -> Vec<(String, String, Option<String>)> {
    if !trusted(address) {
        return vec![("custom".into(), address.into(), None)];
    }
    BUILTIN
        .iter()
        .map(|&(id, _, url, parent)| (id.into(), url.into(), parent.map(String::from)))
        .collect()
}

fn entries(address: &str, custom: &str) -> Vec<NodeEntry> {
    let mut items = Vec::new();
    for (name, url) in BUILTIN.iter().map(|n| (n.1, n.2)).chain([
        ("本地服务器", LOCAL),
        ("自定义节点", custom),
        ("启动参数", address),
    ]) {
        if url.is_empty() || items.iter().any(|n: &NodeEntry| n.url == url) {
            continue;
        }
        items.push(NodeEntry {
            name: name.into(),
            url: url.into(),
            state: "未检测".into(),
            ..Default::default()
        });
    }
    items
}

/// 各节点并发检测，旧一轮的慢响应不能覆盖用户刚选中的入口或注册策略。
fn check(ui: &AppWindow, ctx: &Context, all: bool) {
    let nodes = ui.global::<Nodes>();
    let epoch = nodes.get_epoch().wrapping_add(1);
    nodes.set_epoch(epoch);
    let active = ui.get_server();
    for (index, mut row) in nodes.get_items().iter().enumerate() {
        let selected = row.url == active;
        if !all && !selected {
            continue;
        }
        row.state = "检测中…".into();
        nodes.get_items().set_row_data(index, row.clone());
        let url = row.url.to_string();
        let weak = ui.as_weak();
        let login = selected && !ui.get_logged_in();
        ctx.handle.spawn(async move {
            let health = tokio::time::timeout(Duration::from_secs(6), probe(&url))
                .await
                .ok()
                .and_then(Result::ok);
            let state = health
                .as_ref()
                .map(|h| format!("{} ms", h.elapsed))
                .unwrap_or_else(|| "不可达".into());
            let detail = health
                .map(|h| format!("{}  {}", h.node, h.version))
                .unwrap_or_default();
            let _ = weak.upgrade_in_event_loop(move |ui| {
                let n = ui.global::<Nodes>();
                if n.get_epoch() != epoch {
                    return;
                }
                let items = n.get_items();
                if let Some(mut row) = items.row_data(index) {
                    row.state = state.into();
                    row.detail = detail.into();
                    items.set_row_data(index, row);
                }
            });
            if !login {
                return;
            }
            // 部分旧节点没有 ping，注册能力仍单独查询。探测失败不能挡住登录或切换。
            let api = crate::diagnostics::observe(ApiClient::new(&url, "", ""));
            let Ok(Ok(r)) = tokio::time::timeout(
                Duration::from_secs(5),
                api.get::<serde_json::Value>("/system/status", None),
            )
            .await
            else {
                return;
            };
            if !r.is_ok() {
                return;
            }
            let Some(v) = r.data else { return };
            let _ = weak.upgrade_in_event_loop(move |ui| {
                if ui.global::<Nodes>().get_epoch() != epoch || ui.get_logged_in() || ui.get_busy()
                {
                    return;
                }
                ui.set_registration(v["registration_open"] == true);
                if v["initialized"] == false {
                    ui.set_mode("初始化".into());
                    ui.set_notice("服务器尚未初始化，请填写初始化码".into());
                }
            });
        });
    }
}

pub fn install(ui: &AppWindow, ctx: Context) {
    let nodes = ui.global::<Nodes>();
    let dir = settings::folder();
    let read = |key: &str| {
        dir.as_ref()
            .and_then(|d| fs::read_to_string(d.join(key)).ok())
            .and_then(|v| auth::base(&v).ok().map(String::from))
    };
    let custom = read("custom-node").unwrap_or_default();
    let address = ctx.client().ok().map(|api| api.server_url().to_owned()).or_else(|| std::env::var("FILESYNC_SERVER")
        .ok()
        .and_then(|v| auth::base(&v).ok().map(String::from)))
        .or_else(|| read("active-node"))
        .unwrap_or_else(|| BUILTIN[0].2.into());
    ui.set_server(address.clone().into());
    nodes.set_custom(custom.clone().into());
    nodes.set_items(model(entries(&address, &custom)));
    let weak = ui.as_weak();
    let context = ctx.clone();
    nodes.on_detect(move || {
        if let Some(ui) = weak.upgrade() {
            check(&ui, &context, true);
        }
    });
    let weak = ui.as_weak();
    let context = ctx.clone();
    nodes.on_refresh_current(move || {
        if let Some(ui) = weak.upgrade() {
            check(&ui, &context, false);
        }
    });
    let weak = ui.as_weak();
    nodes.on_select(move |raw, confirmed| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if ui.get_busy() {
            return;
        }
        let n = ui.global::<Nodes>();
        let address = match auth::base(&raw) {
            Ok(a) => a,
            Err(e) => {
                n.set_error(e.into());
                return;
            }
        };
        let current = ui.get_server();
        // 只有已知的同后端线路可以无提示复用会话。手填地址需确认归属，避免泄露令牌。
        if ui.get_logged_in()
            && current != address
            && !(trusted(&current) && trusted(address))
            && !confirmed
        {
            n.set_pending(address.into());
            return;
        }
        if let Err(e) = ctx.switch_relay(address) {
            n.set_error(e.into());
            return;
        }
        let custom = !trusted(address) && address != LOCAL;
        if custom {
            n.set_custom(address.into());
        }
        ui.set_server(address.into());
        crate::diagnostics::record("INFO", "节点", "已切换默认请求入口，保留在途传输");
        n.set_items(model(entries(address, &n.get_custom())));
        n.set_panel(0);
        n.set_pending("".into());
        n.set_error("".into());
        ui.set_notice("".into());
        if !ui.get_logged_in() {
            ui.set_registration(false);
            ui.set_mode("登录".into());
            if current != address {
                ui.global::<crate::LoginPrefs>().set_password("".into());
                #[cfg(windows)]
                auth::remember::restore(&ui, false);
            }
        } else if current != address {
            // 头像只使用新节点，切换线路不重建会话，也不打断原有传输。
            crate::avatar::load(&ui, &ctx);
            if ui.get_page() == "Dashboard" {
                crate::dashboard::refresh(&ui, &ctx);
            }
        }
        if let Some(d) = &dir {
            if (custom && fs::write(d.join("custom-node"), address).is_err())
                || fs::write(d.join("active-node"), address).is_err()
            {
                ui.set_notice("节点已切换，但无法保存偏好".into());
            }
        }
        check(&ui, &ctx, false);
    });
    // 首次启动只检测当前入口，其余节点由用户选择“立即检测所有节点”时再访问。
    nodes.invoke_refresh_current();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relay_switch_keeps_session_and_transfer_snapshot() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let ctx = Context::new(rt.handle().clone(), "device".into());
        ctx.login(
            ApiClient::new(BUILTIN[0].2, "test", "device"),
            "guest".into(),
            Some("static/avatar/example.png".into()),
        );
        let old = ctx.client().unwrap();
        let generation = ctx.generation();
        ctx.switch_relay(BUILTIN[1].2).unwrap();
        assert_eq!(ctx.generation(), generation);
        assert_eq!(ctx.username(), "guest");
        assert_eq!(ctx.avatar_path().as_deref(), Some("static/avatar/example.png"));
        assert_eq!(old.server_url(), BUILTIN[0].2);
        assert_eq!(ctx.client().unwrap().server_url(), BUILTIN[1].2);
        let client = ctx.transfer_client(generation).unwrap();
        assert_eq!(client.server_url(), BUILTIN[1].2);
        let pool = relays(client.server_url());
        assert_eq!(pool.len(), 3);
        assert_eq!(pool[2].2.as_deref(), Some("ddns"));
        assert_eq!(relays(LOCAL).len(), 1);
        ctx.clear();
        assert!(ctx.avatar_path().is_none());
        assert!(ctx.transfer_client(generation).is_err());
    }

    /// 让旧入口保持一个未完成请求。新入口收到相同会话头并返回后，
    /// 再放行旧请求，验证切换没有取消、重发或串改在途请求。
    #[tokio::test]
    async fn new_requests_change_relay_while_previous_request_finishes() {
        use tokio::{
            io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
            net::{TcpListener, TcpStream},
        };
        async fn receive(listener: TcpListener) -> TcpStream {
            let (sock, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(sock);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut headers).await.unwrap() > 0);
            }
            let headers = headers.to_lowercase();
            assert!(headers.starts_with("get /v1/check "));
            assert!(headers.contains("token: test-session\r\n"));
            assert!(headers.contains("device-id: test-device\r\n"));
            reader.into_inner()
        }
        async fn respond(mut socket: TcpStream, id: u8) {
            let body = format!(r#"{{"code":200,"message":"ok","data":{id}}}"#);
            let header = format!(
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(header.as_bytes()).await.unwrap();
        }
        let scenario = async {
            let a = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let b = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let ctx = Context::new(tokio::runtime::Handle::current(), "test-device".into());
            let api = ApiClient::new(
                &format!("http://{}", a.local_addr().unwrap()),
                "test-session",
                "test-device",
            );
            ctx.login(api, "demo".into(), None);
            let request = |api: ApiClient| {
                tokio::spawn(
                    async move { api.get::<u8>("/check", None).await.unwrap().data.unwrap() },
                )
            };
            let first = request(ctx.client().unwrap());
            let pending = receive(a).await;
            ctx.switch_relay(&format!("http://{}", b.local_addr().unwrap()))
                .unwrap();
            let second = request(ctx.client().unwrap());
            respond(receive(b).await, 2).await;
            assert_eq!(second.await.unwrap(), 2);
            assert!(!first.is_finished());
            respond(pending, 1).await;
            assert_eq!(first.await.unwrap(), 1);
        };
        tokio::time::timeout(Duration::from_secs(8), scenario)
            .await
            .unwrap();
    }
}

//! 登录与工作区共用 ddns 和用户维护的中转列表。切换只影响新请求。
mod list;
mod probe;
use probe::probe;
use crate::lifecycle::app;
use list::DDNS;
use crate::{AppWindow, NodeEntry, Nodes, auth, model, settings};
use slint::{ComponentHandle, Model};
use std::{fs, time::Duration};
use sys_core::client_core::api::client::ApiClient;

pub(crate) fn trusted(address: &str) -> bool {
    list::snapshot().iter().any(|n| n.url == address)
}

pub fn relays(address: &str) -> Vec<(String, String, Option<String>)> {
    let items = list::snapshot();
    if !items.iter().any(|n| n.url == address) {
        // FILESYNC_SERVER 可以临时指向独立的开发环境，不写入用户的中转列表。
        return vec![("active".into(), address.into(), None)];
    }
    items.into_iter().map(|n| (n.id, n.url, n.parent)).collect()
}

fn display(ui: &AppWindow) {
    let nodes = ui.global::<Nodes>();
    let previous = nodes.get_items();
    let active = ui.get_server();
    let pool = list::snapshot();
    let mut items: Vec<_> = pool.iter().map(|node| {
        let mut row = previous.iter().find(|r| r.url.as_str() == node.url)
            .unwrap_or_else(|| NodeEntry { state: "未检测".into(), ..Default::default() });
        row.name = node.name.as_str().into();
        row.url = node.url.as_str().into();
        row.editable = node.url != DDNS;
        row.parent = pool.iter().find(|n| Some(&n.id) == node.parent.as_ref())
            .map(|n| n.url.as_str().into()).unwrap_or_default();
        row
    }).collect();
    if !items.iter().any(|r| r.url == active) {
        items.push(NodeEntry { name: "启动参数".into(), url: active, state: "未检测".into(), ..Default::default() });
    }
    nodes.set_items(model(items));
}

/// None 为启动或切换时刷新当前入口；手动检测只访问 ping，空地址表示全部。
fn check(ui: &AppWindow, target: Option<&str>) {
    let nodes = ui.global::<Nodes>();
    let epoch = nodes.get_epoch().wrapping_add(1);
    nodes.set_epoch(epoch);
    let active = ui.get_server();
    for (index, mut row) in nodes.get_items().iter().enumerate() {
        let selected = row.url == active;
        match target {
            None if !selected => continue,
            Some(url) if row.testing || (!url.is_empty() && row.url.as_str() != url) => continue,
            _ => {}
        }
        row.probe_id = epoch;
        row.testing = true;
        row.state = "检测中…".into();
        nodes.get_items().set_row_data(index, row.clone());
        let url = row.url.to_string();
        let probe_url = row.url.clone();
        let weak = ui.as_weak();
        let login = target.is_none() && !ui.get_logged_in();
        app().handle.spawn(async move {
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
                let items = n.get_items();
                // 单独检测另一行时不能使仍在探测的节点丢失回调。
                if let Some((index, mut row)) = items.iter().enumerate()
                    .find(|(_, r)| r.url == probe_url && r.probe_id == epoch) {
                    row.testing = false;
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
                if ui.get_server().as_str() != url || ui.get_logged_in() || ui.get_busy()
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

fn activate(ui: &AppWindow, address: &str) -> Result<(), String> {
    let current = ui.get_server();
    app().switch_relay(address)?;
    ui.set_server(address.into());
    display(ui);
    ui.global::<Nodes>().invoke_open(0);
    ui.set_notice("".into());
    if !ui.get_logged_in() {
        ui.set_registration(false);
        ui.set_mode("登录".into());
        if current != address {
            ui.global::<crate::LoginPrefs>().set_password("".into());
            #[cfg(windows)]
            auth::remember::restore(ui, false);
        }
    } else if current != address {
        crate::avatar::load(ui);
        if ui.get_page() == "Dashboard" { crate::dashboard::refresh(ui); }
    }
    if !settings::folder().is_some_and(|d| fs::write(d.join("active-node"), address).is_ok()) {
        ui.set_notice("节点已切换，但无法保存偏好".into());
    }
    crate::diagnostics::record("INFO", "节点", "已切换默认请求入口，保留在途传输");
    check(ui, None);
    Ok(())
}

fn edit(ui: &AppWindow, original: &str, name: &str, raw: &str, parent: &str, switch: bool) -> Result<(), String> {
    let address = auth::base(raw)?;
    let mut items = list::snapshot();
    list::upsert(&mut items, original, name, address, parent)?;
    list::save(items)?;
    let active = ui.get_server();
    if switch || (active == original && original != address) {
        activate(ui, address)?;
    } else {
        display(ui);
        ui.global::<Nodes>().invoke_open(2);
    }
    Ok(())
}

pub fn install(ui: &AppWindow) {
    let nodes = ui.global::<Nodes>();
    let loaded = list::load();
    if let Err(e) = &loaded { ui.set_notice(e.as_str().into()); }
    let address = app().client().ok().map(|api| api.server_url().to_owned())
        .or_else(|| std::env::var("FILESYNC_SERVER").ok()
            .and_then(|v| auth::base(&v).ok().map(String::from)))
        .or_else(|| settings::folder().and_then(|d| fs::read_to_string(d.join("active-node")).ok())
            .and_then(|v| auth::base(&v).ok().map(String::from)).filter(|v| trusted(v)))
        .unwrap_or_else(|| DDNS.into());
    ui.set_server(address.into());
    display(ui);
    let weak = ui.as_weak();
    nodes.on_detect(move |url| {
        if let Some(ui) = weak.upgrade() { check(&ui, Some(url.as_str())); }
    });
    let weak = ui.as_weak();
    nodes.on_refresh_current(move || {
        if let Some(ui) = weak.upgrade() { check(&ui, None); }
    });
    let weak = ui.as_weak();
    let ready = loaded.clone();
    nodes.on_save(move |original, name, url, parent, switch| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_busy() { return; }
        if let Err(e) = ready.clone().and_then(|_| edit(&ui, &original, &name, &url, &parent, switch)) {
            ui.global::<Nodes>().set_error(e.into());
        }
    });
    let weak = ui.as_weak();
    nodes.on_remove(move |url| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_busy() { return; }
        let result = loaded.clone().and_then(|_| {
            let mut items = list::snapshot();
            list::remove(&mut items, &url)?;
            list::save(items)?;
            if ui.get_server() == url { activate(&ui, DDNS)?; }
            else { display(&ui); }
            ui.global::<Nodes>().invoke_open(2);
            Ok(())
        });
        if let Err(e) = result { ui.global::<Nodes>().set_error(e.into()); }
    });
    let weak = ui.as_weak();
    nodes.on_select(move |address, confirmed| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_busy() || !trusted(&address) { return; }
        let n = ui.global::<Nodes>();
        if ui.get_logged_in() && !trusted(&ui.get_server()) && !confirmed {
            n.set_pending(address);
            return;
        }
        if let Err(e) = activate(&ui, &address) { n.set_error(e.into()); }
    });
    nodes.invoke_refresh_current();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::Context;
    #[test]
    fn relay_switch_keeps_session_and_transfer_snapshot() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let ctx = Context::new(rt.handle().clone(), "device".into());
        ctx.login(
            ApiClient::new(DDNS, "test", "device"),
            "guest".into(),
            Some("static/avatar/example.png".into()),
        );
        let old = ctx.client().unwrap();
        let generation = ctx.generation();
        ctx.switch_relay("https://relay.test/file").unwrap();
        assert_eq!(ctx.generation(), generation);
        assert_eq!(ctx.username(), "guest");
        assert_eq!(ctx.avatar_path().as_deref(), Some("static/avatar/example.png"));
        assert_eq!(old.server_url(), DDNS);
        assert_eq!(ctx.client().unwrap().server_url(), "https://relay.test/file");
        let client = ctx.transfer_client(generation).unwrap();
        assert_eq!(client.server_url(), "https://relay.test/file");
        assert_eq!(relays("https://outside.test").len(), 1);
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

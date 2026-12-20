//! 一个登录会话只维护一条桌面 WS。关闭窗口不销毁连接，节点变更在下次握手时生效。
use crate::{Context, dashboard, diagnostics, shell};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{cell::RefCell, sync::{Arc, Mutex}, time::Duration};
use sys_core::client_core::{api::debug, sync::Socket};
use tokio::{sync::watch, task::JoinHandle, time::{self, Instant}};
use tokio_tungstenite::tungstenite::Message;
mod notification;

const HEARTBEAT: Duration = Duration::from_secs(20);
const IDLE_LIMIT: Duration = Duration::from_secs(75);
const IO_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Subscription {
    enabled: bool,
    revision: u64,
}

#[derive(Default)]
struct Health {
    connected: bool,
    epoch: u64,
    last: Option<(Subscription, Instant)>,
}

struct Session {
    task: JoinHandle<()>,
    monitor: watch::Sender<Subscription>,
    health: Arc<Mutex<Health>>,
}

// 连接生命周期、订阅和窗口状态均由 UI 线程管理。后台只持有共享健康状态和订阅接收端。
thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

pub fn start(ctx: Context) {
    stop();
    let (monitor, rx) = watch::channel(Subscription::default());
    let health = Arc::<Mutex<Health>>::default();
    let task = ctx.handle.clone().spawn(run(ctx, rx, health.clone()));
    SESSION.set(Some(Session { task, monitor, health }));
}

pub fn stop() {
    if let Some(old) = SESSION.take() {
        // 也要取消退避、握手和等待写入中的旧任务，不把它们留给下一位账号。
        old.task.abort();
        if debug::ws_enabled() { debug::ws("退出会话，终止连接和重连任务".into()); }
        diagnostics::record("INFO", "WS", "会话结束，关闭桌面连接");
    }
}

pub fn set_monitor(enabled: bool) {
    SESSION.with_borrow(|slot| {
        if let Some(session) = slot {
            session.monitor.send_if_modified(|sub| {
                if sub.enabled == enabled { return false; }
                sub.enabled = enabled;
                sub.revision = sub.revision.wrapping_add(1);
                true
            });
        }
    });
}

pub fn connected() -> bool {
    SESSION.with_borrow(|slot| slot.as_ref().is_some_and(|s| {
        !s.task.is_finished() && s.health.lock().unwrap().connected
    }))
}

pub fn monitor_live() -> bool {
    SESSION.with_borrow(|slot| slot.as_ref().is_some_and(|s| {
        let sub = *s.monitor.borrow();
        let health = s.health.lock().unwrap();
        sub.enabled && !s.task.is_finished() && health.connected
            && health.last.is_some_and(|(id, ts)| id == sub && ts.elapsed() < Duration::from_secs(10))
    }))
}

async fn run(ctx: Context, mut rx: watch::Receiver<Subscription>, health: Arc<Mutex<Health>>) {
    let generation = ctx.generation();
    let info = json!({
        "deviceType": "desktop",
        "deviceName": "FileSync Desktop",
        "platform": std::env::consts::OS,
        "appVersion": crate::update::VERSION,
    });
    let mut delay = 1_u64;
    while ctx.generation() == generation {
        let Ok(api) = ctx.client() else { break };
        if ctx.generation() != generation { break; }
        if debug::ws_enabled() { debug::ws(format!("开始连接 {}/v1/ws/connect", api.server_url())); }
        let reason = match time::timeout(IO_TIMEOUT, api.connect_desktop_ws(&info)).await {
            Ok(Ok(mut socket)) => {
                if ctx.generation() != generation { break; }
                let epoch = {
                    let mut h = health.lock().unwrap();
                    h.epoch = h.epoch.wrapping_add(1);
                    h.connected = true;
                    h.last = None;
                    h.epoch
                };
                diagnostics::record("INFO", "WS", "桌面连接已建立");
                if debug::ws_enabled() { debug::ws(format!("连接 #{epoch} 已建立")); }
                let since = Instant::now();
                let reason = pump(&mut socket, &mut rx, &health, epoch).await;
                {
                    let mut h = health.lock().unwrap();
                    h.connected = false;
                    h.last = None;
                }
                if since.elapsed() >= HEARTBEAT { delay = 1; }
                reason
            }
            Ok(Err(err)) => {
                if debug::ws_enabled() { debug::ws(format!("握手失败：{err}")); }
                "握手失败"
            }
            Err(_) => "握手超时",
        };
        if ctx.generation() != generation || rx.has_changed().is_err() { break; }
        diagnostics::record("WARN", "WS", format!("{reason}，{delay} 秒后重连"));
        if debug::ws_enabled() { debug::ws(format!("{reason}，{delay} 秒后重连")); }
        time::sleep(Duration::from_secs(delay)).await;
        delay = (delay * 2).min(30);
    }
}

fn trace(direction: &str, frame: &Message) {
    if !debug::ws_enabled() { return; }
    let text = match frame {
        Message::Text(s) => format!("TEXT {}", debug::frame(s)),
        Message::Binary(v) => match std::str::from_utf8(v) {
            Ok(text) => format!("BINARY {} bytes {}", v.len(), debug::frame(text)),
            Err(_) => format!("BINARY {} bytes {v:02x?}", v.len()),
        },
        Message::Ping(v) => format!("PING {} bytes {v:02x?}", v.len()),
        Message::Pong(v) => format!("PONG {} bytes {v:02x?}", v.len()),
        Message::Close(Some(v)) => format!("CLOSE {} {}", v.code, v.reason),
        Message::Close(None) => "CLOSE".into(),
        Message::Frame(_) => "FRAME".into(),
    };
    debug::ws(format!("{direction} {text}"));
}

async fn send(socket: &mut Socket, frame: Message) -> bool {
    trace("→", &frame);
    match time::timeout(IO_TIMEOUT, socket.send(frame)).await {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            if debug::ws_enabled() { debug::ws(format!("写入失败：{error}")); }
            false
        }
        Err(_) => {
            if debug::ws_enabled() { debug::ws("写入超时".into()); }
            false
        }
    }
}

fn subscription(enabled: bool) -> Message {
    let content = if enabled {
        json!({"event":"subscribe", "interval":2, "detail_boost":false})
    } else {
        json!({"event":"unsubscribe"})
    };
    Message::Text(json!({"type":"monitor","content":content}).to_string())
}

fn receive(bytes: &[u8], sub: Subscription, health: &Arc<Mutex<Health>>, epoch: u64) {
    let Ok(mut envelope) = serde_json::from_slice::<Value>(bytes) else { return };
    // 服务端告警为全局广播，没有订阅监控页时也应收到。进入 UI 线程后再次核对登录会话。
    if envelope["type"] == "notification" {
        let Some(note) = notification::Notification::parse(&envelope) else { return };
        let state = health.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let current = SESSION.with_borrow(|slot| slot.as_ref().is_some_and(|s| Arc::ptr_eq(&s.health, &state)));
            if current { note.show(); }
        });
        return;
    }
    if envelope["type"] == "app_update" {
        // 发布广播独立于监控订阅，无主窗口时也能唤起更新。
        let content = envelope["content"].take();
        let state = health.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let current = SESSION.with_borrow(|slot| slot.as_ref().is_some_and(|s| Arc::ptr_eq(&s.health, &state)));
            if current { crate::update::on_release(&content); }
        });
        return;
    }
    if !sub.enabled { return; }
    if envelope["type"] != "monitor" { return; }
    let content = envelope["content"].take();
    if !content["system"].is_object() && !content["network"].is_object() { return; }
    health.lock().unwrap().last = Some((sub, Instant::now()));
    let state = health.clone();
    let _ = slint::invoke_from_event_loop(move || {
        // 已投递的旧帧可能晚于切账号、断线重连或退订到达。
        let valid = SESSION.with_borrow(|slot| slot.as_ref().is_some_and(|s| {
            if !Arc::ptr_eq(&s.health, &state) || *s.monitor.borrow() != sub { return false; }
            let h = state.lock().unwrap();
            h.connected && h.epoch == epoch
        }));
        if valid {
            if let Some(ui) = shell::main_window() {
                dashboard::on_monitor(&ui, &content);
            }
        }
    });
}

async fn pump(
    socket: &mut Socket,
    rx: &mut watch::Receiver<Subscription>,
    health: &Arc<Mutex<Health>>,
    epoch: u64,
) -> &'static str {
    let mut sub = *rx.borrow_and_update();
    if sub.enabled && !send(socket, subscription(true)).await { return "补订阅失败"; }
    let mut heartbeat = time::interval_at(Instant::now() + HEARTBEAT, HEARTBEAT);
    heartbeat.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
    let mut last_rx = Instant::now();
    loop {
        tokio::select! {
            incoming = socket.next() => {
                let frame = match incoming {
                    Some(Ok(frame)) => frame,
                    Some(Err(err)) => {
                        if debug::ws_enabled() { debug::ws(format!("接收异常：{err}")); }
                        return "连接中断";
                    }
                    None => return "对端结束消息流",
                };
                last_rx = Instant::now();
                trace("←", &frame);
                match frame {
                    Message::Text(text) => receive(text.as_bytes(), sub, health, epoch),
                    Message::Binary(bytes) => receive(&bytes, sub, health, epoch),
                    Message::Ping(bytes) => {
                        if !send(socket, Message::Pong(bytes)).await { return "PONG 写入超时或失败"; }
                    }
                    Message::Close(_) => {
                        let _ = time::timeout(IO_TIMEOUT, socket.flush()).await;
                        return "服务端关闭连接";
                    }
                    _ => {}
                }
            }
            changed = rx.changed() => {
                if changed.is_err() { return "会话停止"; }
                sub = *rx.borrow_and_update();
                if !send(socket, subscription(sub.enabled)).await { return "订阅写入失败"; }
            }
            _ = heartbeat.tick() => {
                if !send(socket, Message::Text(r#"{"type":"heartbeat"}"#.into())).await {
                    return "心跳写入失败";
                }
            }
            _ = time::sleep_until(last_rx + IDLE_LIMIT) => return "超过 75 秒未收到消息",
        }
    }
}

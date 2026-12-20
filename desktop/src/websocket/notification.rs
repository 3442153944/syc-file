//! 对应服务端 ws.NotifyAll。触发和恢复均由服务端判断，桌面端不再采样或推算阈值。
use crate::{diagnostics, shell};
use serde_json::Value;

pub(super) struct Notification {
    title: String,
    body: String,
    level: &'static str,
}

impl Notification {
    pub(super) fn parse(envelope: &Value) -> Option<Self> {
        // 客户端之间路由的消息由服务端写入 from，不允许这类消息冒充系统告警。
        if envelope["type"] != "notification" || !envelope["from"].is_null() {
            return None;
        }
        let content = &envelope["content"];
        let title = content["title"].as_str()?.trim();
        let body = content["message"].as_str()?.trim();
        if title.is_empty() || body.is_empty() { return None; }
        let level = match content["level"].as_str() {
            Some("warning") => "warning",
            Some("error") => "error",
            Some("success") => "success",
            _ => "info",
        };
        Some(Self { title: title.into(), body: body.into(), level })
    }

    pub(super) fn show(self) {
        let severity = match self.level {
            "warning" => "WARN",
            "error" => "ERROR",
            _ => "INFO",
        };
        diagnostics::record(severity, "服务通知", format!("{} · {}", self.title, self.body));
        shell::notify_background(&self.title, &self.body, matches!(self.level, "warning" | "error"));
        if let Some(ui) = shell::main_window() {
            ui.invoke_server_notification(self.title.into(), self.body.into(), self.level.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Notification;
    use serde_json::json;

    #[test]
    fn accepts_server_alert_and_recovery_but_not_peer_messages() {
        for (title, level) in [("资源告警", "warning"), ("资源告警已恢复", "info")] {
            let mut frame = json!({"type":"notification","content":{
                "title":title, "message":"CPU 核心 #1", "level":level, "time":123
            }});
            let parsed = Notification::parse(&frame).unwrap();
            assert_eq!(parsed.title, title);
            assert_eq!(parsed.level, level);
            frame["from"] = json!({"user_id":1});
            assert!(Notification::parse(&frame).is_none());
        }
        assert!(Notification::parse(&json!({"type":"notification","content":{}})).is_none());
    }
}

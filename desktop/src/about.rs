//! 关于窗口与手动检查更新。使用共享客户端鉴权，仅查询发布元数据。
use crate::{AboutBridge, AppWindow, Context};
use serde::Deserialize;
use slint::ComponentHandle;
use std::{
    collections::HashMap,
    env::consts::{ARCH, OS},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use sys_core::client_core::api::{client::ApiClient, routes};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Deserialize)]
struct Update {
    has_update: bool,
    #[serde(default)]
    mandatory: bool,
    release: Option<Release>,
}

#[derive(Deserialize)]
struct Release {
    version_name: String,
    #[serde(default)]
    notes: String,
}

// 与服务端 desktopVersionCode 保持一致，次版本和修订号各占两位。
fn version_code(version: &str) -> Option<u64> {
    let mut parts = version.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() || major > 900_000_000_000_000 || minor > 99 || patch > 99 {
        return None;
    }
    Some(major * 10_000 + minor * 100 + patch)
}

async fn check(client: ApiClient) -> Result<(String, String), String> {
    let code = version_code(VERSION).ok_or("当前版本号不符合发布规则")?;
    let bundle = match OS {
        "windows" => "nsis",
        "linux" => "deb",
        _ => return Err("当前平台暂不支持检查更新".into()),
    };
    let arch = if ARCH == "x86" { "i686" } else { ARCH };
    let params = HashMap::from([
        ("version_code", code.to_string()),
        ("platform", OS.to_owned()),
        ("arch", arch.to_owned()),
        ("bundle_type", bundle.to_owned()),
    ]);
    let result = client
        .get::<Update>(routes::UPDATE_CHECK, Some(&params))
        .await?;
    if !result.is_ok() {
        return Err(result.message);
    }
    let update = result.data.ok_or("未收到版本信息")?;
    if !update.has_update {
        return Ok(("暂无可用更新".into(), String::new()));
    }
    let release = update.release.ok_or("缺少发布信息")?;
    let flag = if update.mandatory {
        "（强制更新）"
    } else {
        ""
    };
    Ok((
        format!("发现新版本 v{}{flag}", release.version_name),
        release.notes,
    ))
}

pub fn install(ui: &AppWindow, ctx: Context) {
    let panel = ui.global::<AboutBridge>();
    panel.set_version(VERSION.into());
    panel.set_platform(format!("桌面客户端  ·  {OS}  ·  {ARCH}").into());

    // 重新打开窗口时忽略上次未返回的检查结果，同时隔离不同登录会话。
    let revision = Arc::new(AtomicU64::new(0));
    let open_revision = revision.clone();
    let weak = ui.as_weak();
    panel.on_open(move || {
        let Some(ui) = weak.upgrade() else { return };
        open_revision.fetch_add(1, Ordering::Relaxed);
        let b = ui.global::<AboutBridge>();
        let logged_in = ui.get_logged_in();
        b.set_can_check(logged_in);
        b.set_checking(false);
        b.set_failed(false);
        b.set_notes("".into());
        let status = if logged_in {
            "检查当前平台的最新发布版本"
        } else {
            "登录后可检查更新"
        };
        b.set_status(status.into());
        b.set_showing(true);
    });

    let weak = ui.as_weak();
    panel.on_check(move || {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<AboutBridge>();
        if b.get_checking() || !b.get_showing() {
            return;
        }
        let Ok(client) = ctx.client() else {
            b.set_status("请先登录再检查更新".into());
            return;
        };
        b.set_checking(true);
        b.set_status("正在检查更新…".into());
        b.set_failed(false);
        b.set_notes("".into());
        let revision = revision.clone();
        let request = revision.load(Ordering::Relaxed);
        let generation = ctx.generation();
        let context = ctx.clone();
        let window = weak.clone();
        ctx.handle.spawn(async move {
            let result = check(client).await;
            let _ = window.upgrade_in_event_loop(move |ui| {
                if revision.load(Ordering::Relaxed) != request || context.generation() != generation
                {
                    return;
                }
                let b = ui.global::<AboutBridge>();
                b.set_checking(false);
                if !b.get_showing() {
                    return;
                }
                match result {
                    Ok((status, notes)) => {
                        b.set_status(status.into());
                        b.set_notes(notes.into());
                    }
                    Err(e) => {
                        b.set_failed(true);
                        b.set_status(format!("检查失败 · {e}").into());
                    }
                }
            });
        });
    });
}

#[cfg(test)]
#[test]
fn desktop_version_code_matches_server() {
    assert_eq!(version_code("0.1.0"), Some(100));
    assert_eq!(version_code("1.10.2"), Some(11002));
    assert_eq!(version_code("1.100.0"), None);
    assert_eq!(version_code("1.0.1-beta"), None);
}

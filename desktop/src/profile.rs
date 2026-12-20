//! 个人中心独立管理表单和图片预览。设备列表仍复用分页面板。
#[path = "profile_api.rs"]
mod api;

use crate::{AppWindow, Context, ProfileBridge, avatar, time_format};
use api::{Outcome, Photo, Request};
use serde_json::Value;
use slint::{ComponentHandle, Image};
use std::{cell::RefCell, sync::Arc};

#[derive(Default)]
struct Draft {
    revision: u64,
    original: Option<Value>,
    photo: Option<Arc<Photo>>,
}

thread_local! {
    static DRAFT: RefCell<Draft> = RefCell::default();
}

fn text<'a>(record: &'a Value, key: &str) -> &'a str {
    record[key].as_str().unwrap_or_default()
}

fn clear_password(p: &ProfileBridge) {
    p.set_old_password("".into());
    p.set_new_password("".into());
    p.set_confirmation("".into());
}

fn fill(p: &ProfileBridge, record: &Value) {
    let user = text(record, "username");
    p.set_username(user.into());
    p.set_initials(user.chars().take(1).collect::<String>().to_uppercase().into());
    p.set_email(text(record, "email").into());
    p.set_phone(text(record, "phone").into());
    p.set_avatar_dirty(false);
    p.set_avatar(Image::default());
    p.set_level(match record["level"].as_i64() {
        Some(3) => "超级管理员", Some(2) => "管理员", Some(1) => "用户",
        Some(0) => "访客", _ => text(record, "role"),
    }.into());
    let date = |key| match time_format::local(text(record, key)) {
        s if s == "—" => String::new(),
        s => s,
    };
    p.set_joined(date("created_at").into());
    p.set_last_login(date("last_login").into());
}

fn request(p: &ProfileBridge, action: &str) -> Result<Request, String> {
    match action {
        "load" => Ok(Request::Load),
        "pick-avatar" if p.get_can_edit() => Ok(Request::Pick),
        "save-profile" if p.get_can_edit() => DRAFT.with_borrow(|draft| {
            let original = draft.original.as_ref().ok_or("资料未加载，请先重试")?;
            let mut fields = Vec::new();
            for (key, label, value) in [
                ("username", "用户名", p.get_username()),
                ("email", "邮箱", p.get_email()),
                ("phone", "手机号", p.get_phone()),
            ] {
                let value = value.trim();
                if text(original, key) == value { continue; }
                // 现有服务端忽略空字段，不能把清空联系方式误报为保存成功。
                if value.is_empty() { return Err(format!("{label}不能为空")); }
                fields.push((key, value.to_owned()));
            }
            if fields.is_empty() && draft.photo.is_none() { return Err("资料未变更".into()); }
            Ok(Request::Save(original.clone(), fields, draft.photo.clone()))
        }),
        "save-password" if p.get_can_password() => {
            let old = p.get_old_password();
            let new = p.get_new_password();
            if old.is_empty() { return Err("请输入当前密码".into()); }
            if new.len() < 6 { return Err("新密码长度至少 6 位".into()); }
            if new != p.get_confirmation() { return Err("两次输入的新密码不一致".into()); }
            if new == old { return Err("新密码不能与当前密码相同".into()); }
            Ok(Request::Password(old.to_string(), new.to_string()))
        }
        "save-minutes" if p.get_can_quick() => {
            let minutes = p.get_minutes().trim().parse::<i32>().ok().filter(|n| *n > 0)
                .ok_or("请输入正整数分钟")?;
            Ok(Request::Minutes(minutes))
        }
        _ => Err("当前账号无权执行此操作".into()),
    }
}

fn has_draft(p: &ProfileBridge) -> bool {
    if p.get_avatar_dirty() || !p.get_old_password().is_empty() || !p.get_new_password().is_empty()
        || !p.get_confirmation().is_empty() {
        return true;
    }
    DRAFT.with_borrow(|draft| draft.original.as_ref().is_some_and(|record| {
        let minutes = record["quick_share_expire_minutes"].as_i64()
            .filter(|&n| n > 0).map(|n| n.to_string()).unwrap_or_default();
        p.get_username().as_str() != text(record, "username")
            || p.get_email().as_str() != text(record, "email")
            || p.get_phone().as_str() != text(record, "phone")
            || p.get_minutes().as_str() != minutes.as_str()
    }))
}

fn finish(ui: &AppWindow, ctx: &Context, generation: u64, revision: u64, refresh: bool, result: Result<Outcome, String>) {
    if ctx.generation() != generation { return; }
    let active = DRAFT.with_borrow(|draft| draft.revision == revision);
    let saved = matches!(&result, Ok(Outcome::Saved(_)));
    if !active && !saved && !matches!(&result, Ok(Outcome::Password)) { return; }
    let p = ui.global::<ProfileBridge>();
    // 资料已落库后，即使用户离开个人中心，也应同步顶栏和本机凭据。
    if let Ok(Outcome::Saved(Ok(record)) | Outcome::Loaded(record)) = &result {
        let user = text(record, "username");
        let path = record["avatar"].as_str().filter(|path| !path.is_empty()).map(String::from);
        let changed = path != ctx.avatar_path();
        let previous = ctx.username();
        if !ctx.update_profile(generation, user.to_owned(), path) { return; }
        if previous != user {
            #[cfg(windows)]
            crate::auth::remember::rename(ui, &previous, user);
            ui.set_username(user.into());
            ui.set_initials(user.chars().take(1).collect::<String>().to_uppercase().into());
        }
        // 静态服务修复后 URL 往往没有变化，显式刷新也要允许重试同一路径。
        if changed || refresh || (!saved && ui.get_avatar().size().width == 0 && ctx.avatar_path().is_some()) {
            if active && saved && p.get_avatar_dirty() {
                avatar::replace(ui, p.get_avatar());
            } else if ctx.avatar_path().is_none() {
                avatar::replace(ui, Image::default());
            } else {
                avatar::load(ui, ctx);
            }
        }
    }
    #[cfg(windows)]
    if matches!(&result, Ok(Outcome::Password)) { crate::auth::remember::forget(ui); }
    if !active { return; }
    p.set_busy(false);
    match result {
        Ok(Outcome::Loaded(record) | Outcome::Saved(Ok(record))) => {
            fill(&p, &record);
            if !saved {
                p.set_minutes(record["quick_share_expire_minutes"].as_i64()
                    .filter(|&n| n > 0).map(|n| n.to_string()).unwrap_or_default().into());
            }
            DRAFT.with_borrow_mut(|d| { d.original = Some(record); d.photo = None; });
            p.set_status(if saved { "资料已保存" } else { "" }.into());
        }
        Ok(Outcome::Saved(Err(e))) => {
            DRAFT.with_borrow_mut(|d| { d.original = None; d.photo = None; });
            p.set_status(format!("资料已提交，重新读取失败，点击重置重试：{e}").into());
        }
        Ok(Outcome::Preview(photo, image)) => {
            DRAFT.with_borrow_mut(|d| d.photo = Some(photo));
            p.set_avatar(Image::from_rgba8(image));
            p.set_avatar_dirty(true);
        }
        Ok(Outcome::Password) => {
            clear_password(&p);
            p.set_show_password(false);
            p.set_status("密码已修改".into());
        }
        Ok(Outcome::Minutes(n)) => {
            DRAFT.with_borrow_mut(|draft| {
                if let Some(original) = &mut draft.original {
                    original["quick_share_expire_minutes"] = n.into();
                }
            });
            p.set_minutes(n.to_string().into());
            p.set_status("快传有效期已保存".into());
        }
        Ok(Outcome::Cancelled) => {}
        Err(e) => p.set_status(e.into()),
    }
}

pub fn install(ui: &AppWindow, ctx: Context) {
    let weak = ui.as_weak();
    ui.global::<ProfileBridge>().on_action(move |cmd| {
        let Some(ui) = weak.upgrade() else { return };
        let p = ui.global::<ProfileBridge>();
        let mut action = cmd.as_str();
        if action == "leave" || action == "load" {
            DRAFT.with_borrow_mut(|d| *d = Draft { revision: d.revision.wrapping_add(1), ..Default::default() });
            clear_password(&p);
            fill(&p, &Value::Null);
            p.set_minutes("".into());
            p.set_status("".into());
            p.set_busy(false);
            if action == "leave" { p.set_show_password(false); return; }
        }
        if p.get_busy() || !ui.get_logged_in() || ui.get_page() != "PersonalCenter" { return; }
        let refresh = action == "refresh";
        if refresh {
            if has_draft(&p) {
                if ui.get_avatar().size().width == 0 && ctx.avatar_path().is_some() {
                    avatar::load(&ui, &ctx);
                }
                p.set_status("有未保存的修改，已保留当前表单".into());
                return;
            }
            action = "load";
        }
        if action == "devices" && p.get_can_devices() {
            ui.invoke_navigate("LoginDevices".into());
            return;
        }
        p.set_status("".into());
        if action == "reset" {
            let restored = DRAFT.with_borrow_mut(|d| {
                d.photo = None;
                d.original.as_ref().map(|v| fill(&p, v)).is_some()
            });
            if restored { return; }
            action = "load";
        }
        let req = match request(&p, action) {
            Ok(req) => req,
            Err(e) => { p.set_status(e.into()); return; }
        };
        let Ok(client) = ctx.client() else { return };
        p.set_busy(true);
        let revision = DRAFT.with_borrow(|d| d.revision);
        let generation = ctx.generation();
        let current = ctx.clone();
        let weak = weak.clone();
        ctx.handle.spawn(async move {
            let result = api::execute(&client, req).await;
            let _ = weak.upgrade_in_event_loop(move |ui| finish(&ui, &current, generation, revision, refresh, result));
        });
    });
}

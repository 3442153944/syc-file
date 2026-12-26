//! 快传页和小窗共享同一个增量模型。任务编号对应会话内固定的传输槽位，清理卡片不移动槽位。
use super::{State, data, transfer::Control};
use crate::{AppWindow, QuickBridge, QuickTask, QuickWindow, diagnostics, shell};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{rc::Rc, time::Duration};

thread_local! {
    static TASKS: Rc<VecModel<QuickTask>> = Rc::new(VecModel::default());
}

fn update_count() {
    let count = TASKS.with(|rows| rows.iter().filter(|r| r.running || r.paused).count() as i32);
    if let Some(ui) = shell::main_window() { ui.global::<QuickBridge>().set_active(count); }
    if let Some(ui) = shell::quick_window() { ui.global::<QuickBridge>().set_active(count); }
}

fn bind(bridge: QuickBridge<'_>) {
    TASKS.with(|rows| {
        bridge.set_tasks(ModelRc::from(rows.clone()));
        bridge.set_active(rows.iter().filter(|r| r.running || r.paused).count() as i32);
    });
    bridge.on_command(|id, action| {
        match action.as_str() {
            "pick" => super::incoming::pick(),
            "clear" => TASKS.with(|rows| {
                for i in (0..rows.row_count()).rev() {
                    if rows.row_data(i).is_some_and(|r| !r.running && !r.paused) {
                        rows.remove(i);
                    }
                }
                update_count();
            }),
            command => {
                if let Err(e) = command_for(id, command) { shell::notice(&e); }
            }
        }
    });
}

pub(super) fn install(ui: &AppWindow) {
    bind(ui.global::<QuickBridge>());
}

pub(crate) fn attach(ui: &QuickWindow) { bind(ui.global::<QuickBridge>()); }

pub(super) fn reset() {
    TASKS.with(|rows| rows.set_vec(Vec::new()));
    update_count();
}

fn command_for(id: i32, action: &str) -> Result<(), String> {
    let index = usize::try_from(id).map_err(|_| "无效快传任务")?;
    let shared = super::incoming::shared();
    let mut s = shared.lock().unwrap();
    if !s.jobs.get(index).is_some_and(|row| row[1] == "快传") {
        return Err("任务已结束".into());
    }
    if action == "copy" {
        let link = s.links[index].clone();
        drop(s);
        super::copy_link(link)?;
        shell::notice("链接已复制");
    } else {
        control(&mut s, index, action)?;
        drop(s);
        if let Some(ui) = shell::main_window() {
            let b = ui.global::<crate::LibraryBridge>();
            if ui.get_library() && b.get_mode() == "active" { b.invoke_action("refresh".into()); }
        }
    }
    Ok(())
}

pub(super) fn control(s: &mut State, index: usize, action: &str) -> Result<(), String> {
    let channel = s.controls.get(index).ok_or("任务不存在")?;
    let (signal, label) = match action {
        "pause" => (Control::Pause, "已暂停"),
        "resume" => (Control::Resume, "进行中"),
        "cancel" => (Control::Cancel, "正在取消"),
        _ => return Err("无效传输操作".into()),
    };
    if *channel.borrow() == Control::Cancel { return Err("任务正在取消".into()); }
    channel.send(signal).map_err(|_| "任务已结束")?;
    s.jobs[index][3] = label.into();
    diagnostics::record("INFO", "传输", format!("任务 #{} · {label}", index + 1));
    if s.jobs[index][1] == "快传" { update(s, index, None); }
    Ok(())
}

// 仅更新变化的卡片。传输字节数来自进度回调，避免从已格式化的 MiB 字符串反推百分比。
pub(super) fn update(s: &State, index: usize, progress: Option<(i64, i64, Duration)>) {
    let job = &s.jobs[index];
    let status = job[3].as_str();
    let running = status == "进行中";
    let paused = status == "已暂停";
    let done = status == "已完成";
    let changed = TASKS.with(|rows| {
        let position = rows.iter().position(|t| t.id == index as i32);
        let mut task = position.and_then(|i| rows.row_data(i)).unwrap_or_default();
        let was_active = task.running || task.paused;
        task.id = index as i32;
        task.name = job[0].as_str().into();
        task.running = running;
        task.paused = paused;
        task.status = match status {
            "进行中" => "上传中", "已完成" => "完成",
            "已暂停" | "已取消" | "正在取消" => status, _ => "失败",
        }.into();
        task.error = status.strip_prefix("失败 · ").unwrap_or_default().into();
        task.link = s.links[index].as_str().into();
        if let Some((sent, total, elapsed)) = progress {
            let seconds = elapsed.as_secs_f64();
            let speed = if seconds > 0.0 { (sent as f64 / seconds) as i64 } else { 0 };
            task.percent = if done { 100.0 } else if total > 0 {
                (sent as f32 / total as f32 * 100.).clamp(0., 100.)
            } else { 0.0 };
            let phase = if done && speed > 0 {
                format!("平均 {}/s", data::size(speed))
            } else if running && total > 0 && sent >= total {
                "服务器处理中…".into()
            } else if running && speed > 0 {
                format!("{}/s · 剩余约 {} 秒", data::size(speed), (total - sent).max(0) / speed)
            } else { status.to_owned() };
            task.detail = format!("{} / {} · {phase}", data::size(sent), data::size(total)).into();
        } else {
            task.detail = format!("{} · {status}", job[2]).into();
        }
        if let Some(i) = position {
            rows.set_row_data(i, task);
        } else {
            // 并发任务的首次回调可能乱序，按创建时的槽位编号倒序插入。
            let at = rows.iter().take_while(|row| row.id > task.id).count();
            rows.insert(at, task);
        }
        was_active != (running || paused)
    });
    if changed { update_count(); }
}

#[test]
fn newest_task_first_even_when_callbacks_arrive_out_of_order() {
    let mut state = State::default();
    for _ in 0..3 {
        state.jobs.push(vec!["file".into(), "快传".into(), "0".into(), "进行中".into()]);
        state.links.push(String::new());
    }
    for id in [1, 2, 0, 1] {
        update(&state, id, None);
    }
    TASKS.with(|rows| assert_eq!(rows.iter().map(|row| row.id).collect::<Vec<_>>(), [2, 1, 0]));
    reset();
}

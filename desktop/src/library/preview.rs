//! 同页预览。打开、切换、关闭都会推进代次，旧请求不能覆盖新内容。
mod content;

use super::{ApiClient, Item, Shared, media, transfer};
use crate::{AppWindow, Context, LibraryBridge, PreviewBridge};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use tokio::task::AbortHandle;

type Pixels = SharedPixelBuffer<Rgba8Pixel>;

struct Current {
    item: Item,
    previous: Option<usize>,
    next: Option<usize>,
    task: Option<AbortHandle>,
    media_file: Option<tempfile::TempPath>,
}

impl Drop for Current {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

// 文件列表仅位于主窗口，临时播放文件与其预览弹层同寿命。
thread_local! {
    static CURRENT: RefCell<Option<Current>> = const { RefCell::new(None) };
}

fn reset(ui: &AppWindow) {
    drop(CURRENT.take());
    let b = ui.global::<PreviewBridge>();
    b.set_revision(b.get_revision().wrapping_add(1));
    b.set_picture(Image::default());
    b.set_error("".into());
    b.set_content("".into());
    b.set_loading(false);
}

pub(super) fn close(ui: &AppWindow) {
    reset(ui);
    let b = ui.global::<PreviewBridge>();
    b.set_showing(false);
    b.set_name("".into());
    b.set_kind("".into());
    b.set_has_prev(false);
    b.set_has_next(false);
}

enum Output {
    Text(String),
    Picture(Pixels),
    Cover(Option<Pixels>),
    Playing(tempfile::TempPath),
}

fn run(
    ui: &AppWindow,
    ctx: &Context,
    work: impl std::future::Future<Output = Result<Output, String>> + Send + 'static,
) {
    let b = ui.global::<PreviewBridge>();
    b.set_loading(true);
    b.set_error("".into());
    let revision = b.get_revision();
    let generation = ctx.generation();
    let session = ctx.clone();
    let weak = ui.as_weak();
    let job = ctx.handle.spawn(async move {
        let result = work.await;
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let b = ui.global::<PreviewBridge>();
            if !b.get_showing() || b.get_revision() != revision || session.generation() != generation {
                return;
            }
            b.set_loading(false);
            crate::panels::log("文件预览", "加载预览内容", result.is_ok());
            match result {
                Ok(Output::Picture(pixels)) | Ok(Output::Cover(Some(pixels))) => {
                    b.set_picture(Image::from_rgba8(pixels));
                }
                // 无封面的音视频仍可播放，使用界面内置类型图标。
                Ok(Output::Cover(None)) => {}
                Ok(Output::Text(text)) => b.set_content(text.into()),
                Ok(Output::Playing(path)) => {
                    CURRENT.with_borrow_mut(|slot| {
                        if let Some(current) = slot {
                            current.media_file = Some(path);
                        }
                    });
                    b.set_content("已交给系统播放器".into());
                }
                Err(message) => b.set_error(message.into()),
            }
        });
    });
    CURRENT.with_borrow_mut(|slot| {
        if let Some(current) = slot {
            current.task = Some(job.abort_handle());
        }
    });
}

pub(super) fn open(ui: &AppWindow, ctx: &Context, state: &Shared, index: usize) -> Result<(), String> {
    let client = ctx.client()?;
    let current = {
        let s = state.lock().unwrap();
        if s.generation != ctx.generation() || s.q.mode != "files" {
            return Err("文件列表已切换，请重新选择".into());
        }
        let items = &s.grid.items;
        let item = items.get(index).filter(|item| !item.dir).ok_or("请选择文件")?;
        let supported = |i: &usize| content::kind(&items[*i]) != "none";
        Current {
            item: item.clone(),
            previous: (0..index).rev().find(supported),
            next: (index + 1..items.len()).find(supported),
            task: None,
            media_file: None,
        }
    };
    reset(ui);
    let b = ui.global::<PreviewBridge>();
    let item = current.item.clone();
    let kind = content::kind(&item);
    b.set_name(item.name.as_str().into());
    b.set_kind(kind.into());
    b.set_has_prev(current.previous.is_some());
    b.set_has_next(current.next.is_some());
    CURRENT.set(Some(current));
    ui.global::<LibraryBridge>().set_selected(index as i32);
    b.set_showing(true);
    match kind {
        "image" => run(ui, ctx, async move { content::picture(&client, &item, false).await.map(Output::Picture) }),
        "text" => run(ui, ctx, async move { content::text(&client, &item).await.map(Output::Text) }),
        "audio" | "video" => run(ui, ctx, async move {
            Ok(Output::Cover(content::picture(&client, &item, true).await.ok()))
        }),
        _ => {}
    }
    Ok(())
}

pub(super) fn install(ui: &AppWindow, ctx: Context, state: Shared) {
    let weak = ui.as_weak();
    ui.global::<PreviewBridge>().on_action(move |action| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<PreviewBridge>();
        if !b.get_showing() { return; }
        if action == "close" {
            close(&ui);
            return;
        }
        let Some((item, prev, next)) = CURRENT.with_borrow(|slot| {
            slot.as_ref().map(|v| (v.item.clone(), v.previous, v.next))
        }) else { return };
        match action.as_str() {
            "prev" | "next" => {
                let Some(i) = (if action == "prev" { prev } else { next }) else { return };
                if let Err(e) = open(&ui, &ctx, &state, i) { b.set_error(e.into()); }
            }
            "download" => {
                if let Err(e) = transfer::start(&ui, &ctx, &state, "download", item, None) {
                    b.set_error(e.into());
                } else {
                    close(&ui);
                }
            }
            "rotate" if !b.get_loading() && b.get_kind() == "image" => {
                let Some(buffer) = b.get_picture().to_rgba8() else { return };
                run(&ui, &ctx, async move {
                    tokio::task::spawn_blocking(move || Output::Picture(content::rotate(buffer)))
                        .await.map_err(|_| "图片旋转失败".into())
                });
            }
            "play" if !b.get_loading() && matches!(b.get_kind().as_str(), "audio" | "video") => {
                let Ok(client) = ctx.client() else { return };
                run(&ui, &ctx, async move { media::play(client, item).await.map(Output::Playing) });
            }
            _ => {}
        }
    });
}

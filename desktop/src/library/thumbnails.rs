//! 仅加载当前目录这一页的服务端缩略图，原始文件和下载队列不参与表格绘制。
use super::{Item, Shared, State, file_icon};
use crate::{AppWindow, Context, LibraryBridge, table};
use image::imageops::FilterType;
use slint::{ComponentHandle, SharedString};
use std::{sync::Arc, time::Duration};
use sys_core::client_core::api::file::api::build_thumbnail_url;
use tokio::task::{AbortHandle, JoinSet};

// 与 web-view/src/utils/fileKind.ts 的 hasThumbnail 保持一致。
fn supported(item: &Item) -> bool {
    let Some((stem, ext)) = item.name.rsplit_once('.') else { return false };
    !item.dir && !stem.is_empty() && !item.path.is_empty() && matches!(
        ext.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff"
        | "mp4" | "mkv" | "webm" | "mov" | "avi" | "flv" | "m4v" | "wmv"
        | "3gp" | "mpg" | "mpeg" | "mp3" | "flac" | "m4a" | "ogg" | "opus" | "wma"
    )
}

type Tile = (usize, Arc<[u8]>);

async fn fetch(http: reqwest::Client, index: usize, url: String) -> Option<Tile> {
    // 地址含授权参数，不打印请求地址，也不向重定向目标转发。
    let response = crate::diagnostics::send("GET 缩略图", http.get(url)).await.ok()?.error_for_status().ok()?;
    let bytes = response.bytes().await.ok()?;
    tokio::task::spawn_blocking(move || {
        let image = image::load_from_memory(&bytes).ok()?;
        let side = table::ICON_EDGE;
        let tile = image.resize_to_fill(side, side, FilterType::Triangle).into_rgba8();
        Some((index, Arc::<[u8]>::from(tile.into_raw())))
    }).await.ok()?
}

pub(super) fn start(
    ui: &AppWindow,
    ctx: &Context,
    state: &Shared,
    snapshot: &State,
) -> Option<AbortHandle> {
    let items = &snapshot.grid.items;
    let requests: Vec<_> = items.iter().enumerate()
        .filter(|(_, item)| supported(item))
        .map(|(i, item)| (i, item.clone()))
        .collect();
    if requests.is_empty() { return None; }
    let kinds: Vec<_> = items.iter().map(|item| file_icon::kind(&item.name, item.dir)).collect();
    let (serial, generation) = (snapshot.serial, snapshot.generation);
    let session = ctx.clone();
    let weak = ui.as_weak();
    let state = Arc::downgrade(state);
    let task = ctx.handle.spawn(async move {
        let Ok(http) = reqwest::Client::builder()
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build() else { return };
        let mut tiles = Vec::<Tile>::new();
        let mut pending = requests.into_iter();
        let mut jobs = JoinSet::new();
        let mut published = 0;
        loop {
            // 最多同时处理四个文件。切换目录时取消父任务，JoinSet 一并释放。
            while jobs.len() < 4 {
                let Some((index, item)) = pending.next() else { break };
                let Ok(client) = session.client() else { return };
                if session.generation() != generation { return; }
                let url = build_thumbnail_url(&client, &item.path, &item.name, 256, item.size);
                jobs.spawn(fetch(http.clone(), index, url));
            }
            let Some(result) = jobs.join_next().await else { break };
            if let Ok(Some(tile)) = result { tiles.push(tile); }
            let finished = pending.len() == 0 && jobs.is_empty();
            if tiles.len() == published || (!finished && published > 0 && tiles.len() - published < 4) {
                continue;
            }
            published = tiles.len();
            let images = tiles.clone();
            let kinds = kinds.clone();
            let state = state.clone();
            let current = session.clone();
            let _ = weak.upgrade_in_event_loop(move |ui| {
                if !ui.get_library() || current.generation() != generation { return; }
                let Some(state) = state.upgrade() else { return };
                let s = state.lock().unwrap();
                if s.serial != serial || s.q.mode != "files" || s.generation != generation { return; }
                drop(s);
                let labels = kinds.into_iter().map(SharedString::from).collect();
                ui.global::<LibraryBridge>().set_file_icons(table::file_icons(labels, images));
            });
        }
    });
    Some(task.abort_handle())
}

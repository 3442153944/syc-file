//! 头像只允许从当前服务器读取。请求与解码均在后台进行，失败时保留姓名缩写。
use crate::{AppWindow, Context};
use image::{ImageFormat, ImageReader, Limits, RgbaImage};
use reqwest::Url;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::{
    io::Cursor,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_EDGE: u32 = 2048;
// 同一账号连续更换头像时，后发请求拥有最后一次更新权。
static REVISION: AtomicU64 = AtomicU64::new(0);

fn resolve(server: &str, path: &str) -> Option<Url> {
    let path = path.trim();
    if path.is_empty() || path.starts_with("//") || path.contains('\\') {
        return None;
    }
    let base = Url::parse(&format!("{}/", server.trim_end_matches('/'))).ok()?;
    let url = base.join(path.trim_start_matches('/')).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.origin() != base.origin()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some(url)
}

async fn download(url: Url) -> Option<Vec<u8>> {
    // 静态资源使用独立请求，不携带业务会话头，也不跟随跳转。
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()
        .ok()?;
    let mut response = client.get(url).send().await.ok()?;
    if !response.status().is_success() || response.content_length().unwrap_or(0) > MAX_BYTES as u64
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > MAX_BYTES - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

fn decode(bytes: Vec<u8>) -> Option<RgbaImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    if !matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg)) {
        return None;
    }
    // 压缩尺寸不能代表解码内存，需在分配像素缓冲前限制宽高。
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    Some(reader.decode().ok()?.thumbnail(128, 128).into_rgba8())
}

pub fn load(ui: &AppWindow, ctx: &Context, path: Option<String>) {
    let revision = REVISION.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    ui.set_avatar(Image::default());
    let Some(url) = path.and_then(|p| resolve(&ctx.server(), &p)) else {
        return;
    };
    let generation = ctx.generation();
    let session = ctx.clone();
    let weak = ui.as_weak();
    ctx.handle.spawn(async move {
        let Some(bytes) = download(url).await else {
            return;
        };
        let Ok(Some(pixels)) = tokio::task::spawn_blocking(move || decode(bytes)).await else {
            return;
        };
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if session.generation() != generation || REVISION.load(Ordering::Relaxed) != revision {
                return;
            }
            let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                pixels.as_raw(),
                pixels.width(),
                pixels.height(),
            );
            ui.set_avatar(Image::from_rgba8(buffer));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_keep_server_prefix_and_foreign_origins_are_rejected() {
        let base = "https://example.test/cloud";
        assert_eq!(
            resolve(base, "/static/avatar/a.png").unwrap().as_str(),
            "https://example.test/cloud/static/avatar/a.png"
        );
        for path in [
            "//other.test/a",
            "https://other.test/a",
            "http://example.test/a",
            "https://example.test:444/a",
            "file:///a",
        ] {
            assert!(resolve(base, path).is_none());
        }
    }

    #[test]
    fn oversized_image_is_rejected_before_resize() {
        let image = RgbaImage::new(MAX_EDGE + 1, 1);
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Png).unwrap();
        assert!(decode(bytes.into_inner()).is_none());
    }
}

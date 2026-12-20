//! 登录响应只保存头像相对路径，每次请求都以当前选中的节点为根。
use crate::{AppWindow, Context};
use image::{ImageFormat, ImageReader, RgbaImage};
use reqwest::Url;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::{
    io::Cursor,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

// 同一账号连续更换头像时，后发请求拥有最后一次更新权。
static REVISION: AtomicU64 = AtomicU64::new(0);

fn resolve(server: &str, path: &str) -> Option<Url> {
    let path = path.trim().replace('\\', "/");
    if path.trim_matches('/').is_empty() || path.starts_with("//") || Url::parse(&path).is_ok() {
        return None;
    }
    let base = Url::parse(&format!("{}/", server.trim_end_matches('/'))).ok()?;
    // 有的相对路径已含节点挂载目录。按实际节点路径去重，不写死 /file 或头像目录。
    let relative = path.trim_start_matches('/');
    let prefix = base.path().trim_start_matches('/');
    let relative = relative.strip_prefix(prefix).unwrap_or(relative);
    let url = base.join(relative).ok()?;
    (url.origin() == base.origin()
        && url.path().starts_with(base.path())
        && matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

async fn download(url: Url) -> Result<Vec<u8>, String> {
    // 和业务 API 使用相同的 HTTP 版本，静态资源不携带令牌，也不自动换节点。
    let client = reqwest::Client::builder()
        .http1_only()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| "图片客户端初始化失败")?;
    let mut response = crate::diagnostics::send("GET 头像", client.get(url)).await.map_err(|err| {
        if err.is_timeout() {
            "头像请求超时"
        } else {
            "头像连接失败"
        }
    })?;
    if !response.status().is_success() {
        return Err(format!("头像 HTTP {}", response.status().as_u16()));
    }
    // 不根据响应头预分配或拒收图片，只按实际收到的字节增长。
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "头像传输中断")? {
        bytes.try_reserve(chunk.len()).map_err(|_| "头像缓冲区内存不足")?;
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(crate) fn decode(bytes: Vec<u8>) -> Result<RgbaImage, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "头像格式识别失败")?;
    // 与旧端个人中心的上传格式一致。动画只取首帧，避免导航栏持续重绘。
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP)
    ) {
        return Err("响应不是支持的头像图片".into());
    }
    // 保留原图尺寸和比例，显示区域交给 AccountMenu 的 image-fit 处理。
    reader.no_limits();
    reader.decode()
        .map(|image| image.into_rgba8())
        .map_err(|_| "头像解码失败".into())
}

/// 上传成功后可直接复用原图预览，旧节点上仍在下载的头像不能覆盖它。
pub(crate) fn replace(ui: &AppWindow, image: Image) {
    REVISION.fetch_add(1, Ordering::Relaxed);
    ui.set_avatar(image);
}

pub fn load(ui: &AppWindow, ctx: &Context) {
    let revision = REVISION.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    let Some(path) = ctx.avatar_path().filter(|p| !p.trim().is_empty()) else {
        crate::panels::log("头像", "用户资料无头像", false);
        return;
    };
    let server = ctx.server();
    let Some(url) = resolve(&server, &path) else {
        crate::panels::log("头像", "头像地址无效", false);
        return;
    };
    let generation = ctx.generation();
    let session = ctx.clone();
    let weak = ui.as_weak();
    ctx.handle.spawn(async move {
        let result = async {
            let bytes = download(url).await?;
            // 复制原始像素也在后台执行，界面线程只接收最终缓冲区。
            tokio::task::spawn_blocking(move || {
                let image = decode(bytes)?;
                Ok::<_, String>(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                    image.as_raw(),
                    image.width(),
                    image.height(),
                ))
            })
            .await
            .map_err(|_| "头像解码任务中断")?
        }
        .await;
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if session.generation() != generation || REVISION.load(Ordering::Relaxed) != revision {
                return;
            }
            let buffer = match result {
                Ok(frame) => frame,
                Err(reason) => {
                    crate::panels::log("头像", &reason, false);
                    return;
                }
            };
            crate::panels::log("头像", "当前节点原图加载", true);
            ui.set_avatar(Image::from_rgba8(buffer));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_only_uses_selected_node_and_one_mount_prefix() {
        let file = "static/avatar/avatar_1_1234567890000.png";
        for host in ["first.test:8443", "second.test:8443"] {
            let server = format!("https://{host}/file");
            for path in [file.to_owned(), format!("/{file}"), format!("/file/{file}")] {
                assert_eq!(
                    resolve(&server, &path).unwrap().as_str(),
                    format!("{server}/{file}")
                );
            }
        }
        let base = "https://example.test/cloud/";
        assert_eq!(
            resolve(base, "/static/avatar/a.png").unwrap().as_str(),
            "https://example.test/cloud/static/avatar/a.png"
        );
        for path in [
            "//other.test/a",
            "https://other.test/a",
            "../a",
            "file:///a",
            "",
        ] {
            assert!(resolve(base, path).is_none());
        }
    }

    #[test]
    fn decodes_web_avatar_formats_without_file_extensions() {
        for format in [ImageFormat::Gif, ImageFormat::WebP] {
            let image = RgbaImage::from_pixel(8, 8, image::Rgba([32, 128, 64, 255]));
            let mut bytes = Cursor::new(Vec::new());
            image.write_to(&mut bytes, format).unwrap();
            assert!(decode(bytes.into_inner()).is_ok(), "{format:?}");
        }
    }

    #[test]
    fn original_rgb16_png_over_32_mib_is_accepted() {
        use image::codecs::png::{CompressionType, FilterType, PngEncoder};
        use image::{ExtendedColorType, ImageEncoder};
        let (width, height) = (2508, 3541);
        let mut bytes = Vec::new();
        PngEncoder::new_with_quality(
            &mut bytes,
            CompressionType::Uncompressed,
            FilterType::NoFilter,
        )
        .write_image(
            &vec![0x77; (width * height * 6) as usize],
            width,
            height,
            ExtendedColorType::Rgb16,
        )
        .unwrap();
        assert!(bytes.len() > 32 * 1024 * 1024);
        let decoded = decode(bytes).unwrap();
        assert_eq!(decoded.dimensions(), (width, height));
        assert_eq!(decoded.get_pixel(0, 0).0, [119, 119, 119, 255]);
    }

    #[test]
    fn original_png_dimensions_survive_decoding() {
        let mut bytes = Cursor::new(Vec::new());
        RgbaImage::new(2500, 300)
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        assert_eq!(
            decode(bytes.into_inner()).unwrap().dimensions(),
            (2500, 300)
        );
        let base = "https://example.test/file";
        for path in [r"static\avatar/a.png", "/file/static/avatar/a.png"] {
            assert_eq!(
                resolve(base, path).unwrap().as_str(),
                "https://example.test/file/static/avatar/a.png"
            );
        }
    }

    #[test]
    fn long_edge_is_not_restricted() {
        let image = RgbaImage::new(9000, 1);
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Png).unwrap();
        assert_eq!(decode(bytes.into_inner()).unwrap().dimensions(), (9000, 1));
    }
}

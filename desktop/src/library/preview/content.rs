//! 预览文件仅在内存中解码。签名地址不进入界面、日志或外部程序。
use super::{ApiClient, Item, Pixels};
use image::ImageReader;
use serde_json::Value;
use slint::SharedPixelBuffer;
use std::{collections::HashMap, io::Cursor, time::Duration};
use sys_core::client_core::api::file::{
    api::{build_download_url, build_thumbnail_url},
    params::DownloadParams,
};

// 与 Web 的 fileKind.ts 保持相同的可预览类型；原生端仅列入实际带有解码器的格式。
pub(super) fn kind(item: &Item) -> &'static str {
    if item.dir { return "none"; }
    let name = item.name.to_ascii_lowercase();
    if matches!(name.as_str(),
        "dockerfile" | "makefile" | "readme" | "license" | "hosts" | "crontab" |
        ".env" | ".gitignore" | ".gitattributes" | ".dockerignore" | ".editorconfig" |
        ".bashrc" | ".profile" | ".zshrc" | "fstab"
    ) {
        return "text";
    }
    let Some((stem, ext)) = name.rsplit_once('.') else { return "none" };
    if stem.is_empty() { return "none"; }
    match ext {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "ico" => "image",
        "mp4" | "webm" | "mov" | "m4v" | "ogv" | "mkv" | "avi" | "flv" | "wmv"
        | "3gp" | "mpg" | "mpeg" => "video",
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "opus" | "wma" => "audio",
        "txt" | "md" | "markdown" | "log" | "csv" | "tsv" | "json" | "jsonc" | "yaml"
        | "yml" | "toml" | "ini" | "cfg" | "conf" | "config" | "properties" | "env" | "xml"
        | "html" | "htm" | "css" | "scss" | "js" | "mjs" | "ts" | "vue" | "go" | "py"
        | "rs" | "java" | "kt" | "c" | "h" | "cpp" | "hpp" | "cs" | "sh" | "bash" | "zsh"
        | "bat" | "cmd" | "ps1" | "sql" | "gradle" | "lock" | "gitignore" | "editorconfig"
        | "service" | "rules" => "text",
        _ => "none",
    }
}

pub(super) async fn text(client: &ApiClient, item: &Item) -> Result<String, String> {
    let params = HashMap::from([("path", item.path.clone()), ("name", item.name.clone())]);
    let response = client.get::<Value>("/file/text/read", Some(&params)).await
        .map_err(|_| "读取文本失败，请检查连接")?;
    if !response.is_ok() { return Err(response.message); }
    response.data.as_ref().and_then(|data| data["content"].as_str())
        .map(str::to_owned).ok_or_else(|| "没有收到文本内容".into())
}

pub(super) async fn picture(client: &ApiClient, item: &Item, cover: bool) -> Result<Pixels, String> {
    let url = if cover {
        build_thumbnail_url(client, &item.path, &item.name, 512, item.size)
    } else {
        build_download_url(client, &DownloadParams {
            path: item.path.clone(),
            name: item.name.clone(),
            device_id: String::new(),
        })
    };
    let http = reqwest::Client::builder()
        .http1_only()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build().map_err(|_| "无法创建预览请求")?;
    let response = crate::diagnostics::send("GET 图片预览", http.get(url)).await.map_err(|_| "图片请求失败，请检查连接")?;
    if !response.status().is_success() {
        return Err(format!("图片读取失败（HTTP {}）", response.status().as_u16()));
    }
    let bytes = response.bytes().await.map_err(|_| "图片传输中断")?;
    let svg = !cover && item.name.to_ascii_lowercase().ends_with(".svg");
    tokio::task::spawn_blocking(move || decode(&bytes, svg))
        .await.map_err(|_| "图片解码任务中断")?
}

fn decode(bytes: &[u8], svg: bool) -> Result<Pixels, String> {
    if svg {
        use resvg::{tiny_skia, usvg};
        // 不允许远端 SVG 通过外部引用读取本机路径或加载其他文档。
        let mut options = usvg::Options::default();
        options.image_href_resolver.resolve_string = Box::new(|_, _| None);
        options.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
        let tree = usvg::Tree::from_data(bytes, &options).map_err(|_| "SVG 内容无效")?;
        let size = tree.size().to_int_size();
        let mut map = tiny_skia::Pixmap::new(size.width(), size.height()).ok_or("无法分配图片缓冲区")?;
        resvg::render(&tree, tiny_skia::Transform::identity(), &mut map.as_mut());
        let mut pixels = Pixels::new(size.width(), size.height());
        for (target, source) in pixels.make_mut_slice().iter_mut().zip(map.pixels()) {
            let p = source.demultiply();
            *target = slint::Rgba8Pixel::new(p.red(), p.green(), p.blue(), p.alpha());
        }
        return Ok(pixels);
    }
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()
        .map_err(|_| "无法识别图片类型")?;
    reader.no_limits();
    let img = reader.decode().map_err(|_| "无法解码图片，可下载后查看")?.into_rgba8();
    Ok(SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height()))
}

pub(super) fn rotate(src: Pixels) -> Pixels {
    let (w, h) = (src.width() as usize, src.height() as usize);
    let mut out = Pixels::new(src.height(), src.width());
    let dst = out.make_mut_slice();
    for (i, value) in src.as_slice().iter().enumerate() {
        dst[(i % w) * h + h - 1 - i / w] = *value;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_types_follow_names_and_ignore_directories() {
        let mut item = Item::default();
        for (name, expected) in [(".env", "text"), ("a.TS", "text"), ("a.GIF", "image"),
            ("a.mov", "video"), ("a.flac", "audio"), ("a.exe", "none")] {
            item.name = name.into();
            assert_eq!(kind(&item), expected);
        }
        item.dir = true;
        item.name = "folder.jpg".into();
        assert_eq!(kind(&item), "none");
    }

    #[test]
    fn rotation_preserves_every_pixel() {
        let mut image = Pixels::new(3, 2);
        for (i, p) in image.make_mut_slice().iter_mut().enumerate() { p.r = i as u8; }
        let rotated = rotate(image);
        assert_eq!((rotated.width(), rotated.height()), (2, 3));
        assert_eq!(rotated.as_slice().iter().map(|p| p.r).collect::<Vec<_>>(), [3, 0, 4, 1, 5, 2]);
    }
}

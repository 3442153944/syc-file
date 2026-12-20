//! 只有用户明确点击播放才下载媒体。播放器只接触随机本地路径，不接收带授权参数的地址。
use super::{ApiClient, Item};
use std::{path::Path, time::Duration};
use sys_core::client_core::api::file::{api::build_download_url, params::DownloadParams};
use tempfile::TempPath;
use tokio::io::AsyncWriteExt;

fn media_suffix(name: &str) -> Option<String> {
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "webm" | "mov" | "m4v" | "ogv" | "mkv" | "avi" | "flv" | "wmv" | "3gp"
        | "mpg" | "mpeg" | "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "opus" | "wma" => {
            Some(format!(".{ext}"))
        }
        _ => None,
    }
}

pub(super) async fn play(client: ApiClient, item: Item) -> Result<TempPath, String> {
    let suffix = media_suffix(&item.name)
        .filter(|_| !item.dir)
        .ok_or("不支持播放该文件类型")?;
    let url = build_download_url(&client, &DownloadParams {
        path: item.path,
        name: item.name,
        device_id: String::new(),
    });
    let http = reqwest::Client::builder()
        .http1_only()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "无法初始化媒体请求")?;
    let mut response = crate::diagnostics::send("GET 媒体预览", http.get(url)).await.map_err(|_| "媒体连接失败")?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(format!("媒体下载失败（HTTP {}）", response.status().as_u16()));
    }
    // 错误响应可能使用 HTTP 200，不把登录失效的 JSON 或代理错误页交给播放器。
    let mime = response.headers().get(reqwest::header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    if mime.starts_with("text/") || mime.contains("json") {
        return Err("服务端没有返回媒体文件".into());
    }
    let temp = tempfile::Builder::new().prefix("filesync-play-").suffix(&suffix)
        .tempfile().map_err(|_| "无法创建媒体临时文件")?;
    let (file, path) = temp.into_parts();
    let mut file = tokio::fs::File::from_std(file);
    let mut received = 0_u64;
    while let Some(bytes) = response.chunk().await.map_err(|_| "媒体下载中断")? {
        file.write_all(&bytes).await.map_err(|_| "写入临时文件失败")?;
        received += bytes.len() as u64;
    }
    if received == 0 || (item.size != 0 && received != item.size) {
        return Err("文件已变化或下载不完整，请刷新文件列表".into());
    }
    file.flush().await.map_err(|_| "写入媒体数据失败")?;
    drop(file);
    open_player(&path).await?;
    Ok(path)
}

#[cfg(windows)]
async fn open_player(path: &Path) -> Result<(), String> {
    use std::{os::windows::ffi::OsStrExt, ptr::{null, null_mut}};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let file: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // open 显式使用系统文件关联，参数和工作目录均为空。两个 UTF-16 缓冲区在调用期间有效。
    let result = unsafe {
        ShellExecuteW(null_mut(), windows_sys::core::w!("open"), file.as_ptr(), null(), null(), SW_SHOWNORMAL)
    };
    if result as isize <= 32 {
        return Err("无法启动默认播放器，请检查系统文件关联".into());
    }
    Ok(())
}

#[cfg(not(windows))]
async fn open_player(path: &Path) -> Result<(), String> {
    let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let status = tokio::process::Command::new(program)
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status().await.map_err(|_| "无法启动系统播放器")?;
    if !status.success() {
        return Err("无法启动默认播放器，请检查系统文件关联".into());
    }
    Ok(())
}

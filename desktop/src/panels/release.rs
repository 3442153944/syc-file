//! 发布安装包时先以当前会话复核管理员权限，再验签、上传；用户确认后才写入发布记录。
use crate::{AppWindow, Context, PanelsBridge, ReleaseBridge, library::host, nodes};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use sys_core::{
    client_core::{api::{client::ApiClient, routes}, update::{verify_publish, version_code}},
    upload::{self, protocol::UploadCompleteData},
};

#[derive(Clone)]
struct Package {
    path: PathBuf,
    platform: String,
    arch: &'static str,
    bundle: &'static str,
    version: String,
    signature: String,
}

#[derive(Default)]
struct Draft {
    allowed: bool,
    epoch: u64,
    package: Option<Package>,
    receipt: Option<UploadCompleteData>,
    review: Option<Value>,
    job: Option<tokio::task::AbortHandle>,
}

thread_local! {
    static DRAFT: RefCell<Draft> = RefCell::new(Draft::default());
}

pub(crate) fn can_publish() -> bool {
    DRAFT.with_borrow(|s| s.allowed)
}

pub(crate) fn release_pending() -> bool {
    DRAFT.with_borrow(|s| s.package.is_some() || s.job.is_some())
}

pub(super) fn detach() {
    DRAFT.with_borrow_mut(|s| {
        if let Some(task) = s.job.take() { task.abort(); }
        *s = Draft { epoch: s.epoch.wrapping_add(1), ..Default::default() };
    });
}

pub(super) fn leave(ui: &AppWindow) {
    detach();
    let r = ui.global::<ReleaseBridge>();
    r.set_admin(false);
    r.set_editing(false);
    r.set_busy(false);
    r.set_uploaded(false);
    r.set_signed(false);
    r.set_package_name("".into());
    r.set_target("".into());
    r.set_version("".into());
    r.set_code("".into());
    r.set_minimum("0".into());
    r.set_notes("".into());
    r.set_mandatory(false);
    r.set_progress(0.);
    r.set_prompt("".into());
    r.set_status("".into());
}

pub(super) fn authorize(ui: &AppWindow, allowed: bool) {
    // 服务器的列表与发布接口使用同一 requireAdmin 校验，不按本地账号级别推断。
    DRAFT.with_borrow_mut(|s| s.allowed = allowed);
    ui.global::<ReleaseBridge>().set_admin(allowed);
}

pub(super) fn matches_target(platform: &str, row: &Value) -> bool {
    match platform {
        "windows" => row["bundle_type"] == "slint-nsis",
        "linux" => row["bundle_type"] == "slint-deb",
        "android" => row["bundle_type"].as_str().unwrap_or("").is_empty(),
        _ => false,
    }
}

fn parse(path: PathBuf, platform: &str) -> Result<Package, String> {
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("安装包文件名无效")?;
    let lower = name.to_ascii_lowercase();
    let (bundle, arch, version) = if platform == "android" && lower.ends_with(".apk") {
        let version = lower.trim_end_matches(".apk").split(['-', '_'])
            .find(|s| version_code(s).is_some()).unwrap_or("");
        ("", "", version)
    } else {
        let (version, suffix) = lower.strip_prefix("filesync-native_")
            .and_then(|v| v.split_once('_')).ok_or("请选择 filesync-native 新版安装包")?;
        let (bundle, arch) = match (platform, suffix) {
            ("windows", "x64-setup.exe") => ("slint-nsis", "x86_64"),
            ("windows", "arm64-setup.exe") => ("slint-nsis", "aarch64"),
            ("linux", "amd64.deb") => ("slint-deb", "x86_64"),
            ("linux", "arm64.deb") => ("slint-deb", "aarch64"),
            _ => return Err("安装包名称、平台或架构不匹配".into()),
        };
        if version_code(version).unwrap_or(0) == 0 {
            return Err("安装包版本名必须是有效的 x.y.z".into());
        }
        (bundle, arch, version)
    };
    Ok(Package {
        path, platform: platform.into(), bundle, arch, version: version.into(), signature: String::new(),
    })
}

async fn signature(path: &Path) -> Result<String, String> {
    if path.extension().and_then(|ext| ext.to_str()) != Some("sig") {
        return Err("请选择配套的 .sig 文件".into());
    }
    let meta = tokio::fs::metadata(path).await.map_err(|_| "签名文件不可用")?;
    if !meta.is_file() || meta.len() > 16384 { return Err("签名文件格式或长度无效".into()); }
    let raw = tokio::fs::read_to_string(path).await.map_err(|_| "无法读取签名文件")?;
    let encoded = if raw.trim().starts_with("untrusted comment:") {
        STANDARD.encode(raw.as_bytes())
    } else {
        raw.trim().to_owned()
    };
    if encoded.is_empty() || encoded.len() > 16384 { return Err("签名长度无效".into()); }
    Ok(encoded)
}

async fn pick(platform: &str, previous: Option<Package>) -> Result<Option<Package>, String> {
    let dialog = rfd::AsyncFileDialog::new();
    if let Some(mut package) = previous {
        let dialog = dialog.set_directory(package.path.parent().ok_or("安装包路径无效")?);
        let Some(file) = dialog.add_filter("更新签名", &["sig"]).pick_file().await else { return Ok(None) };
        package.signature = signature(file.path()).await?;
        return Ok(Some(package));
    }
    let extension = match platform {
        "android" => "apk", "windows" => "exe", "linux" => "deb",
        _ => return Err("未知发布平台".into()),
    };
    let Some(file) = dialog.add_filter("安装包", &[extension]).pick_file().await else { return Ok(None) };
    let mut package = parse(file.path().to_owned(), platform)?;
    if platform != "android" {
        let mut sidecar = package.path.as_os_str().to_os_string();
        sidecar.push(".sig");
        package.signature = signature(Path::new(&sidecar)).await.unwrap_or_default();
    }
    Ok(Some(package))
}

async fn admin(api: &ApiClient, platform: &str) -> Result<(), String> {
    let params = std::collections::HashMap::from([("platform", platform.to_owned())]);
    let reply = api.get::<Value>("/update/releases", Some(&params)).await
        .map_err(|_| "无法复核发布权限")?;
    if !reply.is_ok() { return Err("请确认当前账号有管理员发布权限".into()); }
    Ok(())
}

async fn upload_package(
    ctx: Context, generation: u64, package: Package, destination: String, progress: upload::ProgressFn,
) -> Result<UploadCompleteData, String> {
    let api = ctx.transfer_client(generation)?;
    admin(&api, &package.platform).await?;
    let expected = if package.platform == "android" {
        None
    } else {
        let selected = package.clone();
        Some(tokio::task::spawn_blocking(move || {
            let key = option_env!("FILESYNC_UPDATE_PUBLIC_KEY").ok_or("当前构建未内置更新公钥")?;
            verify_publish(&selected.path, key, &selected.signature, &selected.platform,
                selected.arch, selected.bundle, &selected.version)
        }).await.map_err(|_| "验签任务中断")??)
    };
    if ctx.generation() != generation { return Err("登录已变化".into()); }
    let settings = host::settings(api.server_url(), nodes::relays(api.server_url()), Default::default());
    let host = host::DesktopHost { client: api, planner: Default::default() };
    let client = upload::Client::new(Arc::new(host));
    let options = upload::UploadOptions::new(ctx.device_id()).with_timestamp_on_conflict();
    let receipt = upload::upload(&client, &package.path, &destination, &options, progress, &settings)
        .await.map_err(|_| "上传失败，请检查存放目录、权限及网络")?;
    if receipt.file_size <= 0 || receipt.storage_path.is_empty() || receipt.file_hash.is_empty() {
        return Err("服务器没有返回完整的安装包信息".into());
    }
    if let Some((size, hash)) = expected {
        if receipt.file_size as u64 != size || !receipt.file_hash.eq_ignore_ascii_case(&hash) {
            return Err("服务端文件与已验签安装包不一致，请重新选择".into());
        }
    }
    Ok(receipt)
}

fn payload(r: &ReleaseBridge<'_>, platform: &str) -> Result<Value, String> {
    let version = r.get_version().trim().to_owned();
    let code = r.get_code().trim().parse::<i64>().ok().filter(|n| *n > 0).ok_or("请填写正整数版本号")?;
    let minimum = r.get_minimum().trim().parse::<i64>().ok()
        .filter(|n| *n >= 0 && *n <= code).ok_or("最低版本号应在 0 与当前版本号之间")?;
    if version.is_empty() { return Err("请填写版本名".into()); }
    DRAFT.with_borrow(|s| {
        let p = s.package.as_ref().ok_or("请先选择安装包")?;
        let f = s.receipt.as_ref().ok_or("请先上传安装包")?;
        if p.platform != platform || (platform != "android"
            && (p.version != version || version_code(&version) != Some(code as u64) || p.signature.is_empty()))
        {
            return Err("安装包与待发布目标不一致".into());
        }
        Ok(json!({
            "platform": platform, "arch": p.arch, "bundle_type": p.bundle, "signature": p.signature,
            "version_code": code, "version_name": version, "min_version_code": minimum,
            "mandatory": r.get_mandatory(), "notes": r.get_notes().trim(), "enabled": true,
            "file_path": f.storage_path, "file_size": f.file_size, "file_hash": f.file_hash, "file_name": f.file_name,
        }))
    })
}

enum Outcome {
    Selection(Option<Package>),
    Uploaded(UploadCompleteData),
    Published,
}

fn finish(ui: &AppWindow, ctx: &Context, result: Result<Outcome, String>) {
    let r = ui.global::<ReleaseBridge>();
    r.set_busy(false);
    DRAFT.with_borrow_mut(|s| s.job = None);
    match result {
        Err(e) => r.set_status(e.into()),
        Ok(Outcome::Selection(None)) => r.set_status("".into()),
        Ok(Outcome::Selection(Some(p))) => {
            let name = p.path.file_name().unwrap_or_default().to_string_lossy();
            r.set_package_name(name.as_ref().into());
            r.set_signed(!p.signature.is_empty());
            r.set_target(if p.platform == "android" {
                "Android APK".into()
            } else {
                format!("{} · {}", p.bundle, p.arch).into()
            });
            r.set_code(version_code(&p.version).map(|n| n.to_string()).unwrap_or_default().into());
            r.set_version(p.version.as_str().into());
            r.set_status("".into());
            r.set_progress(0.);
            DRAFT.with_borrow_mut(|s| s.package = Some(p));
        }
        Ok(Outcome::Uploaded(receipt)) => {
            r.set_status(format!("已上传 {}（{}）", receipt.file_name, super::data::bytes(receipt.file_size as f64)).into());
            DRAFT.with_borrow_mut(|s| s.receipt = Some(receipt));
            r.set_progress(100.);
            r.set_uploaded(true);
        }
        Ok(Outcome::Published) => {
            leave(ui);
            r.set_status("发布成功，已刷新版本列表".into());
            ui.global::<PanelsBridge>().set_keyword("".into());
            super::run(ui, ctx, "刷新");
        }
    }
}

fn action(ui: &AppWindow, ctx: &Context, cmd: &str) -> Result<(), String> {
    let r = ui.global::<ReleaseBridge>();
    let b = ui.global::<PanelsBridge>();
    if r.get_busy() || b.get_current() != "AppUpdateManage" { return Ok(()); }
    if cmd == "discard" {
        let allowed = can_publish();
        leave(ui);
        authorize(ui, allowed);
        return Ok(());
    }
    if cmd == "back" {
        r.set_prompt("".into());
        DRAFT.with_borrow_mut(|s| s.review = None);
        return Ok(());
    }
    if !can_publish() || b.get_busy() { return Err("请等待管理员权限校验或刷新列表".into()); }
    if cmd == "new" {
        b.set_confirm("".into());
        r.set_status("".into());
        r.set_editing(true);
        return Ok(());
    }
    if !r.get_editing() { return Ok(()); }
    let platform = b.get_platform().to_string();
    let generation = ctx.generation();
    let destination = r.get_destination().trim().to_owned();
    let mut package = DRAFT.with_borrow(|s| s.package.clone());
    let mut body = None;
    match cmd {
        "package" if !r.get_uploaded() => package = None,
        "signature" if !r.get_uploaded() && package.is_some() && platform != "android" => {}
        "upload" if !r.get_uploaded() && !destination.is_empty()
            && package.as_ref().is_some_and(|p| p.platform == platform) => {}
        "review" => {
            let value = payload(&r, &platform)?;
            r.set_prompt(format!("确认上架 {} · {} · {}（版本号 {}）？{}同一目标的相同版本将被替换。",
                r.get_target(), value["file_name"].as_str().unwrap_or_default(),
                r.get_version(), r.get_code(), if r.get_mandatory() { "这是强制更新。" } else { "" }).into());
            DRAFT.with_borrow_mut(|s| s.review = Some(value));
            return Ok(());
        }
        "publish" if !r.get_prompt().is_empty() => {
            let value = payload(&r, &platform)?;
            if !DRAFT.with_borrow(|s| s.review.as_ref() == Some(&value)) {
                return Err("发布参数已更改，请重新确认".into());
            }
            body = Some(value);
        }
        _ => return Err("请检查所选安装包及存放目录".into()),
    }
    let epoch = DRAFT.with_borrow_mut(|s| {
        s.epoch = s.epoch.wrapping_add(1);
        s.epoch
    });
    let weak = ui.as_weak();
    let progress_ui = weak.clone();
    let last = Mutex::new(None::<Instant>);
    let progress: upload::ProgressFn = Arc::new(move |sent, total| {
        if total <= 0 { return; }
        let mut last = last.lock().unwrap();
        if sent != total && last.is_some_and(|t| t.elapsed() < Duration::from_millis(150)) { return; }
        *last = Some(Instant::now());
        let percent = (sent as f64 * 100. / total as f64).clamp(0., 100.) as f32;
        let _ = progress_ui.upgrade_in_event_loop(move |ui| {
            if DRAFT.with_borrow(|s| s.epoch == epoch && s.job.is_some()) {
                ui.global::<ReleaseBridge>().set_progress(percent);
            }
        });
    });
    r.set_busy(true);
    r.set_status(match cmd {
        "upload" => "校验安装包并上传…", "publish" => "正在发布…", _ => "正在选择文件…",
    }.into());
    let session = ctx.clone();
    let upload = cmd == "upload";
    let task = ctx.handle.spawn(async move {
        let result: Result<Outcome, String> = async {
            if let Some(value) = body {
                let api = session.transfer_client(generation)?;
                let response = api.post::<Value, _>(routes::UPDATE_PUBLISH, &value).await
                    .map_err(|_| "发布响应异常，请先刷新核对版本列表")?;
                if !response.is_ok() { return Err(response.message); }
                Ok(Outcome::Published)
            } else if upload {
                upload_package(session.clone(), generation, package.ok_or("安装包失效")?, destination, progress)
                    .await.map(Outcome::Uploaded)
            } else {
                pick(&platform, package).await.map(Outcome::Selection)
            }
        }.await;
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if session.generation() == generation && DRAFT.with_borrow(|s| s.epoch == epoch) {
                finish(&ui, &session, result);
            }
        });
    });
    DRAFT.with_borrow_mut(|s| s.job = Some(task.abort_handle()));
    Ok(())
}

pub fn install(ui: &AppWindow, ctx: Context) {
    let weak = ui.as_weak();
    ui.global::<ReleaseBridge>().on_action(move |cmd| {
        let Some(ui) = weak.upgrade() else { return };
        if let Err(error) = action(&ui, &ctx, cmd.as_str()) {
            ui.global::<ReleaseBridge>().set_status(error.into());
        }
    });
}

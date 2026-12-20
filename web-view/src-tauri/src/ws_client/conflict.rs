//! 桌面冲突处理。每个冲突独立隔离，先下载并校验，再决定是否可三方合并。
//! 上传使用原文件名与服务端哈希做 CAS。进度日志先于清理，断网后只补未完成的步骤。
use super::download::{build_remote_dir, download_and_publish, now_secs, resolve_local_root};
use crate::{
    api::{
        client::ApiClient,
        sync::{api as sync_api, params::NotifyParams, response::SyncConflict},
        ws::types::{ConflictContent, ConflictResolvedContent},
    },
    app_paths, base_store,
    chunked_uploader::{self, UploadOptions},
    config::SharedSyncConfig,
    logger,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};
use tauri::{AppHandle, Emitter};
use tokio::sync::Mutex;

static SERIAL: Mutex<()> = Mutex::const_new(());
type Result<T> = std::result::Result<T, String>;

#[derive(Serialize, Deserialize, Default)]
struct Journal {
    /// 只允许在第一次隔离时用本地分叉替换主目录。
    isolated: bool,
    /// 候选内容独立校验，以便自动上传失败后仍可安全切换为人工决议。
    candidate_hash: String,
    /// 防止账号、目录或冲突记录切换后误用旧回执。
    binding: String,
    /// CAS 成功后先记录结果。重连只补上报和发布，不重传。
    resolution: String,
    hash: String,
    published: bool,
}

fn journal_dir(config: &SharedSyncConfig) -> PathBuf {
    let c = config.read();
    let key = blake3::hash(format!("{}\n{}", c.server_url, c.device_id).as_bytes()).to_hex();
    app_paths::config_dir()
        .join("conflict-journal")
        .join(key.as_str())
}

fn save(path: &Path, j: &Journal) -> Result<()> {
    fs::create_dir_all(path.parent().unwrap()).map_err(|_| "创建冲突日志目录失败")?;
    let tmp = path.with_extension("tmp");
    let mut f = fs::File::create(&tmp).map_err(|_| "无法写入冲突日志")?;
    let bytes = serde_json::to_vec(j).map_err(|_| "无法编码冲突日志")?;
    f.write_all(&bytes)
        .and_then(|_| f.sync_all())
        .map_err(|_| "保存冲突日志失败")?;
    drop(f);
    fs::rename(tmp, path).map_err(|_| "发布冲突日志失败".into())
}

fn valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn hash(file: &Path) -> Result<String> {
    if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err("文件已移走或为链接".into());
    }
    chunked_uploader::file_blake3_hex(file).map_err(|_| "校验文件失败".into())
}
fn safe_path(root: &Path, rel: &str, name: &str) -> Result<PathBuf> {
    if rel.rsplit('/').next() != Some(name)
        || rel.contains(['\\', ':', '\0'])
        || rel.split('/').any(|s| {
            s.is_empty()
                || matches!(s, "." | "..")
                || s.eq_ignore_ascii_case(".syncpending")
                || s.eq_ignore_ascii_case(".synctmp")
        })
    {
        return Err("冲突路径无效".into());
    }
    let mut p = root.to_owned();
    for part in rel.split('/') {
        p.push(part);
        if p.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
            return Err("冲突路径包含链接".into());
        }
    }
    Ok(p)
}

fn private_dir(parent: &Path, name: &str) -> Result<PathBuf> {
    let p = parent.join(name);
    if fs::create_dir(&p).is_err() && !p.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("隔离目录不可用".into());
    }
    Ok(p)
}
fn materialize(path: &Path, data: &[u8]) -> Result<()> {
    let mut out = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|_| "无法创建隔离文件")?;
    out.write_all(data)
        .and_then(|_| out.sync_all())
        .map_err(|_| "写入隔离文件失败".into())
}

// 主文件只有在仍匹配预期版本时才允许覆盖。已发布时重试是幂等的。
fn publish(main: &Path, source: &Path, before: &str, after: &str, dir: &Path) -> Result<()> {
    let current = hash(main)?;
    if current == after {
        return Ok(());
    }
    if current != before || hash(source)? != after {
        return Err("文件已再次编辑，保留隔离副本".into());
    }
    let tmp = dir.join(uuid::Uuid::new_v4().to_string());
    fs::copy(source, &tmp).map_err(|_| "无法暂存冲突结果")?;
    let result = (|| {
        if hash(&tmp)? != after || hash(main)? != before {
            return Err("发布前文件已变化".into());
        }
        crate::sync_engine::mute_path(main);
        fs::rename(&tmp, main).map_err(|_| "文件被占用，暂缓发布".into())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn client(config: &SharedSyncConfig) -> ApiClient {
    let c = config.read();
    crate::api::new_client(&c.server_url, &c.token, &c.device_id)
}
fn matches_config(
    config: &SharedSyncConfig,
    cf: &SyncConflict,
    root: &Path,
    remote: &str,
    journal: &Path,
) -> bool {
    resolve_local_root(config, cf.folder_id).as_deref() == Some(root)
        && build_remote_dir(config, cf.folder_id, &cf.relative_path) == remote
        && journal.parent() == Some(journal_dir(config).as_path())
}

async fn apply(config: &SharedSyncConfig, app: &AppHandle, cf: SyncConflict) -> Result<()> {
    let id = cf.id;
    if id == 0 || cf.device_id != config.read().device_id {
        return Ok(());
    }
    let Some(root) = resolve_local_root(config, cf.folder_id) else {
        return Ok(());
    };
    let journal = journal_dir(config).join(format!("{id}.json"));
    let mut j = match fs::read(&journal) {
        Ok(b) => serde_json::from_slice::<Journal>(&b).map_err(|_| "冲突日志损坏")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Journal::default(),
        Err(_) => return Err("冲突日志无法读取".into()),
    };
    let local = cf
        .local_hash
        .as_deref()
        .filter(|h| valid_hash(h))
        .ok_or("缺少本地版本")?;
    let server = cf
        .server_hash
        .as_deref()
        .filter(|h| valid_hash(h))
        .ok_or("缺少服务器版本")?;
    let main = safe_path(&root, &cf.relative_path, &cf.file_name)?;
    let remote = build_remote_dir(config, cf.folder_id, &cf.relative_path);
    if remote.is_empty() {
        return Err("未配置服务端目录".into());
    }
    let binding = blake3::hash(
        json!([
            cf.user_id,
            cf.folder_id,
            cf.relative_path,
            root,
            remote,
            local,
            server
        ])
        .to_string()
        .as_bytes(),
    )
    .to_hex()
    .to_string();
    if !j.binding.is_empty() && j.binding != binding {
        return Err("冲突上下文已变更，保留隔离副本".into());
    }
    j.binding = binding;
    let api = client(config);
    let pending = private_dir(&root, ".syncpending")?;
    let dir = private_dir(&pending, &id.to_string())?;
    let local_dir = private_dir(&dir, "local")?;
    let merge_dir = private_dir(&dir, "merged")?;
    let copy = local_dir.join(&cf.file_name);
    let merged = merge_dir.join(&cf.file_name);
    let incoming = dir.join("server");
    let ensure = || {
        if matches_config(config, &cf, &root, &remote, &journal) {
            Ok(())
        } else {
            Err("同步映射已切换")
        }
    };
    if !j.published {
        if !j.isolated {
            if !copy.try_exists().map_err(|_| "无法检查隔离副本")? {
                if hash(&main)? != local {
                    return Err("冲突后本地文件已被编辑".into());
                }
                let mut src = fs::File::open(&main).map_err(|_| "无法读取本地版本")?;
                let mut dest = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&copy)
                    .map_err(|_| "无法建立隔离副本")?;
                std::io::copy(&mut src, &mut dest)
                    .and_then(|_| dest.sync_all())
                    .map_err(|_| "无法保存隔离副本")?;
            }
            if hash(&copy)? != local {
                return Err("隔离副本已变化".into());
            }
            save(&journal, &j)?;
            private_dir(&root, ".synctmp")?;
            download_and_publish(
                &api,
                remote.clone(),
                &cf.file_name,
                Some(server),
                &root,
                &incoming.strip_prefix(&root).unwrap().to_path_buf(),
            )
            .await
            .map_err(|_| "获取服务器版本失败")?;
            ensure()?;
            if cf.status == "pending" && !merged.exists() {
                if let Some(value) = sys_core::text_merge::candidate(
                    &app_paths::config_dir(),
                    &main,
                    &copy,
                    &incoming,
                    cf.base_hash.as_deref().unwrap_or_default(),
                    local,
                    server,
                ) {
                    materialize(&merged, value.as_bytes())?;
                    j.candidate_hash = blake3::hash(value.as_bytes()).to_hex().to_string();
                    save(&journal, &j)?;
                }
            }
            publish(&main, &incoming, local, server, &dir)?;
            j.isolated = true;
            save(&journal, &j)?;
            base_store::set_with_file(cf.folder_id, &cf.relative_path, server, &main);
        }
        let decision = match (cf.status.as_str(), cf.resolution.as_deref()) {
            ("resolved", Some("keep_local")) => "keep_local",
            ("resolved", Some("accept_server")) => "accept_server",
            ("pending", _) if !j.candidate_hash.is_empty() && merged.is_file() => "merged",
            _ => {
                app.emit("sync-conflict",json!({"conflictId":id,"folderId":cf.folder_id,"relativePath":cf.relative_path,
                    "fileName":cf.file_name,"serverHash":server,"localHash":local,"quarantine":copy})).ok();
                return Ok(());
            }
        };
        if hash(&copy)? != local {
            return Err("本地隔离副本已变化".into());
        }
        let (source, expected) = match decision {
            "merged" => (&merged, j.candidate_hash.clone()),
            "keep_local" => (&copy, local.to_string()),
            _ => (&incoming, server.to_string()),
        };
        if !j.resolution.is_empty() && j.resolution != decision {
            return Err("处理决定已变化，保留隔离副本".into());
        }
        if j.resolution.is_empty() {
            ensure()?;
            if hash(&main)? != server || hash(source)? != expected {
                return Err("文件已再次修改，停止覆盖".into());
            }
            if decision != "accept_server" && expected != server {
                let opts = UploadOptions::new(cf.device_id.clone()).with_sync_base(server);
                let done = chunked_uploader::upload(
                    &api,
                    source,
                    &remote,
                    &opts,
                    Arc::new(|_, _| {}),
                    config,
                )
                .await?;
                if done.file_hash != expected {
                    return Err("上传结果与候选版本不符".into());
                }
            }
            j.hash = expected;
            j.resolution = decision.into();
            save(&journal, &j)?;
        }
        if decision != "accept_server" && j.hash != server {
            let size = fs::metadata(source).map_err(|_| "文件大小不可用")?.len() as i64;
            let result = sync_api::notify(
                &api,
                NotifyParams {
                    device_id: cf.device_id.clone(),
                    folder_id: cf.folder_id,
                    relative_path: cf.relative_path.clone(),
                    file_name: cf.file_name.clone(),
                    action: "modify".into(),
                    file_size: Some(size),
                    file_hash: Some(j.hash.clone()),
                    base_hash: Some(server.into()),
                    is_dir: false,
                    mtime: Some(now_secs()),
                },
            )
            .await?;
            if !result.is_ok() {
                return Err("服务器未接受变更通知".into());
            }
        }
        ensure()?;
        publish(&main, source, server, &j.hash, &dir)?;
        base_store::set_with_file(cf.folder_id, &cf.relative_path, &j.hash, &main);
        j.published = true;
        save(&journal, &j)?;
    }
    ensure()?;
    // 只清理本编号下明确登记的文件。保留用户后来写入的任何其他文件。
    for (file, expected) in [
        (&copy, local),
        (&incoming, server),
        (&merged, j.candidate_hash.as_str()),
    ] {
        if file.try_exists().map_err(|_| "无法检查待处理文件")? {
            if hash(file)? != expected {
                return Err("隔离文件已改动，暂缓清理".into());
            }
            fs::remove_file(file).map_err(|_| "清理隔离文件失败")?;
        }
    }
    for d in [&local_dir, &merge_dir, &dir] {
        let _ = fs::remove_dir(d);
    }
    let result = api
        .post::<Value, _>(
            &format!("/sync/conflicts/{id}/applied"),
            &json!({"resolution":j.resolution,"file_hash":j.hash}),
        )
        .await?;
    if !result.is_ok() {
        return Err("服务器未确认冲突处理结果".into());
    }
    fs::remove_file(journal).map_err(|_| "无法清除已完成回执")?;
    app.emit(
        "sync-conflict-resolved",
        json!({"conflictId":id,"resolution":j.resolution}),
    )
    .ok();
    Ok(())
}

async fn replay(id: u64, config: &SharedSyncConfig, app: &AppHandle) {
    let r = client(config)
        .get::<SyncConflict>(&format!("/sync/conflicts/{id}"), None)
        .await;
    if let Ok(response) = r {
        if response.is_ok() {
            if let Some(cf) = response.data.filter(|c| c.id == id) {
                if let Err(e) = apply(config, app, cf).await {
                    logger::warn("conflict", format!("待办 {id} 暂缓处理：{e}"));
                }
            }
        }
    }
}

pub async fn on_conflict(cf: ConflictContent, config: &SharedSyncConfig, app: &AppHandle) {
    let _lock = SERIAL.lock().await;
    replay(cf.conflict_id, config, app).await
}
pub async fn on_conflict_resolved(
    cr: ConflictResolvedContent,
    config: &SharedSyncConfig,
    app: &AppHandle,
) {
    let _lock = SERIAL.lock().await;
    replay(cr.conflict_id, config, app).await
}

/// 重连与离线追赶前，处理尚未送达的待办及已经完成但回执未送达的本机任务。
pub(crate) async fn recover(config: &SharedSyncConfig, app: &AppHandle) {
    let _lock = SERIAL.lock().await;
    let mut ids = BTreeSet::new();
    if let Ok(files) = fs::read_dir(journal_dir(config)) {
        for f in files.flatten() {
            if let Some(id) = f
                .file_name()
                .to_str()
                .and_then(|n| n.strip_suffix(".json"))
                .and_then(|s| s.parse::<u64>().ok())
            {
                ids.insert(id);
            }
        }
    }
    if let Ok(list) = sync_api::list_conflicts(&client(config)).await {
        for cf in list.data.unwrap_or_default() {
            if cf.device_id == config.read().device_id {
                ids.insert(cf.id);
            }
        }
    }
    for id in ids {
        replay(id, config, app).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protect_local_edits_and_replay() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root).unwrap();
        let main = root.join("test.txt");
        let source = root.join("candidate");
        fs::write(&main, b"before").unwrap();
        fs::write(&source, b"after").unwrap();
        let before = hash(&main).unwrap();
        let after = hash(&source).unwrap();
        fs::write(&main, b"new edit").unwrap();
        assert!(publish(&main, &source, &before, &after, &root).is_err());
        assert_eq!(fs::read(&main).unwrap(), b"new edit");
        fs::write(&main, b"before").unwrap();
        publish(&main, &source, &before, &after, &root).unwrap();
        publish(&main, &source, &before, &after, &root).unwrap();
        assert_eq!(fs::read(&main).unwrap(), b"after");
        assert!(safe_path(&root, "../out", "out").is_err());
        assert!(safe_path(&root, ".syncpending/x", "x").is_err());
        fs::remove_file(main).unwrap();
        fs::remove_file(source).unwrap();
        fs::remove_dir(root).unwrap();
    }
}

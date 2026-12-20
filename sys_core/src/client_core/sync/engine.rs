use super::{
    ledger::Ledger,
    tree::{self, resolve, stamp, Stamp, Watch},
    wire::Wire,
    Config, Result, Status,
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use uuid::Uuid;

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn num(v: &Value, k: &str) -> u64 {
    v[k].as_u64().unwrap_or_default()
}
fn hash(p: &Path) -> Result<String> {
    crate::upload::file_blake3_hex(p).map_err(|_| "文件哈希计算失败".into())
}
fn current(p: &Path) -> Result<Stamp> {
    stamp(p)?.ok_or_else(|| "文件已移动".into())
}
fn leaf(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or_default()
}
fn safe(root: &Path, rel: &str) -> Result<PathBuf> {
    if rel.split('/').any(tree::ignore) {
        return Err("任务命中排除目录".into());
    }
    resolve(root, rel)
}
fn create_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|_| "创建同步目录失败".into())
}
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub struct Engine {
    pub wire: Wire,
    pub cfg: Config,
    pub watch: Watch,
    pub status: Arc<Mutex<Status>>,
    pub home: PathBuf,
    pub incoming: Vec<Value>,
}
struct Folder<'a> {
    id: u64,
    root: PathBuf,
    remote: String,
    db: Ledger,
    e: &'a mut Engine,
    download_only: bool,
}
impl Engine {
    /// 先持久化收到的事件，再执行本轮同步。完整扫描还会补拉任务并核对回执。
    pub async fn cycle(&mut self, full: bool) -> Result<()> {
        let info = self.wire.api("sync/folder", None).await?;
        self.status.lock().unwrap().folder = info.clone();
        let id = num(&info, "id");
        let Some(map) = self
            .cfg
            .mappings
            .iter()
            .find(|m| m.folder_id == id && m.enabled)
        else {
            self.watch = Watch::new();
            self.incoming.clear();
            return Ok(());
        };
        if id == 0 || !info["enabled"].as_bool().unwrap_or(false) {
            self.watch = Watch::new();
            self.incoming.clear();
            return Ok(());
        }
        let root = PathBuf::from(&map.local_path);
        if !root.is_absolute() || root.parent().is_none() || !current(&root)?.dir {
            return Err("映射目录不可用".into());
        }
        let remote = text(&info, "remote_path").to_owned();
        if remote.is_empty() {
            return Err("远端目录为空".into());
        }
        let key = json!([
            self.cfg.server_id,
            self.cfg.device,
            num(&info, "user_id"),
            id,
            remote,
            root,
            map.generation
        ])
        .to_string();
        let db = Ledger::open(&self.home, key)?;
        let upload_only = text(&info, "direction") == "upload_only";
        let mut f = Folder {
            id,
            root,
            remote,
            db,
            e: self,
            download_only: text(&info, "direction") == "download_only",
        };
        for event in &f.e.incoming {
            if num(event, "folder_id") != id && text(event, "event") != "conflict_resolved" {
                continue;
            }
            let k = match text(event, "event") {
                "task_created" => format!("t{}", num(event, "task_id")),
                "conflict" => format!("c{}", num(event, "conflict_id")),
                "conflict_resolved" => format!("r{}", num(event, "conflict_id")),
                _ => continue,
            };
            f.db.enqueue(&k, event)?;
        }
        f.e.incoming.clear();
        if full && !upload_only {
            f.fetch().await?;
        }
        if full {
            f.recover_receipts().await?;
            let conflicts = f.e.wire.api("sync/conflicts", None).await?;
            for c in conflicts.as_array().into_iter().flatten() {
                if num(c, "folder_id") == id && text(c, "device_id") == f.e.cfg.device {
                    f.db.enqueue(&format!("c{}", num(c, "id")), c)?
                }
            }
        }
        // 完成回执与原冲突可在断线后同时重放。先补报，不能把已合并文件再次隔离。
        let events = f.db.events()?;
        let mut finishing = HashSet::new();
        let mut blocked = HashSet::new();
        for (key, event) in events.iter().filter(|(key, _)| key.starts_with('a')) {
            let id = num(event, "id");
            finishing.insert(id);
            if f.finish_conflict(event).await.is_ok() {
                f.db.done(key)?;
            }
        }
        for (k, v) in events
            .iter()
            .filter(|(k, _)| k.starts_with('c') || k.starts_with('r'))
        {
            let cid = num(v, "conflict_id").max(num(v, "id"));
            if cid == 0 {
                return Err("冲突编号缺失".into());
            }
            if finishing.contains(&cid) {
                f.db.done(k)?;
                continue;
            }
            let result = if k.starts_with('c') {
                f.conflict(cid, v).await
            } else {
                f.resolve_conflict(cid, v).await
            };
            if let Err(error) = result {
                // 阻止本路径回传，同时允许无关文件继续比对。保留事件供下次重试。
                let mut rel = text(v, "relative_path").to_string();
                if rel.is_empty() {
                    let meta = resolve(&f.root, &format!(".syncpending/{cid}/relative-path"))?;
                    rel = fs::read_to_string(meta).map_err(|_| error)?;
                }
                safe(&f.root, &rel)?;
                blocked.insert(rel);
                continue;
            }
            f.db.done(k)?;
        }
        blocked.extend(f.drain_tasks(upload_only).await?);
        f.reconcile(full && !upload_only, blocked).await?;
        // 断线期间的扫描也可能生成任务，需要再次拉取。
        if full && !upload_only {
            f.fetch().await?;
            if !f.drain_tasks(false).await?.is_empty() {
                return Err("补同步任务待重试".into());
            }
        }
        Ok(())
    }
}
impl Folder<'_> {
    async fn fetch(&self) -> Result<()> {
        let tasks = self.e.wire.api("sync/tasks/pending", None).await?;
        for t in tasks.as_array().into_iter().flatten() {
            if num(t, "folder_id") == self.id
                && (text(t, "target_device_id").is_empty()
                    || text(t, "target_device_id") == self.e.cfg.device)
            {
                self.db.enqueue(&format!("t{}", num(t, "id")), t)?
            }
        }
        Ok(())
    }
    async fn drain_tasks(&mut self, upload_only: bool) -> Result<HashSet<String>> {
        let events = self.db.events()?;
        let mut blocked = HashSet::new();
        for (k, t) in events.iter().filter(|(k, _)| k.starts_with('t')) {
            let tid = num(t, "task_id").max(num(t, "id"));
            if tid == 0 {
                self.db.done(k)?;
                continue;
            }
            if upload_only {
                self.db.done(k)?;
                continue;
            }
            let rel = text(t, "relative_path");
            let result = match self.db.applied(tid)? {
                Some(h) => Ok(h),
                None => self.apply(t).await,
            };
            match result {
                Ok(h) => {
                    self.db.mark(tid, &h)?;
                    self.e
                        .wire
                        .api(
                            &format!("sync/tasks/{tid}/complete"),
                            Some(json!({"file_hash":h})),
                        )
                        .await?;
                }
                Err(reason) => {
                    if reason != "本地有未同步修改" {
                        blocked.insert(rel.to_string());
                    }
                    self.e
                        .wire
                        .api(
                            &format!("sync/tasks/{tid}/failed"),
                            Some(json!({"error":reason})),
                        )
                        .await?;
                }
            }
            self.db.done(k)?;
        }
        Ok(blocked)
    }

    /// 从本地待处理副本补查冲突结果。仅将属于当前设备、当前目录且已解决的回执重新入队。
    async fn recover_receipts(&self) -> Result<()> {
        let dir = resolve(&self.root, ".syncpending")?;
        if !dir.is_dir() {
            return Ok(());
        }
        for entry in fs::read_dir(dir).map_err(|_| "无法读取冲突副本")? {
            let entry = entry.map_err(|_| "无法读取冲突目录")?;
            let Ok(id) = entry.file_name().to_string_lossy().parse::<u64>() else {
                continue;
            };
            let path = resolve(&self.root, &format!(".syncpending/{id}/content"))?;
            if !path.is_file() {
                continue;
            }
            // 旧版服务端只支持实时推送，无法补拉历史事件。
            let Ok(receipt) = self.e.wire.api(&format!("sync/conflicts/{id}"), None).await else {
                continue;
            };
            if num(&receipt, "id") == id
                && num(&receipt, "folder_id") == self.id
                && text(&receipt, "device_id") == self.e.cfg.device
                && text(&receipt, "status") == "resolved"
            {
                self.db.enqueue(&format!("r{id}"), &receipt)?;
            }
        }
        Ok(())
    }
    fn dir(&self, rel: &str) -> String {
        match rel.rsplit_once('/') {
            Some((d, _)) => format!("{}/{}", self.remote.trim_end_matches(['/', '\\']), d),
            None => self.remote.clone(),
        }
    }
    fn activity(&self, msg: &str) {
        self.e.status.lock().unwrap().message = msg.to_owned()
    }
    async fn notify(&self, rel: &str, action: &str, base: &str, h: &str, s: &Stamp) -> Result<()> {
        self.e.wire.api("sync/notify",Some(json!({"folder_id":self.id,"device_id":self.e.cfg.device,"relative_path":rel,"file_name":leaf(rel),"action":action,"base_hash":base,"file_hash":h,"file_size":s.size,"mtime":s.ns/1_000_000_000,"is_dir":s.dir}))).await?;
        Ok(())
    }
    async fn upload(&mut self, rel: &str, p: &Path, s: &Stamp, base: &str) -> Result<String> {
        self.activity("正在上传本地变更");
        let out = self.e.wire.upload(p, &self.dir(rel), base).await?;
        self.commit_upload(rel, p, s, base, out).await
    }
    async fn commit_upload(
        &mut self,
        rel: &str,
        p: &Path,
        s: &Stamp,
        base: &str,
        out: crate::upload::protocol::UploadCompleteData,
    ) -> Result<String> {
        if current(p)? != *s || out.file_size != s.size as i64 {
            return Err("上传期间文件发生变化".into());
        }
        let h = if out.file_hash.is_empty() {
            hash(p)?
        } else {
            out.file_hash
        };
        if !out.synced {
            self.notify(
                rel,
                if base.is_empty() { "create" } else { "modify" },
                base,
                &h,
                s,
            )
            .await?
        }
        crate::text_merge::remember(&self.e.home, p, &h);
        self.db.set(rel, &h, s.clone())?;
        self.e.status.lock().unwrap().uploads += 1;
        Ok(h)
    }

    /// 比对本地快照和同步基线。跳过待处理任务占用的路径，避免把远端变更当成本地编辑上传。
    async fn reconcile(&mut self, send_scan: bool, blocked: HashSet<String>) -> Result<()> {
        let mut watch = Watch::new();
        let files = tree::scan(&self.root, |d| {
            if !self.download_only {
                watch.add(d)
            }
        })?;
        let changed = self.e.watch.changed();
        self.e.watch = watch;
        if changed {
            self.e.status.lock().unwrap().rescan = true
        }
        let mut items = Vec::new();
        let mut failures = blocked.len();
        let mut uploads = Vec::new();
        let dirty = files
            .iter()
            .any(|(rel, s)| !s.dir && self.db.entries.get(rel).map(|v| &v.stat) != Some(s));
        if dirty {
            tokio::time::sleep(Duration::from_millis(400)).await
        }
        for (rel, s) in &files {
            if blocked.contains(rel) {
                continue;
            }
            let p = safe(&self.root, rel)?;
            let b = self.db.entries.get(rel).cloned();
            let base = b.as_ref().map(|v| v.hash.as_str()).unwrap_or_default();
            if b.as_ref().is_some_and(|v| v.stat.dir != s.dir) {
                failures += 1;
                continue;
            }
            let h = if s.dir {
                if b.is_none() && !self.download_only {
                    self.notify(rel, "create", "", "", s).await?;
                    self.db.set(rel, "", s.clone())?
                }
                String::new()
            } else if b.as_ref().is_some_and(|v| v.stat == *s) {
                base.into()
            } else {
                if current(&p)? != *s {
                    failures += 1;
                    continue;
                }
                let h = hash(&p)?;
                if current(&p)? != *s {
                    failures += 1;
                    continue;
                }
                if h == base {
                    self.db.set(rel, &h, s.clone())?
                } else if !self.download_only {
                    uploads.push((rel.as_str(), s, p, h.clone(), base.to_owned()));
                }
                h
            };
            if send_scan {
                items.push(json!({"relative_path":rel,"file_name":leaf(rel),"file_hash":h,"file_size":s.size,"mtime":s.ns/1_000_000_000,"is_dir":s.dir}))
            }
        }
        // 最多同时上传两个文件，每个文件使用共享的自适应分片策略。
        // 上传结果统一由当前线程提交，避免并发修改同步基线。
        if !uploads.is_empty() {
            self.activity("正在上传本地变更")
        }
        for batch in uploads.chunks(2) {
            let send = |i: usize| {
                let (rel, _, path, _, base) = &batch[i];
                let dir = self.dir(rel);
                let wire = self.e.wire.clone();
                async move { wire.upload(path, &dir, base).await }
            };
            let results = if batch.len() == 2 {
                let (a, b) = tokio::join!(send(0), send(1));
                vec![a, b]
            } else {
                vec![send(0).await]
            };
            for ((rel, stat, path, expected, base), result) in batch.iter().zip(results) {
                match result {
                    Ok(out) if out.file_hash.is_empty() || &out.file_hash == expected => {
                        if self
                            .commit_upload(rel, path, stat, base, out)
                            .await
                            .is_err()
                        {
                            failures += 1
                        }
                    }
                    _ => failures += 1,
                }
            }
        }
        // 上传失败的文件可能来自重命名。全部本地改动获服务端接受前，
        // 保留远端旧路径，防止新文件尚未上传就丢失原文件。
        if failures > 0 {
            return Err(format!("{failures} 项变更待重试"));
        }
        if !self.download_only {
            let missing: Vec<_> = self
                .db
                .entries
                .keys()
                .rev()
                .filter(|r| !files.contains_key(*r) && !blocked.contains(*r))
                .cloned()
                .collect();
            for rel in missing {
                if !current(&self.root)?.dir || stamp(&safe(&self.root, &rel)?)?.is_some() {
                    return Err("目录状态改变，取消删除".into());
                }
                let b = &self.db.entries[&rel];
                self.notify(&rel, "delete", &b.hash, "", &b.stat).await?;
                self.db.remove(&rel)?;
            }
        }
        if send_scan {
            self.e
                .wire
                .api(
                    "sync/scan",
                    Some(json!({"folder_id":self.id,"device_id":self.e.cfg.device,"items":items})),
                )
                .await?;
        }
        Ok(())
    }
    async fn apply(&mut self, t: &Value) -> Result<String> {
        let rel = text(t, "relative_path");
        let p = safe(&self.root, rel)?;
        let s = stamp(&p)?;
        let op = text(t, "task_type");
        let h = text(t, "file_hash");
        if op == "mkdir" {
            create_dir(&p)?;
            self.db.set(rel, "", current(&p)?)?;
            return Ok(String::new());
        }
        let local = match &s {
            Some(v) if !v.dir => Some(hash(&p)?),
            _ => None,
        };
        if op == "download" && local.as_deref() == Some(h) {
            crate::text_merge::remember(&self.e.home, &p, h);
            self.db.set(rel, h, current(&p)?)?;
            return Ok(h.into());
        }
        if !self.download_only {
            let base = self.db.entries.get(rel);
            if (local.is_some() && local.as_deref() != base.map(|b| b.hash.as_str()))
                || (op == "download" && s.is_none() && base.is_some())
            {
                return Err("本地有未同步修改".into());
            }
        }
        match op {
            "delete" => {
                if let Some(ref before) = s {
                    if current(&p)? != *before {
                        return Err("删除前文件已变更".into());
                    }
                    if before.dir {
                        fs::remove_dir(&p)
                    } else {
                        fs::remove_file(&p)
                    }
                    .map_err(|_| "删除失败")?;
                }
                self.db.remove(rel)?;
                Ok(String::new())
            }
            "download" => {
                self.publish(rel, h, t["file_size"].as_u64(), s).await?;
                Ok(h.into())
            }
            _ => Err("不支持的同步任务".into()),
        }
    }
    fn temp(&self) -> Result<Temp> {
        let dir = resolve(&self.root, ".synctmp")?;
        create_dir(&dir)?;
        Ok(Temp(dir.join(format!("{}.tmp", Uuid::new_v4()))))
    }
    async fn publish(
        &mut self,
        rel: &str,
        h: &str,
        size: Option<u64>,
        before: Option<Stamp>,
    ) -> Result<()> {
        self.activity("正在下载并校验");
        let tmp = self.temp()?;
        let dir = self.dir(rel);
        self.e
            .wire
            .download(&dir, leaf(rel), &tmp.0, h, size)
            .await?;
        let p = safe(&self.root, rel)?;
        if stamp(&p)? != before {
            return Err("下载期间本地文件发生变化".into());
        }
        create_dir(p.parent().ok_or("非法目录")?)?;
        fs::rename(&tmp.0, &p).map_err(|_| "原子发布失败")?;
        crate::text_merge::remember(&self.e.home, &p, h);
        self.db.set(rel, h, current(&p)?)?;
        let mut st = self.e.status.lock().unwrap();
        st.downloads += 1;
        if st.published.len() < 128 {
            st.published.push(json!([dir, leaf(rel), p]))
        }
        Ok(())
    }

    /// 下载并校验远端版本后再处理本地分叉。合并依赖三份内容，不能仅凭文件名或时间覆盖。
    async fn conflict(&mut self, id: u64, c: &Value) -> Result<()> {
        let rel = text(c, "relative_path");
        let p = safe(&self.root, rel)?;
        let dir = format!(".syncpending/{id}");
        let meta = resolve(&self.root, &format!("{dir}/relative-path"))?;
        let copy = resolve(&self.root, &format!("{dir}/content"))?;
        let server = text(c, "server_hash");
        if meta.exists() && fs::read_to_string(&meta).ok().as_deref() != Some(rel) {
            return Err("冲突路径不一致".into());
        }
        let local = if p.exists() { Some(hash(&p)?) } else { None };
        if local.as_deref() == Some(server) {
            self.db.set(rel, server, current(&p)?)?;
            if !copy.exists() {
                self.record_completion(id, "merged", server, None).await?;
            }
            return Ok(());
        }
        if copy.exists() {
            if p.exists() {
                return Err("已保留冲突副本，主文件再次改变".into());
            }
            return self.publish(rel, server, None, None).await;
        }
        let Some(local) = local else {
            return Err("本地分叉已移动，等待重新核对".into());
        };
        let reported = text(c, "local_hash");
        if !reported.is_empty() && local != reported {
            // 重复事件不能隔离已发布的合并结果，也不能覆盖冲突以后产生的新编辑。
            if self.db.entries.get(rel).is_some_and(|b| b.hash == local) {
                return Ok(());
            }
            return Err("冲突后产生了新的本地修改".into());
        }
        let tmp = self.temp()?;
        self.e
            .wire
            .download(&self.dir(rel), leaf(rel), &tmp.0, server, None)
            .await?;
        if hash(&p)? != local {
            return Err("下载冲突版本期间文件发生变化".into());
        }
        if !self.download_only {
            if let Some(merged) = crate::text_merge::candidate(
                &self.e.home,
                &p,
                &p,
                &tmp.0,
                text(c, "base_hash"),
                &local,
                server,
            ) {
                // 以原文件名上传临时合并结果。服务器版本发生变化时 CAS 会拒绝，不动主文件。
                let scratch = resolve(&self.root, &format!(".synctmp/{}", Uuid::new_v4()))?;
                fs::create_dir(&scratch).map_err(|_| "无法创建合并目录")?;
                let candidate = Temp(scratch.join(leaf(rel)));
                let result = async {
                    fs::write(&candidate.0, merged.as_bytes()).map_err(|_| "合并结果写入失败")?;
                    let expected = blake3::hash(merged.as_bytes()).to_hex().to_string();
                    if expected != server {
                        let out = self
                            .e
                            .wire
                            .upload(&candidate.0, &self.dir(rel), server)
                            .await?;
                        if !out.file_hash.is_empty() && out.file_hash != expected {
                            return Err("合并上传校验失败".to_string());
                        }
                        if !out.synced {
                            self.notify(rel, "modify", server, &expected, &current(&candidate.0)?)
                                .await?;
                        }
                    }
                    if hash(&p)? != local {
                        return Err("合并上传期间文件发生变化".to_string());
                    }
                    fs::rename(&candidate.0, &p).map_err(|_| "合并发布失败")?;
                    self.db.set(rel, &expected, current(&p)?)?;
                    crate::text_merge::remember(&self.e.home, &p, &expected);
                    self.record_completion(id, "merged", &expected, None).await
                }
                .await;
                drop(candidate);
                let _ = fs::remove_dir(scratch);
                return result;
            }
        }
        // 无可验证共同版本、二进制或变更重叠时，只隔离这一份本地分叉。
        create_dir(copy.parent().unwrap())?;
        fs::write(&meta, rel).map_err(|_| "冲突路径保存失败")?;
        let fingerprint = resolve(&self.root, &format!("{dir}/local-hash"))?;
        fs::write(fingerprint, &local).map_err(|_| "保存冲突版本失败")?;
        if hash(&p)? != local {
            return Err("隔离前本地文件已更新".into());
        }
        fs::rename(&p, &copy).map_err(|_| "冲突隔离失败")?;
        if let Err(e) = fs::rename(&tmp.0, &p) {
            if !p.exists() {
                let _ = fs::rename(&copy, &p);
            }
            return Err(format!("发布服务器版本失败: {e}"));
        }
        self.db.set(rel, server, current(&p)?)?;
        crate::text_merge::remember(&self.e.home, &p, server);
        Ok(())
    }

    /// 先持久化回执，再清理当前冲突目录并上报。断线或重启后只补发回执，不重复上传。
    async fn record_completion(
        &self,
        id: u64,
        resolution: &str,
        hash: &str,
        pending_hash: Option<&str>,
    ) -> Result<()> {
        let key = format!("a{id}");
        let event =
            json!({"id":id,"resolution":resolution,"file_hash":hash,"pending_hash":pending_hash});
        self.db.enqueue(&key, &event)?;
        if self.finish_conflict(&event).await.is_ok() {
            self.db.done(&key)?;
        }
        Ok(())
    }

    /// 禁止递归删除，用户在目录里新增的文件或改动过的副本必须保留。
    async fn finish_conflict(&self, event: &Value) -> Result<()> {
        let id = num(event, "id");
        let dir = format!(".syncpending/{id}");
        let copy = resolve(&self.root, &format!("{dir}/content"))?;
        let meta = resolve(&self.root, &format!("{dir}/relative-path"))?;
        if copy.exists() {
            if hash(&copy)? != text(event, "pending_hash") {
                return Err("待处理副本已变化".into());
            }
            fs::remove_file(&copy).map_err(|_| "清理冲突副本失败")?;
        }
        let fingerprint = resolve(&self.root, &format!("{dir}/local-hash"))?;
        if fingerprint.exists() {
            fs::remove_file(fingerprint).map_err(|_| "清理冲突版本失败")?;
        }
        if meta.exists() {
            fs::remove_file(&meta).map_err(|_| "清理冲突元数据失败")?;
        }
        let folder = resolve(&self.root, &dir)?;
        if folder.exists() {
            fs::remove_dir(&folder).map_err(|_| "待处理目录仍有文件")?;
        }
        let _ = fs::remove_dir(resolve(&self.root, ".syncpending")?);
        self.e
            .wire
            .api(
                &format!("sync/conflicts/{id}/applied"),
                Some(json!({
                    "resolution":text(event,"resolution"),"file_hash":text(event,"file_hash")
                })),
            )
            .await?;
        Ok(())
    }

    /// 人工决定只作用于该编号。主文件又被编辑时暂停处理，避免覆盖第三个版本。
    async fn resolve_conflict(&mut self, id: u64, c: &Value) -> Result<()> {
        let dir = format!(".syncpending/{id}");
        let meta = resolve(&self.root, &format!("{dir}/relative-path"))?;
        let copy = resolve(&self.root, &format!("{dir}/content"))?;
        if !copy.exists() {
            return Ok(());
        }
        let rel = fs::read_to_string(&meta).map_err(|_| "冲突路径读取失败")?;
        if !text(c, "relative_path").is_empty() && text(c, "relative_path") != rel {
            return Err("冲突元数据不一致".into());
        }
        let p = safe(&self.root, &rel)?;
        let base = text(c, "server_hash");
        let saved = hash(&copy)?;
        // 用户可能在等待决定期间继续编辑隔离副本。未经确认不能删除这次新修改。
        let fingerprint = resolve(&self.root, &format!("{dir}/local-hash"))?;
        if fingerprint.exists()
            && fs::read_to_string(fingerprint).map_err(|_| "读取冲突版本失败")? != saved
        {
            return Err("隔离副本在等待期间已改变，请先保留新的编辑".into());
        }
        let resolution = text(c, "resolution");
        let final_hash = match resolution {
            "keep_local" => {
                if base.is_empty() || (p.exists() && hash(&p)? != base && hash(&p)? != saved) {
                    return Err("主文件再次发生变化".into());
                }
                let tmp = self.temp()?;
                fs::copy(&copy, &tmp.0).map_err(|_| "恢复冲突失败")?;
                create_dir(p.parent().unwrap())?;
                fs::rename(&tmp.0, &p).map_err(|_| "恢复冲突失败")?;
                self.upload(&rel, &p, &current(&p)?, base).await?
            }
            "accept_server" => {
                if hash(&p)? != base {
                    return Err("远端版本尚未收敛".into());
                }
                base.to_string()
            }
            _ => return Err("未知冲突处理方式".into()),
        };
        if hash(&copy)? != saved {
            return Err("待处理副本已修改".into());
        }
        self.record_completion(id, resolution, &final_hash, Some(&saved))
            .await
    }
}

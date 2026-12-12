//! 流式收片（上传协议 v2，服务端）：按字节区间接收，没有分片网格。
//!
//! 与旧的分片接收器（`receiver.rs`）并列、互不影响。旧接收器按「固定 chunk_size +
//! 叶子哈希」收片，本模块按**任意字节区间**收片：
//!
//! - 客户端按链路实时测速把文件切成任意大小的段（几十 KB 到几 MB），服务端只按 `offset`
//!   定位写，维护一个有序、合并后的「已接收区间」集合；
//! - 写入幂等：同一 offset 重复写同样的字节不会重复计数；
//! - `complete` 用整文件 blake3 与客户端在 init 给出的 `file_hash` 比对。BLAKE3 的树根与
//!   切分方式无关，所以不需要叶子数组/Merkle 树，也不存在"片"的概念；
//! - 校验失败时客户端按块发来期望哈希，服务端逐块比对、把不匹配的区间从已接收集合里剔除
//!   （[`StreamReceiver::drop_range`]），客户端只重传这些区间。
//!
//! 约束：所有状态都在进程内（与旧 receiver 相同，服务端按单进程部署）。Redis 只保存
//! 低频快照（已接收区间 JSON），崩溃恢复时用它重建；恢复后无法继续的区间会被当作缺失。

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use super::file_ops::{
    write_chunk_unchecked, FC_ERR_ARG, FC_ERR_IO, FC_ERR_NOT_FOUND, FC_ERR_VERIFY,
};

/// 未指定 TTL（ttl_secs = 0）时的默认会话 TTL，与旧接收器一致。
pub const DEFAULT_TTL: Duration = Duration::from_secs(24 * 3600);
/// 快照节流：dirty 时最多每 1s 通知一次 Go 落 Redis。
pub const SNAPSHOT_INTERVAL: Duration = Duration::from_secs(1);
/// 机会式 GC 间隔。
const GC_INTERVAL: Duration = Duration::from_secs(60);
const MAX_UPLOAD_ID_LEN: usize = 256;
/// 顺序哈希回读的步长：按 1MiB 分块读，避免一次大 Vec。
const HASH_BLOCK: u64 = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamError {
    /// 参数非法（空 id / 越界区间 / 空 body 等）。
    Arg,
    /// 读写磁盘失败。
    Io,
    /// 接收器不存在（已关闭/过期）。
    NotFound,
    /// 整文件哈希与 `file_hash` 不一致（会话保留，可修复后重试）。
    Verify,
}

impl StreamError {
    pub fn code(self) -> i32 {
        match self {
            StreamError::Arg => FC_ERR_ARG,
            StreamError::Io => FC_ERR_IO,
            StreamError::NotFound => FC_ERR_NOT_FOUND,
            StreamError::Verify => FC_ERR_VERIFY,
        }
    }
}

/// write / flush 的返回结果。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamOutcome {
    /// 已覆盖的字节数（区间合并后，不重复计数）。
    pub received_bytes: i64,
    /// 已覆盖 [0,total_size)。
    pub complete: bool,
    /// 是否该向 Go 发快照信号（dirty 且过了节流窗口）。
    pub snapshot_ready: bool,
}

struct StreamReceiver {
    path: PathBuf,
    total: u64,
    /// 有序、互不相邻（已合并）的已接收区间，`[start, end)`。
    intervals: Vec<(u64, u64)>,
    received: u64,
    /// 顺序整文件 blake3；发生区间回退（修复）后置 None，改走整文件重算。
    hasher: Option<blake3::Hasher>,
    hashed_upto: u64,
    ttl: Duration,
    last_activity: Instant,
    last_snapshot_at: Option<Instant>,
    snapshot_interval: Duration,
    dirty: bool,
    closed: bool,
}

impl StreamReceiver {
    fn new(path: PathBuf, total: u64, intervals: Vec<(u64, u64)>, ttl: Duration) -> Self {
        // 从 Redis 快照恢复的会话不再维护顺序 hasher：恢复时已接收集合可能很大，
        // 重新喂一遍等于整文件重读；complete 时整文件重算一次反而更省（页缓存）。
        let restored = !intervals.is_empty();
        let mut r = Self {
            path,
            total,
            intervals: Vec::new(),
            received: 0,
            hasher: if restored {
                None
            } else {
                Some(blake3::Hasher::new())
            },
            hashed_upto: 0,
            ttl,
            last_activity: Instant::now(),
            last_snapshot_at: None,
            snapshot_interval: SNAPSHOT_INTERVAL,
            dirty: false,
            closed: false,
        };
        // 恢复的区间只重建覆盖状态；顺序 hasher 置空（见 new 的说明），区间非法则忽略。
        for (start, end) in intervals {
            if start < end && end <= r.total {
                r.merge_interval(start, end);
            }
        }
        r.received = r.intervals.iter().map(|(s, e)| e - s).sum();
        r.advance_hash();
        r
    }

    fn matches(&self, path: &Path, total: u64) -> bool {
        self.path == path && self.total == total
    }

    fn complete(&self) -> bool {
        self.received == self.total
    }

    /// 合并 `[start, end)`，返回本次新增覆盖的字节数。
    fn merge_interval(&mut self, start: u64, end: u64) -> u64 {
        if start >= end {
            return 0;
        }
        // 找到第一个可能与新区间相邻/重叠的下标
        let mut lo = 0usize;
        while lo < self.intervals.len() && self.intervals[lo].1 < start {
            lo += 1;
        }
        let mut new_start = start;
        let mut new_end = end;
        let mut hi = lo;
        while hi < self.intervals.len() && self.intervals[hi].0 <= end {
            new_start = new_start.min(self.intervals[hi].0);
            new_end = new_end.max(self.intervals[hi].1);
            hi += 1;
        }
        let covered: u64 = self.intervals[lo..hi].iter().map(|(s, e)| e - s).sum();
        self.intervals.drain(lo..hi);
        self.intervals.insert(lo, (new_start, new_end));
        (new_end - new_start).saturating_sub(covered)
    }

    /// 从已接收集合里剔除 `[start, end)`，返回被剔除的字节数。
    fn drop_interval(&mut self, start: u64, end: u64) -> u64 {
        if start >= end {
            return 0;
        }
        let mut removed = 0u64;
        let mut next: Vec<(u64, u64)> = Vec::with_capacity(self.intervals.len() + 1);
        for &(s, e) in &self.intervals {
            if e <= start || s >= end {
                next.push((s, e));
                continue;
            }
            // 与剔除区间有交集：保留左右两段，removed 只统计交集部分
            if s < start {
                next.push((s, start));
            }
            let keep_left = s.max(start);
            let keep_right = e.min(end);
            removed += keep_right - keep_left;
            if e > end {
                next.push((end, e));
            }
        }
        self.intervals = next;
        removed
    }

    /// 顺序推进整文件 hasher：从 `hashed_upto` 开始，沿连续的已接收区间往后读。
    fn advance_hash(&mut self) {
        if self.hasher.is_none() {
            return;
        }
        while self.hashed_upto < self.total {
            let Some(end) = self.interval_end_at(self.hashed_upto) else {
                break;
            };
            let mut pos = self.hashed_upto;
            while pos < end {
                let len = (end - pos).min(HASH_BLOCK);
                match read_range(&self.path, pos, len) {
                    Ok(data) => {
                        if let Some(hasher) = self.hasher.as_mut() {
                            hasher.update(&data);
                        }
                        pos += len;
                    }
                    Err(_) => {
                        // 回读失败：顺序哈希不再可信，complete 时整文件重算
                        self.hasher = None;
                        return;
                    }
                }
            }
            self.hashed_upto = end;
        }
    }

    fn interval_end_at(&self, pos: u64) -> Option<u64> {
        self.intervals
            .iter()
            .find(|&&(s, e)| s <= pos && pos < e)
            .map(|&(_, e)| e)
    }

    fn write_at(&mut self, offset: u64, data: &[u8]) -> Result<u64, StreamError> {
        if data.is_empty() {
            return Err(StreamError::Arg);
        }
        let end = offset
            .checked_add(data.len() as u64)
            .filter(|end| *end <= self.total)
            .ok_or(StreamError::Arg)?;
        write_chunk_unchecked(&self.path, offset, data).map_err(|_| StreamError::Io)?;
        let newly = self.merge_interval(offset, end);
        if newly > 0 {
            self.received += newly;
            self.dirty = true;
        }
        self.advance_hash();
        Ok(newly)
    }

    fn outcome(&mut self, now: Instant) -> StreamOutcome {
        StreamOutcome {
            received_bytes: self.received as i64,
            complete: self.complete(),
            snapshot_ready: self.snapshot_due(now),
        }
    }

    fn snapshot_due(&mut self, now: Instant) -> bool {
        if !self.dirty {
            return false;
        }
        let due = match self.last_snapshot_at {
            Some(at) => now.saturating_duration_since(at) >= self.snapshot_interval,
            None => true,
        };
        if due {
            self.last_snapshot_at = Some(now);
        }
        due
    }

    fn missing(&self) -> Vec<(u64, u64)> {
        let mut missing = Vec::new();
        let mut cursor = 0u64;
        for &(s, e) in &self.intervals {
            if s > cursor {
                missing.push((cursor, s));
            }
            cursor = cursor.max(e);
        }
        if cursor < self.total {
            missing.push((cursor, self.total));
        }
        missing
    }

    fn intervals_json(&self) -> String {
        let ranges: Vec<String> = self
            .intervals
            .iter()
            .map(|(s, e)| format!("[{s},{e}]"))
            .collect();
        format!("[{}]", ranges.join(","))
    }
}

fn read_range(path: &Path, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut data = vec![0u8; len as usize];
    file.read_exact(&mut data)?;
    Ok(data)
}

// ---------------------------------------------------------------------------
// 全局注册表 / GC
// ---------------------------------------------------------------------------

fn registry() -> &'static Mutex<HashMap<String, Arc<Mutex<StreamReceiver>>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<String, Arc<Mutex<StreamReceiver>>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn gc_state() -> &'static Mutex<Option<Instant>> {
    static GC_STATE: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    GC_STATE.get_or_init(|| Mutex::new(None))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn lookup(upload_id: &str) -> Result<Arc<Mutex<StreamReceiver>>, StreamError> {
    lock(registry())
        .get(upload_id)
        .cloned()
        .ok_or(StreamError::NotFound)
}

fn collect_expired(now: Instant) {
    let mut map = lock(registry());
    map.retain(|_, arc| {
        let mut r = lock(arc);
        if r.closed || now.saturating_duration_since(r.last_activity) > r.ttl {
            r.closed = true;
            false
        } else {
            true
        }
    });
}

fn maybe_collect_expired() {
    let now = Instant::now();
    {
        let mut last = lock(gc_state());
        if let Some(at) = *last {
            if now.saturating_duration_since(at) < GC_INTERVAL {
                return;
            }
        }
        *last = Some(now);
    }
    collect_expired(now);
}

// ---------------------------------------------------------------------------
// 对外 API
// ---------------------------------------------------------------------------

/// 打开/注册流式接收器。`intervals_json` 为 Redis 快照里的已接收区间（可为空）。
/// 返回 `Ok(true)` = 本次新建；`Ok(false)` = 已存在且参数一致。
pub fn open(
    upload_id: &str,
    path: &Path,
    total_size: u64,
    intervals_json: Option<&str>,
    ttl_secs: u64,
) -> Result<bool, StreamError> {
    if upload_id.is_empty() || upload_id.len() > MAX_UPLOAD_ID_LEN || total_size == 0 {
        return Err(StreamError::Arg);
    }
    let ttl = if ttl_secs == 0 {
        DEFAULT_TTL
    } else {
        Duration::from_secs(ttl_secs)
    };
    let intervals = parse_intervals(intervals_json).ok_or(StreamError::Arg)?;
    maybe_collect_expired();

    let receiver = Arc::new(Mutex::new(StreamReceiver::new(
        path.to_path_buf(),
        total_size,
        intervals,
        ttl,
    )));
    loop {
        let existing = {
            let mut map = lock(registry());
            match map.get(upload_id) {
                None => {
                    map.insert(upload_id.to_string(), Arc::clone(&receiver));
                    None
                }
                Some(arc) => Some(Arc::clone(arc)),
            }
        };
        let Some(existing) = existing else {
            return Ok(true);
        };
        let (closed, same) = {
            let r = lock(&existing);
            (r.closed, r.matches(path, total_size))
        };
        if !closed {
            return if same {
                Ok(false)
            } else {
                Err(StreamError::Arg)
            };
        }
        let mut map = lock(registry());
        if map
            .get(upload_id)
            .is_some_and(|cur| Arc::ptr_eq(cur, &existing))
        {
            map.remove(upload_id);
        }
    }
}

pub fn exists(upload_id: &str) -> bool {
    maybe_collect_expired();
    match {
        let map = lock(registry());
        map.get(upload_id).cloned()
    } {
        Some(arc) => !lock(&arc).closed,
        None => false,
    }
}

/// 接收一段字节。返回写入后的覆盖进度（幂等：重复区间不重复计数）。
pub fn write(upload_id: &str, offset: u64, data: &[u8]) -> Result<StreamOutcome, StreamError> {
    maybe_collect_expired();
    let arc = lookup(upload_id)?;
    let mut r = lock(&arc);
    if r.closed {
        return Err(StreamError::NotFound);
    }
    let now = Instant::now();
    r.last_activity = now;
    r.write_at(offset, data)?;
    Ok(r.outcome(now))
}

/// 只刷新活动时间/快照信号（complete 前调用，语义与旧 flush 一致）。
pub fn flush(upload_id: &str) -> Result<StreamOutcome, StreamError> {
    maybe_collect_expired();
    let arc = lookup(upload_id)?;
    let mut r = lock(&arc);
    if r.closed {
        return Err(StreamError::NotFound);
    }
    let now = Instant::now();
    r.last_activity = now;
    Ok(r.outcome(now))
}

/// 当前已接收字节数。
pub fn received(upload_id: &str) -> Result<u64, StreamError> {
    let arc = lookup(upload_id)?;
    let r = lock(&arc);
    if r.closed {
        return Err(StreamError::NotFound);
    }
    Ok(r.received)
}

/// 缺失区间（[start,end)，已合并有序）。
pub fn missing(upload_id: &str) -> Result<Vec<(u64, u64)>, StreamError> {
    let arc = lookup(upload_id)?;
    let r = lock(&arc);
    if r.closed {
        return Err(StreamError::NotFound);
    }
    Ok(r.missing())
}

/// 已接收区间 JSON（Redis 快照用）。
pub fn intervals_json(upload_id: &str) -> Result<String, StreamError> {
    let arc = lookup(upload_id)?;
    let r = lock(&arc);
    if r.closed {
        return Err(StreamError::NotFound);
    }
    Ok(r.intervals_json())
}

/// Go 成功把快照写入 Redis 后调用。
pub fn snapshot_ack(upload_id: &str) -> Result<(), StreamError> {
    let arc = lookup(upload_id)?;
    let mut r = lock(&arc);
    if r.closed {
        return Err(StreamError::NotFound);
    }
    r.dirty = false;
    Ok(())
}

/// 计算磁盘上 `[offset, offset+len)` 的 blake3（修复流程逐块比对用）。
pub fn block_hash(upload_id: &str, offset: u64, len: u64) -> Result<[u8; 32], StreamError> {
    let arc = lookup(upload_id)?;
    let r = lock(&arc);
    if r.closed {
        return Err(StreamError::NotFound);
    }
    if len == 0 || offset.checked_add(len).map_or(true, |end| end > r.total) {
        return Err(StreamError::Arg);
    }
    let data = read_range(&r.path, offset, len).map_err(|_| StreamError::Io)?;
    Ok(*blake3::hash(&data).as_bytes())
}

/// 把区间标记为缺失（修复流程发现块哈希不匹配时调用）。
pub fn drop_range(upload_id: &str, offset: u64, len: u64) -> Result<StreamOutcome, StreamError> {
    let arc = lookup(upload_id)?;
    let mut r = lock(&arc);
    if r.closed {
        return Err(StreamError::NotFound);
    }
    if len == 0 || offset.checked_add(len).map_or(true, |end| end > r.total) {
        return Err(StreamError::Arg);
    }
    let removed = r.drop_interval(offset, offset + len);
    if removed > 0 {
        r.received -= removed;
        r.dirty = true;
        // 顺序 hasher 已经吸收过坏数据：作废，complete 时整文件重算
        r.hasher = None;
        r.hashed_upto = 0;
    }
    let now = Instant::now();
    r.last_activity = now;
    Ok(r.outcome(now))
}

/// 校验整文件：必须先收齐；哈希不一致返回 `Verify` 并保留会话（供修复重传）。
/// 成功后接收器从注册表移除（Go 随后 Move 文件）。
pub fn finalize(upload_id: &str, expected: &[u8; 32]) -> Result<[u8; 32], StreamError> {
    let arc = lookup(upload_id)?;
    let mut r = lock(&arc);
    if r.closed {
        return Err(StreamError::NotFound);
    }
    if !r.complete() {
        return Err(StreamError::Arg);
    }
    let hash = match r.hasher.take() {
        Some(hasher) if r.hashed_upto == r.total => *hasher.finalize().as_bytes(),
        _ => {
            let mut hasher = blake3::Hasher::new();
            let mut pos = 0u64;
            while pos < r.total {
                let len = (r.total - pos).min(HASH_BLOCK);
                let data = read_range(&r.path, pos, len).map_err(|_| StreamError::Io)?;
                hasher.update(&data);
                pos += len;
            }
            *hasher.finalize().as_bytes()
        }
    };
    if hash != *expected {
        return Err(StreamError::Verify);
    }
    r.closed = true;
    let mut map = lock(registry());
    if map.get(upload_id).is_some_and(|cur| Arc::ptr_eq(cur, &arc)) {
        map.remove(upload_id);
    }
    Ok(hash)
}

/// 移除接收器（幂等）。
pub fn close(upload_id: &str) -> Result<(), StreamError> {
    let mut map = lock(registry());
    if let Some(arc) = map.remove(upload_id) {
        let mut r = lock(&arc);
        r.closed = true;
    }
    Ok(())
}

fn parse_intervals(json: Option<&str>) -> Option<Vec<(u64, u64)>> {
    let Some(text) = json.filter(|s| !s.trim().is_empty()) else {
        return Some(Vec::new());
    };
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let arr = value.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let pair = item.as_array()?;
        let start = pair.first()?.as_u64()?;
        let end = pair.get(1)?.as_u64()?;
        if start < end {
            out.push((start, end));
        }
    }
    out.sort_unstable();
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        let p =
            std::env::temp_dir().join(format!("stream-recv-{tag}-{}", std::process::id() as u64));
        let f = std::fs::File::create(&p).unwrap();
        f.set_len(1024).unwrap();
        p
    }

    #[test]
    fn out_of_order_ranges_merge_and_complete() {
        let path = temp_path("merge");
        let id = "merge-1";
        open(id, &path, 1024, None, 0).unwrap();
        write(id, 512, &[7u8; 256]).unwrap();
        let out = write(id, 0, &[1u8; 256]).unwrap();
        assert_eq!(out.received_bytes, 512);
        assert!(!out.complete);
        let missing = missing(id).unwrap();
        assert_eq!(missing, vec![(256, 512), (768, 1024)]);
        write(id, 256, &[2u8; 256]).unwrap();
        let out = write(id, 768, &[3u8; 256]).unwrap();
        assert_eq!(out.received_bytes, 1024);
        assert!(out.complete);
        close(id).unwrap();
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn duplicate_write_is_idempotent() {
        let path = temp_path("dup");
        let id = "dup-1";
        open(id, &path, 512, None, 0).unwrap();
        let a = write(id, 0, &[9u8; 256]).unwrap();
        let b = write(id, 0, &[9u8; 256]).unwrap();
        assert_eq!(a.received_bytes, 256);
        assert_eq!(b.received_bytes, 256);
        close(id).unwrap();
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn drop_bad_range_makes_it_missing_again() {
        let path = temp_path("drop");
        let id = "drop-1";
        open(id, &path, 512, None, 0).unwrap();
        write(id, 0, &[1u8; 512]).unwrap();
        assert!(missing(id).unwrap().is_empty());
        let out = drop_range(id, 128, 128).unwrap();
        assert_eq!(out.received_bytes, 384);
        assert!(!out.complete);
        assert_eq!(missing(id).unwrap(), vec![(128, 256)]);
        close(id).unwrap();
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn finalize_verifies_whole_file_hash() {
        let path = temp_path("verify");
        let id = "verify-1";
        let data = vec![5u8; 1024];
        std::fs::write(&path, &data).unwrap();
        open(id, &path, 1024, None, 0).unwrap();
        write(id, 0, &data).unwrap();
        let expected = *blake3::hash(&data).as_bytes();
        assert_eq!(finalize(id, &expected).unwrap(), expected);
        assert!(!exists(id));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn verify_failure_keeps_session_for_repair() {
        let path = temp_path("repair");
        let id = "repair-1";
        let data = vec![4u8; 1024];
        std::fs::write(&path, &data).unwrap();
        open(id, &path, 1024, None, 0).unwrap();
        write(id, 0, &data).unwrap();
        let wrong = *blake3::hash(b"other").as_bytes();
        assert_eq!(finalize(id, &wrong), Err(StreamError::Verify));
        assert!(exists(id));
        // 修复：坏块丢弃 → 重写 → 用正确哈希再 finalize
        drop_range(id, 0, 64).unwrap();
        write(id, 0, &data[..64]).unwrap();
        let expected = *blake3::hash(&data).as_bytes();
        assert!(finalize(id, &expected).is_ok());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn snapshot_intervals_roundtrip() {
        let path = temp_path("snapshot");
        let id = "snapshot-1";
        open(id, &path, 1024, None, 0).unwrap();
        write(id, 0, &[1u8; 256]).unwrap();
        write(id, 512, &[2u8; 256]).unwrap();
        let json = intervals_json(id).unwrap();
        close(id).unwrap();
        let id2 = "snapshot-2";
        open(id2, &path, 1024, Some(&json), 0).unwrap();
        assert_eq!(received(id2).unwrap(), 512);
        assert_eq!(missing(id2).unwrap(), vec![(256, 512), (768, 1024)]);
        close(id2).unwrap();
        let _ = std::fs::remove_file(&path);
    }
}

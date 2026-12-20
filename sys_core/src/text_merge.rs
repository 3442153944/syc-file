//! Android 与桌面共享的保守三方合并。只接受有共同基线、内容可验证的 UTF-8 文本。
//! 合并只生成候选内容，上传、冲突确认及清理由宿主在再次检查版本后执行。
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

/// 单文件限制和固定槽位共同限制私有缓存大小，槽位碰撞只会退回人工处理。
const MAX_BYTES: u64 = 512 * 1024;
const SLOTS: u64 = 256;
const MAX_CELLS: usize = 4_000_000;

fn text(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let mut value = String::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut value)
        .ok()?;
    if value.len() as u64 > MAX_BYTES
        || value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    {
        return None;
    }
    Some(value)
}

fn slot(home: &Path, file: &Path) -> PathBuf {
    let hash = blake3::hash(file.to_string_lossy().as_bytes());
    let key = u64::from_le_bytes(hash.as_bytes()[..8].try_into().unwrap());
    home.join("merge-bases").join((key % SLOTS).to_string())
}

/// 只缓存与上传或下载回执完全一致的内容。缓存不可写时不阻塞正常文件同步。
pub fn remember(home: &Path, file: &Path, expected: &str) {
    let Some(value) = text(file) else {
        return;
    };
    if blake3::hash(value.as_bytes()).to_hex().as_str() != expected {
        return;
    }
    let dest = slot(home, file);
    if fs::create_dir_all(dest.parent().unwrap()).is_err() {
        return;
    }
    let tmp = dest.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut out) = options.open(&tmp) {
        let written = out.write_all(value.as_bytes()).is_ok();
        drop(out);
        if written && fs::rename(&tmp, &dest).is_ok() {
            return;
        }
        let _ = fs::remove_file(tmp);
    }
}

/// 读取同一路径上次确认的基线，校验三份内容后生成候选。缺失、过大或发生并发变动时返回 None。
pub fn candidate(
    home: &Path,
    file: &Path,
    local: &Path,
    remote: &Path,
    base_hash: &str,
    local_hash: &str,
    server_hash: &str,
) -> Option<String> {
    let base = text(&slot(home, file))?;
    let left = text(local)?;
    let right = text(remote)?;
    for (s, hash) in [
        (&base, base_hash),
        (&left, local_hash),
        (&right, server_hash),
    ] {
        if blake3::hash(s.as_bytes()).to_hex().as_str() != hash {
            return None;
        }
    }
    merge(&base, &left, &right)
}

#[derive(PartialEq)]
struct Edit<'a> {
    /// 基线上的半开区间，起止相等表示插入。
    start: usize,
    end: usize,
    /// 替换后的原始行，保留换行符及末尾空行。
    lines: &'a [&'a str],
}

/// 剔除相同前后缀后求最长公共子序列，限制工作量以避免大文件耗尽移动设备内存。
fn edits<'a>(base: &[&str], other: &'a [&'a str]) -> Option<Vec<Edit<'a>>> {
    let first = base.iter().zip(other).take_while(|(a, b)| a == b).count();
    let suffix = base[first..]
        .iter()
        .rev()
        .zip(other[first..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &base[first..base.len() - suffix];
    let b = &other[first..other.len() - suffix];
    let width = b.len() + 1;
    let cells = (a.len() + 1).checked_mul(width)?;
    if cells > MAX_CELLS {
        return None;
    }
    let mut lengths = vec![0u32; cells];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            let k = i * width + j;
            lengths[k] = if a[i] == b[j] {
                lengths[k + width + 1] + 1
            } else {
                lengths[k + 1].max(lengths[k + width])
            };
        }
    }
    let mut changes = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
            continue;
        }
        let (start, insert) = (i, j);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                break;
            }
            let k = i * width + j;
            if j == b.len() || (i < a.len() && lengths[k + width] >= lengths[k + 1]) {
                i += 1;
            } else {
                j += 1;
            }
        }
        changes.push(Edit {
            start: first + start,
            end: first + i,
            lines: &b[insert..j],
        });
    }
    Some(changes)
}

/// 只组合基线坐标不重叠的修改。相同修改只应用一次，同一位置插入不同内容需人工选择。
fn merge(base: &str, left: &str, right: &str) -> Option<String> {
    if left == right || right == base {
        return Some(left.into());
    }
    if left == base {
        return Some(right.into());
    }
    let lines = |s: &str| s.split_inclusive('\n').count();
    if [base, left, right].iter().any(|s| lines(s) > 32_768) {
        return None;
    }
    let base: Vec<_> = base.split_inclusive('\n').collect();
    let left: Vec<_> = left.split_inclusive('\n').collect();
    let right: Vec<_> = right.split_inclusive('\n').collect();
    let mut changes = edits(&base, &left)?;
    changes.extend(edits(&base, &right)?);
    changes.sort_by_key(|e| (e.start, e.end));
    changes.dedup();
    let mut output = String::new();
    let mut cursor = 0;
    let mut last = None;
    for change in changes {
        if change.start < cursor || last == Some(change.start) {
            return None;
        }
        output.extend(base[cursor..change.start].iter().copied());
        output.extend(change.lines.iter().copied());
        cursor = change.end;
        last = Some(change.start);
    }
    output.extend(base[cursor..].iter().copied());
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disjoint_edits_keep_line_endings() {
        let base = "a\r\nb\r\nc\r\nd";
        assert_eq!(
            merge(base, "A\r\nb\r\nC\r\nd", "a\r\nB\r\nc\r\nd").unwrap(),
            "A\r\nB\r\nC\r\nd"
        );
        assert_eq!(
            merge("a\nb\nc", "a\nc", "new\na\nb\nc").unwrap(),
            "new\na\nc"
        );
        assert_eq!(merge("a\nb", "A\nb", "A\nb").unwrap(), "A\nb");
    }
    #[test]
    fn ambiguous_edits_are_pending() {
        assert!(merge("a\nb", "X\nb", "Y\nb").is_none());
        assert!(merge("a\n", "left\na\n", "right\na\n").is_none());
        assert!(merge("a\nb\n", "a\n", "a\nB\n").is_none());
    }
    #[test]
    fn verified_base_or_pending() {
        let dir = std::env::temp_dir().join(format!(
            "filesync-merge-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("main");
        let remote = dir.join("server");
        let hash = |s: &str| blake3::hash(s.as_bytes()).to_hex().to_string();
        fs::write(&file, "a\nb").unwrap();
        remember(&dir, &file, &hash("a\nb"));
        fs::write(&file, "A\nb").unwrap();
        fs::write(&remote, "a\nB").unwrap();
        let attempt = |base: &str| {
            candidate(
                &dir,
                &file,
                &file,
                &remote,
                base,
                &hash("A\nb"),
                &hash("a\nB"),
            )
        };
        assert_eq!(attempt(&hash("a\nb")).unwrap(), "A\nB");
        assert!(attempt(&hash("other")).is_none());
        fs::write(&file, b"b\0x").unwrap();
        assert!(text(&file).is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}

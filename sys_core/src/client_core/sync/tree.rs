use super::Result;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub fn ignore(n: &str) -> bool {
    matches!(n, ".synctmp" | ".syncpending" | ".DS_Store" | "Thumbs.db")
        || n.starts_with("~$")
        // 下载器的私有断点文件不能被自动同步回服务器。
        || (n.starts_with('.') && n.len() == 72 && n.ends_with(".offset") && n.as_bytes()[1..65].iter().all(u8::is_ascii_hexdigit))
        || [".tmp", ".part", ".crdownload"]
            .iter()
            .any(|s| n.ends_with(s))
}
pub fn resolve(root: &Path, rel: &str) -> Result<PathBuf> {
    let mut p = root.to_owned();
    for n in rel.split('/') {
        if matches!(n, "" | "." | "..") || n.contains(['\\', ':', '\0']) {
            return Err("非法同步路径".into());
        }
        p.push(n);
        match fs::symlink_metadata(&p) {
            Ok(m) if m.is_symlink() => return Err("同步路径包含符号链接".into()),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err("同步路径不可读".into())
            }
            _ => {}
        }
    }
    Ok(p)
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub dir: bool,
    pub size: u64,
    pub ns: i64,
}
pub fn stamp(p: &Path) -> Result<Option<Stamp>> {
    let m = match fs::symlink_metadata(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("读取文件状态失败".into()),
        Ok(m) => m,
    };
    if !m.is_dir() && !m.is_file() {
        return Err("不支持的文件类型".into());
    }
    let ns = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .ok_or("无法读取修改时间")?
        .as_nanos() as i64;
    Ok(Some(Stamp {
        dir: m.is_dir(),
        size: if m.is_dir() { 0 } else { m.len() },
        ns,
    }))
}
pub type Tree = BTreeMap<String, Stamp>;
pub fn scan(root: &Path, mut observe: impl FnMut(&Path)) -> Result<Tree> {
    let mut result = Tree::new();
    let mut dirs = vec![String::new()];
    while let Some(dir) = dirs.pop() {
        let p = if dir.is_empty() {
            root.to_owned()
        } else {
            resolve(root, &dir)?
        };
        if !stamp(&p)?.is_some_and(|s| s.dir) {
            return Err("映射目录不可用".into());
        }
        observe(&p);
        for entry in fs::read_dir(&p).map_err(|_| "目录不可读，取消同步")? {
            let entry = entry.map_err(|_| "目录扫描中断")?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| "文件名编码错误")?;
            if ignore(&name) {
                continue;
            }
            let rel = if dir.is_empty() {
                name
            } else {
                format!("{dir}/{name}")
            };
            let s = stamp(&resolve(root, &rel)?)?.ok_or("扫描期间目录发生变化")?;
            if s.dir {
                dirs.push(rel.clone())
            }
            result.insert(rel, s);
        }
    }
    Ok(result)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod platform {
    use super::*;
    use std::{
        ffi::CString,
        io::Read,
        os::unix::{ffi::OsStrExt, io::FromRawFd},
    };
    pub struct Watch {
        fd: Option<fs::File>,
        pub degraded: bool,
        pub attached: bool,
    }
    impl Watch {
        pub fn new() -> Self {
            // 每个实例独占一个非阻塞的 inotify 描述符。
            let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
            Self {
                fd: if raw < 0 {
                    None
                } else {
                    Some(unsafe { fs::File::from_raw_fd(raw) })
                },
                degraded: raw < 0,
                attached: false,
            }
        }
        pub fn add(&mut self, path: &Path) {
            use std::os::unix::io::AsRawFd;
            let Some(fd) = &self.fd else { return };
            let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
                self.degraded = true;
                return;
            };
            let mask = libc::IN_CREATE
                | libc::IN_CLOSE_WRITE
                | libc::IN_DELETE
                | libc::IN_MOVED_FROM
                | libc::IN_MOVED_TO
                | libc::IN_MOVE_SELF
                | libc::IN_DELETE_SELF
                | libc::IN_DONT_FOLLOW
                | libc::IN_ONLYDIR;
            if unsafe { libc::inotify_add_watch(fd.as_raw_fd(), path.as_ptr(), mask) } < 0 {
                self.degraded = true
            } else {
                self.attached = true
            }
        }
        // 移动或事件队列溢出都会使快照失效，下一轮重新建立监听。
        pub fn changed(&mut self) -> bool {
            let Some(fd) = &mut self.fd else { return false };
            let mut buf = [0; 16384];
            let mut dirty = false;
            for _ in 0..32 {
                match fd.read(&mut buf) {
                    Ok(0) => break,
                    Ok(_) => dirty = true,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => {
                        self.degraded = true;
                        break;
                    }
                }
            }
            dirty
        }
    }
}
#[cfg(not(any(target_os = "linux", target_os = "android")))]
mod platform {
    use super::*;
    pub struct Watch {
        pub degraded: bool,
        pub attached: bool,
    }
    impl Watch {
        pub fn new() -> Self {
            Self {
                degraded: true,
                attached: false,
            }
        }
        pub fn add(&mut self, _: &Path) {}
        pub fn changed(&mut self) -> bool {
            false
        }
    }
}
pub use platform::Watch;

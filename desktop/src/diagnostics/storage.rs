//! 单独的写入线程按级别分流，详细网络参数只进入 debug.log。
use super::Entry;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::Path,
    sync::{Mutex, mpsc::{self, Sender}},
    thread,
};

const MAX_BYTES: u64 = 100 * 1024 * 1024;
const BACKUPS: usize = 3;
static WRITER: Mutex<Option<Sender<(&'static str, String)>>> = Mutex::new(None);

pub struct Guard(thread::JoinHandle<()>);

fn filename(level: &str) -> &'static str {
    match level {
        "DEBUG" => "debug.log",
        "WARN" => "warn.log",
        "ERROR" => "error.log",
        _ => "info.log",
    }
}

fn open(folder: &Path, name: &str) -> io::Result<(File, u64)> {
    let file = OpenOptions::new().create(true).append(true).open(folder.join(name))?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

fn rotate(folder: &Path, name: &str) -> io::Result<()> {
    for i in (1..=BACKUPS).rev() {
        let from = if i == 1 { name.to_owned() } else { format!("{name}.{}", i - 1) };
        match fs::rename(folder.join(from), folder.join(format!("{name}.{i}"))) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn write_line(
    files: &mut HashMap<&'static str, (File, u64)>,
    folder: &Path,
    name: &'static str,
    line: &str,
) -> io::Result<()> {
    let output = match files.entry(name) {
        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::hash_map::Entry::Vacant(entry) => entry.insert(open(folder, name)?),
    };
    if output.1 > 0 && output.1.saturating_add(line.len() as u64) > MAX_BYTES {
        files.remove(name);
        rotate(folder, name)?;
        files.insert(name, open(folder, name)?);
    }
    let (file, size) = files.get_mut(name).ok_or_else(|| io::Error::other("日志文件未打开"))?;
    file.write_all(line.as_bytes())?;
    *size += line.len() as u64;
    Ok(())
}

pub fn start() -> Result<Guard, String> {
    let folder = crate::settings::ensure_folder()?.join("log");
    fs::create_dir_all(&folder).map_err(|e| format!("创建日志目录 {} 失败，{e}", folder.display()))?;
    let (tx, rx) = mpsc::channel::<(&'static str, String)>();
    let worker = thread::Builder::new().name("filesync-log".into()).spawn(move || {
        let mut files = HashMap::<&'static str, (File, u64)>::new();
        let mut failed = HashSet::new();
        for (name, line) in rx {
            match write_line(&mut files, &folder, name, &line) {
                Err(error) => {
                    files.remove(name);
                    if failed.insert(name) {
                        super::push("WARN", "日志", format!("写入 {} 失败，{error}，该级别暂存于内存",
                            folder.join(name).display()), false);
                    }
                }
                Ok(()) if failed.remove(name) => {
                    super::push("INFO", "日志", format!("{name} 已恢复写入"), false);
                }
                Ok(()) => {}
            }
        }
    }).map_err(|e| format!("启动日志线程失败，{e}"))?;
    *WRITER.lock().map_err(|_| "日志写入队列不可用")? = Some(tx);
    Ok(Guard(worker))
}

pub fn append(entry: &Entry) {
    if let Ok(writer) = WRITER.lock() {
        if let Some(tx) = writer.as_ref() {
            let line = format!("{} {} [{}] [{}] {}\n", chrono::Local::now().format("%Y-%m-%d"),
                entry.stamp, entry.level, entry.source, entry.message);
            let _ = tx.send((filename(&entry.level), line));
        }
    }
}

impl Guard {
    pub fn finish(self) {
        if let Ok(mut writer) = WRITER.lock() { writer.take(); }
        let _ = self.0.join();
    }
}

#[test]
fn separates_network_details_from_regular_events() {
    assert_eq!(filename("DEBUG"), "debug.log");
    assert_eq!(filename("INFO"), "info.log");
    assert_eq!(filename("WARN"), "warn.log");
    assert_eq!(filename("ERROR"), "error.log");
}

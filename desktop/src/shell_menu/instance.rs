//! 互斥量负责实例唯一性，命名管道只转交唤起和快传请求。两者都不依赖目录写权限。
use std::{
    ffi::OsString,
    io,
    os::windows::{ffi::{OsStrExt, OsStringExt}, io::{AsRawHandle, FromRawHandle, OwnedHandle}},
    path::PathBuf,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
    runtime::Handle,
    time::{sleep, timeout},
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, SetLastError},
    System::Threading::{CreateMutexW, GetProcessId},
    UI::WindowsAndMessaging::AllowSetForegroundWindow,
};

// Windows 命令行至多 32767 个 UTF-16 码元。保留原始码元，支持中文及空格。
const MAX_WORDS: usize = 32768;

/// 依赖命名对象的生存期，不占有互斥量。进程异常终止也会由系统关闭句柄。
pub fn claim(name: &str) -> io::Result<Option<OwnedHandle>> {
    let key: Vec<_> = format!(r"Local\{name}").encode_utf16().chain([0]).collect();
    unsafe {
        SetLastError(0);
        let handle = CreateMutexW(std::ptr::null(), 0, key.as_ptr());
        if handle.is_null() { return Err(io::Error::last_os_error()); }
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        let handle = OwnedHandle::from_raw_handle(handle);
        if exists { return Ok(None); }
        Ok(Some(handle))
    }
}

fn address(name: &str) -> String {
    format!(r"\\.\pipe\{name}")
}

pub struct Listener {
    pipe: NamedPipeServer,
    runtime: Handle,
}

impl Listener {
    pub fn bind(runtime: Handle, name: &str) -> io::Result<Self> {
        let pipe = ServerOptions::new()
            .reject_remote_clients(true)
            .max_instances(1)
            .first_pipe_instance(true)
            .create(address(name))?;
        Ok(Self { pipe, runtime })
    }

    pub fn listen(
        self,
        dispatch: impl Fn(Vec<PathBuf>) -> Result<(), slint::EventLoopError> + Send + Sync + 'static,
    ) {
        let Self { mut pipe, runtime } = self;
        runtime.spawn(async move {
            loop {
                if let Err(error) = pipe.connect().await {
                    crate::diagnostics::record("ERROR", "单实例", format!("监听管道失败，{error}"));
                    break;
                }
                let request = async {
                    let _peer = super::peer::check(&pipe, true)?;
                    let paths = read_paths(&mut pipe).await?;
                    if dispatch(paths).is_ok() {
                        pipe.write_u8(1).await?;
                        // 等待客户端收到确认再断开，避免 Windows 丢弃尚未读取的字节。
                        let _ = pipe.read_u8().await;
                    }
                    Ok::<_, io::Error>(())
                };
                match timeout(Duration::from_secs(3), request).await {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => crate::diagnostics::record("WARN", "单实例", format!("接收请求失败，{error}")),
                    Err(_) => crate::diagnostics::record("WARN", "单实例", "等待请求或确认超时"),
                }
                if let Err(error) = pipe.disconnect() {
                    // 客户端提前关闭时，服务端仍要继续接收后续唤起请求。
                    if error.raw_os_error() != Some(233) {
                        crate::diagnostics::record("ERROR", "单实例", format!("重置管道失败，{error}"));
                        break;
                    }
                }
            }
        });
    }
}

async fn read_paths(pipe: &mut NamedPipeServer) -> io::Result<Vec<PathBuf>> {
    let count = pipe.read_u32_le().await? as usize;
    // 零长度为普通二次启动，仅恢复主窗口，不向快传队列提交空任务。
    if count == 0 { return Ok(Vec::new()); }
    if count > MAX_WORDS {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; count * 2];
    pipe.read_exact(&mut bytes).await?;
    let words: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    let paths: Vec<PathBuf> = words.split(|&w| w == 0)
        .filter(|part| !part.is_empty())
        .map(|part| PathBuf::from(OsString::from_wide(part)))
        .collect();
    if paths.is_empty() || paths.iter().any(|p| !p.is_absolute()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(paths)
}

pub async fn forward(name: &str, paths: &[PathBuf]) -> io::Result<()> {
    let mut bytes = Vec::new();
    for path in paths {
        for word in path.as_os_str().encode_wide().chain([0]) {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
    }
    if bytes.len() / 2 > MAX_WORDS {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let address = address(name);
    let send = async {
        // 并发首启时管道可能尚未创建。只重试连接，发送后不重放快传。
        let mut pipe = loop {
            match ClientOptions::new().open(&address) {
                Ok(pipe) => break pipe,
                Err(err) if matches!(err.raw_os_error(), Some(2 | 231)) => {
                    sleep(Duration::from_millis(50)).await;
                }
                Err(err) => return Err(err),
            }
        };
        let peer = super::peer::check(&pipe, false)?;
        let pid = unsafe { GetProcessId(peer.as_raw_handle()) };
        if pid != 0 { unsafe { AllowSetForegroundWindow(pid); } }
        pipe.write_u32_le((bytes.len() / 2) as u32).await?;
        pipe.write_all(&bytes).await?;
        if pipe.read_u8().await? != 1 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let _ = pipe.write_u8(1).await;
        Ok(())
    };
    timeout(Duration::from_secs(5), send).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_is_exclusive_until_owner_exits() {
        let name = format!("FileSyncTest-{}", uuid::Uuid::new_v4());
        let owner = claim(&name).unwrap().unwrap();
        assert!(claim(&name).unwrap().is_none());
        drop(owner);
        assert!(claim(&name).unwrap().is_some());
    }

    #[tokio::test]
    async fn activation_and_quick_share_use_the_same_listener() {
        let name = format!("FileSyncTest-{}", uuid::Uuid::new_v4());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        Listener::bind(Handle::current(), &name).unwrap().listen(move |paths| {
            tx.send(paths).unwrap();
            Ok(())
        });
        forward(&name, &[]).await.unwrap();
        assert!(rx.recv().await.unwrap().is_empty());
        let files = vec![PathBuf::from(r"C:\测试 目录\图片.png")];
        forward(&name, &files).await.unwrap();
        assert_eq!(rx.recv().await.unwrap(), files);
        assert!(rx.try_recv().is_err());
    }
}

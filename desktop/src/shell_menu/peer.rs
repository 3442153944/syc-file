//! 管道名称只负责寻址，双方身份从已连接的 Windows 句柄查询，不信任报文自报的进程号。
use std::{io, mem::size_of_val, os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle}, ptr};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Security::{EqualSid, GetLengthSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser},
    System::{
        Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    },
};

fn image(process: HANDLE) -> io::Result<Vec<u16>> {
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    if unsafe { QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len) } == 0 {
        return Err(io::Error::last_os_error());
    }
    buf.truncate(len as usize);
    Ok(buf)
}

// TOKEN_USER 内含指向同一缓冲区的指针，必须原地比较，不能把结构移出后再读 SID。
fn user(process: HANDLE, buf: &mut [usize; 32]) -> io::Result<()> {
    let mut handle = ptr::null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut handle) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut len = 0;
    let result = unsafe {
        GetTokenInformation(token.as_raw_handle(), TokenUser, buf.as_mut_ptr().cast(),
            size_of_val(buf) as u32, &mut len)
    };
    if result == 0 { return Err(io::Error::last_os_error()); }
    Ok(())
}

fn session(pid: u32) -> io::Result<u32> {
    let mut id = 0;
    if unsafe { ProcessIdToSessionId(pid, &mut id) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(id)
}

// 名称只用于找到同一登录会话下的同一程序。调试版与安装版各自处理自己的请求。
pub fn instance_name() -> io::Result<String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let process = unsafe { GetCurrentProcess() };
    let mut buf = [0usize; 32];
    user(process, &mut buf)?;
    let mut hash = DefaultHasher::new();
    unsafe {
        let sid = (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize).hash(&mut hash);
    }
    image(process)?.hash(&mut hash);
    Ok(format!("FileSyncNative-{}-{:016x}", session(std::process::id())?, hash.finish()))
}

pub fn check(pipe: &impl AsRawHandle, server: bool) -> io::Result<OwnedHandle> {
    let mut pid = 0;
    let result = unsafe {
        if server {
            GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid)
        } else {
            GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid)
        }
    };
    if result == 0 { return Err(io::Error::last_os_error()); }
    let peer = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if peer.is_null() { return Err(io::Error::last_os_error()); }
    // 保持进程句柄到本次通信结束。GetCurrentProcess 返回伪句柄，无需关闭。
    let peer = unsafe { OwnedHandle::from_raw_handle(peer) };
    let current = unsafe { GetCurrentProcess() };
    if session(pid)? != session(std::process::id())? || image(current)? != image(peer.as_raw_handle())? {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let (mut ours, mut theirs) = ([0usize; 32], [0usize; 32]);
    user(current, &mut ours)?;
    user(peer.as_raw_handle(), &mut theirs)?;
    let same = unsafe {
        EqualSid((*ours.as_ptr().cast::<TOKEN_USER>()).User.Sid,
                 (*theirs.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    };
    if same == 0 { return Err(io::ErrorKind::PermissionDenied.into()); }
    Ok(peer)
}

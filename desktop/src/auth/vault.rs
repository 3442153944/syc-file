//! 仅存本客户端最后一次成功登录的凭据，不读取旧客户端条目。
use super::remember::Saved;
use std::{io, ptr};
use windows_sys::Win32::{
    Foundation::ERROR_NOT_FOUND,
    Security::Credentials::{CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
        CredDeleteW, CredFree, CredReadW, CredWriteW},
};

fn target() -> Vec<u16> {
    "FileSyncNative/LastLogin".encode_utf16().chain([0]).collect()
}

fn absent(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_NOT_FOUND as i32)
}

pub(super) fn read() -> io::Result<Option<Saved>> {
    let mut entry = ptr::null_mut();
    unsafe {
        if CredReadW(target().as_ptr(), CRED_TYPE_GENERIC, 0, &mut entry) == 0 {
            let error = io::Error::last_os_error();
            return if absent(&error) { Ok(None) } else { Err(error) };
        }
        let value = &*entry;
        let result = if value.CredentialBlob.is_null() || value.CredentialBlobSize == 0 {
            Err(io::Error::from(io::ErrorKind::InvalidData))
        } else {
            let bytes = std::slice::from_raw_parts(value.CredentialBlob, value.CredentialBlobSize as usize);
            serde_json::from_slice(bytes).map(Some).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))
        };
        CredFree(entry.cast());
        result
    }
}

pub(super) fn write(saved: &Saved) -> io::Result<()> {
    let mut key = target();
    let mut user: Vec<_> = saved.user.encode_utf16().chain([0]).collect();
    let mut blob = serde_json::to_vec(saved).map_err(io::Error::other)?;
    let entry = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: key.as_mut_ptr(),
        UserName: user.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        CredentialBlob: blob.as_mut_ptr(),
        CredentialBlobSize: blob.len().try_into().map_err(|_| io::ErrorKind::InvalidInput)?,
        ..Default::default()
    };
    if unsafe { CredWriteW(&entry, 0) } == 0 { return Err(io::Error::last_os_error()); }
    Ok(())
}

pub(super) fn clear() -> io::Result<()> {
    if unsafe { CredDeleteW(target().as_ptr(), CRED_TYPE_GENERIC, 0) } != 0 { return Ok(()); }
    let error = io::Error::last_os_error();
    if absent(&error) { Ok(()) } else { Err(error) }
}

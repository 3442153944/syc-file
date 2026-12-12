//! 流式接收器的 C ABI 包装（上传协议 v2）：只做指针/字符串转换与错误码映射。
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::Path;
use std::slice;

use super::file_ops::{ffi_guard, FC_ERR_ARG, FC_OK};
use super::receiver_stream::{self, StreamOutcome};

const HASH_SIZE: usize = 32;

/// 指针返回值的 panic 防护（`ffi_guard` 只适用于 `From<i32>` 的返回类型）。
fn guard_ptr(f: impl FnOnce() -> *mut c_char) -> *mut c_char {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(std::ptr::null_mut())
}

/// C ABI `fc_stream_result`：一次 write/drop/flush 后的进度快照。
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FcStreamResult {
    /// 已覆盖字节数（区间合并后，不重复计数）。
    pub received_bytes: i64,
    /// 1 = 已覆盖 [0,total_size)。
    pub complete: i32,
    /// 1 = dirty 且距上次快照信号 ≥ 快照间隔。
    pub snapshot_ready: i32,
    /// 恒 0。
    pub reserved: i32,
}

impl FcStreamResult {
    fn from_outcome(o: StreamOutcome) -> Self {
        Self {
            received_bytes: o.received_bytes,
            complete: i32::from(o.complete),
            snapshot_ready: i32::from(o.snapshot_ready),
            reserved: 0,
        }
    }
}

unsafe fn cstr<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    CStr::from_ptr(p).to_str().ok()
}

fn optional_cstr<'a>(p: *const c_char) -> Result<Option<&'a str>, i32> {
    if p.is_null() {
        return Ok(None);
    }
    match unsafe { CStr::from_ptr(p) }.to_str() {
        Ok(s) => Ok(Some(s)),
        Err(_) => Err(FC_ERR_ARG),
    }
}

fn bytes<'a>(p: *const u8, len: usize) -> Result<&'a [u8], i32> {
    if len == 0 {
        return Ok(&[]);
    }
    if p.is_null() || len > isize::MAX as usize {
        return Err(FC_ERR_ARG);
    }
    Ok(unsafe { slice::from_raw_parts(p, len) })
}

fn write_out(out: *mut FcStreamResult, o: StreamOutcome) {
    if !out.is_null() {
        unsafe { std::ptr::write(out, FcStreamResult::from_outcome(o)) };
    }
}

fn json_string(text: String) -> *mut c_char {
    CString::new(text)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// 打开/注册流式接收器。`intervals_json` 为 Redis 快照（NULL/空 = 新会话）。
/// 返回 1 = 新建；0 = 已存在（参数一致）；负 = FC_ERR_*。
#[no_mangle]
pub extern "C" fn fc_stream_open(
    upload_id: *const c_char,
    path: *const c_char,
    total_size: u64,
    intervals_json: *const c_char,
    ttl_secs: u64,
) -> i32 {
    ffi_guard(|| {
        let id = match unsafe { cstr(upload_id) } {
            Some(s) => s,
            None => return FC_ERR_ARG,
        };
        let path = match unsafe { cstr(path) } {
            Some(s) if !s.is_empty() => s,
            _ => return FC_ERR_ARG,
        };
        let intervals = match optional_cstr(intervals_json) {
            Ok(v) => v,
            Err(code) => return code,
        };
        match receiver_stream::open(id, Path::new(path), total_size, intervals, ttl_secs) {
            Ok(true) => 1,
            Ok(false) => 0,
            Err(e) => e.code(),
        }
    })
}

/// 1 = 存在；0 = 不存在。
#[no_mangle]
pub extern "C" fn fc_stream_exists(upload_id: *const c_char) -> i32 {
    ffi_guard(|| match unsafe { cstr(upload_id) } {
        Some(id) => i32::from(receiver_stream::exists(id)),
        None => 0,
    })
}

/// 接收一段字节：写盘 + 合并区间 + 更新进度。`out` 可为 NULL。
#[no_mangle]
pub extern "C" fn fc_stream_write(
    upload_id: *const c_char,
    offset: u64,
    data: *const u8,
    len: usize,
    out: *mut FcStreamResult,
) -> i32 {
    ffi_guard(|| {
        let id = match unsafe { cstr(upload_id) } {
            Some(s) => s,
            None => return FC_ERR_ARG,
        };
        let buf = match bytes(data, len) {
            Ok(b) => b,
            Err(code) => return code,
        };
        match receiver_stream::write(id, offset, buf) {
            Ok(o) => {
                write_out(out, o);
                FC_OK
            }
            Err(e) => e.code(),
        }
    })
}

/// 只刷新活动时间/快照信号。
#[no_mangle]
pub extern "C" fn fc_stream_flush(upload_id: *const c_char, out: *mut FcStreamResult) -> i32 {
    ffi_guard(|| {
        let id = match unsafe { cstr(upload_id) } {
            Some(s) => s,
            None => return FC_ERR_ARG,
        };
        match receiver_stream::flush(id) {
            Ok(o) => {
                write_out(out, o);
                FC_OK
            }
            Err(e) => e.code(),
        }
    })
}

/// 已接收字节数；负 = FC_ERR_*。
#[no_mangle]
pub extern "C" fn fc_stream_received(upload_id: *const c_char) -> i64 {
    ffi_guard(|| -> i64 {
        let id = match unsafe { cstr(upload_id) } {
            Some(s) => s,
            None => return FC_ERR_ARG as i64,
        };
        match receiver_stream::received(id) {
            Ok(n) => n as i64,
            Err(e) => e.code() as i64,
        }
    })
}

/// 缺失区间 JSON `[[start,end],...]`；调用方用 `fc_free_string` 释放。
#[no_mangle]
pub extern "C" fn fc_stream_missing_json(upload_id: *const c_char) -> *mut c_char {
    guard_ptr(|| {
        let id = match unsafe { cstr(upload_id) } {
            Some(s) => s,
            None => return std::ptr::null_mut(),
        };
        match receiver_stream::missing(id) {
            Ok(ranges) => {
                let parts: Vec<String> = ranges.iter().map(|(s, e)| format!("[{s},{e}]")).collect();
                json_string(format!("[{}]", parts.join(",")))
            }
            Err(_) => std::ptr::null_mut(),
        }
    })
}

/// 已接收区间 JSON（Redis 快照）；调用方用 `fc_free_string` 释放。
#[no_mangle]
pub extern "C" fn fc_stream_intervals_json(upload_id: *const c_char) -> *mut c_char {
    guard_ptr(|| {
        let id = match unsafe { cstr(upload_id) } {
            Some(s) => s,
            None => return std::ptr::null_mut(),
        };
        match receiver_stream::intervals_json(id) {
            Ok(json) => json_string(json),
            Err(_) => std::ptr::null_mut(),
        }
    })
}

/// 计算磁盘上 `[offset, offset+len)` 的 blake3（修复比对用）。
#[no_mangle]
pub extern "C" fn fc_stream_block_hash(
    upload_id: *const c_char,
    offset: u64,
    len: u64,
    out32: *mut u8,
) -> i32 {
    ffi_guard(|| {
        let id = match unsafe { cstr(upload_id) } {
            Some(s) => s,
            None => return FC_ERR_ARG,
        };
        if out32.is_null() {
            return FC_ERR_ARG;
        }
        match receiver_stream::block_hash(id, offset, len) {
            Ok(hash) => {
                unsafe { slice::from_raw_parts_mut(out32, HASH_SIZE).copy_from_slice(&hash) };
                FC_OK
            }
            Err(e) => e.code(),
        }
    })
}

/// 把区间标记为缺失（块哈希不匹配时调用）。
#[no_mangle]
pub extern "C" fn fc_stream_drop(
    upload_id: *const c_char,
    offset: u64,
    len: u64,
    out: *mut FcStreamResult,
) -> i32 {
    ffi_guard(|| {
        let id = match unsafe { cstr(upload_id) } {
            Some(s) => s,
            None => return FC_ERR_ARG,
        };
        match receiver_stream::drop_range(id, offset, len) {
            Ok(o) => {
                write_out(out, o);
                FC_OK
            }
            Err(e) => e.code(),
        }
    })
}

/// Go 成功写 Redis 快照后调用：清 dirty。
#[no_mangle]
pub extern "C" fn fc_stream_snapshot_ack(upload_id: *const c_char) -> i32 {
    ffi_guard(|| {
        let id = match unsafe { cstr(upload_id) } {
            Some(s) => s,
            None => return FC_ERR_ARG,
        };
        match receiver_stream::snapshot_ack(id) {
            Ok(()) => FC_OK,
            Err(e) => e.code(),
        }
    })
}

/// 校验整文件哈希；不一致返回 FC_ERR_VERIFY（会话保留，供修复重传）。
#[no_mangle]
pub extern "C" fn fc_stream_finalize(
    upload_id: *const c_char,
    expected32: *const u8,
    out_hash32: *mut u8,
) -> i32 {
    ffi_guard(|| {
        let id = match unsafe { cstr(upload_id) } {
            Some(s) => s,
            None => return FC_ERR_ARG,
        };
        if expected32.is_null() || out_hash32.is_null() {
            return FC_ERR_ARG;
        }
        let expected: [u8; HASH_SIZE] =
            match unsafe { slice::from_raw_parts(expected32, HASH_SIZE) }.try_into() {
                Ok(v) => v,
                Err(_) => return FC_ERR_ARG,
            };
        match receiver_stream::finalize(id, &expected) {
            Ok(hash) => {
                unsafe { slice::from_raw_parts_mut(out_hash32, HASH_SIZE).copy_from_slice(&hash) };
                FC_OK
            }
            Err(e) => e.code(),
        }
    })
}

/// 移除接收器（幂等）。
#[no_mangle]
pub extern "C" fn fc_stream_close(upload_id: *const c_char) -> i32 {
    ffi_guard(|| {
        let id = match unsafe { cstr(upload_id) } {
            Some(s) => s,
            None => return FC_ERR_ARG,
        };
        match receiver_stream::close(id) {
            Ok(()) => FC_OK,
            Err(e) => e.code(),
        }
    })
}

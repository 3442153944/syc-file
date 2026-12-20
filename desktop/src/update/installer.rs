//! 只有已经通过本机目标校验的包可以交给系统安装器，不能直接打开网络返回的地址。
use sys_core::client_core::update::{self, Package};

#[cfg(windows)]
pub(super) fn launch(package: &Package, public_key: &str) -> Result<(), String> {
    use std::{fs, os::windows::{ffi::OsStrExt, fs::OpenOptionsExt}, ptr::{null, null_mut}};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let exe = std::env::current_exe().map_err(|_| "无法定位客户端")?;
    let dir = exe.parent().ok_or("安装目录无效")?;
    let expected = format!("filesync-native|slint-nsis|windows|{}", update::target()?.1);
    let installed = fs::read_to_string(dir.join("filesync-native.install")).unwrap_or_default();
    if installed.trim() != expected || exe.file_name().and_then(|v| v.to_str()) != Some("filesync-native.exe") {
        return Err("当前是开发版或便携版，请先用新版安装程序安装，不能覆盖当前目录".into());
    }
    // 复核至启动期间不允许并发写入或替换安装包。用户取消 UAC 时保留原进程和组网。
    let _lock = fs::OpenOptions::new().read(true).share_mode(1).open(package.path())
        .map_err(|_| "安装包已被占用，请重新下载")?;
    update::verify(package, public_key)?;
    let path: Vec<u16> = package.path().as_os_str().encode_wide().chain([0]).collect();
    // NSIS 的 /D= 必须是最后一个参数，目录有空格也不加引号。
    let mut args = std::ffi::OsString::from(format!("/S --wait-pid={} --restart /D=", std::process::id()));
    args.push(dir);
    let params: Vec<u16> = args.encode_wide().chain([0]).collect();
    let result = unsafe {
        ShellExecuteW(null_mut(), windows_sys::core::w!("runas"), path.as_ptr(),
            params.as_ptr(), null(), SW_SHOWNORMAL)
    };
    if result as isize <= 32 {
        return Err(format!("安装程序未启动或已取消授权（系统返回 {}），当前版本继续运行", result as isize));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn launch(package: &Package, public_key: &str) -> Result<(), String> {
    use std::{path::Path, process::Command};
    let installed = Path::new("/usr/bin/filesync-native");
    if std::env::current_exe().ok().as_deref() != Some(installed) {
        return Err("请先通过新版 DEB 安装客户端，不能直接替换开发版本".into());
    }
    update::verify(package, public_key)?;
    let result = Command::new("/usr/bin/pkexec").arg("/usr/bin/dpkg")
        .arg("--install").arg(package.path()).status()
        .map_err(|_| "无法启动 pkexec，请检查系统授权组件")?;
    if !result.success() { return Err("安装已取消或 dpkg 执行失败".into()); }
    Command::new(installed).spawn().map_err(|_| "更新完成，请手动重新启动客户端")?;
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn launch(_: &Package, _: &str) -> Result<(), String> {
    Err("当前平台暂不支持安装".into())
}

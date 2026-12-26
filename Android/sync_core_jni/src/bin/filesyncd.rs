//! 应用显式启动工作进程，访问用户数据前先降权。
#[cfg(target_os = "android")]
fn main() -> std::io::Result<()> {
    use serde_json::{json, Value};
    use std::{
        env, fs,
        io::{self, Read, Write},
        os::{
            fd::AsRawFd,
            unix::net::{UnixListener, UnixStream},
        },
        path::PathBuf,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    use sys_core::client_core::{sync::SyncHost, transfer};
    let mut args = env::args().skip(1);
    let uid: u32 = args.next().unwrap().parse().unwrap();
    let home = PathBuf::from(args.next().unwrap());
    let groups: Vec<u32> = args
        .next()
        .unwrap()
        .split(',')
        .map(|s| s.parse().unwrap())
        .collect();
    let package = args.next().unwrap_or_default();
    let package = if !package.is_empty()
        && package
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
    {
        package
    } else {
        String::new()
    };
    assert!(uid % 100000 >= 10000 && uid % 100000 < 20000);
    if !package.is_empty() {
        // Android 15+ 的 FGS_INTRODUCE_TIME_LIMITS 可针对单个包关闭，消除 dataSync 的 6 小时配额。
        let _ = Command::new("/system/bin/am")
            .args([
                "compat",
                "disable",
                "--no-kill",
                "FGS_INTRODUCE_TIME_LIMITS",
                &package,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let mut notify_fd: libc::c_int = -1;
    if !package.is_empty() {
        let mut fds = [0 as libc::c_int; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return Err(io::Error::last_os_error());
        }
        match unsafe { libc::fork() } {
            -1 => {
                unsafe {
                    libc::close(fds[0]);
                    libc::close(fds[1]);
                }
                return Err(io::Error::last_os_error());
            }
            0 => {
                unsafe { libc::close(fds[0]) };
                notify_fd = fds[1];
            }
            _ => {
                unsafe { libc::close(fds[1]) };
                match unsafe { libc::fork() } {
                    -1 => {
                        unsafe { libc::close(fds[0]) };
                        return Err(io::Error::last_os_error());
                    }
                    0 => {
                        // 权限受限的常驻看护进程：只负责用 root 重新拉起前台通知服务。
                        unsafe { libc::setsid() };
                        let component = format!("{package}/.service.SyncKeepAliveService");
                        let user = (uid / 100000).to_string();
                        let mut byte = [0u8; 1];
                        loop {
                            let n = unsafe { libc::read(fds[0], byte.as_mut_ptr().cast(), 1) };
                            if n == 0 {
                                break;
                            }
                            if n < 0 {
                                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                                    continue;
                                }
                                break;
                            }
                            let _ = Command::new("/system/bin/am")
                                .args([
                                    "start-foreground-service",
                                    "--user",
                                    &user,
                                    "-n",
                                    &component,
                                ])
                                .stdin(Stdio::null())
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .status();
                        }
                        return Ok(());
                    }
                    _ => {
                        unsafe { libc::close(fds[0]) };
                        return Ok(());
                    }
                }
            }
        }
    } else {
        match unsafe { libc::fork() } {
            -1 => return Err(io::Error::last_os_error()),
            0 => {}
            _ => return Ok(()),
        }
    }
    unsafe {
        libc::umask(0o077);
        assert_eq!(libc::setgroups(groups.len(), groups.as_ptr()), 0);
        assert_eq!(libc::setgid(uid), 0);
        assert_eq!(libc::setuid(uid), 0);
        assert_eq!(libc::geteuid(), uid);
        assert_eq!(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), 0);
    }
    unsafe {
        libc::setsid();
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(home.join("worker.lock"))?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Ok(());
    }
    let path = home.join("worker.sock");
    let _ = fs::remove_file(&path);
    let server = UnixListener::bind(&path)?;
    server.set_nonblocking(true)?;
    let mut host = SyncHost::default();
    // 只有在原宿主交还执行权后才恢复队列。监听成功本身不能触发第二个写入者。
    let mut wifi_until: Option<Instant> = None;
    let mut running = false;
    let mut attached = false;
    let mut client_pid: libc::pid_t = 0;
    let mut client_lost = false;
    let mut last_restart: Option<Instant> = None;
    let startup = Instant::now();
    let exe = env::current_exe()?;
    let read = |s: &mut UnixStream| -> io::Result<(Value, libc::pid_t)> {
        let mut peer: libc::ucred = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of_val(&peer) as libc::socklen_t;
        if unsafe {
            libc::getsockopt(
                s.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut peer as *mut libc::ucred).cast(),
                &mut len,
            )
        } != 0
            || peer.uid != uid
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        s.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut header = [0; 4];
        s.read_exact(&mut header)?;
        let n = u32::from_be_bytes(header);
        if n > 524288 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut data = vec![0; n as usize];
        s.read_exact(&mut data)?;
        Ok((serde_json::from_slice(&data)?, peer.pid))
    };
    let client_alive = |pid: libc::pid_t| -> bool {
        if pid <= 0 {
            return false;
        }
        fs::read(format!("/proc/{pid}/cmdline"))
            .map(|bytes| bytes.windows(12).any(|part| part == b":client_core"))
            .unwrap_or(false)
    };
    let heartbeat = home.parent().map(|dir| dir.join("sync_keepalive.heartbeat"));
    let heartbeat_fresh = || -> bool {
        let Some(path) = heartbeat.as_ref() else { return true };
        let Ok(text) = fs::read_to_string(path) else { return true };
        let Ok(written) = text.trim().parse::<i64>() else { return true };
        let mut now: libc::timespec = unsafe { std::mem::zeroed() };
        if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) } != 0 {
            return true;
        }
        let now_ms = now.tv_sec as i64 * 1000 + now.tv_nsec as i64 / 1_000_000;
        now_ms >= written && now_ms - written <= 10_000
    };
    while exe.exists() && path.exists() {
        if client_pid != 0 && !client_alive(client_pid) {
            client_pid = 0;
            client_lost = true;
        }
        let heartbeat_stale = client_pid != 0 && !heartbeat_fresh();
        if (client_lost || heartbeat_stale)
            && notify_fd >= 0
            && last_restart
                .map_or(true, |at| at.elapsed() >= Duration::from_secs(5))
        {
            last_restart = Some(Instant::now());
            let active = host
                .command(home.clone(), json!({"op":"plan"}))
                .ok()
                .and_then(|plan| plan.get("active").and_then(Value::as_bool))
                .unwrap_or(false);
            if active {
                let _ = unsafe { libc::write(notify_fd, b"S".as_ptr().cast(), 1) };
            }
        }
        // Wi-Fi 授权过期只停止受限同步，不能中断用户单独提交的快传。
        if wifi_until.is_some_and(|d| Instant::now() >= d) {
            host = SyncHost::default();
            running = false;
            wifi_until = None;
        }
        if !attached && startup.elapsed() > Duration::from_secs(45) {
            break;
        }
        let mut poll = libc::pollfd {
            fd: server.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        if unsafe { libc::poll(&mut poll, 1, 250) } <= 0 {
            continue;
        }
        let Ok((mut stream, _)) = server.accept() else {
            continue;
        };
        let Ok((input, peer_pid)) = read(&mut stream) else {
            continue;
        };
        client_pid = peer_pid;
        client_lost = false;
        // 所有业务命令固定使用本次启动绑定的私有目录，忽略客户端传来的存储路径。
        let op = input["op"].as_str().unwrap_or_default().to_owned();
        let stop = op == "shutdown";
        let reply = |mut stream: UnixStream, mut out: Value| {
            if !out.is_object() {
                out = json!({"error":"无效的后台响应"});
            }
            out["daemon_pid"] = json!(std::process::id());
            let data = out.to_string();
            let _ = stream
                .write_all(&(data.len() as u32).to_be_bytes())
                .and_then(|_| stream.write_all(data.as_bytes()));
        };
        let out = if op == "ping" {
            json!({"running":running,"attached":attached,"protocol":2})
        } else if stop {
            json!({"stopped":true})
        } else if op == "attach" {
            if attached {
                json!({"ok":true})
            } else {
                match transfer::command(&home, json!({"op":"transfer_restore"})) {
                    Ok(_) => {
                        attached = true;
                        json!({"ok":true})
                    }
                    Err(e) => json!({"error":e}),
                }
            }
        } else if !attached {
            json!({"error":"独立服务尚未接管"})
        } else if op == "quick_list" || op == "quick_revoke" {
            // 快传管理可能等待网络，不阻塞同步心跳或通知查询。
            let dir = home.clone();
            std::thread::spawn(move || {
                reply(
                    stream,
                    transfer::command(&dir, input).unwrap_or_else(|e| json!({"error":e})),
                )
            });
            continue;
        } else if op.starts_with("transfer_")
            && !matches!(op.as_str(), "transfer_shutdown" | "transfer_release")
        {
            transfer::command(&home, input).unwrap_or_else(|e| json!({"error":e}))
        } else {
            let wifi = input["wifi_only"] == true;
            let configured = op == "recover" || (input.get("config").is_some() && op != "ws_poll");
            match host.command(home.clone(), input) {
                Ok(value) => {
                    if op == "stop" {
                        running = false;
                        wifi_until = None;
                    } else if configured {
                        running = true;
                        wifi_until = wifi.then(|| Instant::now() + Duration::from_secs(15));
                    }
                    value
                }
                Err(e) => json!({"error":e}),
            }
        };
        reply(stream, out);
        if stop {
            break;
        }
    }
    drop(host);
    if attached {
        let _ = transfer::command(&home, json!({"op":"transfer_release"}));
    }
    let _ = fs::remove_file(path);
    Ok(())
}
#[cfg(not(target_os = "android"))]
fn main() {}

use super::*;
use netstat2::{AddressFamilyFlags, ProtocolFlags, ProtocolSocketInfo, TcpState};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

fn unavailable() -> HostError {
    HostError::new("TARGET_UNAVAILABLE", "目标进程已退出或无法读取")
}
pub(super) fn validate(reference: &Reference) -> HostResult<()> {
    super::unix_birth(std::env::consts::OS, reference.pid, &reference.started_at)
}

#[cfg(target_os = "linux")]
fn identity(pid: u32) -> HostResult<(String, u32)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).map_err(|_| unavailable())?;
    // comm 可以含空格与右括号；后续固定字段从最后一个右括号开始。
    let ticks = super::linux_ticks(&stat)?;
    let status =
        std::fs::read_to_string(format!("/proc/{pid}/status")).map_err(|_| unavailable())?;
    let uid = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .and_then(|value| value.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u32>().ok())
        .ok_or_else(unavailable)?;
    let boot =
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id").map_err(|_| unavailable())?;
    Ok((format!("linux-proc:{}:{ticks}", boot.trim()), uid))
}

#[cfg(target_os = "macos")]
fn identity(pid: u32) -> HostResult<(String, u32)> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    let read = unsafe {
        libc::proc_pidinfo(
            pid as i32,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if read != size {
        return Err(unavailable());
    }
    let info = unsafe { info.assume_init() };
    if info.pbi_pid != pid || info.pbi_status == 5 {
        return Err(unavailable());
    }
    Ok((
        format!(
            "macos-proc:{}:{}",
            info.pbi_start_tvsec, info.pbi_start_tvusec
        ),
        info.pbi_uid,
    ))
}
fn system() -> System {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_exe(UpdateKind::Always)
            .with_memory(UpdateKind::Always),
    );
    system
}
fn protected(system: &System) -> HashSet<u32> {
    let mut protected = HashSet::from([0, 1, std::process::id()]);
    loop {
        let previous = protected.len();
        for (pid, process) in system.processes() {
            if process
                .parent()
                .is_some_and(|parent| parent.as_u32() > 1 && protected.contains(&parent.as_u32()))
            {
                protected.insert(pid.as_u32());
            }
        }
        if protected.len() == previous {
            return protected;
        }
    }
}
pub(super) fn list(query: Query) -> HostResult<Value> {
    let system = system();
    let protected = protected(&system);
    let sockets = netstat2::get_sockets_info(
        AddressFamilyFlags::IPV4 | AddressFamilyFlags::IPV6,
        ProtocolFlags::TCP | ProtocolFlags::UDP,
    );
    let ports_available = sockets.is_ok();
    if !ports_available && query.port.is_some() {
        return Err(HostError::new(
            "IO_ERROR",
            "无法读取端口所属进程，请检查系统权限",
        ));
    }
    let mut ports: HashMap<u32, Vec<Value>> = HashMap::new();
    for socket in sockets.unwrap_or_default() {
        let (protocol, address, port) = match socket.protocol_socket_info {
            ProtocolSocketInfo::Tcp(socket) if socket.state == TcpState::Listen => {
                ("tcp", socket.local_addr, socket.local_port)
            }
            ProtocolSocketInfo::Udp(socket) => ("udp", socket.local_addr, socket.local_port),
            _ => continue,
        };
        for pid in socket.associated_pids {
            ports
                .entry(pid)
                .or_default()
                .push(json!({"port":port,"protocol":protocol,"address":address.to_string()}));
        }
    }
    let name_filter = query.name.unwrap_or_default().to_lowercase();
    let mut result = Vec::new();
    for (pid, process) in system.processes() {
        let pid = pid.as_u32();
        let name = process.name().to_string_lossy();
        if !name.to_lowercase().contains(&name_filter) {
            continue;
        }
        let Ok((started_at, uid)) = identity(pid) else {
            continue;
        };
        let mut entries = ports.remove(&pid).unwrap_or_default();
        entries.sort_by(|a, b| {
            (
                a["port"].as_u64(),
                a["protocol"].as_str(),
                a["address"].as_str(),
            )
                .cmp(&(
                    b["port"].as_u64(),
                    b["protocol"].as_str(),
                    b["address"].as_str(),
                ))
        });
        entries.dedup();
        if query.port.is_some_and(|port| {
            !entries
                .iter()
                .any(|entry| entry["port"].as_u64() == Some(u64::from(port)))
        }) {
            continue;
        }
        result.push(json!({"pid":pid,"startedAt":started_at,"name":name,"executableName":process.exe().and_then(|path| path.file_name()).map(|name| name.to_string_lossy()).unwrap_or_else(||name.clone()),"memoryBytes":process.memory(),"ports":entries,"portsAvailable":ports_available,"terminationAllowed": uid != 0 && uid == unsafe {libc::geteuid()} && !protected.contains(&pid)}));
    }
    result.sort_by_key(|entry| entry["pid"].as_u64());
    Ok(json!(result))
}
pub(super) fn icon_path(reference: &Reference) -> HostResult<PathBuf> {
    validate(reference)?;
    let system = system();
    let path = system
        .process(Pid::from_u32(reference.pid))
        .and_then(|process| process.exe())
        .ok_or_else(unavailable)?
        .to_path_buf();
    check(reference)?;
    Ok(path)
}
fn check(reference: &Reference) -> HostResult<u32> {
    let (started_at, uid) = identity(reference.pid)?;
    if started_at != reference.started_at {
        return Err(HostError::new("TARGET_CHANGED", "PID 已被其他进程复用"));
    }
    Ok(uid)
}
fn denied(reference: &Reference, mode: &str, reason: &str) -> Value {
    let signal = if mode == "force" { 9 } else { 15 };
    let script = if cfg!(target_os = "linux") {
        r#"import os,sys; p=int(sys.argv[1]); b=open("/proc/sys/kernel/random/boot_id").read().strip(); t=open("/proc/%d/stat"%p).read().rsplit(")",1)[1].split()[19]; assert "linux-proc:%s:%s"%(b,t)==sys.argv[2], "Target changed"; os.kill(p,int(sys.argv[3]))"#
    } else {
        r#"import ctypes,struct,os,sys; p=int(sys.argv[1]); b=ctypes.create_string_buffer(136); l=ctypes.CDLL("/usr/lib/libproc.dylib"); assert l.proc_pidinfo(p,3,0,b,136)==136, "Target unavailable"; s,u=struct.unpack_from("=QQ",b.raw,120); assert "macos-proc:%d:%d"%(s,u)==sys.argv[2], "Target changed"; os.kill(p,int(sys.argv[3]))"#
    };
    json!({"terminated":false,"reason":reason,"manualCommand":format!("python3 -c '{script}' {} '{}' {signal}",reference.pid,reference.started_at),"shell":"posix"})
}
pub(super) async fn terminate(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
    reference: Reference,
    mode: &str,
) -> HostResult<Value> {
    validate(&reference)?;
    let app_handle = app.clone();
    let session_id = session.id.clone();
    let request_copy = request.clone();
    let target = Reference {
        pid: reference.pid,
        started_at: reference.started_at.clone(),
    };
    let force = mode == "force";
    let sent = tauri::async_runtime::spawn_blocking(move || {
        let system = system();
        bridge::ensure_active(&app_handle, &session_id, &request_copy)?;
        let uid = check(&target)?;
        if uid == 0 || uid != unsafe { libc::geteuid() } || protected(&system).contains(&target.pid)
        {
            return Ok(false);
        }
        signal(&target, force, || {
            bridge::ensure_active(&app_handle, &session_id, &request_copy)
        })
    })
    .await
    .map_err(|_| HostError::new("IO_ERROR", "进程结束任务异常"))??;
    if !sent {
        return Ok(denied(
            &reference,
            mode,
            "目标受保护、系统拒绝结束或缺少按身份发送信号的接口，请核对目标后手动处理（命令需要 Python 3）",
        ));
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        bridge::ensure_active(app, &session.id, request)?;
        let pid = reference.pid;
        let current = tauri::async_runtime::spawn_blocking(move || identity(pid))
            .await
            .map_err(|_| unavailable())?;
        match current {
            Ok((birth, _)) if birth != reference.started_at => {
                return Ok(json!({"terminated":true}));
            }
            Ok(_) => {}
            Err(_) => {
                let absent = unsafe { libc::kill(reference.pid as i32, 0) } != 0
                    && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
                return if absent {
                    Ok(json!({"terminated":true}))
                } else {
                    Ok(denied(
                        &reference,
                        mode,
                        "无法确认进程是否退出，请核对目标后手动处理（命令需要 Python 3）",
                    ))
                };
            }
        }
        if Instant::now() >= deadline {
            return Ok(denied(
                &reference,
                mode,
                "目标未在三秒内退出，请核对目标后手动处理（命令需要 Python 3）",
            ));
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}
#[cfg(target_os = "linux")]
fn signal(
    reference: &Reference,
    force: bool,
    active: impl Fn() -> HostResult<()>,
) -> HostResult<bool> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, reference.pid as i32, 0) };
    if fd < 0 {
        return Ok(false);
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    // 打开内核进程句柄后再次比对出生信息，信号由 pidfd 发送，不跟随后续 PID 复用。
    check(reference)?;
    active()?;
    Ok(unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            fd.as_raw_fd(),
            if force { libc::SIGKILL } else { libc::SIGTERM },
            std::ptr::null::<libc::siginfo_t>(),
            0,
        )
    } == 0)
}
#[cfg(target_os = "macos")]
fn signal(
    reference: &Reference,
    force: bool,
    active: impl Fn() -> HostResult<()>,
) -> HostResult<bool> {
    #[repr(C)]
    struct AuditToken {
        val: [u32; 8],
    }
    unsafe extern "C" {
        static mach_task_self_: libc::mach_port_t;
        fn task_name_for_pid(
            task: libc::mach_port_t,
            pid: libc::pid_t,
            name: *mut libc::mach_port_t,
        ) -> libc::kern_return_t;
        fn mach_port_deallocate(
            task: libc::mach_port_t,
            name: libc::mach_port_t,
        ) -> libc::kern_return_t;
    }
    type Signal = unsafe extern "C" fn(*mut AuditToken, libc::c_int) -> libc::c_int;
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    // 较新系统可按不随 PID 复用的 audit token 发信号；动态查询保留 macOS 14 兼容性。
    let function =
        unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"proc_signal_with_audittoken".as_ptr()) };
    if !function.is_null() {
        // mach_task_self() 是 SDK 中读取该导出变量的宏。
        let task = unsafe { mach_task_self_ };
        let mut name = 0;
        if unsafe { task_name_for_pid(task, reference.pid as i32, &mut name) } != 0 || name == 0 {
            return Ok(false);
        }
        let mut token = AuditToken { val: [0; 8] };
        let mut count = 8;
        // SDK 的 TASK_AUDIT_TOKEN=15；仅请求 name port，不请求调试或控制权限。
        let result = unsafe {
            libc::task_info(name, 15, (&mut token as *mut AuditToken).cast(), &mut count)
        };
        unsafe { mach_port_deallocate(task, name) };
        if result != 0 || count != 8 {
            return Ok(false);
        }
        active()?;
        check(reference)?;
        let send: Signal = unsafe { std::mem::transmute(function) };
        return Ok(unsafe { send(&mut token, signal) } == 0);
    }
    // 缺少按身份发送信号的接口时，保留手动反馈，不按可能已复用的 PID 发送。
    active()?;
    check(reference)?;
    Ok(false)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::{os::unix::process::ExitStatusExt, process::Command};

    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn native_signals_reject_stale_birth_and_revoked_call_before_terminating() {
        for force in [false, true] {
            let mut child = Child(Command::new("/bin/sleep").arg("30").spawn().unwrap());
            let reference = Reference {
                pid: child.0.id(),
                started_at: identity(child.0.id()).unwrap().0,
            };
            let stale = Reference {
                pid: reference.pid,
                started_at: "macos-proc:1:0".into(),
            };
            assert_eq!(
                signal(&stale, force, || Ok(())).unwrap_err().code,
                "TARGET_CHANGED"
            );
            assert_eq!(
                signal(&reference, force, || Err(HostError::new(
                    "INACTIVE", "revoked"
                )))
                .unwrap_err()
                .code,
                "INACTIVE"
            );
            assert!(child.0.try_wait().unwrap().is_none());
            let sent = signal(&reference, force, || Ok(())).unwrap();
            if unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"proc_signal_with_audittoken".as_ptr()) }
                .is_null()
            {
                assert!(!sent);
                assert!(child.0.try_wait().unwrap().is_none());
                continue;
            }
            assert!(sent);
            assert_eq!(
                child.0.wait().unwrap().signal(),
                Some(if force { libc::SIGKILL } else { libc::SIGTERM })
            );
        }
    }
}

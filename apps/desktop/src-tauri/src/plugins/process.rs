use super::{bridge, sessions::Session};
use crate::error::{HostError, HostResult};
use serde::Deserialize;
use serde_json::Value;
use tauri::AppHandle;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    name: Option<String>,
    port: Option<u16>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reference {
    pid: u32,
    started_at: String,
}
#[cfg(windows)]
impl Reference {
    fn birth(&self) -> HostResult<u64> {
        self.started_at
            .strip_prefix("windows-filetime:")
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| *value != 0 && self.started_at == format!("windows-filetime:{value}"))
            .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "进程出生标识无效"))
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn unix_birth(platform: &str, pid: u32, reference: &str) -> HostResult<()> {
    let valid = pid != 0
        && pid <= i32::MAX as u32
        && match platform {
            "linux" => reference
                .strip_prefix("linux-proc:")
                .and_then(|value| value.split_once(':'))
                .is_some_and(|(boot, ticks)| {
                    uuid::Uuid::parse_str(boot).is_ok_and(|id| id.to_string() == boot)
                        && ticks
                            .parse::<u64>()
                            .is_ok_and(|value| value > 0 && value.to_string() == ticks)
                }),
            "macos" => reference
                .strip_prefix("macos-proc:")
                .and_then(|value| value.split_once(':'))
                .is_some_and(|(sec, micro)| {
                    sec.parse::<u64>()
                        .is_ok_and(|value| value > 0 && value.to_string() == sec)
                        && micro
                            .parse::<u64>()
                            .is_ok_and(|value| value < 1_000_000 && value.to_string() == micro)
                }),
            _ => false,
        };
    if valid {
        Ok(())
    } else {
        Err(HostError::new("INVALID_ARGUMENT", "进程出生标识无效"))
    }
}

#[cfg(any(target_os = "linux", test))]
fn linux_ticks(stat: &str) -> HostResult<u64> {
    let unavailable = || HostError::new("TARGET_UNAVAILABLE", "目标进程已退出或无法读取");
    let fields: Vec<_> = stat
        .rsplit_once(')')
        .ok_or_else(unavailable)?
        .1
        .split_whitespace()
        .collect();
    if fields
        .first()
        .is_some_and(|state| matches!(*state, "Z" | "X"))
    {
        return Err(unavailable());
    }
    fields
        .get(19)
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or_else(unavailable)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "process/unix.rs"]
mod unix;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use unix as native;
#[cfg(windows)]
use windows as native;

#[cfg(windows)]
mod windows {
    use super::*;
    use serde::Serialize;
    use serde_json::json;
    use std::{
        collections::{HashMap, HashSet},
        net::{Ipv4Addr, Ipv6Addr},
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::*,
        NetworkManagement::IpHelper::*,
        Networking::WinSock::{AF_INET, AF_INET6},
        System::{Diagnostics::ToolHelp::*, ProcessStatus::*, Threading::*},
        UI::WindowsAndMessaging::*,
    };

    struct Handle(HANDLE);
    // Windows 内核句柄允许跨线程使用；此 guard 唯一持有并且仅关闭一次。
    unsafe impl Send for Handle {}
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }
    fn open(pid: u32, force: bool) -> Option<Handle> {
        let access = PROCESS_QUERY_LIMITED_INFORMATION
            | PROCESS_SYNCHRONIZE
            | if force { PROCESS_TERMINATE } else { 0 };
        // 内存计数需要 VM_READ；权限不足时退回基础权限，至少保留进程名与结束入口。
        let handle = unsafe { OpenProcess(access | PROCESS_VM_READ, 0, pid) };
        let handle = if handle.is_null() {
            unsafe { OpenProcess(access, 0, pid) }
        } else {
            handle
        };
        (!handle.is_null()).then_some(Handle(handle))
    }
    fn memory(handle: &Handle) -> Option<u64> {
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        (unsafe { GetProcessMemoryInfo(handle.0, &mut counters, counters.cb) } != 0)
            .then_some(counters.WorkingSetSize as u64)
    }
    fn birth(handle: &Handle) -> HostResult<u64> {
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if unsafe { GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user) }
            == 0
        {
            return Err(HostError::new(
                "OS_PERMISSION_DENIED",
                "无法复核进程出生标识",
            ));
        }
        Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }
    pub(super) fn active_birth(pid: u32) -> HostResult<u64> {
        let handle = open(pid, false)
            .ok_or_else(|| HostError::new("TARGET_UNAVAILABLE", "无法复核目标进程"))?;
        let value = birth(&handle)?;
        if unsafe { WaitForSingleObject(handle.0, 0) } != WAIT_TIMEOUT {
            return Err(HostError::new("TARGET_UNAVAILABLE", "目标进程已退出"));
        }
        Ok(value)
    }
    fn executable(handle: &Handle) -> Option<String> {
        let mut path = vec![0u16; 32768];
        let mut length = path.len() as u32;
        if unsafe { QueryFullProcessImageNameW(handle.0, 0, path.as_mut_ptr(), &mut length) } == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&path[..length as usize]);
        std::path::Path::new(&path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }
    pub(super) fn icon_path(reference: &Reference) -> HostResult<std::path::PathBuf> {
        let handle = open(reference.pid, false)
            .ok_or_else(|| HostError::new("TARGET_UNAVAILABLE", "无法读取目标进程图标来源"))?;
        if birth(&handle)? != reference.birth()?
            || unsafe { WaitForSingleObject(handle.0, 0) } != WAIT_TIMEOUT
        {
            return Err(HostError::new(
                "TARGET_CHANGED",
                "进程已退出或出生标识已改变",
            ));
        }
        let mut path = vec![0u16; 32768];
        let mut length = path.len() as u32;
        if unsafe { QueryFullProcessImageNameW(handle.0, 0, path.as_mut_ptr(), &mut length) } == 0 {
            return Err(HostError::new(
                "OS_PERMISSION_DENIED",
                "系统拒绝读取进程图标来源",
            ));
        }
        Ok(std::path::PathBuf::from(String::from_utf16_lossy(
            &path[..length as usize],
        )))
    }
    fn processes() -> HostResult<Vec<(u32, u32, String)>> {
        let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if handle == INVALID_HANDLE_VALUE {
            return Err(HostError::new("IO_ERROR", "无法读取系统进程快照"));
        }
        let handle = Handle(handle);
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut result = Vec::new();
        let mut found = unsafe { Process32FirstW(handle.0, &mut entry) };
        while found != 0 {
            let length = entry
                .szExeFile
                .iter()
                .position(|value| *value == 0)
                .unwrap_or(entry.szExeFile.len());
            result.push((
                entry.th32ProcessID,
                entry.th32ParentProcessID,
                String::from_utf16_lossy(&entry.szExeFile[..length]),
            ));
            if result.len() > 32768 {
                return Err(HostError::new("QUOTA_EXCEEDED", "系统进程快照超过限额"));
            }
            found = unsafe { Process32NextW(handle.0, &mut entry) };
        }
        if unsafe { GetLastError() } != ERROR_NO_MORE_FILES {
            return Err(HostError::new("IO_ERROR", "系统进程快照读取不完整"));
        }
        Ok(result)
    }
    fn protected(processes: &[(u32, u32, String)]) -> HashSet<u32> {
        let mut result = HashSet::from([0, 4, std::process::id()]);
        loop {
            let previous = result.len();
            for (pid, parent, _) in processes {
                if result.contains(parent) && *parent != 0 && *parent != 4 {
                    result.insert(*pid);
                }
            }
            if previous == result.len() {
                return result;
            }
        }
    }
    #[derive(Clone, PartialEq, Eq, Serialize)]
    struct Port {
        port: u16,
        protocol: &'static str,
        address: String,
    }
    fn rows<T: Copy>(query: impl Fn(*mut std::ffi::c_void, &mut u32) -> u32) -> HostResult<Vec<T>> {
        let mut size = 4096_u32;
        for _ in 0..4 {
            if size > 8 * 1024 * 1024 {
                return Err(HostError::new("QUOTA_EXCEEDED", "系统端口快照超过限额"));
            }
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            let result = query(buffer.as_mut_ptr().cast(), &mut size);
            if result == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if result != 0 {
                return Err(HostError::new("IO_ERROR", "无法读取系统端口快照"));
            }
            let count = unsafe { *buffer.as_ptr().cast::<u32>() } as usize;
            let available = (size as usize).min(buffer.len() * 8);
            if available < 4 || count > (available - 4) / std::mem::size_of::<T>() {
                return Err(HostError::new("IO_ERROR", "系统端口快照长度无效"));
            }
            // Windows OWNER_PID 表由 DWORD 数量及对齐到 4 字节的行组成；复制后释放缓冲区。
            let first = unsafe { buffer.as_ptr().cast::<u8>().add(4).cast::<T>() };
            return Ok((0..count)
                .map(|index| unsafe { first.add(index).read_unaligned() })
                .collect());
        }
        Err(HostError::new("IO_ERROR", "系统端口快照持续变化，请重试"))
    }
    fn ports() -> (HashMap<u32, Vec<Port>>, bool) {
        let mut ports: HashMap<u32, Vec<Port>> = HashMap::new();
        let mut available = true;
        macro_rules! collect {
            ($row:ty, $api:ident, $family:expr, $class:expr, $protocol:expr, $ip:expr) => {
                match rows::<$row>(|buffer, size| unsafe {
                    $api(buffer, size, 0, u32::from($family), $class, 0)
                }) {
                    Ok(rows) => {
                        for row in rows {
                            let port = Port {
                                port: u16::from_be(row.dwLocalPort as u16),
                                protocol: $protocol,
                                address: ($ip)(&row),
                            };
                            let entries = ports.entry(row.dwOwningPid).or_default();
                            if port.port != 0 {
                                entries.push(port);
                            }
                        }
                    }
                    Err(_) => available = false,
                }
            };
        }
        collect!(
            MIB_TCPROW_OWNER_PID,
            GetExtendedTcpTable,
            AF_INET,
            TCP_TABLE_OWNER_PID_ALL,
            "tcp",
            |row: &MIB_TCPROW_OWNER_PID| Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string()
        );
        collect!(
            MIB_TCP6ROW_OWNER_PID,
            GetExtendedTcpTable,
            AF_INET6,
            TCP_TABLE_OWNER_PID_ALL,
            "tcp",
            |row: &MIB_TCP6ROW_OWNER_PID| ipv6(row.ucLocalAddr, row.dwLocalScopeId)
        );
        collect!(
            MIB_UDPROW_OWNER_PID,
            GetExtendedUdpTable,
            AF_INET,
            UDP_TABLE_OWNER_PID,
            "udp",
            |row: &MIB_UDPROW_OWNER_PID| Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string()
        );
        collect!(
            MIB_UDP6ROW_OWNER_PID,
            GetExtendedUdpTable,
            AF_INET6,
            UDP_TABLE_OWNER_PID,
            "udp",
            |row: &MIB_UDP6ROW_OWNER_PID| ipv6(row.ucLocalAddr, row.dwLocalScopeId)
        );
        (ports, available)
    }
    fn ipv6(bytes: [u8; 16], zone: u32) -> String {
        let ip = Ipv6Addr::from(bytes);
        if ip.is_unicast_link_local() && zone != 0 {
            format!("{ip}%{zone}")
        } else {
            ip.to_string()
        }
    }
    pub fn list(query: Query) -> HostResult<Value> {
        let processes = processes()?;
        let protected = protected(&processes);
        // 持有原进程句柄，避免读取端口期间 PID 被复用后拼接到新进程。
        let inspected: Vec<_> = processes
            .into_iter()
            .filter_map(|(pid, _, _)| {
                let handle = open(pid, false)?;
                let created = birth(&handle).ok()?;
                let executable = executable(&handle)?;
                let memory = memory(&handle);
                Some((pid, handle, created, executable, memory))
            })
            .collect();
        let (mut ports, ports_available) = ports();
        if query.port.is_some() && !ports_available {
            return Err(HostError::new("IO_ERROR", "端口快照不完整，无法按端口筛选"));
        }
        let name = query.name.unwrap_or_default().to_lowercase();
        let mut result = Vec::new();
        for (pid, handle, created, executable, memory) in inspected {
            if !executable.to_lowercase().contains(&name) {
                continue;
            }
            if unsafe { WaitForSingleObject(handle.0, 0) } != WAIT_TIMEOUT {
                continue;
            }
            let mut entries = ports.remove(&pid).unwrap_or_default();
            entries.sort_by(|a, b| {
                (a.port, a.protocol, &a.address).cmp(&(b.port, b.protocol, &b.address))
            });
            entries.dedup();
            if query
                .port
                .is_some_and(|port| !entries.iter().any(|entry| entry.port == port))
            {
                continue;
            }
            result.push(json!({"pid":pid,"startedAt":format!("windows-filetime:{created}"),"name":executable.strip_suffix(".exe").unwrap_or(&executable),"executableName":executable,"memoryBytes":memory,"ports":entries,"portsAvailable":ports_available,"terminationAllowed":!protected.contains(&pid) && open(pid,true).is_some()}));
        }
        result.sort_by_key(|entry| entry["pid"].as_u64());
        Ok(json!(result))
    }
    fn denied(reference: &Reference, mode: &str, reason: &str) -> Value {
        let force = if mode == "force" { " -Force" } else { "" };
        let birth = reference.birth().unwrap();
        json!({"terminated":false,"reason":reason,"manualCommand":format!("$p = Get-Process -Id {} -ErrorAction Stop; if ($p.StartTime.ToUniversalTime().ToFileTimeUtc() -ne {birth}) {{ throw 'Target changed' }}; Stop-Process -Id $p.Id{force}",reference.pid),"shell":"powershell"})
    }
    struct Windows {
        pid: u32,
        handles: Vec<HWND>,
    }
    unsafe extern "system" fn collect_window(window: HWND, data: LPARAM) -> i32 {
        let windows = unsafe { &mut *(data as *mut Windows) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, &mut pid) };
        if pid == windows.pid && unsafe { IsWindowVisible(window) } != 0 {
            windows.handles.push(window);
        }
        1
    }
    pub async fn terminate(
        app: &AppHandle,
        session: &Session,
        request: &bridge::Request,
        reference: Reference,
        mode: &str,
    ) -> HostResult<Value> {
        let expected = reference.birth()?;
        let processes = tauri::async_runtime::spawn_blocking(processes)
            .await
            .map_err(|_| HostError::new("IO_ERROR", "进程查询失败"))??;
        bridge::ensure_active(app, &session.id, request)?;
        let Some(handle) = open(reference.pid, mode == "force") else {
            if !processes.iter().any(|(pid, _, _)| *pid == reference.pid) {
                return Err(HostError::new("TARGET_UNAVAILABLE", "目标进程已退出"));
            }
            return Ok(denied(&reference, mode, "操作系统拒绝访问目标进程"));
        };
        if birth(&handle)? != expected {
            return Err(HostError::new("TARGET_CHANGED", "PID 已被其他进程复用"));
        }
        if protected(&processes).contains(&reference.pid) {
            return Ok(denied(
                &reference,
                mode,
                "系统进程和 Sol 自身进程不能由插件结束",
            ));
        }
        if unsafe { WaitForSingleObject(handle.0, 0) } == WAIT_OBJECT_0 {
            return Err(HostError::new("TARGET_UNAVAILABLE", "目标进程已退出"));
        }
        bridge::ensure_active(app, &session.id, request)?;
        if mode == "force" {
            if unsafe { TerminateProcess(handle.0, 1) } == 0 {
                return Ok(denied(&reference, mode, "操作系统拒绝强制结束目标进程"));
            }
        } else {
            let mut windows = Windows {
                pid: reference.pid,
                handles: Vec::new(),
            };
            if unsafe {
                EnumWindows(
                    Some(collect_window),
                    (&mut windows as *mut Windows) as LPARAM,
                )
            } == 0
            {
                return Ok(denied(&reference, mode, "无法读取目标窗口"));
            }
            let mut sent = false;
            for window in windows.handles {
                bridge::ensure_active(app, &session.id, request)?;
                let mut pid = 0;
                unsafe { GetWindowThreadProcessId(window, &mut pid) };
                if pid == reference.pid {
                    sent |= unsafe { PostMessageW(window, WM_CLOSE, 0, 0) } != 0;
                }
            }
            if !sent {
                return Ok(denied(
                    &reference,
                    mode,
                    "目标没有可正常关闭的窗口，请选择强制结束或手动结束",
                ));
            }
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            bridge::ensure_active(app, &session.id, request)?;
            match unsafe { WaitForSingleObject(handle.0, 0) } {
                WAIT_OBJECT_0 => return Ok(json!({"terminated":true})),
                WAIT_TIMEOUT if Instant::now() < deadline => {}
                _ => return Ok(denied(&reference, mode, "目标未在三秒内退出，请手动处理")),
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    if request.method == "process.list" {
        let query: Query = serde_json::from_value(request.params["query"].clone())
            .map_err(|_| HostError::new("INVALID_ARGUMENT", "ProcessQuery 无效"))?;
        if query.port == Some(0)
            || query
                .name
                .as_ref()
                .is_some_and(|name| name.len() > 256 || name.contains('\0'))
        {
            return Err(HostError::new("INVALID_ARGUMENT", "进程名称或端口无效"));
        }
        {
            let result = tauri::async_runtime::spawn_blocking(move || native::list(query))
                .await
                .map_err(|_| HostError::new("IO_ERROR", "进程查询失败"))??;
            bridge::ensure_active(app, &session.id, request)?;
            Ok(result)
        }
    } else {
        let reference: Reference = serde_json::from_value(request.params["process"].clone())
            .map_err(|_| HostError::new("INVALID_ARGUMENT", "ProcessRef 无效"))?;
        #[cfg(windows)]
        reference.birth()?;
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        native::validate(&reference)?;
        let mode = request.params["mode"]
            .as_str()
            .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "缺少进程结束模式"))?;
        if !matches!(mode, "graceful" | "force") {
            return Err(HostError::new("INVALID_ARGUMENT", "进程结束模式无效"));
        }
        native::terminate(app, session, request, reference, mode).await
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub async fn execute(_: &AppHandle, _: &Session, _: &bridge::Request) -> HostResult<Value> {
    Err(HostError::new(
        "UNSUPPORTED_PLATFORM",
        "此平台尚未提供进程查询与结束",
    ))
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub(crate) fn icon_path(value: &Value) -> HostResult<std::path::PathBuf> {
    let reference: Reference = serde_json::from_value(value.clone())
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "ProcessRef 无效"))?;
    #[cfg(windows)]
    reference.birth()?;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    native::validate(&reference)?;
    native::icon_path(&reference)
}
#[cfg(windows)]
pub(crate) fn active_birth(pid: u32) -> HostResult<u64> {
    windows::active_birth(pid)
}
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub(crate) fn icon_path(_: &Value) -> HostResult<std::path::PathBuf> {
    Err(HostError::new(
        "UNSUPPORTED_PLATFORM",
        "此平台尚未提供进程图标来源",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unix_process_references_reject_noncanonical_and_cross_platform_identifiers() {
        let linux = "linux-proc:5c5d0f3e-2158-4476-9813-9b076af7856f:12345";
        assert!(unix_birth("linux", 12, linux).is_ok());
        assert!(unix_birth("macos", 12, "macos-proc:1700000000:999999").is_ok());
        for (platform, pid, reference) in [
            ("macos", 12, linux),
            ("linux", 12, "macos-proc:1700000000:0"),
            ("linux", 0, linux),
            ("linux", i32::MAX as u32 + 1, linux),
            (
                "linux",
                12,
                "linux-proc:5c5d0f3e-2158-4476-9813-9b076af7856f:012345",
            ),
            (
                "linux",
                12,
                "linux-proc:5c5d0f3e-2158-4476-9813-9b076af7856f:0",
            ),
            ("linux", 12, "linux-proc:invalid:12345"),
            ("macos", 12, "macos-proc:0:0"),
            ("macos", 12, "macos-proc:1700000000:1000000"),
            ("macos", 12, "macos-proc:1700000000:01"),
            ("macos", 12, "macos-proc:1700000000:1'; kill 1"),
        ] {
            assert_eq!(
                unix_birth(platform, pid, reference).unwrap_err().code,
                "INVALID_ARGUMENT"
            );
        }
    }
    #[test]
    fn linux_start_ticks_preserve_names_with_spaces_and_parentheses_and_reject_zombies() {
        let tail = "S 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 12345 0";
        assert_eq!(
            linux_ticks(&format!("12 (name with ) parentheses) {tail}")).unwrap(),
            12345
        );
        assert_eq!(
            linux_ticks(&format!("12 (ordinary) {tail}")).unwrap(),
            12345
        );
        for stat in [
            "",
            "12 (unterminated",
            "12 (short) S 1",
            "12 (zombie) Z 1 0",
        ] {
            assert_eq!(linux_ticks(stat).unwrap_err().code, "TARGET_UNAVAILABLE");
        }
    }
}

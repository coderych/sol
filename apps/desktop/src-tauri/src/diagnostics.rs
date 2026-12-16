use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::error::{DIAGNOSTICS_FAILED, HostError, HostResult};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub platform: String,
    pub config_dir: String,
    pub log_dir: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsExportResult {
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceMetrics {
    pub cold_start_ms: Option<u64>,
    pub last_show_ms: Option<u64>,
    pub app_index_ms: Option<u64>,
    pub file_index_ms: Option<u64>,
    pub usage_db_ms: Option<u64>,
    pub resident_memory_bytes: Option<u64>,
    pub app_count: usize,
    pub file_count: usize,
    pub usage_count: u64,
}

fn resident_memory() -> Option<u64> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
        if ok != 0 {
            return Some(counters.WorkingSetSize as u64);
        }
        None
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
        let pid = Pid::from_u32(std::process::id());
        let mut system = System::new();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        system.process(pid).map(|process| process.memory())
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

/// 性能数据来自真实执行计时；未执行或平台不支持的项返回 null。
#[tauri::command]
pub fn performance_metrics(state: State<'_, AppState>) -> PerformanceMetrics {
    let metrics = state
        .metrics
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let app_count = state
        .apps
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .apps
        .len();
    let file_count = state
        .files
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .len();
    PerformanceMetrics {
        cold_start_ms: metrics.cold_start_ms,
        last_show_ms: metrics.last_show_ms,
        app_index_ms: metrics.app_index_ms,
        file_index_ms: metrics.file_index_ms,
        usage_db_ms: metrics.usage_db_ms,
        resident_memory_bytes: resident_memory(),
        app_count,
        file_count,
        usage_count: state.usage_count(),
    }
}

#[tauri::command]
pub fn app_info(app: AppHandle) -> AppInfo {
    let package = app.package_info();
    AppInfo {
        name: "Sol".into(),
        version: package.version.to_string(),
        platform: std::env::consts::OS.into(),
        config_dir: crate::paths::config_dir().to_string_lossy().into_owned(),
        log_dir: crate::paths::log_dir().to_string_lossy().into_owned(),
    }
}

fn summary(app: &AppHandle, state: &AppState) -> String {
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let hotkey = state
        .hotkey
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let apps = state.apps.read().unwrap_or_else(|error| error.into_inner());
    let package = app.package_info();

    let mut lines = vec![
        format!("Sol {}", package.version),
        format!("平台: {}", std::env::consts::OS),
        format!("设置 revision: {}", settings.revision),
        format!(
            "快捷键: {} (registered={}, error={})",
            hotkey.accelerator,
            hotkey.registered,
            hotkey.error.as_deref().unwrap_or("none")
        ),
        format!(
            "应用索引: {} 项, revision {}",
            apps.apps.len(),
            apps.revision
        ),
    ];
    for diagnostic in &settings.diagnostics {
        lines.push(format!(
            "设置诊断 [{}] {}: {}",
            diagnostic.level, diagnostic.code, diagnostic.message
        ));
    }
    for diagnostic in state
        .usage_diagnostics
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
    {
        lines.push(format!("存储诊断: {diagnostic}"));
    }
    {
        let usage = state
            .usage
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match usage.as_ref() {
            Some(store) => lines.push(format!(
                "使用记录库: {} (inMemory={})",
                store.path.display(),
                store.in_memory
            )),
            None => lines.push("使用记录库: 不可用".into()),
        }
    }
    let metrics = state
        .metrics
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    lines.push(format!(
        "计时: cold={:?}ms show={:?}ms apps={:?}ms files={:?}ms db={:?}ms",
        metrics.cold_start_ms,
        metrics.last_show_ms,
        metrics.app_index_ms,
        metrics.file_index_ms,
        metrics.usage_db_ms
    ));
    lines.push(String::new());
    lines.join("\n")
}

/// 导出日志与运行摘要；不包含剪贴板正文、凭据或设置值。
#[tauri::command]
pub fn diagnostics_export(
    app: AppHandle,
    state: State<'_, AppState>,
) -> HostResult<DiagnosticsExportResult> {
    let log_path = crate::paths::log_dir().join("sol.log");
    let log = read_log_tail(&log_path, 512 * 1024);

    let target_dir = dirs::download_dir()
        .or_else(|| Some(crate::paths::root()))
        .ok_or_else(|| HostError::new(DIAGNOSTICS_FAILED, "无法确定导出目录"))?;
    std::fs::create_dir_all(&target_dir)
        .map_err(|error| HostError::io(DIAGNOSTICS_FAILED, "无法创建导出目录", error))?;

    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let target = target_dir.join(format!("sol-diagnostics-{timestamp}.log"));
    let content = format!("{}\n--- 日志 ---\n{log}\n", summary(&app, &state));
    std::fs::write(&target, content)
        .map_err(|error| HostError::io(DIAGNOSTICS_FAILED, "日志导出失败", error))?;

    Ok(DiagnosticsExportResult {
        path: target.to_string_lossy().into_owned(),
    })
}

fn read_log_tail(path: &std::path::Path, max_bytes: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return "（暂无日志）".into();
    };
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return "（暂无日志）".into();
    };
    let truncated = len > max_bytes;
    if truncated && file.seek(SeekFrom::Start(len - max_bytes)).is_err() {
        return "（暂无日志）".into();
    }
    let mut buf = Vec::with_capacity(len.min(max_bytes) as usize);
    if file.read_to_end(&mut buf).is_err() {
        return "（暂无日志）".into();
    }
    let text = String::from_utf8_lossy(&buf);
    if truncated {
        format!("…（已截断，仅保留末尾 {} KiB）\n{text}", max_bytes / 1024)
    } else {
        text.into_owned()
    }
}

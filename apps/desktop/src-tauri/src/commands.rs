use serde::Deserialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;

use crate::error::{
    AUTOSTART_FAILED, HOTKEY_CONFLICT, HostError, HostResult, SETTINGS_CONFLICT, SETTINGS_INVALID,
};
use crate::settings::{self, HotkeyStatus, SettingsSnapshot};
use crate::state::AppState;
use crate::usage::{PinnedEntry, UsageRecord, UsageRecordRequest};
use crate::{files, hotkey, quick_actions, window};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSaveRequest {
    pub value: Value,
    pub expected_revision: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsResetRequest {
    pub scope: String,
    pub expected_revision: u64,
}

fn set_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    result.map_err(|error| error.to_string())
}

pub fn reconcile_autostart(app: &AppHandle) {
    let (desired, revision) = {
        let state = app.state::<AppState>();
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        (settings.value.autostart, settings.revision)
    };

    let actual = match app.autolaunch().is_enabled() {
        Ok(actual) => actual,
        Err(error) => {
            log::warn!("无法读取开机自启状态：{error}");
            return;
        }
    };
    if desired == actual {
        return;
    }

    let result = if desired {
        app.autolaunch().enable()
    } else {
        app.autolaunch().disable()
    };
    if let Err(error) = result {
        log::warn!("开机自启同步失败：{error}");
        let state = app.state::<AppState>();
        let mut current = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Ok(mut value) = serde_json::to_value(current.value.clone()) {
            value["autostart"] = serde_json::json!(actual);
            if let Err(persist_error) = settings::persist(&mut current, &value, revision) {
                log::warn!("回写开机自启状态失败：{persist_error}");
            }
        }
    }
}

fn conflict() -> HostError {
    HostError::new(
        SETTINGS_CONFLICT,
        "设置已在其他窗口更新，请重新读取后再保存",
    )
}

fn apply(
    app: &AppHandle,
    state: &AppState,
    value: Value,
    expected_revision: u64,
) -> HostResult<SettingsSnapshot> {
    let next = settings::validated(&value)?;
    hotkey::resume(app);

    let mut current = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if current.revision != expected_revision {
        return Err(conflict());
    }

    let previous = current.value.clone();
    let hotkey_changed = previous.hotkey != next.hotkey;
    let autostart_changed = previous.autostart != next.autostart;
    let layer_changed = previous.always_on_top != next.always_on_top;
    let quick_changed = previous.quick_actions != next.quick_actions;

    if hotkey_changed && let Err(error) = hotkey::replace(app, &previous.hotkey, &next.hotkey) {
        log::warn!("更换全局快捷键失败：{error}");
        let _ = app.emit("hotkey:failed", error.clone());
        return Err(HostError::new(HOTKEY_CONFLICT, error));
    }
    if quick_changed
        && let Err(error) =
            quick_actions::replace(app, &previous.quick_actions, &next.quick_actions)
    {
        if hotkey_changed {
            let _ = hotkey::replace(app, &next.hotkey, &previous.hotkey);
        }
        return Err(HostError::new(HOTKEY_CONFLICT, error));
    }

    if autostart_changed && let Err(error) = set_autostart(app, next.autostart) {
        if quick_changed {
            let _ = quick_actions::replace(app, &next.quick_actions, &previous.quick_actions);
        }
        if hotkey_changed {
            let _ = hotkey::replace(app, &next.hotkey, &previous.hotkey);
        }
        return Err(HostError::new(AUTOSTART_FAILED, error));
    }

    if layer_changed && let Err(error) = window::set_main_layer(app, next.always_on_top) {
        if autostart_changed {
            let _ = set_autostart(app, previous.autostart);
        }
        if quick_changed {
            let _ = quick_actions::replace(app, &next.quick_actions, &previous.quick_actions);
        }
        if hotkey_changed {
            let _ = hotkey::replace(app, &next.hotkey, &previous.hotkey);
        }
        return Err(error);
    }

    if let Err(error) = settings::persist(&mut current, &value, expected_revision) {
        if layer_changed && let Err(rollback) = window::set_main_layer(app, previous.always_on_top)
        {
            log::warn!("恢复窗口层级失败：{rollback}");
        }
        if autostart_changed {
            let _ = set_autostart(app, previous.autostart);
        }
        if quick_changed {
            let _ = quick_actions::replace(app, &next.quick_actions, &previous.quick_actions);
        }
        if hotkey_changed {
            let _ = hotkey::replace(app, &next.hotkey, &previous.hotkey);
        }
        return Err(error);
    }

    if hotkey_changed {
        state
            .hotkey_suspended
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let mut status = state
            .hotkey
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        status.accelerator = next.hotkey.clone();
        status.registered = true;
        status.error = None;
    }
    drop(current);

    apply_log_level(&next.log_level);
    if previous.file_search_enabled != next.file_search_enabled
        || previous.file_search_directories != next.file_search_directories
    {
        files::scan_requested_roots(app);
    }

    let snapshot = current_snapshot(state);
    settings::emit_changed(app, &snapshot);
    Ok(snapshot)
}

pub(crate) fn apply_log_level(level: &str) {
    let filter = match level {
        "error" => log::LevelFilter::Error,
        "warn" => log::LevelFilter::Warn,
        "debug" => log::LevelFilter::Debug,
        _ => log::LevelFilter::Info,
    };
    log::set_max_level(filter);
}

fn current_snapshot(state: &AppState) -> SettingsSnapshot {
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let hotkey = state
        .hotkey
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    settings::snapshot(&settings, hotkey.clone())
}

#[tauri::command]
pub fn settings_get(state: State<'_, AppState>) -> SettingsSnapshot {
    current_snapshot(&state)
}

#[tauri::command]
pub fn settings_save(
    app: AppHandle,
    state: State<'_, AppState>,
    request: SettingsSaveRequest,
) -> HostResult<SettingsSnapshot> {
    apply(&app, &state, request.value, request.expected_revision)
}

#[tauri::command]
pub fn settings_reset(
    app: AppHandle,
    state: State<'_, AppState>,
    request: SettingsResetRequest,
) -> HostResult<SettingsSnapshot> {
    let allowed = ["all", "general", "hotkey", "theme", "language"];
    if !allowed.contains(&request.scope.as_str()) {
        return Err(HostError::new(SETTINGS_INVALID, "未知的重置范围"));
    }
    let next_value = {
        let current = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        settings::reset_value(&current.value, &request.scope)
    };
    let value = serde_json::to_value(next_value)
        .map_err(|error| HostError::io(SETTINGS_INVALID, "无法序列化重置值", error))?;
    apply(&app, &state, value, request.expected_revision)
}

#[tauri::command]
pub fn hotkey_status(state: State<'_, AppState>) -> HotkeyStatus {
    state
        .hotkey
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

#[tauri::command]
pub async fn window_show_settings(app: AppHandle) -> HostResult<()> {
    window::show_settings(&app)
}

#[tauri::command]
pub fn app_quit(app: AppHandle) {
    window::remember_main(&app);
    app.exit(0);
}

#[tauri::command]
pub async fn usage_list(app: AppHandle, limit: usize) -> HostResult<Vec<UsageRecord>> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<AppState>().usage_records(limit.clamp(1, 200))
    })
    .await
    .map_err(|error| HostError::with_detail(crate::usage::USAGE_IO, "无法读取使用记录", error))?
}

#[tauri::command]
pub fn notify_error(app: AppHandle, message: String) -> HostResult<()> {
    use tauri_plugin_notification::NotificationExt;
    app.notification()
        .builder()
        .title("Sol")
        .body(message)
        .show()
        .map_err(|error| {
            log::warn!("系统通知发送失败：{error}");
            HostError::with_detail("notification_failed", "无法发送系统通知", error)
        })
}

#[tauri::command]
pub fn usage_remove(state: State<'_, AppState>, key: String) -> HostResult<()> {
    state.remove_usage(&key)
}

#[tauri::command]
pub async fn pinned_list(app: AppHandle) -> HostResult<Vec<PinnedEntry>> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let guard = state
            .usage
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        guard
            .as_ref()
            .map_or(Ok(Vec::new()), |store| store.pinned())
    })
    .await
    .map_err(|error| HostError::with_detail(crate::usage::USAGE_IO, "读取固定项失败", error))?
}

#[tauri::command]
pub async fn pinned_set(
    app: AppHandle,
    entry: PinnedEntry,
    pinned: bool,
) -> HostResult<Vec<PinnedEntry>> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if pinned {
            let expected_key = match entry.kind.as_str() {
                "app" => format!("app:{}\0{}", entry.target.to_lowercase(), entry.args),
                "file" => format!("file:{}", entry.target.to_lowercase()),
                "directory" => format!("dir:{}", entry.target.to_lowercase()),
                "command" => format!("command:{}", entry.target),
                _ => return Err(HostError::new(SETTINGS_INVALID, "固定目标无效")),
            };
            if entry.key != expected_key {
                return Err(HostError::new(SETTINGS_INVALID, "固定目标标识无效"));
            }
            match entry.kind.as_str() {
                "app" => {
                    let apps = state.apps.read().unwrap_or_else(|error| error.into_inner());
                    if !apps
                        .apps
                        .iter()
                        .any(|app| app.target == entry.target && app.args == entry.args)
                    {
                        return Err(HostError::new(SETTINGS_INVALID, "应用目标已失效"));
                    }
                }
                "file" | "directory" => files::require_known(&state, &entry.target)?,
                "command" if settings::HOST_COMMANDS.contains(&entry.target.as_str()) => {}
                _ => return Err(HostError::new(SETTINGS_INVALID, "固定目标无效")),
            }
        }
        let guard = state
            .usage
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let store = guard
            .as_ref()
            .ok_or_else(|| HostError::new(crate::usage::USAGE_IO, "固定项存储不可用"))?;
        store.set_pinned(&entry, pinned)?;
        let records = store.pinned()?;
        let _ = app.emit("pins:changed", ());
        Ok(records)
    })
    .await
    .map_err(|error| HostError::with_detail(crate::usage::USAGE_IO, "保存固定项失败", error))?
}

#[tauri::command]
pub fn usage_record(
    state: State<'_, AppState>,
    request: UsageRecordRequest,
) -> HostResult<UsageRecord> {
    state.record_usage(&request)
}

fn toggle_display(app: &AppHandle, state: &AppState) -> HostResult<()> {
    let snapshot = {
        let mut current = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let revision = current.revision;
        let mut value = serde_json::to_value(current.value.clone())
            .map_err(|error| HostError::io(SETTINGS_INVALID, "无法序列化设置", error))?;
        let next = if current.value.display_mode == "aggregate" {
            "list"
        } else {
            "aggregate"
        };
        value["displayMode"] = serde_json::json!(next);
        settings::persist(&mut current, &value, revision)?;
        drop(current);
        current_snapshot(state)
    };
    settings::emit_changed(app, &snapshot);
    Ok(())
}

fn copy_text(text: &str) -> HostResult<()> {
    use clipboard_rs::{Clipboard, ClipboardContext};
    if text.is_empty() {
        return Err(HostError::new(SETTINGS_INVALID, "没有可复制的文本"));
    }
    let context = ClipboardContext::new()
        .map_err(|error| HostError::with_detail("clipboard_unavailable", "剪贴板不可用", error))?;
    context
        .set_text(text.to_string())
        .map_err(|error| HostError::with_detail("clipboard_unavailable", "无法写入剪贴板", error))
}

/// 内置命令的唯一执行入口；搜索阶段只展示元数据，不调用此命令。
#[tauri::command]
pub async fn commands_run(
    app: AppHandle,
    state: State<'_, AppState>,
    command_id: String,
    query: Option<String>,
    title: Option<String>,
) -> HostResult<()> {
    let text = query.unwrap_or_default();
    match command_id.as_str() {
        "sol:settings" => {
            window::show_settings(&app)?;
        }
        "sol:settings-detached" => {
            window::toggle_settings_detached(&app)?;
        }
        "sol:rescan" => crate::apps::start_scan(&app),
        "sol:rescan-files" => files::scan_requested_roots(&app),
        "sol:clear-cache" => {
            crate::maintenance::clear_cache()?;
        }
        "sol:toggle-display" => toggle_display(&app, &state)?,
        "sol:open-url" => {
            let lower = text.to_ascii_lowercase();
            if !(lower.starts_with("http://") || lower.starts_with("https://")) {
                return Err(HostError::new(
                    SETTINGS_INVALID,
                    "只允许打开 http/https 链接",
                ));
            }
            crate::platform::open_path(std::path::Path::new(&text))
                .map_err(|error| HostError::with_detail("open_failed", "无法打开链接", error))?;
        }
        "sol:copy-text" => copy_text(&text)?,
        "sol:reveal-path" => {
            files::require_known(&state, &text)?;
            crate::platform::reveal_path(std::path::Path::new(&text))
                .map_err(|error| HostError::with_detail("open_failed", "无法定位路径", error))?;
        }
        "sol:quit" => {
            app.exit(0);
            return Ok(());
        }
        _ => return Err(HostError::new(SETTINGS_INVALID, "未知的内置命令")),
    }

    let request = UsageRecordRequest {
        key: format!("command:{command_id}"),
        kind: "command".into(),
        title: title
            .filter(|text| !text.trim().is_empty())
            .unwrap_or(command_id.clone()),
        target: command_id,
    };
    if let Err(error) = state.record_usage(&request) {
        log::warn!("命令使用记录写入失败：{error}");
    }
    Ok(())
}

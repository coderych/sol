use serde::Deserialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::error::{HostError, HostResult, SETTINGS_INVALID};
use crate::settings::{self, HotkeyStatus, SettingsSnapshot};
use crate::state::AppState;
use crate::usage::{PinnedEntry, UsageRecord, UsageRecordRequest};
use crate::{files, settings_service, window};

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

#[tauri::command]
pub fn settings_get(state: State<'_, AppState>) -> SettingsSnapshot {
    settings_service::current_snapshot(&state)
}

#[tauri::command]
pub fn settings_save(
    app: AppHandle,
    state: State<'_, AppState>,
    request: SettingsSaveRequest,
) -> HostResult<SettingsSnapshot> {
    settings_service::apply(&app, &state, request.value, request.expected_revision)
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
    settings_service::apply(&app, &state, value, request.expected_revision)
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
pub fn app_quit(app: AppHandle) -> HostResult<()> {
    crate::actions::quit(&app)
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
pub async fn notify_error(
    app: AppHandle,
    webview: tauri::Webview,
    message: String,
) -> HostResult<()> {
    let owner = webview.label().to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        crate::plugins::toast::notify(&app, "Sol", &message, "error", Some(owner.as_str()))
    })
    .await
    .map_err(|error| HostError::with_detail("notification_failed", "无法显示通知", error))?
    .map_err(|error| {
        log::warn!("自定义通知发送失败：{error:?}");
        HostError::with_detail("notification_failed", "无法显示通知", error)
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
                        .candidates::<crate::apps::AppEntry>(
                            "",
                            "",
                            &[entry.target.to_lowercase()],
                        )?
                        .iter()
                        .any(|app| app.target == entry.target && app.args == entry.args)
                    {
                        return Err(HostError::new(SETTINGS_INVALID, "应用目标已失效"));
                    }
                }
                "file" | "directory" => files::require_known(&state, &entry.target)?,
                "command"
                    if settings::is_host_command(&entry.target)
                        || crate::plugins::command(&app, &entry.target).is_ok() => {}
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

/// 内置命令委托同一宿主动作服务，供搜索、快捷键和托盘复用。
#[tauri::command]
pub async fn commands_run(
    app: AppHandle,
    command_id: String,
    query: Option<String>,
    title: Option<String>,
    path_tokens: Option<Vec<String>>,
) -> HostResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::actions::run(
            &app,
            &command_id,
            query.as_deref().unwrap_or(""),
            title.as_deref(),
            &path_tokens.unwrap_or_default(),
        )
    })
    .await
    .map_err(|error| HostError::with_detail("IO_ERROR", "宿主动作执行失败", error))?
}

use crate::error::{
    AUTOSTART_FAILED, HOTKEY_CONFLICT, HostError, HostResult, SETTINGS_CONFLICT, SETTINGS_INVALID,
};
use crate::settings::{self, SettingsSnapshot};
use crate::state::AppState;
use crate::{files, hotkey, quick_actions, window};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt;

fn set_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let manager = app.autolaunch();
    if manager.is_enabled().map_err(|error| error.to_string())? == enabled {
        return Ok(());
    }
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    result.map_err(|error| error.to_string())
}

pub fn reconcile_autostart(app: &AppHandle) {
    let state = app.state::<AppState>();
    let _mutation = state
        .settings_mutation
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let (desired, revision) = {
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if settings
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "settings_recovery")
        {
            return;
        }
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
        let mut current = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Ok(mut value) = serde_json::to_value(current.value.clone()) {
            value["autostart"] = serde_json::json!(actual);
            if let Err(persist_error) = settings::persist(&mut current, &value, revision) {
                log::warn!("回写开机自启状态失败：{persist_error}");
            } else {
                *state
                    .settings_source
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = Some(serde_json::json!({
                    "schemaVersion": settings::SETTINGS_VERSION,
                    "revision": current.revision,
                    "values": current.value,
                }));
                drop(current);
                settings::emit_changed(app, &current_snapshot(&state));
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

enum Save<'a> {
    Ordinary,
    Recovery(&'a Value),
    External(&'a Value),
}

pub fn apply(
    app: &AppHandle,
    state: &AppState,
    value: Value,
    expected_revision: u64,
) -> HostResult<SettingsSnapshot> {
    let _mutation = state
        .settings_mutation
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    recover_pending(app, state)?;
    reload_external_inner(app, state)?;
    let snapshot = apply_inner(app, state, value, expected_revision, Save::Ordinary)?;
    crate::workspace::notify_local_change(app);
    Ok(snapshot)
}

pub(crate) fn apply_workspace_field(
    app: &AppHandle,
    state: &AppState,
    field: &str,
    next: &Value,
) -> HostResult<bool> {
    let _mutation = state
        .settings_mutation
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    recover_pending(app, state)?;
    reload_external_inner(app, state)?;
    let (mut values, revision) = {
        let current = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        (serde_json::json!(current.value), current.revision)
    };
    if values.get(field) == Some(next) {
        return Ok(true);
    }
    values[field] = next.clone();
    if serde_json::json!(settings::validated(&values)?)[field] != *next {
        return Err(HostError::new(SETTINGS_INVALID, "远端设置不适用于本机"));
    }
    apply_inner(app, state, values, revision, Save::Ordinary)?;
    Ok(true)
}

pub(crate) fn apply_workspace_map_entry(
    app: &AppHandle,
    state: &AppState,
    map_field: &str,
    entry_key: &str,
    next: Option<&Value>,
) -> HostResult<bool> {
    let _mutation = state
        .settings_mutation
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    recover_pending(app, state)?;
    reload_external_inner(app, state)?;
    let (mut values, revision) = {
        let current = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        (serde_json::json!(current.value), current.revision)
    };
    let Some(map) = values.get_mut(map_field).and_then(Value::as_object_mut) else {
        return Ok(false);
    };
    match next {
        Some(val) => {
            if map.get(entry_key) == Some(val) {
                return Ok(true);
            }
            map.insert(entry_key.to_string(), val.clone());
        }
        None => {
            if map.remove(entry_key).is_none() {
                return Ok(true);
            }
        }
    }
    settings::validated(&values)?;
    apply_inner(app, state, values, revision, Save::Ordinary)?;
    Ok(true)
}

pub(crate) fn apply_workspace_plugin_source(
    app: &AppHandle,
    state: &AppState,
    source_id: &str,
    next: Option<&Value>,
) -> HostResult<bool> {
    let _mutation = state
        .settings_mutation
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    recover_pending(app, state)?;
    reload_external_inner(app, state)?;
    let (mut values, revision) = {
        let current = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        (serde_json::json!(current.value), current.revision)
    };
    let Some(list) = values
        .get_mut("pluginSources")
        .and_then(Value::as_array_mut)
    else {
        return Ok(false);
    };
    let existing_idx = list
        .iter()
        .position(|item| item.get("id").and_then(Value::as_str) == Some(source_id));
    match next {
        Some(val) => {
            if let Some(idx) = existing_idx {
                if &list[idx] == val {
                    return Ok(true);
                }
                list[idx] = val.clone();
            } else {
                list.push(val.clone());
            }
        }
        None => {
            let Some(idx) = existing_idx else {
                return Ok(true);
            };
            list.remove(idx);
        }
    }
    settings::validated(&values)?;
    apply_inner(app, state, values, revision, Save::Ordinary)?;
    Ok(true)
}

pub(crate) fn recover_pending(app: &AppHandle, state: &AppState) -> HostResult<()> {
    let root = {
        let current = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        current
            .file
            .parent()
            .ok_or_else(|| HostError::new(crate::error::SETTINGS_IO, "设置文件路径无效"))?
            .to_path_buf()
    };
    if let Some(pending) = crate::config_write::pending(&root, crate::config_write::Item::Settings)?
    {
        let (next, _) = settings::checked_document(&pending)?;
        let revision = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .revision;
        apply_inner(
            app,
            state,
            serde_json::to_value(next)
                .map_err(|_| HostError::new(crate::error::SETTINGS_IO, "无法读取待恢复设置"))?,
            revision,
            Save::Recovery(&pending),
        )?;
    }
    Ok(())
}

pub(crate) fn reload_external_inner(app: &AppHandle, state: &AppState) -> HostResult<()> {
    let current = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let Some(document) = settings::read_external(&current.file)? else {
        return if current.revision == 0 {
            Ok(())
        } else {
            Err(HostError::new(
                crate::error::SETTINGS_IO,
                "设置文件已移除，保留最近有效设置",
            ))
        };
    };
    if state
        .settings_source
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        == Some(&document)
    {
        return Ok(());
    }
    let (next, revision) = settings::checked_document(&document)?;
    if next == current.value && revision == current.revision {
        *state
            .settings_source
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(document);
        return Ok(());
    }
    let expected_revision = current.revision;
    drop(current);
    apply_inner(
        app,
        state,
        document["values"].clone(),
        expected_revision,
        Save::External(&document),
    )?;
    Ok(())
}

fn report_external(app: &AppHandle, state: &AppState, result: HostResult<()>) {
    let mut current = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let previous = current
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == "settings_external")
        .map(|diagnostic| diagnostic.message.clone());
    let next = result.err().map(|error| match error.detail {
        Some(detail) => format!("{}：{detail}", error.message),
        None => error.message,
    });
    if previous == next {
        return;
    }
    current
        .diagnostics
        .retain(|diagnostic| diagnostic.code != "settings_external");
    if let Some(message) = next {
        current.diagnostics.push(settings::SettingsDiagnostic {
            level: "error".into(),
            code: "settings_external".into(),
            message,
        });
    }
    drop(current);
    settings::emit_changed(app, &current_snapshot(state));
}

// 保存持有串行锁时重试本次事件，防止防抖窗口内的手动修改被旧草稿覆盖。
pub(crate) fn reload_external(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let Ok(_mutation) = state.settings_mutation.try_lock() else {
        return false;
    };
    let result = recover_pending(app, &state).and_then(|()| reload_external_inner(app, &state));
    report_external(app, &state, result);
    true
}

fn apply_inner(
    app: &AppHandle,
    state: &AppState,
    value: Value,
    expected_revision: u64,
    save: Save<'_>,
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
    let quick_changed = previous.quick_actions != next.quick_actions
        || previous.command_preferences != next.command_preferences;
    let previous_quick = quick_actions::registered(state);
    let next_quick = quick_actions::available(state, &next);

    if hotkey_changed && let Err(error) = hotkey::replace(app, &previous.hotkey, &next.hotkey) {
        log::warn!("更换全局快捷键失败：{error}");
        let _ = app.emit("hotkey:failed", error.clone());
        return Err(HostError::new(HOTKEY_CONFLICT, error));
    }
    if quick_changed && let Err(error) = quick_actions::replace(app, &previous_quick, &next_quick) {
        if hotkey_changed {
            let _ = hotkey::replace(app, &next.hotkey, &previous.hotkey);
        }
        return Err(HostError::new(HOTKEY_CONFLICT, error));
    }

    if autostart_changed && let Err(error) = set_autostart(app, next.autostart) {
        if quick_changed {
            let _ = quick_actions::replace(app, &next_quick, &previous_quick);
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
            let _ = quick_actions::replace(app, &next_quick, &previous_quick);
        }
        if hotkey_changed {
            let _ = hotkey::replace(app, &next.hotkey, &previous.hotkey);
        }
        return Err(error);
    }

    let saved = match save {
        Save::Recovery(expected) => settings::recover(&mut current, expected),
        Save::External(document) => {
            settings::persist_external(&mut current, document, expected_revision)
        }
        Save::Ordinary => {
            let source = state
                .settings_source
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            settings::read_external(&current.file).and_then(|document| {
                if document != *source {
                    return Err(HostError::new(
                        SETTINGS_CONFLICT,
                        "设置文件在保存期间再次改变",
                    ));
                }
                settings::persist(&mut current, &value, expected_revision)
            })
        }
    };
    if let Err(error) = saved {
        if layer_changed && let Err(rollback) = window::set_main_layer(app, previous.always_on_top)
        {
            log::warn!("恢复窗口层级失败：{rollback}");
        }
        if autostart_changed {
            let _ = set_autostart(app, previous.autostart);
        }
        if quick_changed {
            let _ = quick_actions::replace(app, &next_quick, &previous_quick);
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
    *state
        .settings_source
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(serde_json::json!({
        "schemaVersion": settings::SETTINGS_VERSION,
        "revision": current.revision,
        "values": current.value,
    }));
    drop(current);

    apply_log_level(&next.log_level);
    if previous.window_top != next.window_top {
        window::refresh_default_positions(app);
    }
    if previous.theme != next.theme || previous.animations_enabled != next.animations_enabled {
        crate::plugins::theme::refresh(app, None);
    }
    if previous.file_search_enabled != next.file_search_enabled
        || previous.file_search_directories != next.file_search_directories
    {
        files::scan_requested_roots(app);
    }

    let snapshot = current_snapshot(state);
    settings::emit_changed(app, &snapshot);
    if previous.language != next.language {
        if let Err(error) = crate::plugins::reproject_all(app) {
            log::warn!("语言切换后重新投影插件指令失败：{}", error.code);
        }
        crate::plugins::sessions::broadcast_all_plugins(
            app,
            "locale",
            &serde_json::json!(&next.language),
        );
        let _ = app.emit("plugins:changed", ());
    }
    if previous.command_preferences != next.command_preferences {
        crate::plugins::sessions::sync_minimize_preferences(app);
        let _ = app.emit("plugins:changed", ());
    }
    crate::tray::refresh(app);
    Ok(snapshot)
}

pub(crate) fn apply_log_level(level: &str) {
    crate::logging::set_level(level);
}

pub fn current_snapshot(state: &AppState) -> SettingsSnapshot {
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

// 调用方持有 settings_mutation，确认卸载写入并发布偏好，不再次递增 revision。
pub(crate) fn adopt_plugin_preferences(app: &AppHandle, state: &AppState) {
    let result = (|| -> HostResult<bool> {
        let mut current = state.settings.lock().unwrap_or_else(|e| e.into_inner());
        let root = current
            .file
            .parent()
            .ok_or_else(|| HostError::new(crate::error::SETTINGS_IO, "设置文件路径无效"))?;
        crate::config_write::ensure_clear(root, crate::config_write::Item::Settings)?;
        let Some(document) = settings::read_external(&current.file)? else {
            return Ok(false);
        };
        let (next, revision) = settings::checked_document(&document)?;
        let mut previous = current.value.clone();
        previous.plugin_preferences = next.plugin_preferences.clone();
        if previous != next || revision < current.revision {
            return Ok(false);
        }
        let changed = current.value != next || current.revision != revision;
        current.value = next;
        current.revision = revision;
        *state
            .settings_source
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(document);
        Ok(changed)
    })();
    match result {
        Ok(true) => settings::emit_changed(app, &current_snapshot(state)),
        Err(error) => log::warn!("卸载偏好尚未确认：{}", error.code),
        _ => {}
    }
}

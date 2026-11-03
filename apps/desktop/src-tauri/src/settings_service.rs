use crate::error::{AUTOSTART_FAILED, HOTKEY_CONFLICT, HostError, HostResult, SETTINGS_CONFLICT};
use crate::settings::{self, SettingsSnapshot};
use crate::state::AppState;
use crate::{files, hotkey, quick_actions, window};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt;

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

pub fn apply(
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
    crate::tray::refresh(app);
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

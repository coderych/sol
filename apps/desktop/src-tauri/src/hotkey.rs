use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tauri::Emitter;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::state::AppState;

static RECORDING_GENERATION: AtomicU64 = AtomicU64::new(0);

fn parse(accelerator: &str) -> Result<Shortcut, String> {
    accelerator
        .parse::<Shortcut>()
        .map_err(|error| format!("无法解析快捷键 {accelerator}：{error}"))
}

/// 注册前不注销旧键，失败时旧绑定保持有效。
pub fn activate<R: tauri::Runtime>(app: &AppHandle<R>, accelerator: &str) -> Result<(), String> {
    let shortcut = parse(accelerator)?;
    app.global_shortcut()
        .register(shortcut)
        .map_err(|error| format!("快捷键注册失败，可能已被其他应用占用：{error}"))
}

pub fn deactivate<R: tauri::Runtime>(app: &AppHandle<R>, accelerator: &str) {
    if let Ok(shortcut) = parse(accelerator) {
        let _ = app.global_shortcut().unregister(shortcut);
    }
}

/// 新键注册成功后才解除旧键，避免配置失败后无法唤起。
pub fn replace<R: tauri::Runtime>(
    app: &AppHandle<R>,
    previous: &str,
    next: &str,
) -> Result<(), String> {
    let previous_shortcut = parse(previous)?;
    let next_shortcut = parse(next)?;
    if previous_shortcut == next_shortcut {
        return Ok(());
    }
    activate(app, next)?;
    deactivate(app, previous);
    Ok(())
}

pub fn setup(app: &AppHandle) {
    let accelerator = {
        let state = app.state::<AppState>();
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        settings.value.hotkey.clone()
    };

    let result = activate(app, &accelerator);
    let state = app.state::<AppState>();
    let mut hotkey = state
        .hotkey
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    hotkey.accelerator = accelerator.clone();
    match result {
        Ok(()) => {
            hotkey.registered = true;
            hotkey.error = None;
            log::info!("已注册全局快捷键 {accelerator}");
        }
        Err(error) => {
            hotkey.registered = false;
            hotkey.error = Some(error.clone());
            log::warn!("{error}");
            let _ = app.emit("hotkey:failed", error);
        }
    }
}

/// 恢复主唤起键与所有快捷动作，供录制结束、窗口隐藏和超时兜底共用。
fn restore<R: tauri::Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let quick_result = crate::quick_actions::set_suspended(app, false);
    let accelerator = {
        let state = app.state::<AppState>();
        let hotkey = state
            .hotkey
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        hotkey.accelerator.clone()
    };
    let result = if app.global_shortcut().is_registered(accelerator.as_str()) {
        Ok(())
    } else {
        activate(app, &accelerator)
    };
    let state = app.state::<AppState>();
    let mut hotkey = state
        .hotkey
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    match result {
        Ok(()) => {
            hotkey.registered = true;
            hotkey.error = None;
            log::info!("已恢复全局快捷键 {accelerator}");
        }
        Err(error) => {
            hotkey.registered = false;
            hotkey.error = Some(error.clone());
            log::warn!("恢复全局快捷键失败：{error}");
            let _ = app.emit("hotkey:failed", error.clone());
            return Err(error);
        }
    }
    quick_result
}

/// 录制被窗口隐藏、设置页离开或前端异常打断时，清除暂停态。
pub fn resume<R: tauri::Runtime>(app: &AppHandle<R>) {
    let suspended = app
        .state::<AppState>()
        .hotkey_suspended
        .swap(false, Ordering::SeqCst);
    if suspended {
        log::info!("快捷键录制未正常结束，恢复快捷键与快捷动作");
        if let Err(error) = restore(app) {
            log::warn!("恢复快捷键失败：{error}");
        }
    }
}

/// 录制新快捷键时临时注销全局唤起键，避免按下当前组合键直接切换窗口。
#[tauri::command]
pub fn hotkey_set_recording(
    app: AppHandle,
    state: State<'_, AppState>,
    active: bool,
) -> crate::error::HostResult<bool> {
    let was_suspended = state.hotkey_suspended.load(Ordering::SeqCst);
    if active && !was_suspended {
        let generation = RECORDING_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let accelerator = {
            let hotkey = state
                .hotkey
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            hotkey.accelerator.clone()
        };
        state.hotkey_suspended.store(true, Ordering::SeqCst);
        if let Err(error) = app.global_shortcut().unregister_all() {
            resume(&app);
            return Err(crate::error::HostError::with_detail(
                "hotkey_pause_failed",
                "无法暂停全局快捷键",
                error,
            ));
        }
        log::info!("快捷键录制开始，已临时注销 {accelerator} 与快捷动作");
        // 前端异常或窗口未触发 blur 时，30 秒后自动恢复，避免快捷键永久失效。
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            if RECORDING_GENERATION.load(Ordering::SeqCst) != generation {
                return;
            }
            if handle
                .state::<AppState>()
                .hotkey_suspended
                .load(Ordering::SeqCst)
            {
                log::warn!("快捷键录制超时，自动恢复");
                resume(&handle);
            }
        });
    } else if !active && was_suspended {
        state.hotkey_suspended.store(false, Ordering::SeqCst);
        RECORDING_GENERATION.fetch_add(1, Ordering::SeqCst);
        restore(&app)
            .map_err(|error| crate::error::HostError::new("hotkey_restore_failed", error))?;
        log::info!("快捷键录制结束，已恢复快捷键与快捷动作");
    }
    // 返回 false 表示由 WebView 捕获按键，不使用系统级键盘钩子。
    Ok(false)
}

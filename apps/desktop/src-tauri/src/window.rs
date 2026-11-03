use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, Monitor, PhysicalPosition, Window, WindowEvent,
};

use crate::error::{HostError, HostResult, WINDOW_FAILED};
use crate::state::AppState;

pub const MAIN_LABEL: &str = "main";
pub const SETTINGS_LABEL: &str = "settings";

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq)]
enum BlurAction {
    Hide,
    Minimize,
}

fn blur_delay(policy: &str, delay_ms: i64) -> Option<Duration> {
    match policy {
        "never" => None,
        "delay" => Some(Duration::from_millis(delay_ms.clamp(100, 2000) as u64)),
        _ => Some(Duration::from_millis(80)),
    }
}

fn blur_action(
    label: &str,
    visible: bool,
    focused: bool,
    pinned: bool,
    suppressed: bool,
) -> Option<BlurAction> {
    if !visible || focused || suppressed {
        return None;
    }
    match label {
        MAIN_LABEL => Some(BlurAction::Hide),
        SETTINGS_LABEL if !pinned => Some(BlurAction::Minimize),
        _ => None,
    }
}

fn main_window<R: tauri::Runtime>(app: &AppHandle<R>) -> HostResult<tauri::Window<R>> {
    app.get_window(MAIN_LABEL)
        .ok_or_else(|| HostError::new(WINDOW_FAILED, "主窗口不存在"))
}

fn cursor_monitor<R: tauri::Runtime>(window: &tauri::Window<R>) -> Option<Monitor> {
    let cursor = window.cursor_position().ok()?;
    window.monitor_from_point(cursor.x, cursor.y).ok().flatten()
}

fn last_active_monitor<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window: &tauri::Window<R>,
) -> Option<Monitor> {
    let state = app.state::<AppState>();
    let name = state
        .last_monitor
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()?;
    window
        .available_monitors()
        .ok()?
        .into_iter()
        .find(|monitor| {
            monitor
                .name()
                .map(|candidate| candidate == &name)
                .unwrap_or(false)
        })
}

fn monitor_for<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window: &tauri::Window<R>,
) -> Option<Monitor> {
    let strategy = {
        let state = app.state::<AppState>();
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        settings.value.window_position.clone()
    };

    let monitor = match strategy.as_str() {
        "primary" => window.primary_monitor().ok().flatten(),
        "lastActive" => last_active_monitor(app, window).or_else(|| cursor_monitor(window)),
        "remember" => window
            .outer_position()
            .ok()
            .and_then(|position| {
                window
                    .monitor_from_point(position.x as f64, position.y as f64)
                    .ok()
                    .flatten()
            })
            .or_else(|| cursor_monitor(window)),
        _ => cursor_monitor(window),
    };
    monitor.or_else(|| window.primary_monitor().ok().flatten())
}

fn apply_size<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window: &tauri::Window<R>,
    width: f64,
    height: f64,
) {
    let (max_width, max_height) = monitor_for(app, window)
        .map(|monitor| {
            let scale = window.scale_factor().unwrap_or(1.0);
            (
                monitor.work_area().size.width as f64 / scale - 24.0,
                monitor.work_area().size.height as f64 / scale - 24.0,
            )
        })
        .unwrap_or((width, height));
    let width = width.clamp(480.0, max_width.max(480.0));
    let height = height.clamp(40.0, max_height.max(40.0));
    let _ = window.set_size(LogicalSize::new(width, height));
}

/// Windows 下透明窗口偶尔会回落到白底，显式把原生背景设为全透明。
fn ensure_transparent<R: tauri::Runtime>(window: &tauri::Window<R>) {
    let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
}

fn hide_window<R: tauri::Runtime>(app: &AppHandle<R>, window: &tauri::Window<R>) {
    let _ = window.hide();
    let _ = app.emit("window:hidden", ());
    crate::hotkey::resume(app);
}

/// 以目标显示器可用区域定位；窗口越界时夹回可用范围。
fn position_main<R: tauri::Runtime>(app: &AppHandle<R>, window: &tauri::Window<R>) {
    let Some(monitor) = monitor_for(app, window) else {
        return;
    };
    if let Some(name) = monitor.name() {
        let state = app.state::<AppState>();
        *state
            .last_monitor
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(name.clone());
    }

    let area = monitor.work_area();
    let size = window
        .outer_size()
        .unwrap_or(tauri::PhysicalSize::new(720, 57));
    let width = size.width as i32;
    let height = size.height as i32;
    let area_width = area.size.width as i32;
    let area_height = area.size.height as i32;

    let max_x = area.position.x + (area_width - width).max(0);
    let max_y = area.position.y + (area_height - height).max(0);

    let strategy = {
        let state = app.state::<AppState>();
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        settings.value.window_position.clone()
    };
    if strategy == "remember"
        && let Ok(position) = window.outer_position()
    {
        let x = position.x.clamp(area.position.x, max_x);
        let y = position.y.clamp(area.position.y, max_y);
        let _ = window.set_position(PhysicalPosition::new(x, y));
        return;
    }

    let x = (area.position.x + (area_width - width) / 2).clamp(area.position.x, max_x);
    let y = (area.position.y + area_height / 6).clamp(area.position.y, max_y);
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

pub fn show_main<R: tauri::Runtime>(app: &AppHandle<R>) {
    let started = Instant::now();
    let Ok(window) = main_window(app) else {
        return;
    };
    crate::hotkey::resume(app);
    let state = app.state::<AppState>();
    state.blur_suppressed.store(false, Ordering::SeqCst);
    let _ = window.unminimize();
    ensure_transparent(&window);
    position_main(app, &window);
    let _ = window.show();
    let _ = window.set_focus();
    let _ = window.emit_to(window.label(), "window:shown", ());
    let elapsed = started.elapsed().as_millis() as u64;
    state
        .metrics
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .last_show_ms = Some(elapsed);
    log::info!("唤起耗时：{elapsed} ms");
}

pub fn hide_main<R: tauri::Runtime>(app: &AppHandle<R>) {
    if let Ok(window) = main_window(app) {
        hide_window(app, &window);
    }
}

pub fn toggle_main<R: tauri::Runtime>(app: &AppHandle<R>) {
    let Ok(window) = main_window(app) else {
        return;
    };
    if window_should_hide(
        window.is_visible().unwrap_or(false),
        window.is_focused().unwrap_or(false),
        window.is_minimized().unwrap_or(false),
    ) {
        hide_main(app);
    } else {
        show_main(app);
    }
}

fn window_should_hide(visible: bool, focused: bool, minimized: bool) -> bool {
    visible && focused && !minimized
}

pub(crate) fn schedule_blur_hide<R: tauri::Runtime>(app: &AppHandle<R>, label: &str) {
    // 原生确认框的焦点转移不属于用户离开应用，不安排延时隐藏。
    if app
        .state::<AppState>()
        .active_dialogs
        .load(Ordering::SeqCst)
        > 0
        || app
            .state::<AppState>()
            .native_menu_open
            .load(Ordering::SeqCst)
    {
        return;
    }
    let (policy, delay) = {
        let state = app.state::<AppState>();
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        (
            settings.value.blur_policy.clone(),
            settings.value.blur_delay_ms,
        )
    };
    let Some(wait) = blur_delay(&policy, delay) else {
        return;
    };

    let handle = app.clone();
    let label = label.to_owned();
    thread::spawn(move || {
        thread::sleep(wait);
        let state = handle.state::<AppState>();
        // 启动器与分离设置之间切焦点，不最小化设置，避免原生窗口再次抢焦点。
        if label == SETTINGS_LABEL
            && handle
                .get_window(MAIN_LABEL)
                .is_some_and(|window| window.is_focused().unwrap_or(false))
        {
            return;
        }
        if let Some(window) = handle.get_window(&label) {
            match blur_action(
                &label,
                window.is_visible().unwrap_or(false),
                window.is_focused().unwrap_or(false),
                window.is_always_on_top().unwrap_or(false),
                state.blur_suppressed.load(Ordering::SeqCst)
                    || state.active_dialogs.load(Ordering::SeqCst) > 0
                    || state.native_menu_open.load(Ordering::SeqCst),
            ) {
                Some(BlurAction::Hide) => hide_window(&handle, &window),
                Some(BlurAction::Minimize) => {
                    let _ = window.minimize();
                }
                None => {}
            }
        }
    });
}

pub fn handle_window_event<R: tauri::Runtime>(window: &Window<R>, event: &WindowEvent) {
    let app = window.app_handle().clone();
    match event {
        WindowEvent::Resized(_) => {
            // WebView 创建/销毁期间也会重入窗口事件，不能在回调里取 WebView 管理锁。
            // 使用实际客户区尺寸，避免旧 resize 事件把宿主裁窄或按旧比例缩放。
            let label = window.label().to_string();
            tauri::async_runtime::spawn_blocking(move || {
                if let (Some(window), Some(webview)) =
                    (app.get_window(&label), app.get_webview(&label))
                    && let Ok(size) = window.inner_size()
                {
                    let _ = webview.set_auto_resize(false);
                    let _ = webview.set_bounds(tauri::Rect {
                        position: tauri::Position::Physical(PhysicalPosition::new(0, 0)),
                        size: tauri::Size::Physical(size),
                    });
                }
            });
        }
        WindowEvent::CloseRequested { api, .. } if window.label() == MAIN_LABEL => {
            api.prevent_close();
            if let Some(main) = app.get_window(MAIN_LABEL) {
                hide_window(&app, &main);
            }
        }
        WindowEvent::CloseRequested { api, .. } if window.label() == SETTINGS_LABEL => {
            api.prevent_close();
            let _ = window.hide();
            crate::hotkey::resume(&app);
        }
        WindowEvent::Destroyed if window.label() == SETTINGS_LABEL => {
            app.state::<AppState>()
                .settings_detached
                .store(false, Ordering::SeqCst);
            crate::hotkey::resume(&app);
        }
        WindowEvent::CloseRequested { api, .. }
            if window.label().starts_with("plugin-window-")
                || window.label().starts_with("plugin-overlay-") =>
        {
            api.prevent_close();
            crate::plugins::runtime::close_window_sessions(&app, window.label());
        }
        WindowEvent::Destroyed
            if window.label().starts_with("plugin-window-")
                || window.label().starts_with("plugin-overlay-") =>
        {
            crate::plugins::runtime::close_window_sessions(&app, window.label());
        }
        WindowEvent::Focused(false) if matches!(window.label(), MAIN_LABEL | SETTINGS_LABEL) => {
            schedule_blur_hide(&app, window.label());
        }
        _ => {}
    }
}

fn clamp_window_to_monitor<R: tauri::Runtime>(app: &AppHandle<R>, window: &tauri::Window<R>) {
    let Ok(size) = window.outer_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    apply_size(
        app,
        window,
        size.width as f64 / scale,
        size.height as f64 / scale,
    );
}

fn open_settings<R: tauri::Runtime>(app: &AppHandle<R>) -> HostResult<()> {
    crate::hotkey::resume(app);
    let state = app.state::<AppState>();
    let window = if let Some(window) = app.get_window(SETTINGS_LABEL) {
        window
    } else {
        // 创建期间的重复入口复用首个请求，不能在原生消息泵中等待互斥锁。
        if state.settings_window_creating.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let created = (|| {
            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|config| config.label == SETTINGS_LABEL)
                .ok_or_else(|| HostError::new(WINDOW_FAILED, "独立设置窗口配置不存在"))?;
            tauri::WebviewWindowBuilder::from_config(app, config)
                .and_then(|builder| builder.build())
                .map(|window| window.as_ref().window())
                .map_err(|error| {
                    HostError::with_detail(WINDOW_FAILED, "无法创建独立设置窗口", error)
                })
        })();
        state
            .settings_window_creating
            .store(false, Ordering::SeqCst);
        created?
    };
    let was_detached = state.settings_detached.swap(true, Ordering::SeqCst);
    state.blur_suppressed.store(false, Ordering::SeqCst);
    let _ = window.unminimize();
    ensure_transparent(&window);
    let _ = window.show();
    if !was_detached {
        clamp_window_to_monitor(app, &window);
        position_main(app, &window);
    }
    let _ = window.set_focus();
    let _ = window.emit_to(window.label(), "window:shown", ());
    Ok(())
}

pub fn show_settings<R: tauri::Runtime>(app: &AppHandle<R>) -> HostResult<()> {
    if app
        .state::<AppState>()
        .settings_detached
        .load(Ordering::SeqCst)
    {
        open_settings(app)
    } else {
        show_main(app);
        app.emit_to(MAIN_LABEL, "nav:settings", ())
            .map_err(|error| {
                HostError::with_detail(WINDOW_FAILED, "无法打开设置", error.to_string())
            })
    }
}

pub fn toggle_detached_settings<R: tauri::Runtime>(app: &AppHandle<R>) -> HostResult<()> {
    let window = app
        .get_window(SETTINGS_LABEL)
        .ok_or_else(|| HostError::new(WINDOW_FAILED, "独立设置窗口不存在"))?;
    if window_should_hide(
        window.is_visible().unwrap_or(false),
        window.is_focused().unwrap_or(false),
        window.is_minimized().unwrap_or(false),
    ) {
        hide_detached_settings(app, &window);
        Ok(())
    } else {
        open_settings(app)
    }
}

fn hide_detached_settings<R: tauri::Runtime>(app: &AppHandle<R>, window: &tauri::Window<R>) {
    let _ = window.hide();
    crate::hotkey::resume(app);
}

pub fn setup<R: tauri::Runtime>(app: &AppHandle<R>) -> HostResult<()> {
    let window = main_window(app)?;
    ensure_transparent(&window);
    log::info!(
        "主窗口 scale={} inner={:?} outer={:?}",
        window.scale_factor().unwrap_or(1.0),
        window.inner_size().ok(),
        window.outer_size().ok()
    );
    position_main(app, &window);

    Ok(())
}

#[tauri::command]
pub async fn window_show(app: AppHandle) {
    show_main(&app);
}

#[tauri::command]
pub async fn window_hide(app: AppHandle) {
    hide_main(&app);
}

#[tauri::command]
pub async fn window_toggle(app: AppHandle) {
    toggle_main(&app);
}

#[tauri::command]
pub async fn window_set_size(app: AppHandle, width: f64, height: f64) {
    let Ok(window) = main_window(&app) else {
        return;
    };
    apply_size(&app, &window, width, height);
    position_main(&app, &window);
}

#[tauri::command]
pub fn window_set_blur_suppressed(app: AppHandle, active: bool) {
    let state = app.state::<AppState>();
    state.blur_suppressed.store(active, Ordering::SeqCst);
}

#[tauri::command]
pub async fn window_open_settings(app: AppHandle) -> HostResult<()> {
    open_settings(&app)
}

/// 分离命令再次执行时，由设置 WebView 先转存页面状态，再确认收回主窗口。
pub fn toggle_settings_detached<R: tauri::Runtime>(app: &AppHandle<R>) -> HostResult<()> {
    if app
        .state::<AppState>()
        .settings_detached
        .load(Ordering::SeqCst)
    {
        app.emit_to(SETTINGS_LABEL, "settings:attach-request", ())
            .map_err(|error| {
                HostError::with_detail(WINDOW_FAILED, "无法收回设置窗口", error.to_string())
            })
    } else {
        open_settings(app)
    }
}

#[tauri::command]
pub async fn window_control(app: AppHandle, target: String, action: String) -> HostResult<()> {
    control_window(&app, &target, &action)
}

fn control_window<R: tauri::Runtime>(
    app: &AppHandle<R>,
    target: &str,
    action: &str,
) -> HostResult<()> {
    let label = match target {
        "settings" => SETTINGS_LABEL,
        _ => MAIN_LABEL,
    };
    let window = app
        .get_window(label)
        .ok_or_else(|| HostError::new(WINDOW_FAILED, "目标窗口不存在"))?;

    match action {
        "attach" if label == SETTINGS_LABEL => {
            // 先检查主窗口可用，失败时保留独立设置。
            main_window(app)?;
            let _ = window.hide();
            app.state::<AppState>()
                .settings_detached
                .store(false, Ordering::SeqCst);
            crate::hotkey::resume(app);
            show_main(app);
            let _ = app.emit_to(MAIN_LABEL, "nav:settings", ());
        }
        "minimize" => {
            let _ = window.minimize();
        }
        "maximize" => {
            let maximized = window.is_maximized().unwrap_or(false);
            let _ = if maximized {
                window.unmaximize()
            } else {
                window.maximize()
            };
        }
        "close" => {
            if label == SETTINGS_LABEL {
                hide_detached_settings(app, &window);
            } else {
                hide_window(app, &window);
            }
        }
        _ => {
            return Err(HostError::new(WINDOW_FAILED, "未知的窗口操作"));
        }
    }
    Ok(())
}

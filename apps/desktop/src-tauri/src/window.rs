use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, Monitor, PhysicalPosition, Window, WindowEvent};

use crate::error::{HostError, HostResult, WINDOW_FAILED};
use crate::state::AppState;

pub mod geometry;
use geometry::WorkArea;

pub const MAIN_LABEL: &str = "main";
pub const SETTINGS_LABEL: &str = "settings";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsViewState {
    pub value: crate::settings::Settings,
    pub revision: u64,
    pub section: String,
    pub search: String,
    pub scrolls: std::collections::BTreeMap<String, f64>,
    pub navigation_scroll: f64,
}

#[derive(Clone)]
pub struct SettingsTransfer {
    pub target: String,
    pub view: SettingsViewState,
}

fn transfer_settings<R: tauri::Runtime>(
    app: &AppHandle<R>,
    target: &str,
    view: SettingsViewState,
) -> HostResult<()> {
    if !matches!(target, MAIN_LABEL | SETTINGS_LABEL)
        || !matches!(
            view.section.as_str(),
            "general" | "shortcuts" | "plugins" | "about"
        )
    {
        return Err(HostError::new(WINDOW_FAILED, "设置迁移目标无效"));
    }
    let state = app.state::<AppState>();
    *state
        .settings_transfer
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(SettingsTransfer {
        target: target.into(),
        view,
    });
    let result = if target == SETTINGS_LABEL {
        open_settings(app)
    } else {
        control_window(app, SETTINGS_LABEL, "attach")
    };
    if result.is_err() {
        *state
            .settings_transfer
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
    }
    result
}

#[tauri::command]
pub async fn settings_transfer(
    app: AppHandle,
    target: String,
    view: SettingsViewState,
) -> HostResult<()> {
    transfer_settings(&app, &target, view)
}

#[tauri::command]
pub fn settings_transfer_get(
    window: tauri::Window,
    state: tauri::State<'_, AppState>,
) -> Option<SettingsViewState> {
    let mut transfer = state
        .settings_transfer
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if transfer
        .as_ref()
        .is_some_and(|transfer| transfer.target == window.label())
    {
        return transfer.take().map(|transfer| transfer.view);
    }
    None
}

/// 唤起只改变可见与焦点，持续置顶仅由设置变更控制。
pub fn set_main_layer<R: tauri::Runtime>(app: &AppHandle<R>, pinned: bool) -> HostResult<()> {
    main_window(app)?
        .set_always_on_top(pinned)
        .map_err(|error| HostError::with_detail(WINDOW_FAILED, "无法调整窗口层级", error))
}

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
    if window.label() == SETTINGS_LABEL {
        return app
            .get_window(MAIN_LABEL)
            .and_then(|main| main.current_monitor().ok().flatten())
            .or_else(|| window.primary_monitor().ok().flatten());
    }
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
        "remember" => {
            let saved = app
                .state::<AppState>()
                .remembered_window
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            saved
                .and_then(|saved| {
                    window
                        .available_monitors()
                        .ok()?
                        .into_iter()
                        .find(|monitor| monitor.name() == saved.monitor.as_ref())
                })
                .or_else(|| cursor_monitor(window))
        }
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
    if let Some(monitor) = monitor_for(app, window) {
        let size = WorkArea::from_monitor(&monitor).fit_size(width, height);
        let _ = window.set_size(size);
    } else {
        let _ = window.set_size(tauri::LogicalSize::new(width, height));
    }
}

/// Windows 下透明窗口偶尔会回落到白底，显式把原生背景设为全透明。
fn ensure_transparent<R: tauri::Runtime>(window: &tauri::Window<R>) {
    let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
}

fn hide_window<R: tauri::Runtime>(app: &AppHandle<R>, window: &tauri::Window<R>) {
    remember_main(app);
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

    let area = WorkArea::from_monitor(&monitor);
    let size = window
        .outer_size()
        .unwrap_or(tauri::PhysicalSize::new(720, 58));
    let state = app.state::<AppState>();
    let remember = window.label() == MAIN_LABEL
        && state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .value
            .window_position
            == "remember";
    let saved = state
        .remembered_window
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let position = if window.label() == SETTINGS_LABEL {
        area.center(size)
    } else {
        area.position(size, if remember { saved.as_ref() } else { None })
    };
    let _ = window.set_position(position);
}

pub fn show_main<R: tauri::Runtime>(app: &AppHandle<R>) {
    crate::clipboard::native::remember_target(app);
    let started = Instant::now();
    let Ok(window) = main_window(app) else {
        return;
    };
    crate::hotkey::resume(app);
    let state = app.state::<AppState>();
    state.blur_suppressed.store(false, Ordering::SeqCst);
    let _ = window.unminimize();
    ensure_transparent(&window);
    clamp_window_to_monitor(app, &window);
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

pub fn remember_main<R: tauri::Runtime>(app: &AppHandle<R>) {
    let Ok(window) = main_window(app) else {
        return;
    };
    let (Ok(position), Ok(Some(monitor))) = (window.outer_position(), window.current_monitor())
    else {
        return;
    };
    let area = monitor.work_area();
    let saved = geometry::RememberedWindow {
        x: position.x,
        y: position.y,
        monitor: monitor.name().cloned(),
        origin_x: area.position.x,
        origin_y: area.position.y,
        scale: monitor.scale_factor(),
    };
    let state = app.state::<AppState>();
    *state
        .remembered_window
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(saved.clone());
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if settings.file.file_name().is_some() {
        let path = settings.file.with_file_name("window-state.json");
        if let Err(error) = geometry::save(&path, &saved) {
            log::warn!("保存窗口位置失败：{error}");
        }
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

pub(crate) fn window_should_hide(visible: bool, focused: bool, minimized: bool) -> bool {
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
    let handle = app.clone();
    let label = label.to_owned();
    thread::spawn(move || {
        // 失焦回调在原生消息泵中执行，读取设置锁也必须放到后台。
        let (policy, delay) = {
            let state = handle.state::<AppState>();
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
        thread::sleep(wait);
        let state = handle.state::<AppState>();
        // 宿主两个窗口之间切焦点不隐藏或最小化，避免设置迁移丢失焦点。
        let other_label = if label == SETTINGS_LABEL {
            MAIN_LABEL
        } else {
            SETTINGS_LABEL
        };
        if handle
            .get_window(other_label)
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
        WindowEvent::ThemeChanged(theme) if window.label() == MAIN_LABEL => {
            let theme = *theme;
            tauri::async_runtime::spawn_blocking(move || {
                crate::plugins::theme::refresh(&app, Some(theme));
            });
        }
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
                    let _ = window.emit_to(window.label(), "window:geometry-changed", ());
                }
            });
        }
        WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. }
            if window.label() == MAIN_LABEL =>
        {
            let _ = window.emit_to(window.label(), "window:geometry-changed", ());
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
            let _ = app.emit("settings:window-state", ());
            crate::hotkey::resume(&app);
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
    position_main(app, window);
    apply_size(
        app,
        window,
        size.width as f64 / scale,
        size.height as f64 / scale,
    );
    position_main(app, window);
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
    crate::plugins::record::protect_window(&window)?;
    let was_detached = state.settings_detached.swap(true, Ordering::SeqCst);
    let _ = app.emit("settings:window-state", ());
    state.blur_suppressed.store(false, Ordering::SeqCst);
    let _ = window.unminimize();
    ensure_transparent(&window);
    let _ = window.show();
    if !was_detached {
        clamp_window_to_monitor(app, &window);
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

pub fn show_settings_section(app: &AppHandle, section: &str) -> HostResult<()> {
    let target = if app
        .state::<AppState>()
        .settings_detached
        .load(Ordering::SeqCst)
    {
        SETTINGS_LABEL
    } else {
        MAIN_LABEL
    };
    *app.state::<AppState>()
        .settings_section
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((target.into(), section.into()));
    show_settings(app)?;
    app.emit_to(target, "nav:settings-section", section)
        .map_err(|error| HostError::with_detail(WINDOW_FAILED, "无法打开设置栏目", error))
}

#[tauri::command]
pub fn settings_section_get(
    window: tauri::Window,
    state: tauri::State<'_, AppState>,
) -> Option<String> {
    let mut section = state
        .settings_section
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if section
        .as_ref()
        .is_some_and(|(target, _)| target == window.label())
    {
        return section.take().map(|(_, section)| section);
    }
    None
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
    let state = app.state::<AppState>();
    let pinned = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .always_on_top;
    set_main_layer(app, pinned)?;
    log::info!(
        "主窗口 scale={} inner={:?} outer={:?}",
        window.scale_factor().unwrap_or(1.0),
        window.inner_size().ok(),
        window.outer_size().ok()
    );
    clamp_window_to_monitor(app, &window);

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
pub async fn window_set_size(app: AppHandle, width: f64, height: f64, search: bool) {
    let Ok(window) = main_window(&app) else {
        return;
    };
    if !search {
        position_main(&app, &window);
        apply_size(&app, &window, width, height);
        position_main(&app, &window);
        return;
    }
    // 输入引发的尺寸变化保留当前屏幕与锚点；唤起时才选择光标屏。
    if let Ok(Some(monitor)) = window.current_monitor()
        && let Ok(position) = window.outer_position()
    {
        let area = WorkArea::from_monitor(&monitor);
        let bottom = area.y as f64 + area.height as f64;
        let available = ((bottom - position.y as f64) / area.scale - 8.0).max(58.0);
        let size = tauri::PhysicalSize::new(
            (width.min(area.width as f64 / area.scale) * area.scale).round() as u32,
            (height.min(available) * area.scale).round() as u32,
        );
        let _ = window.set_size(size);
    }
}

#[tauri::command]
pub async fn window_search_geometry(app: AppHandle) -> HostResult<f64> {
    let window = main_window(&app)?;
    let monitor = window
        .current_monitor()
        .map_err(|error| HostError::new(WINDOW_FAILED, error.to_string()))?
        .ok_or_else(|| HostError::new(WINDOW_FAILED, "无法读取主窗口显示器"))?;
    let position = window
        .outer_position()
        .map_err(|error| HostError::new(WINDOW_FAILED, error.to_string()))?;
    let size = window
        .outer_size()
        .map_err(|error| HostError::new(WINDOW_FAILED, error.to_string()))?;
    let (clamped, height) = WorkArea::from_monitor(&monitor).search_layout(position, size.width);
    if clamped != position {
        window
            .set_position(clamped)
            .map_err(|error| HostError::new(WINDOW_FAILED, error.to_string()))?;
    }
    Ok(height)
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
            let _ = app.emit("settings:window-state", ());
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

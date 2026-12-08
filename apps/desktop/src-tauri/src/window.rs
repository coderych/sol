use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use tauri::{
    AppHandle, Emitter, Manager, Monitor, PhysicalPosition, PhysicalSize, Window, WindowEvent,
};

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
            "general" | "shortcuts" | "plugins" | "sync" | "about"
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

pub(crate) fn is_focused<R: tauri::Runtime>(window: &tauri::Window<R>) -> bool {
    #[cfg(windows)]
    if let Ok(hwnd) = window.hwnd() {
        // Taskbar activation can precede WebView2 focus events; use the native
        // foreground window instead of the cached WebView focus state.
        return unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() == hwnd.0
        };
    }
    window.is_focused().unwrap_or(false)
}

fn main_window<R: tauri::Runtime>(app: &AppHandle<R>) -> HostResult<tauri::Window<R>> {
    app.get_window(MAIN_LABEL)
        .ok_or_else(|| HostError::new(WINDOW_FAILED, "主窗口不存在"))
}

#[cfg(target_os = "macos")]
fn cursor_point<R: tauri::Runtime>(_window: &tauri::Window<R>) -> Option<(f64, f64)> {
    // tao 的 cursor_position 会把逻辑点按主屏缩放换算，而 monitor_from_point
    // 按全局逻辑点命中，两者跨屏时不一致；直接读取同一坐标系的 Quartz 光标。
    let event = objc2_core_graphics::CGEvent::new(None)?;
    let point = objc2_core_graphics::CGEvent::location(Some(&event));
    Some((point.x, point.y))
}

#[cfg(not(target_os = "macos"))]
fn cursor_point<R: tauri::Runtime>(window: &tauri::Window<R>) -> Option<(f64, f64)> {
    let cursor = window.cursor_position().ok()?;
    Some((cursor.x, cursor.y))
}

fn cursor_monitor<R: tauri::Runtime>(window: &tauri::Window<R>) -> Option<Monitor> {
    let (x, y) = cursor_point(window)?;
    let mut nearest: Option<(f64, Monitor)> = None;
    for monitor in window.available_monitors().ok()? {
        let ratio = if cfg!(target_os = "macos") {
            let scale = monitor.scale_factor();
            if scale > 0.0 { scale } else { 1.0 }
        } else {
            1.0
        };
        let area = WorkArea::from_monitor(&monitor);
        if area.contains_point(x, y, ratio) {
            return Some(monitor);
        }
        // 光标位于菜单栏或任务栏等非工作区时，取中心最近的工作区兜底。
        let distance = area.center_distance(x, y, ratio);
        if nearest.as_ref().is_none_or(|(best, _)| distance < *best) {
            nearest = Some((distance, monitor));
        }
    }
    nearest.map(|(_, monitor)| monitor)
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
        let scale = monitor.scale_factor();
        let size = WorkArea::from_monitor(&monitor).fit_size(width, height);
        let _ = window.set_size(scaled_size(window, size, scale));
    } else {
        let _ = window.set_size(tauri::LogicalSize::new(width, height));
    }
}

/// set_size 是异步投递到主线程的，命令线程里立刻读 outer_size 仍是旧值；
/// 居中必须使用即将应用的目标尺寸。
fn target_size<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window: &tauri::Window<R>,
    width: f64,
    height: f64,
) -> tauri::PhysicalSize<u32> {
    if let Some(monitor) = monitor_for(app, window) {
        WorkArea::from_monitor(&monitor).fit_size(width, height)
    } else {
        let scale = window.scale_factor().unwrap_or(1.0);
        tauri::PhysicalSize::new(
            (width * scale).round() as u32,
            (height * scale).round() as u32,
        )
    }
}

/// Windows 下透明窗口偶尔会回落到白底，显式把原生背景设为全透明。
fn ensure_transparent<R: tauri::Runtime>(window: &tauri::Window<R>) {
    let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
}

/// macOS 的 set_position/set_size 会按窗口当前缩放把物理值换回逻辑点。
/// 跨不同 DPI 的显示器时必须先以目标屏缩放还原为逻辑点再投递，
/// 否则会按当前屏与目标屏的缩放比偏移，甚至落回原屏幕。
#[cfg(target_os = "macos")]
fn scale_ratio<R: tauri::Runtime>(window: &tauri::Window<R>, target_scale: f64) -> f64 {
    if target_scale <= 0.0 {
        return 1.0;
    }
    window.scale_factor().unwrap_or(target_scale) / target_scale
}

#[cfg(not(target_os = "macos"))]
fn scale_ratio<R: tauri::Runtime>(_window: &tauri::Window<R>, _target_scale: f64) -> f64 {
    1.0
}

fn scaled_position<R: tauri::Runtime>(
    window: &tauri::Window<R>,
    position: PhysicalPosition<i32>,
    target_scale: f64,
) -> PhysicalPosition<i32> {
    let ratio = scale_ratio(window, target_scale);
    if ratio == 1.0 {
        return position;
    }
    PhysicalPosition::new(
        (position.x as f64 * ratio).round() as i32,
        (position.y as f64 * ratio).round() as i32,
    )
}

fn scaled_size<R: tauri::Runtime>(
    window: &tauri::Window<R>,
    size: PhysicalSize<u32>,
    target_scale: f64,
) -> PhysicalSize<u32> {
    let ratio = scale_ratio(window, target_scale);
    if ratio == 1.0 {
        return size;
    }
    PhysicalSize::new(
        (size.width as f64 * ratio).round() as u32,
        (size.height as f64 * ratio).round() as u32,
    )
}

/// 启动器需要出现在所有 Space 并允许覆盖全屏应用，否则在别的 Space 唤起时会切回桌面。
#[cfg(target_os = "macos")]
fn join_all_spaces<R: tauri::Runtime>(window: &tauri::Window<R>) {
    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
    let Ok(raw) = window.ns_window() else {
        return;
    };
    let ns_window = unsafe { &*raw.cast::<NSWindow>() };
    ns_window.setCollectionBehavior(
        ns_window.collectionBehavior()
            | NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
}

pub(crate) fn hide_window_now<R: tauri::Runtime>(app: &AppHandle<R>, window: &tauri::Window<R>) {
    remember_main(app);
    let _ = window.hide();
    let _ = app.emit("window:hidden", ());
    crate::hotkey::resume(app);
}

pub(crate) fn hide_main_now<R: tauri::Runtime>(app: &AppHandle<R>) {
    if let Ok(window) = main_window(app) {
        hide_window_now(app, &window);
    }
}

/// 以目标显示器可用区域定位；窗口越界时夹回可用范围。
fn position_main<R: tauri::Runtime>(app: &AppHandle<R>, window: &tauri::Window<R>) {
    position_main_with(app, window, None);
}

fn position_main_with<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window: &tauri::Window<R>,
    size: Option<tauri::PhysicalSize<u32>>,
) {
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

    if window.label() == SETTINGS_LABEL {
        let _ = position_default(app, window, &monitor);
        return;
    }
    let area = WorkArea::from_monitor(&monitor);
    let size = size
        .or_else(|| window.outer_size().ok())
        .unwrap_or(tauri::PhysicalSize::new(720, 58));
    let state = app.state::<AppState>();
    let (remember, top) = {
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        (
            settings.value.window_position == "remember",
            settings.value.window_top,
        )
    };
    let saved = state
        .remembered_window
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let position = area.position(size, if remember { saved.as_ref() } else { None }, top);
    let _ = window.set_position(scaled_position(window, position, area.scale));
}

pub(crate) fn position_default<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window: &tauri::Window<R>,
    monitor: &Monitor,
) -> tauri::Result<()> {
    let top = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .window_top;
    let area = WorkArea::from_monitor(monitor);
    let scale = monitor.scale_factor();
    let position = area.position(window.outer_size()?, None, top);
    window.set_position(scaled_position(window, position, scale))?;
    // Moving across monitors may resize the window for the new DPI.
    let position = area.position(window.outer_size()?, None, top);
    window.set_position(scaled_position(window, position, scale))
}

pub(crate) fn refresh_default_positions(app: &AppHandle) {
    let state = app.state::<AppState>();
    let mut labels = vec![MAIN_LABEL.to_owned(), SETTINGS_LABEL.to_owned()];
    labels.extend(
        state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .values()
            .filter(|session| {
                matches!(session.presentation.as_str(), "detached" | "settings")
                    && session.context.get("imagePin").is_none()
            })
            .map(|session| session.window.clone()),
    );
    for label in labels {
        if let Some(window) = app.get_window(&label)
            && !window.is_minimized().unwrap_or(false)
            && !window.is_maximized().unwrap_or(false)
            && let Ok(Some(monitor)) = window.current_monitor()
        {
            if label == MAIN_LABEL {
                position_main(app, &window);
            } else {
                let _ = position_default(app, &window, &monitor);
            }
        }
    }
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
    focus_window(app, MAIN_LABEL);
    let _ = window.emit_to(window.label(), "window:shown", ());
    let elapsed = started.elapsed().as_millis() as u64;
    state
        .metrics
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .last_show_ms = Some(elapsed);
    log::info!("唤起耗时：{elapsed} ms");
}

/// 已显式切换到独立插件窗口时隐藏启动器，不触发“隐藏后返回搜索”的清理流程。
pub(crate) fn hide_main_silently<R: tauri::Runtime>(app: &AppHandle<R>) {
    if let Ok(window) = main_window(app) {
        let _ = window.hide();
    }
}

/// 收起分离设置窗口（若可见）；分离状态保留，快捷键仍可恢复。
pub(crate) fn hide_settings_window<R: tauri::Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_window(SETTINGS_LABEL)
        && window.is_visible().unwrap_or(false)
    {
        hide_detached_settings(app, &window);
    }
}

/// 把窗口带回前台并聚焦。Windows 前台锁可能拒绝首次 set_focus，
/// 短暂重试只在窗口仍未获得焦点时执行，避免长时间抢走用户焦点。
pub(crate) fn focus_window<R: tauri::Runtime>(app: &AppHandle<R>, label: &str) {
    let Some(window) = app.get_window(label) else {
        return;
    };
    bring_to_front(&window);
    let handle = app.clone();
    let label = label.to_owned();
    thread::spawn(move || {
        let mut delay = 40;
        for _ in 0..3 {
            thread::sleep(Duration::from_millis(delay));
            delay *= 2;
            let Some(window) = handle.get_window(&label) else {
                return;
            };
            if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
                return;
            }
            if is_focused(&window) {
                return;
            }
            bring_to_front(&window);
        }
    });
}

fn bring_to_front<R: tauri::Runtime>(window: &tauri::Window<R>) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
        };
        if let Ok(raw) = window.hwnd() {
            let hwnd: windows_sys::Win32::Foundation::HWND = raw.0;
            unsafe {
                if GetForegroundWindow() != hwnd && SetForegroundWindow(hwnd) == 0 {
                    // 系统拒绝前台切换时临时附加目标线程的输入队列，越过前台锁定限制。
                    let mut process = 0;
                    let thread = GetWindowThreadProcessId(hwnd, &mut process);
                    let current = GetCurrentThreadId();
                    let attached = AttachThreadInput(current, thread, 1) != 0;
                    BringWindowToTop(hwnd);
                    SetForegroundWindow(hwnd);
                    if attached {
                        AttachThreadInput(current, thread, 0);
                    }
                }
            }
        }
    }
    let _ = window.set_focus();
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

pub(crate) fn window_should_hide(visible: bool, focused: bool, minimized: bool) -> bool {
    visible && focused && !minimized
}

/// 任意其他 Sol 窗口（主窗口、设置窗口或 `plugin-window-*`）获得焦点即为应用内切焦点。
fn same_app_window_focused<'a>(
    label: &str,
    windows: impl IntoIterator<Item = (&'a str, bool)>,
) -> bool {
    windows
        .into_iter()
        .any(|(other, focused)| other != label && focused)
}

pub(crate) fn schedule_blur_hide<R: tauri::Runtime + 'static>(app: &AppHandle<R>, label: &str) {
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
        // 焦点只在 Sol 窗口之间移动（主窗口、分离设置、分离插件窗口）时不隐藏也不最小化。
        let same_app_focused = same_app_window_focused(
            &label,
            handle
                .windows()
                .iter()
                .map(|(label, window)| (label.as_str(), is_focused(window))),
        );
        if same_app_focused {
            return;
        }
        if let Some(window) = handle.get_window(&label) {
            if window.is_minimized().unwrap_or(false) {
                return;
            }
            match blur_action(
                &label,
                window.is_visible().unwrap_or(false),
                is_focused(&window),
                window.is_always_on_top().unwrap_or(false),
                state.blur_suppressed.load(Ordering::SeqCst)
                    || state.active_dialogs.load(Ordering::SeqCst) > 0
                    || state.native_menu_open.load(Ordering::SeqCst),
            ) {
                Some(BlurAction::Hide) => {
                    crate::navigation::hide_main(&handle, crate::navigation::HideKind::Stashed);
                }
                Some(BlurAction::Minimize) => {
                    let _ = window.minimize();
                }
                None => {}
            }
        }
    });
}

pub fn handle_window_event<R: tauri::Runtime + 'static>(window: &Window<R>, event: &WindowEvent) {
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
            // 读取客户区与应用 WebView 尺寸在同一主线程任务内完成，避免旧尺寸晚到覆盖。
            let label = window.label().to_string();
            tauri::async_runtime::spawn_blocking(move || {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let (Some(window), Some(webview)) =
                        (handle.get_window(&label), handle.get_webview(&label))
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
            });
        }
        WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. }
            if window.label() == MAIN_LABEL =>
        {
            let _ = window.emit_to(window.label(), "window:geometry-changed", ());
        }
        WindowEvent::CloseRequested { api, .. } if window.label() == MAIN_LABEL => {
            api.prevent_close();
            crate::navigation::hide_main(&app, crate::navigation::HideKind::Dismissed);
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

pub(crate) fn open_settings<R: tauri::Runtime>(app: &AppHandle<R>) -> HostResult<()> {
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
    if !was_detached {
        clamp_window_to_monitor(app, &window);
    }
    let _ = window.show();
    // 分离设置接管前台后收起启动器：主窗口回到搜索，下次唤起不恢复旧插件。
    crate::navigation::detached_settings_opened(app);
    if let Ok(main) = main_window(app)
        && main.is_visible().unwrap_or(false)
    {
        hide_window_now(app, &main);
    }
    focus_window(app, SETTINGS_LABEL);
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
        crate::navigation::open_settings_embedded(app, None)
    }
}

pub fn show_settings_section(app: &AppHandle, section: &str) -> HostResult<()> {
    if !app
        .state::<AppState>()
        .settings_detached
        .load(Ordering::SeqCst)
    {
        *app.state::<AppState>()
            .settings_section
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some((MAIN_LABEL.into(), section.into()));
        return crate::navigation::open_settings_embedded(app, Some(section));
    }
    *app.state::<AppState>()
        .settings_section
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((SETTINGS_LABEL.into(), section.into()));
    open_settings(app)?;
    app.emit_to(SETTINGS_LABEL, "nav:settings-section", section)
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
        is_focused(&window),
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
    #[cfg(target_os = "macos")]
    join_all_spaces(&window);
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
    crate::navigation::show_main_from_hotkey(&app);
}

#[tauri::command]
pub async fn window_hide(app: AppHandle) {
    crate::navigation::hide_main(&app, crate::navigation::HideKind::Dismissed);
}

#[tauri::command]
pub async fn window_toggle(app: AppHandle) {
    crate::navigation::toggle_main(&app);
}

/// 透明窗口仅改尺寸时 WebView2 可能不提交新帧（录制/点击强制重绘后才恢复）。
/// wry 只在父窗口 WM_MOVE 时通知 WebView2 合成器位置变化，因此尺寸生效后做一次
/// 1 像素往返移动，强制所有子 WebView 重新合成。
fn nudge_composition<R: tauri::Runtime>(window: tauri::Window<R>) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        let Ok(position) = window.outer_position() else {
            return;
        };
        let _ = window.set_position(tauri::PhysicalPosition::new(position.x + 1, position.y));
        tokio::time::sleep(std::time::Duration::from_millis(16)).await;
        let _ = window.set_position(position);
    });
}

#[tauri::command]
pub async fn window_set_size(
    app: AppHandle,
    width: f64,
    height: f64,
    search: bool,
    center: Option<bool>,
) {
    let Ok(window) = main_window(&app) else {
        return;
    };
    if !search {
        position_main(&app, &window);
        let monitor = monitor_for(&app, &window);
        let scale = monitor
            .as_ref()
            .map(|monitor| monitor.scale_factor())
            .unwrap_or(1.0);
        let size = target_size(&app, &window, width, height);
        let _ = window.set_size(scaled_size(&window, size, scale));
        if center.unwrap_or(false) {
            if let (Some(monitor), Ok(outer), Ok(inner)) =
                (monitor.as_ref(), window.outer_size(), window.inner_size())
            {
                // set_size 尚未落到主线程，外框尺寸用当前边框差补上，避免按内尺寸居中偏半条边框。
                let border = PhysicalSize::new(
                    outer.width.saturating_sub(inner.width),
                    outer.height.saturating_sub(inner.height),
                );
                let frame =
                    PhysicalSize::new(size.width + border.width, size.height + border.height);
                let _ = window.set_position(WorkArea::from_monitor(monitor).centered(frame));
            }
        } else {
            position_main_with(&app, &window, Some(size));
        }
        nudge_composition(window);
        return;
    }
    // 搜索保留当前屏幕与纵向锚点；从其他页面返回时按新宽度重新居中。
    if let Ok(Some(monitor)) = window.current_monitor()
        && let Ok(position) = window.outer_position()
    {
        let area = WorkArea::from_monitor(&monitor);
        let (remember, top_offset) = {
            let state = app.state::<AppState>();
            let settings = state
                .settings
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            (
                settings.value.window_position == "remember",
                settings.value.window_top,
            )
        };
        // 插件面板可能被垂直居中；退回搜索时若窗口仍很高，必须先把纵向锚点放回顶部，
        // 否则搜索框会停在屏幕中间，结果区可用高度也会被压缩。
        let requested = (height * area.scale).round() as u32;
        let leaving_tall = !remember
            && window.outer_size().is_ok_and(|current| {
                // 结果区展开最多约 380px；超过 460px 才视为从插件面板退回，
                // 避免收起搜索结果时把用户挪过的窗口弹回顶部。
                current.height > requested.saturating_add((200.0 * area.scale) as u32)
                    && current.height > (460.0 * area.scale) as u32
            });
        let base_y = if leaving_tall {
            area.y + (top_offset as f64 * area.scale).round() as i32
        } else {
            position.y
        };
        let bottom = area.y as f64 + area.height as f64;
        let available = ((bottom - base_y as f64) / area.scale - 8.0).max(58.0);
        let size = tauri::PhysicalSize::new(
            (width.min(area.width as f64 / area.scale) * area.scale).round() as u32,
            (height.min(available) * area.scale).round() as u32,
        );
        let recenter = window
            .outer_size()
            .is_ok_and(|current| current.width != size.width)
            && !remember;
        let _ = window.set_size(size);
        if recenter || leaving_tall {
            let x = if recenter {
                area.x + area.width.saturating_sub(size.width) as i32 / 2
            } else {
                position.x
            };
            let _ = window.set_position(PhysicalPosition::new(x, base_y));
            nudge_composition(window);
        }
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

fn control_window<R: tauri::Runtime + 'static>(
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
            let _ = window.set_always_on_top(false);
            let _ = window.hide();
            app.state::<AppState>()
                .settings_detached
                .store(false, Ordering::SeqCst);
            crate::hotkey::resume(app);
            let _ = app.emit("settings:window-state", ());
            crate::navigation::settings_attached(app);
            show_main(app);
            let _ = app.emit_to(MAIN_LABEL, "nav:settings", ());
        }
        "pin" => {
            window.set_always_on_top(true).map_err(|error| {
                HostError::with_detail(WINDOW_FAILED, "无法固定窗口", error.to_string())
            })?;
        }
        "unpin" => {
            window.set_always_on_top(false).map_err(|error| {
                HostError::with_detail(WINDOW_FAILED, "无法取消固定窗口", error.to_string())
            })?;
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
                crate::navigation::hide_main(app, crate::navigation::HideKind::Dismissed);
            }
        }
        _ => {
            return Err(HostError::new(WINDOW_FAILED, "未知的窗口操作"));
        }
    }
    Ok(())
}

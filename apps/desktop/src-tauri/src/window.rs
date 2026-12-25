use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
            "general" | "shortcuts" | "plugins" | "schedules" | "sync" | "about"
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
    let window = main_window(app)?;
    #[cfg(target_os = "macos")]
    {
        // 主窗口唤起期间保持浮动层级以覆盖全屏 Space；取消置顶仅在失焦且不隐藏时降回普通层。
        let floating = pinned || (window.is_visible().unwrap_or(false) && is_focused(&window));
        crate::platform::set_launcher_level(&window, floating);
    }
    #[cfg(not(target_os = "macos"))]
    window
        .set_always_on_top(pinned)
        .map_err(|error| HostError::with_detail(WINDOW_FAILED, "无法调整窗口层级", error))?;
    crate::plugins::confirm::sync_owner_layer(app, MAIN_LABEL, pinned);
    Ok(())
}

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq)]
enum BlurAction {
    Hide,
    Minimize,
    HideDetachedPlugin,
}

fn blur_delay(policy: &str, delay_ms: i64) -> Option<Duration> {
    match policy {
        "never" => None,
        "delay" => Some(Duration::from_millis(delay_ms.clamp(100, 2000) as u64)),
        _ => Some(Duration::from_millis(80)),
    }
}

fn tracks_blur_hide(label: &str) -> bool {
    matches!(label, MAIN_LABEL | SETTINGS_LABEL)
        || crate::plugins::sessions::is_plugin_window(label)
}

fn blur_action(
    label: &str,
    visible: bool,
    focused: bool,
    pinned: bool,
    suppressed: bool,
    detached_hides_on_blur: bool,
) -> Option<BlurAction> {
    if !visible || focused || suppressed {
        return None;
    }
    match label {
        MAIN_LABEL => Some(BlurAction::Hide),
        SETTINGS_LABEL if !pinned => Some(BlurAction::Minimize),
        _ if detached_hides_on_blur && !pinned => Some(BlurAction::HideDetachedPlugin),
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
    crate::platform::cursor_logical_point()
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

pub(crate) fn work_area_for_owner_or_cursor<R: tauri::Runtime>(
    app: &AppHandle<R>,
    owner_label: Option<&str>,
    fallback: &tauri::Window<R>,
) -> Option<WorkArea> {
    let monitor = owner_label
        .and_then(|label| app.get_window(label))
        .filter(|owner| owner.is_visible().unwrap_or(false))
        .and_then(|owner| owner.current_monitor().ok().flatten())
        .or_else(|| cursor_monitor(fallback))
        .or_else(|| fallback.primary_monitor().ok().flatten());
    monitor.as_ref().map(WorkArea::from_monitor)
}

pub(crate) fn scaled_position<R: tauri::Runtime>(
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

pub(crate) fn scaled_size<R: tauri::Runtime>(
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

/// 启动器需要以非激活面板出现在所有 Space 并允许覆盖全屏应用，否则唤起时会切回桌面。
#[cfg(target_os = "macos")]
fn configure_launcher_panel<R: tauri::Runtime>(window: &tauri::Window<R>) {
    crate::platform::configure_launcher_panel(window);
}

#[cfg(windows)]
fn trim_process_working_set() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

#[cfg(windows)]
fn set_webview_low_memory<R: tauri::Runtime>(window: &tauri::Window<R>, low: bool) {
    use webview_core::Interface;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        ICoreWebView2_19,
    };
    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    for webview in window.webviews() {
        let _ = webview.with_webview(move |wv| unsafe {
            if let Ok(core) = wv.controller().CoreWebView2()
                && let Ok(core19) = core.cast::<ICoreWebView2_19>()
            {
                let _ = core19.SetMemoryUsageTargetLevel(level);
            }
        });
    }
}

pub(crate) fn hide_window_now<R: tauri::Runtime>(app: &AppHandle<R>, window: &tauri::Window<R>) {
    remember_main(app);
    let _ = window.hide();
    crate::plugins::confirm::cancel_for_owner(app, window.label());
    let _ = app.emit("window:hidden", ());
    crate::hotkey::resume(app);
    #[cfg(windows)]
    {
        set_webview_low_memory(window, true);
        trim_process_working_set();
    }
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
    cancel_nudge();
    let _ = window.set_position(scaled_position(window, position, area.scale));
}

fn size_on_monitor<R: tauri::Runtime>(
    window: &tauri::Window<R>,
    target_scale: f64,
) -> tauri::Result<PhysicalSize<u32>> {
    let size = window.outer_size()?;
    let current_scale = window.scale_factor().unwrap_or(target_scale);
    if current_scale <= 0.0 || target_scale <= 0.0 || (current_scale - target_scale).abs() < 1e-6 {
        return Ok(size);
    }
    let ratio = target_scale / current_scale;
    Ok(PhysicalSize::new(
        (size.width as f64 * ratio).round() as u32,
        (size.height as f64 * ratio).round() as u32,
    ))
}

pub(crate) fn same_monitor(a: &Monitor, b: &Monitor) -> bool {
    a.name() == b.name() && a.position() == b.position() && a.size() == b.size()
}

/// 判断已存在的分离窗口是否需要按当前定位策略迁移到目标屏幕。
pub(crate) fn needs_monitor_move<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window: &tauri::Window<R>,
) -> bool {
    if window.is_maximized().unwrap_or(false) {
        return false;
    }
    let strategy = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .window_position
        .clone();
    if strategy == "remember" {
        return false;
    }
    let Some(target) = monitor_for(app, window) else {
        return false;
    };
    !window
        .current_monitor()
        .ok()
        .flatten()
        .is_some_and(|current| same_monitor(&current, &target))
}

pub(crate) fn position_centered<R: tauri::Runtime>(
    window: &tauri::Window<R>,
    monitor: &Monitor,
) -> tauri::Result<()> {
    let area = WorkArea::from_monitor(monitor);
    let scale = monitor.scale_factor();
    let position = area.centered(size_on_monitor(window, scale)?);
    window.set_position(scaled_position(window, position, scale))?;
    // Moving across monitors may resize the window for the new DPI.
    let position = area.centered(size_on_monitor(window, scale)?);
    window.set_position(scaled_position(window, position, scale))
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
    let position = area.position(size_on_monitor(window, scale)?, None, top);
    window.set_position(scaled_position(window, position, scale))?;
    // Moving across monitors may resize the window for the new DPI.
    let position = area.position(size_on_monitor(window, scale)?, None, top);
    window.set_position(scaled_position(window, position, scale))
}

/// 按当前窗口位置策略定位分离插件窗口：
/// - 首次建窗（`only_if_other_monitor = false`）始终落到目标屏幕；
/// - 复用已有窗口（`only_if_other_monitor = true`）仅在跨屏时迁移，同屏保留用户拖拽位置。
pub(crate) fn position_detached<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window: &tauri::Window<R>,
    center: bool,
    only_if_other_monitor: bool,
) -> tauri::Result<()> {
    if window.is_maximized().unwrap_or(false) {
        return Ok(());
    }
    if only_if_other_monitor && !needs_monitor_move(app, window) {
        return Ok(());
    }
    let Some(monitor) = monitor_for(app, window) else {
        return Ok(());
    };
    if let Some(name) = monitor.name() {
        let state = app.state::<AppState>();
        *state
            .last_monitor
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(name.clone());
    }
    if center {
        position_centered(window, &monitor)
    } else {
        position_default(app, window, &monitor)
    }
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
            .filter(|session| matches!(session.presentation.as_str(), "detached" | "settings"))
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
    #[cfg(windows)]
    set_webview_low_memory(&window, false);
    ensure_transparent(&window);
    #[cfg(target_os = "macos")]
    crate::platform::prepare_launcher_for_show(&window);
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
        crate::plugins::confirm::cancel_for_owner(app, MAIN_LABEL);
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

static FOCUS_GENERATION: AtomicU64 = AtomicU64::new(0);

#[cfg(windows)]
const FOCUS_GUARD_SUBCLASS_ID: usize = 0x534F_4C46;

#[cfg(windows)]
struct FocusGuardState<R: tauri::Runtime> {
    app: AppHandle<R>,
    label: String,
    block_alt_menu: bool,
}

#[cfg(windows)]
fn has_visible_child_focus(hwnd: windows_sys::Win32::Foundation::HWND) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GA_ROOT, GUITHREADINFO, GetAncestor, GetForegroundWindow, GetGUIThreadInfo,
        GetWindowThreadProcessId, IsWindowVisible,
    };
    unsafe {
        if GetForegroundWindow() != hwnd {
            return false;
        }
        let mut pid = 0;
        let tid = GetWindowThreadProcessId(hwnd, &mut pid);
        if tid == 0 {
            return false;
        }
        let mut info: GUITHREADINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut info) == 0 {
            return false;
        }
        let focused = info.hwndFocus;
        !focused.is_null()
            && focused != hwnd
            && GetAncestor(focused, GA_ROOT) == hwnd
            && IsWindowVisible(focused) != 0
    }
}

fn is_ready_for_input<R: tauri::Runtime>(window: &tauri::Window<R>) -> bool {
    #[cfg(windows)]
    {
        is_focused(window)
            && match window.hwnd() {
                Ok(hwnd) => has_visible_child_focus(hwnd.0),
                Err(_) => true,
            }
    }
    #[cfg(not(windows))]
    {
        is_focused(window)
    }
}

/// 计算目标窗口当前应该持有键盘焦点的 WebView 标签。
///
/// Windows 多 WebView 窗口存在两类上游焦点缺陷：
/// 1. wry 在销毁子 WebView 时会误卸载父窗口的 `WM_SETFOCUS` 子类；
/// 2. tauri-runtime-wry 的 `FocusState` 会在内嵌插件隐藏或 reparent 分离后指向已隐藏/已迁出的子 WebView。
///
/// 因此窗口激活与焦点重试必须按宿主权威视图显式聚焦对应 WebView。
pub(crate) fn active_webview_label<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window_label: &str,
) -> Option<String> {
    let state = app.state::<AppState>();
    if window_label == MAIN_LABEL {
        let plugin_id = {
            let nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
            nav.active_plugin_id().map(ToOwned::to_owned)
        };
        if let Some(session_id) = plugin_id {
            let candidate = {
                let sessions = state
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                sessions
                    .entries
                    .get(&session_id)
                    .filter(|session| {
                        !session.idle.disposing
                            && session.window == MAIN_LABEL
                            && session.visible
                            && (session.header == "none"
                                || session.sub_input.is_null()
                                || session
                                    .sub_input
                                    .get("focus")
                                    .and_then(serde_json::Value::as_bool)
                                    == Some(true))
                    })
                    .and_then(|session| session.webview.clone())
            };
            if let Some(view) = candidate {
                let dialog_open = state
                    .plugins
                    .preference_dialogs
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .contains_key(&session_id);
                if !dialog_open {
                    return Some(view);
                }
            }
        }
        return Some(MAIN_LABEL.to_owned());
    }
    if window_label == SETTINGS_LABEL || window_label == crate::plugins::confirm::WINDOW_LABEL {
        return Some(window_label.to_owned());
    }
    let session = {
        let sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        sessions
            .entries
            .values()
            .find(|session| !session.idle.disposing && session.window == window_label)
            .cloned()
    };
    if let Some(session) = session {
        let dialog_open = state
            .plugins
            .preference_dialogs
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains_key(&session.id);
        let content_focus = !dialog_open
            && (session.header == "none"
                || session.presentation == "overlay"
                || session.sub_input.is_null()
                || session
                    .sub_input
                    .get("focus")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true));
        if content_focus && let Some(view) = session.webview {
            return Some(view);
        }
        return Some(format!("plugin-shell-{}", session.id));
    }
    Some(window_label.to_owned())
}

pub(crate) fn focus_active_webview<R: tauri::Runtime>(app: &AppHandle<R>, window_label: &str) {
    let Some(window) = app.get_window(window_label) else {
        return;
    };
    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
        return;
    }
    let Some(webview_label) = active_webview_label(app, window_label) else {
        return;
    };
    if let Some(view) = app.get_webview(&webview_label) {
        let _ = view.set_focus();
    }
}

#[cfg(windows)]
unsafe extern "system" fn focus_guard_proc<R: tauri::Runtime + 'static>(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
    id: usize,
    ref_data: usize,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SC_KEYMENU, WM_NCDESTROY, WM_SETFOCUS, WM_SYSCOMMAND,
    };

    if msg == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(focus_guard_proc::<R>), id);
            if ref_data != 0 {
                drop(Box::from_raw(ref_data as *mut FocusGuardState<R>));
            }
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
    }

    // 无边框窗口没有系统菜单栏：全局快捷键（如 Alt+Space）切回窗口后，
    // 迟到的裸 Alt 松开可能触发 SC_KEYMENU 菜单循环，导致后续按键被吞掉。
    if msg == WM_SYSCOMMAND
        && ref_data != 0
        && (wparam as u32 & 0xfff0) == SC_KEYMENU
        && lparam == 0
    {
        let guard = unsafe { &*(ref_data as *const FocusGuardState<R>) };
        if guard.block_alt_menu {
            return 0;
        }
    }

    let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };

    if msg == WM_SETFOCUS && ref_data != 0 {
        let guard = unsafe { &*(ref_data as *const FocusGuardState<R>) };
        let handle = guard.app.clone();
        let label = guard.label.clone();
        let _ = guard.app.run_on_main_thread(move || {
            if let Some(window) = handle.get_window(&label)
                && window.is_visible().unwrap_or(false)
                && !window.is_minimized().unwrap_or(false)
                && is_focused(&window)
                && !is_ready_for_input(&window)
            {
                focus_active_webview(&handle, &label);
            }
        });
    }

    result
}

/// 为 Windows 交互窗口安装独立的 `WM_SETFOCUS` 兜底子类：
/// 即使 wry 子类被卸载或 tauri-runtime-wry 的多 WebView 焦点状态失效，
/// Alt+Tab / 任务栏点击 / 系统激活窗口时仍把焦点转交到正确的可见 WebView。
pub(crate) fn install_focus_guard<R: tauri::Runtime + 'static>(
    app: &AppHandle<R>,
    window: &tauri::Window<R>,
) {
    #[cfg(windows)]
    {
        if window.hwnd().is_err() {
            return;
        }
        let handle = app.clone();
        let label = window.label().to_owned();
        let _ = app.run_on_main_thread(move || {
            use windows_sys::Win32::UI::Shell::{GetWindowSubclass, SetWindowSubclass};
            let Some(window) = handle.get_window(&label) else {
                return;
            };
            let Ok(raw) = window.hwnd() else {
                return;
            };
            let mut existing = 0usize;
            unsafe {
                if GetWindowSubclass(
                    raw.0,
                    Some(focus_guard_proc::<R>),
                    FOCUS_GUARD_SUBCLASS_ID,
                    &mut existing,
                ) != 0
                {
                    return;
                }
                let state = Box::new(FocusGuardState {
                    app: handle.clone(),
                    label,
                    block_alt_menu: !window.is_decorated().unwrap_or(false),
                });
                let ptr = Box::into_raw(state) as usize;
                if SetWindowSubclass(
                    raw.0,
                    Some(focus_guard_proc::<R>),
                    FOCUS_GUARD_SUBCLASS_ID,
                    ptr,
                ) == 0
                {
                    drop(Box::from_raw(ptr as *mut FocusGuardState<R>));
                }
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (app, window);
    }
}

/// 把窗口带回前台并聚焦其当前活跃 WebView。Windows 前台锁可能拒绝首次激活，
/// 或多 WebView 窗口在隐藏/分离后把焦点留在外层 HWND / 隐藏子 WebView 上；
/// 短暂重试带代数保护，避免旧请求晚到抢回焦点，且所有原生操作均在主线程执行。
pub(crate) fn focus_window<R: tauri::Runtime + 'static>(app: &AppHandle<R>, label: &str) {
    let generation = FOCUS_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = app.clone();
    let label_owned = label.to_owned();
    let _ = app.run_on_main_thread(move || {
        if FOCUS_GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        if let Some(window) = handle.get_window(&label_owned)
            && window.is_visible().unwrap_or(false)
            && !window.is_minimized().unwrap_or(false)
        {
            bring_to_front_on_main_thread(&window);
            focus_active_webview(&handle, &label_owned);
        }
    });
    let handle = app.clone();
    let label = label.to_owned();
    tauri::async_runtime::spawn(async move {
        let mut delay = 40;
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            delay *= 2;
            if FOCUS_GENERATION.load(Ordering::SeqCst) != generation {
                return;
            }
            let Some(window) = handle.get_window(&label) else {
                return;
            };
            if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
                return;
            }
            if is_ready_for_input(&window) {
                return;
            }
            let inner = handle.clone();
            let target = label.clone();
            let _ = handle.run_on_main_thread(move || {
                if FOCUS_GENERATION.load(Ordering::SeqCst) != generation {
                    return;
                }
                if let Some(window) = inner.get_window(&target)
                    && window.is_visible().unwrap_or(false)
                    && !window.is_minimized().unwrap_or(false)
                    && !is_ready_for_input(&window)
                {
                    bring_to_front_on_main_thread(&window);
                    focus_active_webview(&inner, &target);
                }
            });
        }
    });
}

pub(crate) fn bring_to_front_on_main_thread<R: tauri::Runtime>(window: &tauri::Window<R>) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, HWND_TOPMOST,
            IsIconic, IsWindow, IsWindowVisible, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow,
            SetWindowPos,
        };
        if let Ok(raw) = window.hwnd() {
            let hwnd: windows_sys::Win32::Foundation::HWND = raw.0;
            let topmost = window.is_always_on_top().unwrap_or(false);
            unsafe {
                if IsWindow(hwnd) == 0 || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                    return;
                }
                // 置顶窗口（如截图/录屏覆盖层）再次显示时显式重申 HWND_TOPMOST，
                // 确保其 Z-order 压过同样置顶的主启动器窗口，避免启动器遮挡并吃掉鼠标/ESC。
                if topmost {
                    SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
                }
                BringWindowToTop(hwnd);
                let fg = GetForegroundWindow();
                if fg != hwnd && SetForegroundWindow(hwnd) == 0 {
                    // 仅在主线程附加当前前台窗口线程以越过前台锁，绝不从无消息队列的后台线程附加到主线程。
                    let mut process = 0;
                    let fg_thread = if !fg.is_null() {
                        GetWindowThreadProcessId(fg, &mut process)
                    } else {
                        0
                    };
                    let current = GetCurrentThreadId();
                    let attached = fg_thread != 0
                        && fg_thread != current
                        && AttachThreadInput(current, fg_thread, 1) != 0;
                    if topmost {
                        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
                    }
                    BringWindowToTop(hwnd);
                    SetForegroundWindow(hwnd);
                    if attached {
                        AttachThreadInput(current, fg_thread, 0);
                    }
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    if crate::platform::focus_panel_on_main_thread(window) {
        return;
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
    let changed = {
        let mut slot = state
            .remembered_window
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if slot.as_ref() == Some(&saved) {
            false
        } else {
            *slot = Some(saved.clone());
            true
        }
    };
    if !changed {
        return;
    }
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

/// 仅当目标窗口本身或归属它的确认弹窗持有焦点时，失焦后才视为仍处于同一交互上下文。
/// 焦点切向分离插件窗口、独立设置窗口或其他外部窗口均属于离开当前窗口，必须按失焦策略处理。
fn blur_keeps_focus(
    label: &str,
    self_focused: bool,
    confirm_owner: Option<&str>,
    confirm_focused: bool,
) -> bool {
    self_focused || (confirm_focused && confirm_owner == Some(label))
}

fn window_or_owned_confirm_focused<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window: &tauri::Window<R>,
) -> bool {
    let label = window.label();
    let confirm_owner = crate::plugins::confirm::active_owner(app);
    let confirm_focused = confirm_owner.as_deref() == Some(label)
        && app
            .get_window(crate::plugins::confirm::WINDOW_LABEL)
            .is_some_and(|confirm| confirm.is_visible().unwrap_or(false) && is_focused(&confirm));
    blur_keeps_focus(
        label,
        is_focused(window),
        confirm_owner.as_deref(),
        confirm_focused,
    )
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
    tauri::async_runtime::spawn(async move {
        // 失焦回调在原生消息泵中执行，读取设置锁也必须放到后台。
        let (policy, delay, always_on_top) = {
            let state = handle.state::<AppState>();
            let settings = state
                .settings
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            (
                settings.value.blur_policy.clone(),
                settings.value.blur_delay_ms,
                settings.value.always_on_top,
            )
        };
        let Some(wait) = blur_delay(&policy, delay) else {
            #[cfg(target_os = "macos")]
            if label == MAIN_LABEL
                && !always_on_top
                && let Some(window) = handle.get_window(&label)
                && !window_or_owned_confirm_focused(&handle, &window)
            {
                crate::platform::set_launcher_level(&window, false);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = always_on_top;
            return;
        };
        let is_plugin_window = crate::plugins::sessions::is_plugin_window(&label);
        if is_plugin_window
            && !crate::plugins::sessions::blur_hides_detached_window(&handle, &label)
        {
            return;
        }
        tokio::time::sleep(wait).await;
        let state = handle.state::<AppState>();
        if let Some(window) = handle.get_window(&label) {
            if window.is_minimized().unwrap_or(false) {
                return;
            }
            let detached_hides_on_blur = is_plugin_window
                && crate::plugins::sessions::blur_hides_detached_window(&handle, &label);
            match blur_action(
                &label,
                window.is_visible().unwrap_or(false),
                window_or_owned_confirm_focused(&handle, &window),
                window.is_always_on_top().unwrap_or(false),
                state.blur_suppressed.load(Ordering::SeqCst)
                    || state.active_dialogs.load(Ordering::SeqCst) > 0
                    || state.native_menu_open.load(Ordering::SeqCst),
                detached_hides_on_blur,
            ) {
                Some(BlurAction::Hide) => {
                    crate::navigation::hide_main(&handle, crate::navigation::HideKind::Stashed);
                }
                Some(BlurAction::Minimize) => {
                    let _ = window.minimize();
                    crate::plugins::confirm::cancel_for_owner(&handle, &label);
                }
                Some(BlurAction::HideDetachedPlugin) => {
                    crate::plugins::sessions::hide_detached_on_blur(&handle, &label);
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
                    if label != MAIN_LABEL {
                        let _ = window.emit_to(window.label(), "window:geometry-changed", ());
                    }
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
            crate::navigation::hide_main(&app, crate::navigation::HideKind::Dismissed);
        }
        WindowEvent::CloseRequested { api, .. } if window.label() == SETTINGS_LABEL => {
            api.prevent_close();
            let _ = window.hide();
            crate::plugins::confirm::cancel_for_owner(&app, SETTINGS_LABEL);
            crate::hotkey::resume(&app);
            #[cfg(target_os = "macos")]
            crate::plugins::sessions::sync_macos_standalone_state(&app, None, false);
        }
        WindowEvent::CloseRequested { api, .. }
            if window.label() == crate::plugins::toast::WINDOW_LABEL =>
        {
            api.prevent_close();
            let _ = window.hide();
        }
        WindowEvent::CloseRequested { api, .. }
            if window.label() == crate::plugins::confirm::WINDOW_LABEL =>
        {
            api.prevent_close();
            crate::plugins::confirm::cancel_active(&app);
        }
        WindowEvent::Destroyed if window.label() == SETTINGS_LABEL => {
            crate::plugins::confirm::cancel_for_owner(&app, SETTINGS_LABEL);
            app.state::<AppState>()
                .settings_detached
                .store(false, Ordering::SeqCst);
            let _ = app.emit("settings:window-state", ());
            crate::hotkey::resume(&app);
            #[cfg(target_os = "macos")]
            crate::plugins::sessions::sync_macos_standalone_state(&app, None, false);
        }
        #[cfg(target_os = "macos")]
        WindowEvent::Focused(true) if window.label() == SETTINGS_LABEL => {
            crate::plugins::sessions::sync_macos_standalone_state(
                &app,
                Some(SETTINGS_LABEL),
                false,
            );
        }
        WindowEvent::Focused(false) if tracks_blur_hide(window.label()) => {
            schedule_blur_hide(&app, window.label());
        }
        WindowEvent::Focused(false) if window.label() == crate::plugins::confirm::WINDOW_LABEL => {
            if let Some(owner) = crate::plugins::confirm::active_owner(&app)
                && tracks_blur_hide(&owner)
            {
                schedule_blur_hide(&app, &owner);
            }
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

struct CreatingGuard<'a>(&'a AtomicBool);

impl Drop for CreatingGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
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
        let _creating_guard = CreatingGuard(&state.settings_window_creating);
        let config = app
            .config()
            .app
            .windows
            .iter()
            .find(|config| config.label == SETTINGS_LABEL)
            .ok_or_else(|| HostError::new(WINDOW_FAILED, "独立设置窗口配置不存在"))?;
        let builder = tauri::WebviewWindowBuilder::from_config(app, config).map_err(|error| {
            HostError::with_detail(WINDOW_FAILED, "无法创建独立设置窗口", error)
        })?;
        #[cfg(target_os = "macos")]
        let builder = builder
            .decorations(true)
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
        let built = builder
            .build()
            .map(|window| window.as_ref().window())
            .map_err(|error| {
                HostError::with_detail(WINDOW_FAILED, "无法创建独立设置窗口", error)
            })?;
        #[cfg(target_os = "macos")]
        crate::platform::configure_detached_window(&built, false);
        built
    };
    install_focus_guard(app, &window);
    let was_detached = state.settings_detached.swap(true, Ordering::SeqCst);
    let _ = app.emit("settings:window-state", ());
    state.blur_suppressed.store(false, Ordering::SeqCst);
    let _ = window.unminimize();
    #[cfg(windows)]
    set_webview_low_memory(&window, false);
    ensure_transparent(&window);
    if !was_detached {
        clamp_window_to_monitor(app, &window);
    }
    #[cfg(target_os = "macos")]
    crate::plugins::sessions::sync_macos_standalone_state(app, Some(SETTINGS_LABEL), true);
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
    crate::plugins::confirm::cancel_for_owner(app, SETTINGS_LABEL);
    crate::hotkey::resume(app);
    #[cfg(target_os = "macos")]
    crate::plugins::sessions::sync_macos_standalone_state(app, None, false);
}

fn ensure_main_window<R: tauri::Runtime>(app: &AppHandle<R>) -> HostResult<tauri::Window<R>> {
    if let Some(window) = app.get_window(MAIN_LABEL) {
        return Ok(window);
    }
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|config| config.label == MAIN_LABEL)
        .ok_or_else(|| HostError::new(WINDOW_FAILED, "主窗口配置不存在"))?;
    let builder = tauri::WebviewWindowBuilder::from_config(app, config)
        .map_err(|error| HostError::with_detail(WINDOW_FAILED, "无法创建主窗口", error))?;
    #[cfg(target_os = "macos")]
    let built = crate::platform::with_panel_window(|| builder.build());
    #[cfg(not(target_os = "macos"))]
    let built = builder.build();
    built
        .map(|window| window.as_ref().window())
        .map_err(|error| HostError::with_detail(WINDOW_FAILED, "无法创建主窗口", error))
}

pub fn setup<R: tauri::Runtime>(app: &AppHandle<R>) -> HostResult<()> {
    let window = ensure_main_window(app)?;
    #[cfg(target_os = "macos")]
    configure_launcher_panel(&window);
    ensure_transparent(&window);
    install_focus_guard(app, &window);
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

static NUDGE_GENERATION: AtomicU64 = AtomicU64::new(0);

fn cancel_nudge() {
    NUDGE_GENERATION.fetch_add(1, Ordering::SeqCst);
}

/// 透明窗口仅改尺寸时 WebView2 可能不提交新帧（录制/点击强制重绘后才恢复）。
/// wry 只在父窗口 WM_MOVE 时通知 WebView2 合成器位置变化，因此尺寸生效后做一次
/// 1 像素往返移动，强制所有子 WebView 重新合成。
#[cfg(windows)]
fn nudge_composition<R: tauri::Runtime>(window: tauri::Window<R>) {
    let generation = NUDGE_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(120)).await;
        if NUDGE_GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        let Ok(position) = window.outer_position() else {
            return;
        };
        let base = (position.x, position.y);
        let mover = window.clone();
        let _ = window.run_on_main_thread(move || {
            if NUDGE_GENERATION.load(Ordering::SeqCst) == generation {
                let _ = mover.set_position(PhysicalPosition::new(base.0 + 1, base.1));
            }
        });
        tokio::time::sleep(Duration::from_millis(16)).await;
        let restorer = window.clone();
        let _ = window.run_on_main_thread(move || {
            if NUDGE_GENERATION.load(Ordering::SeqCst) != generation {
                return;
            }
            // 仅在窗口仍停留在本次临时偏移时恢复，避免覆盖期间显式设置的新位置。
            if let Ok(current) = restorer.outer_position()
                && current.x == base.0 + 1
                && current.y == base.1
            {
                let _ = restorer.set_position(PhysicalPosition::new(base.0, base.1));
            }
        });
    });
}

#[cfg(not(windows))]
fn nudge_composition<R: tauri::Runtime>(_window: tauri::Window<R>) {}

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
        cancel_nudge();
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
        let move_to = (recenter || leaving_tall).then(|| {
            let x = area.x + area.width.saturating_sub(size.width) as i32 / 2;
            PhysicalPosition::new(x, base_y)
        });
        if move_to.is_some() {
            cancel_nudge();
        }
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(window) = handle.get_window(MAIN_LABEL) {
                let _ = window.set_size(size);
                if let Some(target) = move_to {
                    let _ = window.set_position(target);
                }
                if let (Some(webview), Ok(inner)) =
                    (handle.get_webview(MAIN_LABEL), window.inner_size())
                {
                    let _ = webview.set_auto_resize(false);
                    let _ = webview.set_bounds(tauri::Rect {
                        position: tauri::Position::Physical(PhysicalPosition::new(0, 0)),
                        size: tauri::Size::Physical(inner),
                    });
                }
            }
        });
        if move_to.is_none() {
            // 位置变化本身会触发 WM_MOVE 刷新合成；仅在只改尺寸时做往返微移。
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
            crate::plugins::confirm::cancel_for_owner(app, SETTINGS_LABEL);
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
            crate::plugins::confirm::sync_owner_layer(app, label, true);
        }
        "unpin" => {
            window.set_always_on_top(false).map_err(|error| {
                HostError::with_detail(WINDOW_FAILED, "无法取消固定窗口", error.to_string())
            })?;
            crate::plugins::confirm::sync_owner_layer(app, label, false);
        }
        "minimize" => {
            let _ = window.minimize();
            crate::plugins::confirm::cancel_for_owner(app, label);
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

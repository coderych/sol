use super::CommandInfo;
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl};

pub(crate) fn focus_main_webview<R: tauri::Runtime>(app: &AppHandle<R>) {
    if app
        .get_window("main")
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false)
        && let Some(view) = app.get_webview("main")
    {
        let _ = view.set_focus();
    }
}

#[derive(Clone, Debug)]
pub struct LauncherReturn {
    pub query: String,
    pub opened_at: Instant,
}

const LAUNCHER_RETURN_WINDOW: Duration = Duration::from_secs(3);

#[derive(Clone, Debug)]
pub struct Session {
    pub id: String,
    pub plugin_id: String,
    pub command_id: Option<String>,
    pub window: String,
    pub webview: Option<String>,
    pub presentation: String,
    pub header: String,
    pub chrome: String,
    pub title: String,
    pub window_options: super::manifest::WindowOptions,
    /// 插件通过 `ui.setWindowSize` 声明的逻辑窗口尺寸，优先于清单默认值。
    /// 宿主初始布局与后续 Header 信息都以它为准，避免与插件动态调整互相覆盖。
    pub window_size: Option<(f64, f64)>,
    pub context: Value,
    pub ready: bool,
    pub precreated: bool,
    pub shown: bool,
    /// 外壳页已挂载 Header 并报告就绪；分离窗口在此前保持隐藏。
    pub shell_ready: bool,
    pub entered: tokio::sync::watch::Sender<Option<bool>>,
    pub visible: bool,
    /// 托盘最小化会隐藏原生窗口，但仍保留“用户最小化”的语义，空闲回收不将其当作后台隐藏。
    pub minimized: bool,
    /// 窗口当前是否隐藏任务栏图标；overlay 选区/录制期间为 true，Windows 下同步维护 WS_EX_TOOLWINDOW 防止遮挡判定令浏览器视频黑屏。
    pub skip_taskbar: bool,
    pub escape_enabled: bool,
    /// 启动器最近一次直接打开本窗口的记录；用于短时间内返回启动器并还原搜索。
    pub launcher_return: Option<LauncherReturn>,
    pub idle: super::idle::Idle,
    pub terminal: Option<Value>,
    pub sub_input: Value,
    pub input_resources: super::input::Resources,
    pub parent: Option<super::command_calls::Parent>,
    pub call_chain: Vec<String>,
    pub paste_target: Option<crate::clipboard::native::Target>,
    pub overlay_return_window: Option<String>,
    /// 开发预览页面直接加载本机开发服务器，恢复 Vite HMR。
    pub origin: Option<String>,
}

impl Session {
    pub(super) fn takes_overlay_keys(&self) -> bool {
        self.presentation == "overlay"
            && self.visible
            && self.skip_taskbar
            && self.window_options.ignore_cursor_events != Some(true)
            && self.webview.is_some()
    }

    fn created_window(&self) -> bool {
        self.context["trigger"] == "window"
    }

    pub(super) fn can_reuse(&self, command_id: &str, multiple: bool) -> bool {
        self.command_id.as_deref() == Some(command_id)
            && !self.created_window()
            && (self.precreated || !multiple)
    }
}

#[derive(Default)]
pub struct Sessions {
    pub entries: HashMap<String, Session>,
    pub dialogs: HashMap<String, usize>,
    pub cursor_watch_gen: HashMap<String, u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunRequest {
    pub command_id: String,
    #[serde(default)]
    pub query: String,
    pub input: Option<Value>,
    pub args: Option<Value>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub session_id: String,
    pub plugin_id: String,
    pub name: String,
    pub icon_url: String,
    pub presentation: String,
    pub detachable: bool,
    pub attachable: bool,
    pub settings: bool,
    pub escape_enabled: bool,
    pub behavior_availability: super::preferences::Availability,
    pub sub_input: Value,
    pub header: String,
    pub chrome: String,
    pub title: String,
    pub always_on_top: bool,
    pub transparent: bool,
    pub ignore_cursor_events: bool,
    pub insets: super::manifest::WindowInsets,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub center: bool,
    pub development: bool,
}

pub fn get(app: &AppHandle, id: &str) -> HostResult<Session> {
    app.state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .get(id)
        .filter(|session| !session.idle.disposing)
        .cloned()
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "会话已销毁"))
}

pub(crate) fn active_selection_overlay(app: &AppHandle) -> Option<Session> {
    app.state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .find(|entry| entry.takes_overlay_keys())
        .cloned()
}

pub(crate) fn escape_selection(app: &AppHandle, session: &Session) {
    if session.escape_enabled {
        event(
            app,
            session,
            "default-action",
            &json!({"action": "escape", "source": "host"}),
        );
    }
}

pub(super) fn record_launcher_return<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session: &Session,
    trigger: &str,
    query: &str,
) {
    let returning = (trigger == "launcher"
        && matches!(session.presentation.as_str(), "embedded" | "detached"))
    .then(|| LauncherReturn {
        query: query.to_owned(),
        opened_at: Instant::now(),
    });
    let state = app.state::<AppState>();
    let mut sessions = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(current) = sessions.entries.get_mut(&session.id)
        && current.window == session.window
    {
        current.launcher_return = returning;
    }
}

pub(crate) fn take_recent_launcher_return<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session: &Session,
) -> Option<String> {
    let state = app.state::<AppState>();
    let mut sessions = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let current = sessions.entries.get_mut(&session.id)?;
    if current.window != session.window
        || !matches!(current.presentation.as_str(), "embedded" | "detached")
        || current.idle.disposing
    {
        return None;
    }
    let recent = current
        .launcher_return
        .as_ref()
        .is_some_and(|returning| returning.opened_at.elapsed() < LAUNCHER_RETURN_WINDOW);
    if recent {
        current.launcher_return.take().map(|value| value.query)
    } else {
        current.launcher_return = None;
        None
    }
}

pub(crate) fn clear_launcher_return<R: tauri::Runtime>(app: &AppHandle<R>, id: &str) {
    if let Some(current) = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .get_mut(id)
    {
        current.launcher_return = None;
    }
}

fn mark_launcher_return_shown<R: tauri::Runtime>(app: &AppHandle<R>, session: &Session) {
    let state = app.state::<AppState>();
    let mut sessions = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(current) = sessions.entries.get_mut(&session.id)
        && current.window == session.window
        && current.presentation == "detached"
        && let Some(returning) = current.launcher_return.as_mut()
    {
        returning.opened_at = Instant::now();
    }
}

pub fn event<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session: &Session,
    kind: &str,
    payload: &Value,
) {
    if let Some(view) = session
        .webview
        .as_ref()
        .and_then(|label| app.get_webview(label))
        && let Err(error) = view.eval(format!(
            "globalThis.__SOL_DELIVER__({});",
            json!({"type":kind,"payload":payload})
        ))
    {
        log::warn!("插件事件无法发送：{error}");
    }
}

pub fn broadcast_plugin(app: &AppHandle, plugin_id: &str, kind: &str, payload: &Value) {
    let entries: Vec<_> = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|session| session.plugin_id == plugin_id)
        .cloned()
        .collect();
    for session in entries {
        event(app, &session, kind, payload);
    }
}

/// 向所有插件会话广播（如语言切换）；不按插件过滤。
pub fn broadcast_all_plugins(app: &AppHandle, kind: &str, payload: &Value) {
    let entries: Vec<_> = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .cloned()
        .collect();
    for session in entries {
        event(app, &session, kind, payload);
    }
}

/// 正在运行的插件：存在已显示的 ui 会话（含隐藏/最小化的分离窗口）。
/// 预创建、未显示的页面、插件设置页与脚本会话不计入。
pub fn running_plugins<R: tauri::Runtime>(app: &AppHandle<R>) -> Vec<String> {
    let mut running: Vec<String> = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|session| {
            session.shown
                && !session.precreated
                && !session.idle.disposing
                && matches!(
                    session.presentation.as_str(),
                    "embedded" | "detached" | "overlay"
                )
        })
        .map(|session| session.plugin_id.clone())
        .collect();
    running.sort();
    running.dedup();
    running
}

pub(super) fn emit_running<R: tauri::Runtime>(app: &AppHandle<R>) {
    let _ = app.emit("plugins:sessions", running_plugins(app));
}

pub fn window_insets(chrome: &str) -> super::manifest::WindowInsets {
    if chrome == "system" && cfg!(target_os = "macos") {
        super::manifest::WindowInsets {
            top: 52.,
            left: 80.,
            right: 12.,
            bottom: 0.,
        }
    } else {
        super::manifest::WindowInsets::default()
    }
}

pub fn state_snapshot(app: &AppHandle, session: &Session) -> HostResult<Value> {
    let window = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?;
    let scale = window
        .scale_factor()
        .map_err(|_| HostError::new("IO_ERROR", "无法读取窗口缩放"))?;
    let position = window
        .inner_position()
        .map_err(|_| HostError::new("IO_ERROR", "无法读取窗口位置"))?;
    let size = window
        .inner_size()
        .map_err(|_| HostError::new("IO_ERROR", "无法读取窗口尺寸"))?;
    let logical = |value: i32| (f64::from(value) / scale).round();
    let logical_size = |value: u32| (f64::from(value) / scale).round();
    Ok(json!({
        "presentation": session.presentation,
        "title": session.title,
        "header": session.header,
        "chrome": session.chrome,
        "visible": window.is_visible().unwrap_or(false),
        "focused": crate::window::is_focused(&window),
        "minimized": session.minimized || window.is_minimized().unwrap_or(false),
        "maximized": window.is_maximized().unwrap_or(false),
        "fullscreen": window.is_fullscreen().unwrap_or(false),
        "alwaysOnTop": window.is_always_on_top().unwrap_or(false),
        "transparent": session.window_options.transparent.unwrap_or(false),
        "ignoreCursorEvents": session.window_options.ignore_cursor_events.unwrap_or(false),
        "resizable": window.is_resizable().unwrap_or(true),
        "escapeEnabled": session.escape_enabled,
        "bounds": {
            "x": logical(position.x),
            "y": logical(position.y),
            "width": logical_size(size.width),
            "height": logical_size(size.height)
        },
        "scaleFactor": scale,
        "insets": window_insets(&session.chrome)
    }))
}

/// 通过不同指令打开同一插件时，Header 名称与图标跟随命中的指令：
/// 静态指令取本地化名称，动态指令取配置项名称；站点图标/指令 logo 来自指令投影。
pub(super) fn command_identity(
    plugin_name: &str,
    plugin_icon: &str,
    command: Option<&CommandInfo>,
) -> (String, String) {
    command.map_or_else(
        || (plugin_name.to_owned(), plugin_icon.to_owned()),
        |command| {
            (
                command.name.clone(),
                if command.icon_url.is_empty() {
                    plugin_icon.to_owned()
                } else {
                    command.icon_url.clone()
                },
            )
        },
    )
}

/// 插件声明的尺寸优先于清单默认值；缺省回退值与前端 PluginPanel 保持一致。
pub(super) fn effective_window_size(session: &Session) -> (u32, u32) {
    match session.window_size {
        Some((width, height)) => (width.round() as u32, height.round() as u32),
        None => (
            session.window_options.width.unwrap_or(720),
            session.window_options.height.unwrap_or(500),
        ),
    }
}

/// 内嵌插件即使仍在启动器窗口里，也用清单或会话声明的目标尺寸创建内容页，
/// 避免插件先以搜索框尺寸完成首帧、动态测量高度后再跳变。
pub(super) fn content_view_size(session: &Session, current: (f64, f64)) -> (f64, f64) {
    if session.window == "main" && session.presentation == "embedded" {
        let (width, height) = effective_window_size(session);
        return (f64::from(width).max(1.), f64::from(height).max(1.));
    }
    let width = if current.0 > 0. {
        current.0
    } else {
        session.window_options.width.map_or(718., f64::from).max(1.)
    };
    let height = if current.1 > 0. {
        current.1
    } else {
        session
            .window_options
            .height
            .map_or(440., f64::from)
            .max(1.)
    };
    (width, height)
}

pub fn info(app: &AppHandle, session: &Session) -> HostResult<Info> {
    let plugin = super::installed(app, &session.plugin_id)?;
    let always_on_top = app
        .get_window(&session.window)
        .is_some_and(|window| window.is_always_on_top().unwrap_or(false));
    let (settings, recent) = super::preferences::availability_inputs(app);
    let command = plugin
        .commands
        .iter()
        .find(|command| session.command_id.as_ref() == Some(&command.id));
    let plugin_name = super::manifest::localize(
        &plugin.package.manifest.name,
        &super::active_locale(app),
        &plugin.package.manifest.languages,
    );
    let plugin_icon = super::icon_data_url(&plugin.package.root, &plugin.package.manifest.icon)
        .unwrap_or_else(|| "/app-icon.png".into());
    // 通过不同指令打开同一插件时，Header 名称与图标跟随命中的指令：
    // 静态指令取本地化名称，动态指令取配置项名称；站点图标/指令 logo 来自指令投影。
    let (name, icon_url) = command_identity(&plugin_name, &plugin_icon, command);
    let (width, height) = effective_window_size(session);
    Ok(Info {
        session_id: session.id.clone(),
        plugin_id: session.plugin_id.clone(),
        name,
        icon_url,
        presentation: session.presentation.clone(),
        detachable: command.is_some_and(|command| command.command.detachable == Some(true)),
        attachable: session.presentation == "detached"
            && !session.created_window()
            && command.is_some_and(|command| command.command.detachable == Some(true)),
        settings: plugin.package.manifest.settings_entry.is_some()
            || plugin
                .package
                .manifest
                .settings_schema
                .as_object()
                .is_some_and(|schema| !schema.is_empty()),
        escape_enabled: session.escape_enabled,
        behavior_availability: super::preferences::availability(
            &plugin.commands,
            &settings,
            &recent,
        ),
        sub_input: session.sub_input.clone(),
        header: session.header.clone(),
        chrome: session.chrome.clone(),
        title: session.title.clone(),
        always_on_top,
        transparent: session.window_options.transparent.unwrap_or(false),
        ignore_cursor_events: session.window_options.ignore_cursor_events.unwrap_or(false),
        insets: window_insets(&session.chrome),
        // 插件声明的尺寸优先于清单默认值，宿主初始布局因此不会覆盖动态调整。
        width: Some(width),
        height: Some(height),
        center: session.window_options.center.unwrap_or(false),
        development: plugin.development.is_some(),
    })
}

/// 记录插件通过 `ui.setWindowSize` 声明的尺寸，供后续 `info()` 与宿主初始布局复用。
pub fn set_window_size<R: tauri::Runtime>(app: &AppHandle<R>, session_id: &str, size: (f64, f64)) {
    let state = app.state::<AppState>();
    let mut sessions = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(session) = sessions.entries.get_mut(session_id) {
        session.window_size = Some(size);
    }
}

pub(super) fn resolve_minimize_target(
    preference: Option<&crate::settings::CommandPreference>,
    options: &super::manifest::WindowOptions,
) -> super::manifest::MinimizeTarget {
    match preference.map(|preference| preference.minimize_to.as_str()) {
        Some("taskbar") => super::manifest::MinimizeTarget::Taskbar,
        Some("tray") => super::manifest::MinimizeTarget::Tray,
        Some("none") => super::manifest::MinimizeTarget::None,
        _ => options.minimize_target(),
    }
}

pub(super) fn minimize_window_placement(
    target: super::manifest::MinimizeTarget,
    minimized: bool,
    base_skip_taskbar: bool,
) -> (bool, bool) {
    match target {
        super::manifest::MinimizeTarget::Tray => (true, true),
        super::manifest::MinimizeTarget::None => (true, false),
        super::manifest::MinimizeTarget::Taskbar => ((!minimized && base_skip_taskbar), false),
    }
}

pub(crate) fn is_plugin_window(label: &str) -> bool {
    label.starts_with("plugin-window-")
}

fn detached_session_for_window<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window_label: &str,
) -> Option<Session> {
    app.state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .find(|session| {
            session.window == window_label
                && session.presentation == "detached"
                && !session.idle.disposing
                && session.visible
        })
        .cloned()
}

pub(crate) fn blur_hides_detached_window<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window_label: &str,
) -> bool {
    detached_session_for_window(app, window_label).is_some_and(|session| {
        minimize_target(app, &session) == super::manifest::MinimizeTarget::None
    })
}

pub(crate) fn hide_detached_on_blur<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window_label: &str,
) -> bool {
    let Some(session) = detached_session_for_window(app, window_label) else {
        return false;
    };
    if minimize_target(app, &session) != super::manifest::MinimizeTarget::None {
        return false;
    }
    let Some(window) = app.get_window(&session.window) else {
        return false;
    };
    super::screen::window_hidden(app, &session.window);
    if window.hide().is_err() {
        return false;
    }
    super::confirm::cancel_for_owner(app, &session.window);
    if let Some(current) = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .get_mut(&session.id)
    {
        current.visible = false;
        current.minimized = false;
        current.launcher_return = None;
        current.idle.reset();
    }
    event(app, &session, "visibility", &json!(false));
    emit_running(app);
    #[cfg(target_os = "macos")]
    sync_macos_standalone_state(app, None, false);
    true
}

fn minimize_target<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session: &Session,
) -> super::manifest::MinimizeTarget {
    let preference = session.command_id.as_ref().and_then(|command_id| {
        app.state::<AppState>()
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .value
            .command_preferences
            .get(command_id)
            .cloned()
    });
    resolve_minimize_target(preference.as_ref(), &session.window_options)
}

fn tray_menu_label(action: &str, locale: &str) -> &'static str {
    match (action, locale.starts_with("zh")) {
        ("show", true) => "显示插件",
        ("show", false) => "Show Plugin",
        (_, true) => "关闭插件",
        (_, false) => "Close Plugin",
    }
}

fn tray_menu_entries(app: &AppHandle, session: &Session) -> Option<crate::tray::PluginMenu> {
    let locale = super::active_locale(app);
    let languages = super::installed(app, &session.plugin_id)
        .ok()
        .map(|plugin| plugin.package.manifest.languages)
        .unwrap_or_default();
    let configured = match &session.window_options.context_menu {
        Some(items) if items.is_empty() => return None,
        Some(items) => items,
        None => {
            return Some(crate::tray::PluginMenu {
                custom: false,
                entries: vec![
                    crate::tray::PluginMenuEntry::HostAction {
                        id: "show",
                        label: tray_menu_label("show", &locale).into(),
                    },
                    crate::tray::PluginMenuEntry::Separator,
                    crate::tray::PluginMenuEntry::HostAction {
                        id: "close",
                        label: tray_menu_label("close", &locale).into(),
                    },
                ],
            });
        }
    };
    Some(crate::tray::PluginMenu {
        custom: true,
        entries: configured
            .iter()
            .map(|item| match item {
                super::manifest::WindowContextMenuItem::Separator => {
                    crate::tray::PluginMenuEntry::Separator
                }
                super::manifest::WindowContextMenuItem::Item { id, label } => {
                    crate::tray::PluginMenuEntry::Item {
                        id: id.clone(),
                        label: super::manifest::localize(label, &locale, &languages),
                    }
                }
            })
            .collect(),
    })
}

pub(super) fn sync_minimize_window(
    app: &AppHandle,
    session: &Session,
    minimized: bool,
) -> HostResult<()> {
    if session.presentation != "detached" {
        return Ok(());
    }
    let window = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?;
    let target = minimize_target(app, session);
    let (skip_taskbar, use_tray) =
        minimize_window_placement(target, minimized, session.skip_taskbar);
    window
        .set_skip_taskbar(skip_taskbar)
        .map_err(|_| HostError::new("IO_ERROR", "窗口任务栏设置失败"))?;
    let tray_visible = crate::tray::plugin_visible(app, &session.id);
    if use_tray {
        if !tray_visible
            && let Err(error) = crate::tray::show_plugin(
                app,
                &session.id,
                &session.title,
                window_icon(app, session),
                tray_menu_entries(app, session),
            )
        {
            // 托盘不可用时至少保留任务栏入口，避免窗口最小化后无法恢复。
            window
                .set_skip_taskbar(false)
                .map_err(|_| HostError::new("IO_ERROR", "窗口任务栏恢复失败"))?;
            return Err(HostError::new(
                "IO_ERROR",
                format!("插件托盘创建失败：{error}"),
            ));
        }
    } else if tray_visible {
        crate::tray::hide_plugin(app, &session.id);
    }
    #[cfg(target_os = "macos")]
    sync_macos_standalone_state(app, None, false);
    Ok(())
}

pub(crate) fn sync_minimize_preferences(app: &AppHandle) {
    let sessions: Vec<Session> = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|session| session.presentation == "detached" && !session.idle.disposing)
        .cloned()
        .collect();
    for session in sessions {
        let Some(window) = app.get_window(&session.window) else {
            continue;
        };
        let system_minimized = window.is_minimized().unwrap_or(false);
        let minimized = session.minimized || system_minimized;
        let target = minimize_target(app, &session);
        if let Err(error) = sync_minimize_window(app, &session, minimized) {
            log::warn!("同步插件最小化位置失败：{}", error.message);
            continue;
        }
        if system_minimized
            && matches!(
                target,
                super::manifest::MinimizeTarget::Tray | super::manifest::MinimizeTarget::None
            )
            && let Err(error) = hide_window_inner(app, &session, true)
        {
            log::warn!("切换最小化位置后隐藏窗口失败：{}", error.message);
        }
    }
    #[cfg(target_os = "macos")]
    sync_macos_standalone_state(app, None, false);
}

fn store(app: &AppHandle, session: Session) {
    app.state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .insert(session.id.clone(), session);
}

pub async fn start(app: &AppHandle, request: RunRequest, trigger: &str) -> HostResult<Value> {
    start_from(app, request, trigger, None).await
}

pub async fn start_from(
    app: &AppHandle,
    request: RunRequest,
    trigger: &str,
    origin: Option<super::command_calls::Origin>,
) -> HostResult<Value> {
    start_inner(app, request, trigger, origin, None).await
}

pub(super) async fn create_window(
    app: &AppHandle,
    session: &Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    let source = super::command_calls::Parent {
        session: session.id.clone(),
        invocation: super::bridge::string(&session.context, "invocationId")?.into(),
        request: request.request_id.clone(),
    };
    let run = RunRequest {
        command_id: session
            .command_id
            .clone()
            .ok_or_else(|| HostError::new("INVALID_CONTEXT", "缺少当前指令"))?,
        query: String::new(),
        input: None,
        args: request.params.get("args").cloned(),
    };
    start_inner(app, run, "window", None, Some(source)).await
}

async fn start_inner(
    app: &AppHandle,
    mut request: RunRequest,
    trigger: &str,
    origin: Option<super::command_calls::Origin>,
    creator: Option<super::command_calls::Parent>,
) -> HostResult<Value> {
    if origin.is_none() && creator.is_none() && trigger != "startup" {
        crate::clipboard::native::remember_target(app);
    }
    let state = app.state::<AppState>();
    let mutation = state.plugins.mutation.lock().await;
    // 创建窗口只校验调用来源，不建立父子生命周期关系。
    let source = creator
        .as_ref()
        .or_else(|| origin.as_ref().map(|o| &o.parent))
        .map(|parent| super::command_calls::check_parent(app, parent))
        .transpose()?;
    let paste_target = if let Some(source) = &source {
        source.paste_target.clone()
    } else if trigger == "startup" {
        None
    } else {
        state
            .clipboard_target
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    };
    let (plugin, command) = super::command(app, &request.command_id)?;
    let precreated = trigger == "startup";
    let preference = super::preferences::get(app, &command.plugin_id);
    let auto_detach =
        !precreated && preference.auto_detach && command.command.detachable == Some(true);
    let is_overlay_command = command.command.presentation.as_deref() == Some("overlay");
    #[cfg(windows)]
    let _opening = (is_overlay_command && trigger == "shortcut")
        .then(|| super::overlay_keys::OpeningSelection::new(app));
    if precreated
        && (command.kind != "ui"
            || (!preference.launch_at_startup && !is_overlay_command)
            || state
                .plugins
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entries
                .values()
                .any(|session| session.plugin_id == command.plugin_id))
    {
        return Ok(Value::Null);
    }
    if let Some(origin) = &origin {
        super::command_calls::validate_target(&command, origin.wait_result)?;
    }
    if let Some(args) = &request.args {
        super::manifest::validate_schema(
            command
                .command
                .args_schema
                .as_ref()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "指令没有公开参数 schema"))?,
            args,
        )?;
    }
    let invocation = super::id("invocation");
    let is_script = command.kind == "script";
    if !is_script && creator.is_none() {
        let reused = {
            let state = app.state::<AppState>();
            let sessions = state
                .plugins
                .sessions
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            sessions
                .entries
                .values()
                .find(|session| {
                    session.can_reuse(
                        &command.id,
                        command.command.instance.as_deref() == Some("multiple"),
                    )
                })
                .cloned()
        };
        if let Some(mut session) = reused {
            let was_precreated = session.precreated;
            if was_precreated {
                await_enter(app, &session).await?;
                session = get(app, &session.id)?;
            }
            let replace = was_precreated
                || session.presentation == "overlay"
                || request.input.is_some()
                || !request.query.is_empty()
                || request.args.is_some();
            if was_precreated && session.presentation == "embedded" {
                activate_precreated(app, &session)?;
                session = get(app, &session.id)?;
            }
            if was_precreated
                && session.presentation == "embedded"
                && (auto_detach || origin.as_ref().is_some_and(|origin| origin.wait_result))
            {
                move_detached(app, &session, false)?;
                session = get(app, &session.id)?;
            }
            {
                let mut sessions = state
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(current) = sessions.entries.get_mut(&session.id) {
                    current.idle.reset();
                    current.paste_target = paste_target.clone();
                }
            }
            session.paste_target = paste_target.clone();
            if replace {
                let (input, resources) = super::input::prepare_from(
                    app,
                    &session.plugin_id,
                    &session.id,
                    request.input.as_ref(),
                    origin.as_ref().map(|origin| &origin.parent),
                )?;
                request.input = input;
                // 先读语言（settings 锁）再锁 sessions：加锁顺序固定为 settings → sessions。
                let locale = super::active_locale(app);
                let previous = {
                    let mut sessions = state
                        .plugins
                        .sessions
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let Some(current) = sessions.entries.get_mut(&session.id) else {
                        drop(sessions);
                        resources.release(app, &session.plugin_id, &session.id);
                        return Err(HostError::new("INVALID_CONTEXT", "输入接收会话已关闭"));
                    };
                    current.entered.send_replace(Some(false));
                    current.entered = tokio::sync::watch::channel(None).0;
                    current.context = context(
                        &session.id,
                        &invocation,
                        &command,
                        &request,
                        trigger,
                        &locale,
                    );
                    current.precreated = false;
                    current.terminal = None;
                    current.parent = origin.as_ref().map(|origin| origin.parent.clone());
                    current.call_chain = origin
                        .as_ref()
                        .map_or_else(|| vec![command.id.clone()], |origin| origin.chain.clone());
                    let previous = std::mem::replace(&mut current.input_resources, resources);
                    session = current.clone();
                    previous
                };
                previous.release(app, &session.plugin_id, &session.id);
                super::command_calls::cancel_children(app, &session.id, None, None);
                if let Some(origin) = &origin {
                    super::command_calls::watch_parent(app, &session.id, &origin.parent);
                }
            }
            if (auto_detach || origin.as_ref().is_some_and(|origin| origin.wait_result))
                && session.presentation == "embedded"
            {
                move_detached(app, &session, false)?;
                session = get(app, &session.id)?;
            }
            drop(mutation);
            if session.presentation == "overlay" {
                // 仅通过启动器打开覆盖层时才收起启动器窗口；快捷键等其他入口不隐藏启动器、设置页或任何插件窗口。
                if trigger == "launcher" {
                    crate::navigation::hide_launcher_for_detached(app, trigger);
                }
                // 可见的浮动工具栏由插件清空画面后再扩展，避免旧内容先被拉伸至全屏。
                if session.skip_taskbar || !session.visible {
                    position_overlay_on_cursor_monitor(app, &session);
                }
            }
            if replace && session.ready {
                if !was_precreated {
                    event(app, &session, "leave", &json!("replaced"));
                }
                event(app, &session, "enter", &session.context);
            }
            await_enter(app, &session).await?;
            if session.presentation != "overlay" {
                hide_settings_for_launcher(app, &session, trigger);
            }
            record_launcher_return(app, &session, trigger, &request.query);
            show_from(app, &session, Some(trigger))?;
            if session.presentation != "overlay" {
                reveal_from_launcher(app, &session, trigger);
            }
            if replace && matches!(trigger, "launcher" | "shortcut") {
                record_usage(app, &command)?;
            }
            return Ok(
                json!({"type":"ui","sessionId":session.id,"invocationId":session.context["invocationId"],"reused":true}),
            );
        }
    }
    let id = super::id("session");
    let (input, input_resources) = super::input::prepare_from(
        app,
        &plugin.package.manifest.id,
        &id,
        request.input.as_ref(),
        origin.as_ref().map(|origin| &origin.parent),
    )?;
    request.input = input;
    let presentation = if is_script {
        "script"
    } else if (creator.is_some()
        || auto_detach
        || origin.as_ref().is_some_and(|origin| origin.wait_result))
        && command
            .command
            .presentation
            .as_deref()
            .unwrap_or("embedded")
            == "embedded"
    {
        "detached"
    } else {
        command
            .command
            .presentation
            .as_deref()
            .unwrap_or("embedded")
    };
    let window_options = command.command.window.clone().unwrap_or_default();
    let header = if presentation == "embedded" {
        "host"
    } else if presentation == "overlay" {
        "none"
    } else {
        window_options.header.as_deref().unwrap_or("host")
    };
    let chrome = if presentation == "embedded" {
        "host"
    } else if presentation == "overlay" {
        "none"
    } else {
        window_options.chrome.as_deref().unwrap_or("host")
    };
    let locale = super::active_locale(app);
    // 未显式声明窗口标题时，Header 显示命中的指令名（含动态指令名）而不是插件名。
    let title = window_options
        .title
        .as_ref()
        .map(|title| super::manifest::localize(title, &locale, &plugin.package.manifest.languages))
        .unwrap_or_else(|| command.name.clone());
    let session = Session {
        id: id.clone(),
        plugin_id: plugin.package.manifest.id.clone(),
        command_id: Some(command.id.clone()),
        window: if precreated && presentation == "embedded" {
            format!("plugin-preload-{id}")
        } else if matches!(presentation, "detached" | "overlay") {
            format!("plugin-window-{id}")
        } else {
            "main".into()
        },
        webview: (!is_script).then(|| format!("plugin-{id}")),
        presentation: presentation.into(),
        header: header.into(),
        chrome: chrome.into(),
        title,
        window_options,
        window_size: None,
        context: context(&id, &invocation, &command, &request, trigger, &locale),
        ready: false,
        precreated,
        shown: false,
        shell_ready: false,
        entered: tokio::sync::watch::channel(None).0,
        visible: !precreated,
        minimized: false,
        skip_taskbar: presentation == "overlay",
        escape_enabled: true,
        launcher_return: None,
        idle: Default::default(),
        terminal: None,
        sub_input: Value::Null,
        input_resources,
        paste_target,
        overlay_return_window: None,
        parent: origin.as_ref().map(|origin| origin.parent.clone()),
        call_chain: origin
            .as_ref()
            .map(|o| o.chain.clone())
            .or_else(|| source.map(|s| s.call_chain))
            .unwrap_or_else(|| vec![command.id.clone()]),
        origin: plugin
            .development
            .as_ref()
            .and_then(|registration| registration.origin.clone()),
    };
    store(app, session.clone());
    if is_script {
        let (cancel, cancelled) = tokio::sync::oneshot::channel();
        let (finished, completion) = tokio::sync::watch::channel(false);
        state
            .plugins
            .processes
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(
                id.clone(),
                super::script::Process {
                    plugin_id: session.plugin_id.clone(),
                    cancel: Some(cancel),
                    finished: completion,
                },
            );
        if let Some(origin) = &origin {
            super::command_calls::watch_parent(app, &id, &origin.parent);
        }
        drop(mutation);
        let result = super::script::run(app, &plugin, &command, &session, cancelled).await;
        remove(app, &session.id, "closed");
        finished.send_replace(true);
        state
            .plugins
            .processes
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&id);
        let result = result?;
        if origin.is_some() {
            return Ok(json!({"type":"script","result":result}));
        }
        if matches!(trigger, "launcher" | "shortcut") {
            record_usage(app, &command)?;
        }
        return Ok(
            json!({"type":"script","data":result["data"],"afterSuccess":command.command.after_success.as_deref().unwrap_or("hide")}),
        );
    }
    if presentation == "overlay"
        && !plugin
            .permissions
            .iter()
            .any(|permission| matches!(permission.as_str(), "screen:capture" | "screen:record"))
    {
        remove(app, &id, "closed");
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "覆盖层需要捕获或录制授权",
        ));
    }
    let create = create_ui(
        app,
        command.command.entry.as_deref().unwrap_or_default(),
        &session,
    );
    if let Err(error) = create {
        remove(app, &id, "closed");
        return Err(error);
    }
    if let Some(origin) = &origin {
        if let Err(error) = super::command_calls::check_parent(app, &origin.parent) {
            remove(app, &id, "closed");
            close_ui(app, &session);
            return Err(error);
        }
        super::command_calls::watch_parent(app, &id, &origin.parent);
    }
    drop(mutation);
    if !precreated && session.presentation == "overlay" {
        if trigger == "launcher" {
            crate::navigation::hide_launcher_for_detached(app, trigger);
        }
        position_overlay_on_cursor_monitor(app, &session);
    }
    await_enter(app, &session).await?;
    if precreated {
        return Ok(Value::Null);
    }
    if session.presentation != "overlay" {
        hide_settings_for_launcher(app, &session, trigger);
    }
    record_launcher_return(app, &session, trigger, &request.query);
    show_from(app, &session, Some(trigger))?;
    if session.presentation != "overlay" {
        reveal_from_launcher(app, &session, trigger);
    }
    if matches!(trigger, "launcher" | "shortcut") {
        record_usage(app, &command)?;
    }
    Ok(json!({"type":"ui","sessionId":id,"invocationId":invocation,"reused":false}))
}

pub(super) fn context(
    id: &str,
    invocation: &str,
    command: &CommandInfo,
    request: &RunRequest,
    trigger: &str,
    locale: &str,
) -> Value {
    json!({"sessionId":id,"invocationId":invocation,"commandId":command.id,"commandCode":command.command.code,"variantId":command.variant_id,"query":request.query,"input":request.input,"args":request.args,"trigger":trigger,"locale":locale})
}

pub fn record_usage(app: &AppHandle, command: &CommandInfo) -> HostResult<()> {
    app.state::<AppState>()
        .record_usage(&crate::usage::UsageRecordRequest {
            key: format!("command:{}", command.id),
            kind: "command".into(),
            title: command.name.clone(),
            target: command.id.clone(),
        })?;
    Ok(())
}

const WINDOW_ICON_SIZE: u32 = 256;

/// 本地指令图标以 `data:image/...;base64,` 形式投影；非 base64 或远程 URL 交由调用方回退到插件默认图标。
pub(super) fn decode_icon_data_url(url: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let (meta, encoded) = url.strip_prefix("data:")?.split_once(',')?;
    if !meta.contains(";base64") {
        return None;
    }
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()
}

fn rasterize_svg_icon(bytes: &[u8], size: u32) -> Option<image::RgbaImage> {
    let tree = resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default()).ok()?;
    let source = tree.size();
    let max_side = source.width().max(source.height());
    if !max_side.is_finite() || max_side <= 0.0 {
        return None;
    }
    let scale = size as f32 / max_side;
    let width = source.width() * scale;
    let height = source.height() * scale;
    let offset_x = (size as f32 - width) / 2.0;
    let offset_y = (size as f32 - height) / 2.0;
    let mut pixels = resvg::tiny_skia::Pixmap::new(size, size)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(offset_x, offset_y),
        &mut pixels.as_mut(),
    );
    // tiny-skia 输出预乘 alpha；经 PNG 编码再解码得到供 Tauri 窗口图标使用的直通 RGBA。
    let png = pixels.encode_png().ok()?;
    Some(image::load_from_memory(&png).ok()?.to_rgba8())
}

pub(super) fn decode_window_icon(bytes: &[u8]) -> Option<tauri::image::Image<'static>> {
    let image = image::load_from_memory(bytes)
        .ok()
        .map(|decoded| decoded.to_rgba8())
        .or_else(|| rasterize_svg_icon(bytes, WINDOW_ICON_SIZE))?;
    let (width, height) = image.dimensions();
    Some(tauri::image::Image::new_owned(
        image.into_raw(),
        width,
        height,
    ))
}

#[cfg(target_os = "macos")]
fn encode_rgba_png(image: &image::RgbaImage) -> Option<Vec<u8>> {
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(png)
}

#[cfg(target_os = "macos")]
fn encode_icon_png(icon: &tauri::image::Image<'_>) -> Option<Vec<u8>> {
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            icon.rgba(),
            icon.width(),
            icon.height(),
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(png)
}

/// 将无外边距满铺的插件图标按 macOS HIG 标准（824/1024 ≈ 80.5%）居中放入 256×256 透明画布，
/// 避免在 Dock 栏中比系统应用图标大一圈；已自带透明安全边距的图标不再重复缩小。
#[cfg(target_os = "macos")]
pub(super) fn encode_dock_icon_png(icon: &tauri::image::Image<'_>) -> Option<Vec<u8>> {
    let source = image::RgbaImage::from_raw(icon.width(), icon.height(), icon.rgba().to_vec())?;
    let (src_w, src_h) = source.dimensions();
    if src_w == 0 || src_h == 0 {
        return None;
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (src_w, src_h, 0u32, 0u32);
    let mut has_opaque = false;
    for (x, y, pixel) in source.enumerate_pixels() {
        if pixel[3] > 16 {
            has_opaque = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    if !has_opaque {
        return encode_icon_png(icon);
    }
    let fill_ratio =
        ((max_x - min_x + 1) as f64 / src_w as f64).max((max_y - min_y + 1) as f64 / src_h as f64);
    if fill_ratio <= 0.84 {
        return encode_icon_png(icon);
    }
    let canvas_size = WINDOW_ICON_SIZE;
    // macOS Big Sur+ Dock 图标安全区比例：824 / 1024 ≈ 0.8047（256px 下为 206px，四边各留 25px）。
    let target_inner = ((canvas_size as f64) * 824.0 / 1024.0).round() as u32;
    let scale = target_inner as f64 / src_w.max(src_h) as f64;
    let dst_w = ((src_w as f64) * scale).round().max(1.0) as u32;
    let dst_h = ((src_h as f64) * scale).round().max(1.0) as u32;
    let resized =
        image::imageops::resize(&source, dst_w, dst_h, image::imageops::FilterType::Lanczos3);
    let mut canvas = image::RgbaImage::new(canvas_size, canvas_size);
    let offset_x = ((canvas_size - dst_w) / 2) as i64;
    let offset_y = ((canvas_size - dst_h) / 2) as i64;
    image::imageops::overlay(&mut canvas, &resized, offset_x, offset_y);
    encode_rgba_png(&canvas)
}

#[cfg(target_os = "macos")]
pub(super) fn miniwindow_image(
    icon: &tauri::image::Image<'_>,
) -> Option<objc2::rc::Retained<objc2_app_kit::NSImage>> {
    let png = encode_dock_icon_png(icon)?;
    let data = objc2_foundation::NSData::with_bytes(&png);
    objc2_app_kit::NSImage::initWithData(objc2::AnyThread::alloc(), &data)
}

#[cfg(target_os = "macos")]
fn window_icon_from_state(
    state: &AppState,
    session: &Session,
) -> Option<tauri::image::Image<'static>> {
    let plugin = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&session.plugin_id)
        .cloned()?;
    let command = session
        .command_id
        .as_ref()
        .and_then(|id| plugin.commands.iter().find(|command| &command.id == id));
    command
        .and_then(|command| decode_icon_data_url(&command.icon_url))
        .and_then(|bytes| decode_window_icon(&bytes))
        .or_else(|| {
            std::fs::read(plugin.package.root.join(&plugin.package.manifest.icon))
                .ok()
                .and_then(|bytes| decode_window_icon(&bytes))
        })
}

/// 同步 macOS 独立窗口的激活策略（Regular/Accessory）与台前调度 / 程序坞应用图标：
/// - 只要存在可见的独立插件窗口或独立设置窗口，就保持 Regular 策略，让台前调度将其视为独立窗口而非并入其它应用；
/// - 优先展示当前激活/目标独立插件的图标；若当前为设置窗口或已无可见独立窗口则还原为 Sol 图标。
#[cfg(target_os = "macos")]
pub(crate) fn sync_macos_standalone_state<R: tauri::Runtime>(
    app: &AppHandle<R>,
    preferred_window: Option<&str>,
    activate: bool,
) {
    if std::any::TypeId::of::<R>() != std::any::TypeId::of::<tauri::Wry>() {
        return;
    }
    let state = app.state::<AppState>();
    let candidates: Vec<Session> = {
        let sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        sessions
            .entries
            .values()
            .filter(|session| {
                matches!(session.presentation.as_str(), "detached" | "settings")
                    && session.window != crate::window::MAIN_LABEL
                    && !session.idle.disposing
                    && session.visible
                    && app.get_window(&session.window).is_some()
            })
            .cloned()
            .collect()
    };
    let visible_detached: Vec<Session> = candidates
        .into_iter()
        .filter(|session| {
            if session.presentation == "settings" {
                return true;
            }
            let minimized = app
                .get_window(&session.window)
                .is_some_and(|w| w.is_minimized().unwrap_or(false));
            let (skip_taskbar, _) = minimize_window_placement(
                minimize_target(app, session),
                minimized,
                session.skip_taskbar,
            );
            !skip_taskbar
        })
        .collect();
    let settings_visible = preferred_window == Some(crate::window::SETTINGS_LABEL)
        || app
            .get_window(crate::window::SETTINGS_LABEL)
            .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false));
    let has_visible_standalone = !visible_detached.is_empty() || settings_visible;

    let chosen_session = if preferred_window == Some(crate::window::SETTINGS_LABEL) {
        None
    } else if let Some(label) = preferred_window {
        visible_detached
            .iter()
            .find(|session| session.window == label)
            .or_else(|| visible_detached.first())
    } else {
        visible_detached
            .iter()
            .find(|session| {
                app.get_window(&session.window)
                    .is_some_and(|w| w.is_focused().unwrap_or(false))
            })
            .or_else(|| visible_detached.first())
    };
    let icon_png = chosen_session
        .and_then(|session| window_icon_from_state(&state, session))
        .and_then(|icon| encode_dock_icon_png(&icon));

    crate::platform::sync_standalone_app_state(app, has_visible_standalone, icon_png, activate);
}

fn window_icon(app: &AppHandle, session: &Session) -> Option<tauri::image::Image<'static>> {
    let plugin = super::installed(app, &session.plugin_id).ok()?;
    let command = session
        .command_id
        .as_ref()
        .and_then(|id| plugin.commands.iter().find(|command| &command.id == id));
    // 分离窗口的原生图标同样跟随打开它的指令；无法解码时回退插件图标。
    command
        .and_then(|command| decode_icon_data_url(&command.icon_url))
        .and_then(|bytes| decode_window_icon(&bytes))
        .or_else(|| {
            std::fs::read(plugin.package.root.join(&plugin.package.manifest.icon))
                .ok()
                .and_then(|bytes| decode_window_icon(&bytes))
        })
}

#[cfg(windows)]
fn set_window_app_id(raw: isize, app_id: &str) -> HostResult<()> {
    use windows::Win32::Foundation::{HWND, PROPERTYKEY};
    use windows::Win32::System::Com::StructuredStorage::{
        PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0, PropVariantClear,
    };
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemAlloc, CoUninitialize,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::UI::Shell::PropertiesSystem::{
        IPropertyStore, SHGetPropertyStoreForWindow,
    };
    use windows::core::{GUID, PWSTR};

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com = ComGuard(com_hr.is_ok());
    // PKEY_AppUserModel_ID：9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3, 5
    const APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    let hwnd = HWND(raw as _);
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }
        .map_err(|_| HostError::new("IO_ERROR", "无法设置任务栏标识"))?;
    let wide: Vec<u16> = app_id.encode_utf16().chain(Some(0)).collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();
    let memory = unsafe { CoTaskMemAlloc(bytes) }.cast::<u16>();
    if memory.is_null() {
        return Err(HostError::new("IO_ERROR", "无法分配任务栏标识"));
    }
    unsafe {
        std::ptr::copy_nonoverlapping(wide.as_ptr(), memory, wide.len());
    }
    let inner = PROPVARIANT_0_0 {
        vt: VT_LPWSTR,
        wReserved1: 0,
        wReserved2: 0,
        wReserved3: 0,
        Anonymous: PROPVARIANT_0_0_0 {
            pwszVal: PWSTR(memory),
        },
    };
    let mut value = PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(inner),
        },
    };
    let result = unsafe {
        store
            .SetValue(&APP_USER_MODEL_ID, &value)
            .and_then(|()| store.Commit())
    };
    unsafe {
        let _ = PropVariantClear(&mut value);
    }
    result.map_err(|_| HostError::new("IO_ERROR", "无法设置任务栏标识"))
}

#[cfg(windows)]
fn apply_app_user_model_id(
    app: &AppHandle,
    window: &tauri::Window,
    app_id: &str,
) -> HostResult<()> {
    let raw = window
        .hwnd()
        .map_err(|_| HostError::new("IO_ERROR", "无法读取插件窗口句柄"))?
        .0 as isize;
    let app_id = app_id.to_owned();
    // 异步投递到主线程设置任务栏标识，避免在持有 mutation 锁的建窗流程中阻塞等待主线程。
    app.run_on_main_thread(move || {
        if let Err(error) = set_window_app_id(raw, &app_id) {
            log::warn!("插件任务栏标识设置失败：{}", error.message);
        }
    })
    .map_err(|_| HostError::new("IO_ERROR", "无法安排任务栏标识设置"))
}

#[cfg(not(windows))]
fn apply_app_user_model_id(_: &AppHandle, _: &tauri::Window, _: &str) -> HostResult<()> {
    Ok(())
}

fn overlay_target_monitor(app: &AppHandle) -> Option<tauri::Monitor> {
    #[cfg(target_os = "macos")]
    if let Some((cx, cy)) = crate::platform::cursor_logical_point()
        && let Ok(monitors) = app.available_monitors()
    {
        if let Some(monitor) = monitors.iter().find(|monitor| {
            let scale = monitor.scale_factor().max(1.0);
            let pos = monitor.position();
            let size = monitor.size();
            let x = f64::from(pos.x) / scale;
            let y = f64::from(pos.y) / scale;
            let w = f64::from(size.width) / scale;
            let h = f64::from(size.height) / scale;
            cx >= x && cx < x + w && cy >= y && cy < y + h
        }) {
            return Some(monitor.clone());
        }
        if let Some(monitor) = monitors.into_iter().min_by(|a, b| {
            let dist = |m: &tauri::Monitor| {
                let scale = m.scale_factor().max(1.0);
                let x = f64::from(m.position().x) / scale;
                let y = f64::from(m.position().y) / scale;
                let w = f64::from(m.size().width) / scale;
                let h = f64::from(m.size().height) / scale;
                let dx = if cx < x {
                    x - cx
                } else if cx > x + w {
                    cx - (x + w)
                } else {
                    0.0
                };
                let dy = if cy < y {
                    y - cy
                } else if cy > y + h {
                    cy - (y + h)
                } else {
                    0.0
                };
                dx * dx + dy * dy
            };
            dist(a).total_cmp(&dist(b))
        }) {
            return Some(monitor);
        }
    }
    #[cfg(not(target_os = "macos"))]
    if let Ok(cursor) = app.cursor_position()
        && let Ok(monitors) = app.available_monitors()
        && let Some(monitor) = monitors.into_iter().find(|monitor| {
            let pos = monitor.position();
            let size = monitor.size();
            let x = f64::from(pos.x);
            let y = f64::from(pos.y);
            cursor.x >= x
                && cursor.x < x + f64::from(size.width)
                && cursor.y >= y
                && cursor.y < y + f64::from(size.height)
        })
    {
        return Some(monitor);
    }
    app.get_window("main")
        .and_then(|main| main.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
}

/// 在 overlay 窗口显示前将其定位到光标所在显示器；若物理位置与尺寸已一致则跳过，避免 WebView2 重建表面引发闪屏。
fn position_overlay_on_cursor_monitor(app: &AppHandle, session: &Session) {
    if session.presentation != "overlay" {
        return;
    }
    let Some(window) = app.get_window(&session.window) else {
        return;
    };
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let Some(monitor) = overlay_target_monitor(app) else {
        return;
    };
    #[cfg(target_os = "macos")]
    {
        if session.skip_taskbar {
            crate::platform::configure_overlay_panel(&window);
        }
        let scale = monitor.scale_factor().max(1.0);
        let x = f64::from(monitor.position().x) / scale;
        let y = f64::from(monitor.position().y) / scale;
        let width = f64::from(monitor.size().width) / scale;
        let height = f64::from(monitor.size().height) / scale;
        let matches =
            crate::platform::window_logical_frame(&window).is_some_and(|(fx, fy, fw, fh)| {
                (fx - x).abs() <= 1.0
                    && (fy - y).abs() <= 1.0
                    && (fw - width).abs() <= 1.0
                    && (fh - height).abs() <= 1.0
            });
        if !matches {
            let _ = crate::platform::set_window_frame(&window, x, y, width, height);
        }
        if let Some(view_label) = session.webview.as_deref()
            && let Some(view) = app.get_webview(view_label)
        {
            let _ = view.set_bounds(tauri::Rect {
                position: LogicalPosition::new(0., 0.).into(),
                size: LogicalSize::new(width, height).into(),
            });
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let target_pos = *monitor.position();
        let target_size = *monitor.size();
        let pos_matches = window.outer_position().is_ok_and(|pos| {
            (pos.x - target_pos.x).abs() <= 1 && (pos.y - target_pos.y).abs() <= 1
        });
        let size_matches = window.inner_size().is_ok_and(|size| {
            size.width.abs_diff(target_size.width) <= 1
                && size.height.abs_diff(target_size.height) <= 1
        });
        if pos_matches && size_matches {
            return;
        }
        let _ = window.set_position(tauri::Position::Physical(target_pos));
        let _ = window.set_size(tauri::Size::Physical(target_size));
        if let Some(view_label) = session.webview.as_deref()
            && let Some(view) = app.get_webview(view_label)
        {
            let _ = view.set_bounds(tauri::Rect {
                position: tauri::Position::Physical(tauri::PhysicalPosition::new(0, 0)),
                size: tauri::Size::Physical(target_size),
            });
        }
    }
}

#[cfg(windows)]
pub(super) fn overlay_tool_window_ex_style(current: isize, tool_window: bool) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };
    if tool_window {
        (current | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize) & !(WS_EX_APPWINDOW as isize)
    } else {
        (current & !((WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize)) | WS_EX_APPWINDOW as isize
    }
}

#[cfg(windows)]
pub(super) fn overlay_ignore_cursor_ex_style(
    current: isize,
    ignore: bool,
    tool_window: bool,
) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{WS_EX_LAYERED, WS_EX_TRANSPARENT};
    let styled = overlay_tool_window_ex_style(current, tool_window);
    let click_through = (WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize;
    if ignore {
        styled | click_through
    } else {
        styled & !click_through
    }
}

/// 同步 Windows overlay 窗口的 WS_EX_TOOLWINDOW 扩展样式：
/// 选区/录制等全屏透明覆盖层启用 WS_EX_TOOLWINDOW，防止 Chromium NativeWindowOcclusionTrackerWin
/// 将覆盖层误判为不透明全屏遮挡窗口而暂停/黑屏下方浏览器视频；切到预览窗口恢复任务栏时移除。
/// 由于 tao 在 show / set_resizable / set_always_on_top / set_ignore_cursor_events 中会按内部
/// WindowFlags 重写 GWL_EXSTYLE，需在这些状态变更后重新同步。
pub(super) fn sync_overlay_tool_window(window: &tauri::Window, tool_window: bool) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
        };
        let Ok(hwnd) = window.hwnd() else {
            return;
        };
        unsafe {
            let current = GetWindowLongPtrW(hwnd.0, GWL_EXSTYLE);
            let next = overlay_tool_window_ex_style(current, tool_window);
            if next != current {
                SetWindowLongPtrW(hwnd.0, GWL_EXSTYLE, next);
                let _ = SetWindowPos(
                    hwnd.0,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (window, tool_window);
    }
}

#[cfg(target_os = "macos")]
pub(super) fn set_overlay_level(window: &tauri::Window, above: bool) -> HostResult<()> {
    crate::platform::set_overlay_panel_mode(window, above)
}

#[cfg(any(target_os = "macos", test))]
fn other_monitor_rects(
    monitors: &[(f64, f64, f64, f64)],
    active_frame: (f64, f64, f64, f64),
) -> Vec<(f64, f64, f64, f64)> {
    if monitors.len() <= 1 {
        return Vec::new();
    }
    let (fx, fy, fw, fh) = active_frame;
    let Some(active_idx) = monitors.iter().position(|&(mx, my, mw, mh)| {
        (fx - mx).abs() <= 2.0
            && (fy - my).abs() <= 2.0
            && (fw - mw).abs() <= 2.0
            && (fh - mh).abs() <= 2.0
    }) else {
        return Vec::new();
    };
    monitors
        .iter()
        .enumerate()
        .filter_map(|(idx, &rect)| (idx != active_idx).then_some(rect))
        .collect()
}

#[cfg(target_os = "macos")]
pub(super) fn overlay_backdrop_rects_for_frame(
    app: &AppHandle,
    session: &Session,
    frame: (f64, f64, f64, f64),
) -> Vec<(f64, f64, f64, f64)> {
    if session.presentation != "overlay"
        || !session.visible
        || !session.skip_taskbar
        || session.window_options.ignore_cursor_events == Some(true)
    {
        return Vec::new();
    }
    let Ok(monitors) = app.available_monitors() else {
        return Vec::new();
    };
    let monitor_rects: Vec<(f64, f64, f64, f64)> = monitors
        .iter()
        .map(|monitor| {
            let scale = monitor.scale_factor().max(1.0);
            let pos = monitor.position();
            let size = monitor.size();
            (
                f64::from(pos.x) / scale,
                f64::from(pos.y) / scale,
                f64::from(size.width) / scale,
                f64::from(size.height) / scale,
            )
        })
        .collect();
    other_monitor_rects(&monitor_rects, frame)
}

/// 同步多屏选区期间非活动显示器的暗色伴随蒙版：
/// 仅当存在可见、高于菜单栏、未鼠标穿透且覆盖整块显示器的覆盖层时，在其余显示器铺设暗色遮罩；
/// 一旦切回预览/贴图/小窗/穿透录制或隐藏关闭，立即收起全部伴随蒙版。
pub(super) fn sync_overlay_backdrops(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        let active_label = {
            let state = app.state::<AppState>();
            let sessions = state
                .plugins
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            sessions
                .entries
                .values()
                .find(|session| {
                    session.presentation == "overlay"
                        && session.visible
                        && session.skip_taskbar
                        && session.window_options.ignore_cursor_events != Some(true)
                })
                .map(|session| session.window.clone())
        };
        let Some(label) = active_label else {
            crate::platform::set_overlay_backdrops(app, Vec::new());
            return;
        };
        let Some(window) = app.get_window(&label) else {
            crate::platform::set_overlay_backdrops(app, Vec::new());
            return;
        };
        let Ok(monitors) = app.available_monitors() else {
            crate::platform::set_overlay_backdrops(app, Vec::new());
            return;
        };
        let monitor_rects: Vec<(f64, f64, f64, f64)> = monitors
            .iter()
            .map(|monitor| {
                let scale = monitor.scale_factor().max(1.0);
                let pos = monitor.position();
                let size = monitor.size();
                (
                    f64::from(pos.x) / scale,
                    f64::from(pos.y) / scale,
                    f64::from(size.width) / scale,
                    f64::from(size.height) / scale,
                )
            })
            .collect();
        if monitor_rects.len() <= 1 {
            crate::platform::set_overlay_backdrops(app, Vec::new());
            return;
        }
        let Some(frame) = crate::platform::overlay_active_logical_frame(&window) else {
            crate::platform::set_overlay_backdrops(app, Vec::new());
            return;
        };
        let rects = other_monitor_rects(&monitor_rects, frame);
        crate::platform::set_overlay_backdrops(app, rects);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn selection_window_covers_menu_bar_but_preview_does_not() {
    use objc2_app_kit::{NSNormalWindowLevel, NSPopUpMenuWindowLevel, NSScreenSaverWindowLevel};
    assert!(crate::platform::overlay_level(true) > NSPopUpMenuWindowLevel);
    assert_eq!(
        crate::platform::overlay_level(true),
        NSScreenSaverWindowLevel
    );
    assert_eq!(crate::platform::overlay_level(false), NSNormalWindowLevel);
}

#[cfg(test)]
#[test]
fn other_monitor_rects_masks_only_inactive_displays_during_fullscreen_selection() {
    let monitors = vec![(0.0, 0.0, 1920.0, 1080.0), (1920.0, 124.0, 1470.0, 956.0)];
    assert_eq!(
        other_monitor_rects(&monitors, (0.0, 0.0, 1920.0, 1080.0)),
        vec![(1920.0, 124.0, 1470.0, 956.0)]
    );
    assert_eq!(
        other_monitor_rects(&monitors, (1920.0, 124.0, 1470.0, 956.0)),
        vec![(0.0, 0.0, 1920.0, 1080.0)]
    );
    // 贴图或连拍小窗不覆盖整屏时，不应给其他屏幕加蒙版。
    assert!(other_monitor_rects(&monitors, (400.0, 200.0, 500.0, 320.0)).is_empty());
    // 单屏无需伴随蒙版。
    assert!(other_monitor_rects(&monitors[..1], (0.0, 0.0, 1920.0, 1080.0)).is_empty());
}

/// 将选区窗口提升到系统任务栏或菜单栏之上。
pub(super) fn raise_overlay_above_taskbar(app: &AppHandle, window: &tauri::Window) {
    #[cfg(target_os = "macos")]
    let _ = set_overlay_level(window, true);
    #[cfg(windows)]
    {
        let handle = app.clone();
        let label = window.label().to_owned();
        let _ = app.run_on_main_thread(move || {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                HWND_TOPMOST, IsWindowVisible, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
            };
            let Some(window) = handle.get_window(&label) else {
                return;
            };
            let Ok(hwnd) = window.hwnd() else {
                return;
            };
            unsafe {
                if IsWindowVisible(hwnd.0) != 0 {
                    SetWindowPos(
                        hwnd.0,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (app, window);
    }
}

/// 在 Windows 上直接通过 GWL_EXSTYLE 切换 overlay 窗口的鼠标穿透，避免经过 tao 的
/// `set_ignore_cursor_events`：
/// 非抢焦显示的 overlay 使用 `SW_SHOWNOACTIVATE` 绕过了 tao 内部的 `WindowFlags::VISIBLE`，
/// 经过 tao 修改 flags 会触发 `ShowWindow(hwnd, SW_HIDE)` 导致录制中蒙版与悬浮工具栏整窗消失，
/// 同时还会用内部 flags 覆盖 `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`。
pub(super) fn set_overlay_ignore_cursor_events(
    app: &AppHandle,
    window: &tauri::Window,
    ignore: bool,
    tool_window: bool,
) -> HostResult<()> {
    #[cfg(windows)]
    {
        let handle = app.clone();
        let label = window.label().to_owned();
        app.run_on_main_thread(move || {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GWL_EXSTYLE, GetWindowLongPtrW, HWND_TOPMOST, IsWindowVisible, SWP_FRAMECHANGED,
                SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW,
                SetWindowPos,
            };
            let Some(window) = handle.get_window(&label) else {
                return;
            };
            let Ok(hwnd) = window.hwnd() else {
                return;
            };
            unsafe {
                let current = GetWindowLongPtrW(hwnd.0, GWL_EXSTYLE);
                let next = overlay_ignore_cursor_ex_style(current, ignore, tool_window);
                let style_changed = next != current;
                if style_changed {
                    SetWindowLongPtrW(hwnd.0, GWL_EXSTYLE, next);
                }
                let raise = tool_window && IsWindowVisible(hwnd.0) != 0;
                if style_changed || raise {
                    let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                    if style_changed {
                        flags |= SWP_FRAMECHANGED;
                    }
                    let insert_after = if raise {
                        HWND_TOPMOST
                    } else {
                        flags |= SWP_NOZORDER;
                        std::ptr::null_mut()
                    };
                    let _ = SetWindowPos(hwnd.0, insert_after, 0, 0, 0, 0, flags);
                }
            }
        })
        .map_err(|_| HostError::new("IO_ERROR", "鼠标穿透设置失败"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, tool_window);
        window
            .set_ignore_cursor_events(ignore)
            .map_err(|_| HostError::new("IO_ERROR", "鼠标穿透设置失败"))
    }
}

/// 为非抢焦 overlay 窗口及其 WebView2 子窗口安装鼠标点击不激活子类：
/// `WS_EX_NOACTIVATE` 仅对顶层 HWND 的 `DefWindowProc` 生效，WebView2 子窗口
/// （`Chrome_WidgetWin_0` / `Chrome_RenderWidgetHostHWND`）默认仍会在 `WM_MOUSEACTIVATE`
/// 返回 `MA_ACTIVATE`，导致拖拽选区或点击工具栏时抢占下方软件焦点。
#[cfg(windows)]
const OVERLAY_NO_ACTIVATE_SUBCLASS_ID: usize = 0x534f_4c4f;

#[cfg(windows)]
unsafe extern "system" fn overlay_no_activate_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
    id: usize,
    _ref_data: usize,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GA_ROOT, GWL_EXSTYLE, GetAncestor, GetWindowLongPtrW, MA_NOACTIVATE, WM_MOUSEACTIVATE,
        WM_NCDESTROY,
    };
    if msg == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(overlay_no_activate_proc), id);
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
    }
    if msg == WM_MOUSEACTIVATE {
        unsafe {
            let root = GetAncestor(hwnd, GA_ROOT);
            let target = if root.is_null() { hwnd } else { root };
            if (GetWindowLongPtrW(target, GWL_EXSTYLE) & WS_EX_NOACTIVATE_FLAG) != 0 {
                return MA_NOACTIVATE as windows_sys::Win32::Foundation::LRESULT;
            }
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

#[cfg(windows)]
const WS_EX_NOACTIVATE_FLAG: isize =
    windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_NOACTIVATE as isize;

#[cfg(windows)]
unsafe extern "system" fn install_overlay_child_subclass(
    hwnd: windows_sys::Win32::Foundation::HWND,
    _lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::core::BOOL {
    use windows_sys::Win32::UI::Shell::{GetWindowSubclass, SetWindowSubclass};
    let mut existing = 0usize;
    unsafe {
        if GetWindowSubclass(
            hwnd,
            Some(overlay_no_activate_proc),
            OVERLAY_NO_ACTIVATE_SUBCLASS_ID,
            &mut existing,
        ) == 0
        {
            let _ = SetWindowSubclass(
                hwnd,
                Some(overlay_no_activate_proc),
                OVERLAY_NO_ACTIVATE_SUBCLASS_ID,
                0,
            );
        }
    }
    1
}

#[cfg(windows)]
pub(super) fn sync_overlay_no_activate_children(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::EnumChildWindows;
    unsafe {
        let _ = install_overlay_child_subclass(hwnd, 0);
        let _ = EnumChildWindows(hwnd, Some(install_overlay_child_subclass), 0);
    }
}

/// 在向 tao 派发窗口状态变更（set_resizable / set_always_on_top 等）后排队到同一主线程队列执行，
/// 恢复 overlay 的工具窗扩展样式，并在窗口本应可见时补救 tao 因 WindowFlags::VISIBLE=false 触发的 SW_HIDE。
pub(super) fn sync_overlay_window_after_tao(app: &AppHandle, session_id: &str) {
    #[cfg(windows)]
    {
        let handle = app.clone();
        let sid = session_id.to_owned();
        let _ = app.run_on_main_thread(move || {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GWL_EXSTYLE, GetWindowLongPtrW, HWND_TOPMOST, IsWindowVisible, SW_SHOWNOACTIVATE,
                SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
                SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos, ShowWindow,
            };
            let Ok(current) = get(&handle, &sid) else {
                return;
            };
            if current.presentation != "overlay" {
                return;
            }
            let Some(window) = handle.get_window(&current.window) else {
                return;
            };
            let Ok(hwnd) = window.hwnd() else {
                return;
            };
            let ignore = current.window_options.ignore_cursor_events == Some(true);
            unsafe {
                let style = GetWindowLongPtrW(hwnd.0, GWL_EXSTYLE);
                let next = overlay_ignore_cursor_ex_style(style, ignore, current.skip_taskbar);
                if next != style {
                    SetWindowLongPtrW(hwnd.0, GWL_EXSTYLE, next);
                    let _ = SetWindowPos(
                        hwnd.0,
                        std::ptr::null_mut(),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
                if current.visible && current.skip_taskbar {
                    sync_overlay_no_activate_children(hwnd.0);
                    if IsWindowVisible(hwnd.0) == 0 {
                        ShowWindow(hwnd.0, SW_SHOWNOACTIVATE);
                    }
                    SetWindowPos(
                        hwnd.0,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (app, session_id);
    }
}

pub(super) fn hide_window(app: &AppHandle, session: &Session) -> HostResult<()> {
    hide_window_inner(app, session, false)
}

fn hide_window_inner(app: &AppHandle, session: &Session, minimized: bool) -> HostResult<()> {
    let state = app.state::<AppState>();
    let owner = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?;
    super::screen::window_hidden(app, &session.window);
    if session.window == "main" {
        crate::navigation::hide_main(app, crate::navigation::HideKind::Dismissed);
        return Ok(());
    }
    // WebView2 拖拽可能激活非抢焦窗口。仅在覆盖层确实接管了焦点时归还。
    let restore_focus = if session.presentation == "overlay" {
        let focused = crate::window::is_focused(&owner);
        hide_overlay_window(&owner) && focused
    } else {
        owner
            .hide()
            .map_err(|_| HostError::new("IO_ERROR", "窗口操作失败"))?;
        false
    };
    if let Some(current) = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .get_mut(&session.id)
    {
        current.visible = false;
        current.minimized = minimized;
        current.launcher_return = None;
        current.idle.reset();
    }
    event(app, session, "visibility", &json!(false));
    emit_running(app);
    #[cfg(target_os = "macos")]
    if session.presentation != "overlay" {
        sync_macos_standalone_state(app, None, false);
    }
    if session.presentation == "overlay" {
        super::overlay_keys::sync(app);
        sync_overlay_backdrops(app);
    }
    if restore_focus {
        if let Some(label) = &session.overlay_return_window {
            crate::window::focus_window(app, label);
            return Ok(());
        }
        let target = session.paste_target.clone();
        let _ = app.run_on_main_thread(move || {
            crate::clipboard::native::restore_focus(target);
        });
    }
    Ok(())
}

pub(super) fn minimize_window(app: &AppHandle, session: &Session) -> HostResult<()> {
    let window = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?;
    if session.presentation != "detached" {
        return window
            .minimize()
            .map_err(|_| HostError::new("IO_ERROR", "最小化窗口失败"));
    }
    clear_launcher_return(app, &session.id);
    let target = minimize_target(app, session);
    if target == super::manifest::MinimizeTarget::Tray {
        if let Err(error) = sync_minimize_window(app, session, true) {
            // 托盘不可用时退回系统最小化，至少保留任务栏入口。
            log::warn!("插件托盘不可用，回退任务栏最小化：{}", error.message);
            super::confirm::cancel_for_owner(app, &session.window);
            return window
                .minimize()
                .map_err(|_| HostError::new("IO_ERROR", "最小化窗口失败"));
        }
        super::confirm::cancel_for_owner(app, &session.window);
        return hide_window_inner(app, session, true);
    }
    if target == super::manifest::MinimizeTarget::None {
        sync_minimize_window(app, session, true)?;
        super::confirm::cancel_for_owner(app, &session.window);
        return hide_window_inner(app, session, true);
    }
    sync_minimize_window(app, session, true)?;
    super::confirm::cancel_for_owner(app, &session.window);
    window
        .minimize()
        .map_err(|_| HostError::new("IO_ERROR", "最小化窗口失败"))
}

#[cfg(windows)]
struct TrayMinimizeState {
    app: AppHandle,
    session_id: String,
    window: String,
}

#[cfg(windows)]
const TRAY_MINIMIZE_SUBCLASS_ID: usize = 0x534F4C54;

#[cfg(windows)]
unsafe extern "system" fn tray_minimize_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
    id: usize,
    ref_data: usize,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SC_MINIMIZE, WM_NCDESTROY, WM_SYSCOMMAND};

    if msg == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(tray_minimize_proc), id);
            if ref_data != 0 {
                drop(Box::from_raw(ref_data as *mut TrayMinimizeState));
            }
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
    }

    if msg == WM_SYSCOMMAND && ref_data != 0 && (wparam as u32 & 0xfff0) == SC_MINIMIZE {
        let state = unsafe { &*(ref_data as *const TrayMinimizeState) };
        let should_hide = get(&state.app, &state.session_id).is_ok_and(|session| {
            session.window == state.window
                && session.presentation == "detached"
                && matches!(
                    minimize_target(&state.app, &session),
                    super::manifest::MinimizeTarget::Tray | super::manifest::MinimizeTarget::None
                )
        });
        if should_hide {
            let app = state.app.clone();
            let handle = state.app.clone();
            let session_id = state.session_id.clone();
            let window = state.window.clone();
            let _ = handle.run_on_main_thread(move || {
                if let Ok(session) = get(&app, &session_id)
                    && session.window == window
                    && session.presentation == "detached"
                    && matches!(
                        minimize_target(&app, &session),
                        super::manifest::MinimizeTarget::Tray
                            | super::manifest::MinimizeTarget::None
                    )
                {
                    super::confirm::cancel_for_owner(&app, &session.window);
                    if let Err(error) = hide_window_inner(&app, &session, true) {
                        log::warn!("系统标题栏最小化隐藏窗口失败：{}", error.message);
                    }
                }
            });
            return 0;
        }
    }

    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

#[cfg(windows)]
fn install_tray_minimize_handler(app: &AppHandle, window: &tauri::Window, session_id: &str) {
    if window.hwnd().is_err() {
        return;
    }
    let handle = app.clone();
    let label = window.label().to_owned();
    let session_id = session_id.to_owned();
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
                Some(tray_minimize_proc),
                TRAY_MINIMIZE_SUBCLASS_ID,
                &mut existing,
            ) != 0
            {
                return;
            }
            let state = Box::new(TrayMinimizeState {
                app: handle.clone(),
                session_id,
                window: label,
            });
            let ptr = Box::into_raw(state) as usize;
            if SetWindowSubclass(
                raw.0,
                Some(tray_minimize_proc),
                TRAY_MINIMIZE_SUBCLASS_ID,
                ptr,
            ) == 0
            {
                drop(Box::from_raw(ptr as *mut TrayMinimizeState));
            }
        }
    });
}

/// 隐藏 overlay 窗口（返回隐藏前是否真实可见）：
/// Windows 非抢焦显示使用 `SW_SHOWNOACTIVATE` 绕过了 tao 的 `WindowFlags::VISIBLE`，
/// 因此隐藏时必须显式调用 `ShowWindow(hwnd, SW_HIDE)`，避免 tao 误判已隐藏而跳过隐藏导致透明全屏窗残留吃掉所有点击。
fn hide_overlay_window(window: &tauri::Window) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindowVisible, SW_HIDE, ShowWindow};
        let was_visible = window
            .hwnd()
            .ok()
            .is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd.0) } != 0);
        let _ = window.hide();
        if let Ok(hwnd) = window.hwnd() {
            unsafe {
                ShowWindow(hwnd.0, SW_HIDE);
            }
        }
        was_visible
    }
    #[cfg(not(windows))]
    {
        let was_visible = window.is_visible().unwrap_or(false);
        let _ = window.hide();
        was_visible
    }
}

pub(super) fn shell(app: &AppHandle, session: &Session) -> HostResult<tauri::Window> {
    let system = session.chrome == "system";
    let is_overlay = session.presentation == "overlay";
    let (skip_taskbar_on_create, use_tray) = if session.presentation == "detached" {
        minimize_window_placement(minimize_target(app, session), false, session.skip_taskbar)
    } else {
        (session.skip_taskbar, false)
    };
    let hide_from_taskbar = is_overlay || skip_taskbar_on_create;
    let options = &session.window_options;
    let overlay_monitor = if is_overlay {
        overlay_target_monitor(app)
    } else {
        None
    };
    let (width, height) = if let Some(ref monitor) = overlay_monitor
        && options.width.is_none()
        && options.height.is_none()
    {
        let scale = monitor.scale_factor().max(1.);
        let size = monitor.size();
        (
            f64::from(size.width) / scale,
            f64::from(size.height) / scale,
        )
    } else {
        (
            options.width.map_or(900., f64::from),
            options.height.map_or(620., f64::from),
        )
    };
    let (min_width, min_height) = if is_overlay {
        (
            options.min_width.map_or(48., f64::from).min(width),
            options.min_height.map_or(48., f64::from).min(height),
        )
    } else {
        (
            options.min_width.map_or(480., f64::from).min(width),
            options.min_height.map_or(360., f64::from).min(height),
        )
    };
    #[cfg(target_os = "macos")]
    let macos_managed_custom = !is_overlay && !system && options.transparent != Some(true);
    #[cfg(not(target_os = "macos"))]
    let macos_managed_custom = false;

    let overlay_position = overlay_monitor.as_ref().map(|monitor| {
        let scale = monitor.scale_factor().max(1.);
        let pos = monitor.position();
        (f64::from(pos.x) / scale, f64::from(pos.y) / scale)
    });
    let win_label = session.window.clone();
    let win_title = session.title.clone();
    let always_on_top = options.always_on_top.unwrap_or(false) || is_overlay;
    let resizable = options.resizable.unwrap_or(true);
    let shadow =
        system || (cfg!(target_os = "macos") && !is_overlay && options.transparent != Some(true));
    let build_window = move |target_app: &AppHandle| {
        let mut builder = tauri::WindowBuilder::new(target_app, &win_label)
            .title(&win_title)
            .always_on_top(always_on_top)
            .transparent(!system)
            .background_color(tauri::webview::Color(0, 0, 0, 0))
            .inner_size(width, height)
            .min_inner_size(min_width, min_height)
            .resizable(resizable)
            .decorations(system || macos_managed_custom)
            .shadow(shadow)
            .skip_taskbar(hide_from_taskbar)
            .focused(!is_overlay)
            .visible(false);
        #[cfg(windows)]
        if is_overlay {
            // 禁用 GDI 重定向位图，避免 tao 对透明全屏覆盖层调用 DwmEnableBlurBehindWindow
            // 与下方浏览器的硬件视频叠加层 (MPO / DirectComposition) 冲突导致黑屏或模糊。
            builder = builder.no_redirection_bitmap(true);
        }
        if let Some((x, y)) = overlay_position {
            builder = builder.position(x, y);
        }
        #[cfg(target_os = "macos")]
        if system || macos_managed_custom {
            builder = builder
                .title_bar_style(tauri::TitleBarStyle::Overlay)
                .hidden_title(true);
        }
        builder.build()
    };
    #[cfg(target_os = "macos")]
    let window = if is_overlay {
        if objc2::MainThreadMarker::new().is_some() {
            crate::platform::with_panel_window(|| build_window(app))
                .map_err(|_| HostError::new("IO_ERROR", "无法创建插件窗口"))?
        } else {
            let handle = app.clone();
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            app.run_on_main_thread(move || {
                let result = crate::platform::with_panel_window(|| build_window(&handle));
                let _ = tx.send(result);
            })
            .map_err(|_| HostError::new("IO_ERROR", "无法创建插件窗口"))?;
            rx.recv()
                .map_err(|_| HostError::new("IO_ERROR", "无法创建插件窗口"))?
                .map_err(|_| HostError::new("IO_ERROR", "无法创建插件窗口"))?
        }
    } else {
        build_window(app).map_err(|_| HostError::new("IO_ERROR", "无法创建插件窗口"))?
    };
    #[cfg(not(target_os = "macos"))]
    let window = build_window(app).map_err(|_| HostError::new("IO_ERROR", "无法创建插件窗口"))?;
    if skip_taskbar_on_create {
        window
            .set_skip_taskbar(true)
            .map_err(|_| HostError::new("IO_ERROR", "无法隐藏任务栏入口"))?;
    }
    #[cfg(windows)]
    if hide_from_taskbar && let Ok(hwnd) = window.hwnd() {
        use windows_sys::Win32::Graphics::Dwm::{
            DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute,
        };
        // 禁用 DWM 显隐过渡，避免覆盖层残影及托盘窗口隐藏、恢复时出现缩放掉帧。
        let disable: i32 = 1;
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd.0,
                DWMWA_TRANSITIONS_FORCEDISABLED as u32,
                (&disable as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
    #[cfg(windows)]
    if is_overlay {
        sync_overlay_tool_window(&window, session.skip_taskbar);
    }
    #[cfg(target_os = "macos")]
    if is_overlay {
        crate::platform::configure_overlay_panel(&window);
        if let Some(ref monitor) = overlay_monitor {
            let scale = monitor.scale_factor().max(1.0);
            let pos = monitor.position();
            let size = monitor.size();
            let _ = crate::platform::set_window_frame(
                &window,
                f64::from(pos.x) / scale,
                f64::from(pos.y) / scale,
                f64::from(size.width) / scale,
                f64::from(size.height) / scale,
            );
        }
    } else if options.transparent != Some(true) {
        crate::platform::configure_detached_window(&window, system);
    }
    let icon = window_icon(app, session);
    #[cfg(target_os = "macos")]
    if !is_overlay && let Some(icon) = icon.clone() {
        let owner = window.clone();
        let _ = window.run_on_main_thread(move || {
            if let Ok(raw) = owner.ns_window()
                && let Some(image) = miniwindow_image(&icon)
            {
                let native = unsafe { &*raw.cast::<objc2_app_kit::NSWindow>() };
                native.setMiniwindowImage(Some(&image));
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(icon) = icon.clone()
        && let Err(error) = window.set_icon(icon)
    {
        log::warn!("插件窗口图标设置失败：{error}");
    }
    if use_tray
        && let Err(error) = crate::tray::show_plugin(
            app,
            &session.id,
            &session.title,
            icon,
            tray_menu_entries(app, session),
        )
    {
        log::warn!("插件托盘创建失败，回退任务栏入口：{error}");
        let _ = window.set_skip_taskbar(false);
    }
    #[cfg(windows)]
    if session.presentation == "detached" {
        install_tray_minimize_handler(app, &window, &session.id);
    }
    if options.ignore_cursor_events == Some(true) {
        if is_overlay {
            if let Err(error) =
                set_overlay_ignore_cursor_events(app, &window, true, session.skip_taskbar)
            {
                log::warn!("插件窗口鼠标穿透设置失败：{}", error.message);
            }
        } else if let Err(error) = window.set_ignore_cursor_events(true) {
            log::warn!("插件窗口鼠标穿透设置失败：{error}");
        }
    }
    if !is_overlay {
        let identity = format!("sol.plugin.{}", session.plugin_id);
        if let Err(error) = apply_app_user_model_id(app, &window, &identity) {
            log::warn!("插件任务栏标识设置失败：{error}");
        }
    }
    if !is_overlay {
        crate::window::install_focus_guard(app, &window);
    }
    if !system && session.chrome != "none" {
        super::rounded::install(&window)?;
    }
    if matches!(session.presentation.as_str(), "detached" | "settings") {
        crate::window::position_detached(app, &window, options.center.unwrap_or(false), false)
            .map_err(|_| HostError::new("IO_ERROR", "无法设置插件窗口位置"))?;
    }
    let handle = app.clone();
    let id = session.id.clone();
    let label = session.window.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            // 删除/迁移会话先于程序化关窗；只保护仍归属该窗口的原生关闭。
            if let Ok(session) = get(&handle, &id)
                && session.window == label
                && session.presentation == "detached"
            {
                // 启动器刚打开的分离窗口在短时间内返回并还原搜索；其余情况只收起窗口，
                // 会话、页面与分离状态保留，结束运行仍由“更多”菜单与显式 close 动作完成。
                api.prevent_close();
                match try_return_detached_to_launcher(&handle, &session) {
                    Ok(true) => return,
                    Ok(false) => {}
                    Err(error) => {
                        log::warn!("分离窗口返回启动器失败：{}", error.message);
                    }
                }
                super::screen::window_hidden(&handle, &session.window);
                if let Some(window) = handle.get_window(&session.window) {
                    let _ = window.hide();
                }
                if let Some(current) = handle
                    .state::<AppState>()
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .entries
                    .get_mut(&session.id)
                {
                    current.visible = false;
                    current.minimized = false;
                    current.launcher_return = None;
                    current.idle.reset();
                }
                self::event(&handle, &session, "visibility", &json!(false));
                #[cfg(target_os = "macos")]
                sync_macos_standalone_state(&handle, None, false);
            }
        }
        if let tauri::WindowEvent::Resized(size) = event
            && size.width > 0
            && size.height > 0
        {
            // WebView 创建/销毁期间会重入窗口事件，不能在 WndProc 内同步取 WebView 锁或调用 eval；
            // 在主线程读取窗口当前真实 inner_size，避免旧 resize 事件乱序覆盖最新全屏尺寸。
            let app_handle = handle.clone();
            let sid = id.clone();
            let win_label = label.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let inner = app_handle.clone();
                let _ = app_handle.run_on_main_thread(move || {
                    if let Ok(session) = get(&inner, &sid)
                        && session.presentation == "overlay"
                        && session.window == win_label
                        && let Some(window) = inner.get_window(&win_label)
                        && let Ok(current_size) = window.inner_size()
                        && current_size.width > 0
                        && current_size.height > 0
                        && let Some(view_label) = session.webview.as_deref()
                        && let Some(view) = inner.get_webview(view_label)
                    {
                        let _ = view.set_bounds(tauri::Rect {
                            position: tauri::Position::Physical(tauri::PhysicalPosition::new(0, 0)),
                            size: tauri::Size::Physical(current_size),
                        });
                    }
                });
            });
        }
        #[cfg(target_os = "macos")]
        if let tauri::WindowEvent::Focused(true) = event {
            let app_handle = handle.clone();
            let win_label = label.clone();
            sync_macos_standalone_state(&app_handle, Some(&win_label), false);
        }
        if matches!(
            event,
            tauri::WindowEvent::Resized(_)
                | tauri::WindowEvent::Moved(_)
                | tauri::WindowEvent::Focused(_)
                | tauri::WindowEvent::ScaleFactorChanged { .. }
        ) {
            // 异步派发 window-state，避免在 WndProc 回调内同步调用 view.eval 引发 WebView2 死锁；
            // 隐藏会话与覆盖层不派发，减少焦点切换时对主线程的同步查询风暴。
            let app_handle = handle.clone();
            let sid = id.clone();
            let win_label = label.clone();
            tauri::async_runtime::spawn_blocking(move || {
                if let Ok(session) = get(&app_handle, &sid)
                    && session.window == win_label
                    && session.visible
                    && session.presentation != "overlay"
                    && let Ok(state) = state_snapshot(&app_handle, &session)
                {
                    self::event(&app_handle, &session, "window-state", &state);
                }
            });
        }
        if matches!(event, tauri::WindowEvent::Destroyed) {
            crate::tray::hide_plugin(&handle, &id);
            super::confirm::cancel_for_owner(&handle, &label);
            // 分离失败而关闭临时窗口时，会话仍属于原窗口。先摘除会话并释放 sessions 锁，再清理资源，避免主线程嵌套持锁。
            let state = handle.state::<AppState>();
            let removed = {
                let mut sessions = state
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if sessions
                    .entries
                    .get(&id)
                    .is_some_and(|session| session.window == label)
                {
                    sessions.cursor_watch_gen.remove(&id);
                    sessions.entries.remove(&id)
                } else {
                    None
                }
            };
            if let Some(session) = removed {
                super::command_calls::cancel_children(&handle, &id, None, None);
                super::input_listen::revoke(&id);
                state
                    .plugins
                    .files
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .revoke_session(&id);
                super::assets::revoke(&handle, &id);
                super::screen::revoke(&handle, &id);
                session.entered.send_replace(Some(false));
                if session.presentation == "overlay" {
                    super::overlay_keys::sync(&handle);
                    sync_overlay_backdrops(&handle);
                } else {
                    #[cfg(target_os = "macos")]
                    sync_macos_standalone_state(&handle, None, false);
                }
                emit_running(&handle);
            }
            state
                .plugins
                .preference_dialogs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
        }
    });
    // 覆盖层（header=none, chrome=none）不需要宿主外壳 WebView：
    // 跳过创建可省去一半 WebView2 启动开销，并彻底消除底层不透明外壳页的闪屏。
    if !is_overlay {
        let url = format!("index.html#view=plugin&sessionId={}&detached=1", session.id);
        window
            .add_child(
                tauri::webview::WebviewBuilder::new(
                    format!("plugin-shell-{}", session.id),
                    WebviewUrl::App(url.into()),
                )
                .transparent(true)
                .auto_resize(),
                LogicalPosition::new(0., 0.),
                LogicalSize::new(width, height),
            )
            .map_err(|_| HostError::new("IO_ERROR", "无法创建插件窗口外壳"))?;
    }
    Ok(window)
}

fn create_ui(app: &AppHandle, entry: &str, session: &Session) -> HostResult<()> {
    let window = if session.precreated && session.presentation == "embedded" {
        tauri::WindowBuilder::new(app, &session.window)
            .visible(false)
            .focused(false)
            .background_color(super::theme::current(app, None).background)
            .build()
            .map_err(|_| HostError::new("IO_ERROR", "无法预创建插件窗口"))?
    } else if session.window == "main" {
        app.get_window("main")
            .ok_or_else(|| HostError::new("IO_ERROR", "启动器窗口不存在"))?
    } else {
        shell(app, session)?
    };
    let url = match &session.origin {
        Some(origin) => {
            let path = entry.strip_prefix("dist/").unwrap_or(entry);
            format!("{origin}/{path}")
        }
        None => super::package_url(&session.plugin_id, entry),
    };
    let id = session.plugin_id.clone();
    let origin = session.origin.clone();
    let theme = super::theme::current(app, None);
    let (clip_top, clip_bottom) = content_clip_radii(&session.presentation, &session.chrome);
    let clip_app = app.clone();
    let clip_session_id = session.id.clone();
    let mut view = tauri::webview::WebviewBuilder::new(
        session.webview.as_ref().unwrap(),
        WebviewUrl::External(
            url.parse()
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "页面 URL 无效"))?,
        ),
    )
    .focused(false)
    .transparent(true)
    .initialization_script(include_str!("ui-bridge.js"))
    .initialization_script(format!(
        "globalThis.__SOL_EDGE_RESIZE__ = {}; globalThis.__SOL_EDGE_RESIZE_TOP__ = {}; globalThis.__SOL_TRANSPARENT__ = {}; globalThis.__SOL_SET_CLIP__({clip_top},{clip_bottom});",
        session.presentation == "detached"
            && session.chrome == "host"
            && session.window_options.resizable.unwrap_or(true),
        session.header == "none",
        session.presentation == "overlay" || session.window_options.transparent == Some(true),
    ))
    .initialization_script(format!(
        "globalThis.__SOL_APPLY_THEME__({});",
        theme.payload()
    ))
    .on_navigation(move |url| valid_url(url, &id, origin.as_deref()))
    .on_page_load(move |webview, payload| {
        // 开发预览的页面来自本地开发服务器，记录每次加载便于排查白屏。
        log::info!("插件页面加载：{} {:?}", payload.url(), payload.event());
        if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
            let handle = clip_app.clone();
            let sid = clip_session_id.clone();
            let label = webview.label().to_string();
            let _ = clip_app.run_on_main_thread(move || {
                if let Ok(current) = get(&handle, &sid)
                    && let Some(view) = handle.get_webview(&label)
                {
                    let _ = apply_content_clip(&view, &current.presentation, &current.chrome);
                }
            });
        }
    })
    .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
    .on_download(|_, _| false)
    .background_color(tauri::webview::Color(0, 0, 0, 0));
    if session.presentation == "overlay" {
        view = view.auto_resize();
    }
    let top = if session.header == "none" { 0. } else { 56. };
    let scale = window.scale_factor().unwrap_or(1.).max(1.);
    let inner = window.inner_size().ok().map_or((0., 0.), |size| {
        (
            f64::from(size.width) / scale,
            f64::from(size.height) / scale,
        )
    });
    let (width, height) = content_view_size(session, inner);
    let inset = if session.chrome == "host" { 2. } else { 0. };
    window
        .add_child(
            view,
            LogicalPosition::new(inset, top),
            LogicalSize::new((width - inset * 2.).max(1.), (height - top - inset).max(1.)),
        )
        .map_err(|_| HostError::new("IO_ERROR", "无法创建插件内容 WebView"))?;
    // 嵌入启动器时窗口仍是搜索框尺寸，先隐藏内容页；前端在尺寸与边界落定后再显示，
    // 避免 WebView2 以错误边界完成首次绘制后等待焦点才重绘。
    if session.window == "main"
        && session.presentation == "embedded"
        && let Some(webview) = session
            .webview
            .as_deref()
            .and_then(|label| app.get_webview(label))
    {
        let _ = webview.hide();
    }
    if session.presentation == "overlay" {
        #[cfg(target_os = "macos")]
        set_overlay_level(&window, true)?;
        #[cfg(not(target_os = "macos"))]
        window
            .set_always_on_top(true)
            .map_err(|_| HostError::new("IO_ERROR", "无法设置捕获窗口"))?;
        sync_overlay_window_after_tao(app, &session.id);
    }
    Ok(())
}

async fn await_enter(app: &AppHandle, session: &Session) -> HostResult<()> {
    // 开发预览的页面来自本地开发服务器，冷启动与依赖优化会明显慢于打包产物。
    let limit = if session.origin.is_some() { 20 } else { 5 };
    let mut receiver = session.entered.subscribe();
    match tokio::time::timeout(
        std::time::Duration::from_secs(limit),
        receiver.wait_for(Option::is_some),
    )
    .await
    {
        Ok(Ok(result)) if *result == Some(true) => Ok(()),
        Ok(_) => Err(HostError::new("CANCELLED", "页面调用已关闭或替换")),
        Err(_) => {
            remove_current(app, &session.id, Some(&session.context), None, "closed");
            Err(HostError::new(
                "TIMEOUT",
                "插件页面未在时限内就绪并接收调用",
            ))
        }
    }
}

pub fn valid_url(url: &tauri::Url, plugin_id: &str, origin: Option<&str>) -> bool {
    if let Some(origin) = origin
        && let Ok(local) = tauri::Url::parse(origin)
        && local.scheme() == "http"
        && matches!(local.host_str(), Some("127.0.0.1" | "localhost"))
    {
        return url.scheme() == local.scheme()
            && url.host_str() == local.host_str()
            && url.port_or_known_default() == local.port_or_known_default()
            && url.username().is_empty()
            && url.password().is_none();
    }
    matches!(
        (url.scheme(), url.host_str()),
        ("sol-plugin", Some("localhost")) | ("http", Some("sol-plugin.localhost"))
    ) && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path().starts_with(&format!("/{plugin_id}/"))
}

/// 独立外壳与设置页显示时通知自身窗口，重新显示时 Header 可恢复焦点；
/// 主窗口由 show_main 统一发送，避免同一窗口重复通知。
pub(super) fn notify_shown<R: tauri::Runtime>(app: &AppHandle<R>, session: &Session) {
    if session.window != "main" {
        let _ = app.emit_to(&session.window, "window:shown", ());
    }
}

pub fn show(app: &AppHandle, session: &Session) -> HostResult<()> {
    show_from(app, session, None)
}

/// `trigger` 为本次打开来源：launcher（搜索/插件管理）、shortcut（插件快捷动作）等。
/// 主窗口内的视图栈由 navigation 维护；分离窗口直接显示并聚焦自身。
pub fn show_from(app: &AppHandle, session: &Session, trigger: Option<&str>) -> HostResult<()> {
    get(app, &session.id)?;
    crate::clipboard::native::remember_target(app);
    if trigger != Some("launcher") {
        clear_launcher_return(app, &session.id);
    }
    if session.window == "main" {
        return crate::navigation::show_embedded(app, session, trigger);
    }
    let reposition = matches!(trigger, Some("launcher" | "shortcut" | "tray"))
        && session.presentation == "detached";
    present_with_options(app, session, reposition)
}

/// 外壳页 Header 就绪的超时兜底：页面异常时仍显示窗口，避免完全无响应。
const SHELL_READY_TIMEOUT: Duration = Duration::from_millis(1000);
const SHELL_READY_POLL: Duration = Duration::from_millis(10);

pub(super) fn shell_ready<R: tauri::Runtime>(app: &AppHandle<R>, id: &str, label: &str) -> bool {
    app.state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .get(id)
        .is_some_and(|session| session.shell_ready && session.window == label)
}

pub(super) fn mark_shell_ready<R: tauri::Runtime>(app: &AppHandle<R>, id: &str) {
    if let Some(session) = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .get_mut(id)
    {
        session.shell_ready = true;
    }
}

/// 恢复插件最近一次请求的焦点：focus:true 表示自绘输入/列表在内容页；
/// 其余情况聚焦外壳 Header，使可见搜索框可直接键入。
fn focus_session_webview(app: &AppHandle, session: &Session) {
    let content_focus = session.header == "none"
        || session.sub_input.is_null()
        || session.sub_input.get("focus").and_then(Value::as_bool) == Some(true);
    let focus_label = if content_focus {
        session.webview.clone()
    } else if session.window == "main" {
        Some("main".to_owned())
    } else {
        Some(format!("plugin-shell-{}", session.id))
    };
    if let Some(view) = focus_label
        .as_deref()
        .and_then(|label| app.get_webview(label))
    {
        let _ = view.set_focus();
    }
}

/// 分离外壳的显示以 Header 就绪为前提：迁移过来的内容页已经绘制完成，
/// 若此时立即 show，会先看到内容、标题栏晚一步补上。
fn present_shell_window(app: &AppHandle, session: &Session) {
    present_shell_window_with(app, session, false);
}

fn present_shell_window_with(app: &AppHandle, session: &Session, reposition: bool) {
    let label = session.window.clone();
    // overlay 或无宿主 Header 窗口不会挂载外壳页，无需等待 plugin_shell_ready（否则会硬等 1000ms 超时）。
    if session.presentation == "overlay"
        || session.header == "none"
        || shell_ready(app, &session.id, &label)
    {
        show_shell_now(app, session, reposition);
        return;
    }
    let handle = app.clone();
    let id = session.id.clone();
    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        while !shell_ready(&handle, &id, &label) && started.elapsed() < SHELL_READY_TIMEOUT {
            tokio::time::sleep(SHELL_READY_POLL).await;
        }
        if !shell_ready(&handle, &id, &label) {
            log::warn!("分离窗口 {label} 的外壳未在时限内就绪，按超时显示");
        }
        let Ok(current) = get(&handle, &id) else {
            return;
        };
        // 等待期间被隐藏、收回或移回主窗口时不再显示旧窗口。
        if current.window != label || !current.visible {
            return;
        }
        show_shell_now(&handle, &current, reposition);
    });
}

fn show_shell_now(app: &AppHandle, session: &Session, reposition: bool) {
    let handle = app.clone();
    let focused = session.clone();
    // 在同一主线程任务内原子完成显示、置顶前置与 WebView 聚焦，避免消息交错导致焦点停在旧窗口或外层 HWND。
    let _ = app.run_on_main_thread(move || {
        let Some(window) = handle.get_window(&focused.window) else {
            return;
        };
        #[cfg(windows)]
        if focused.presentation == "overlay" && focused.skip_taskbar {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                HWND_TOPMOST, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                SWP_SHOWWINDOW, SetWindowPos, ShowWindow,
            };
            sync_overlay_tool_window(&window, true);
            super::overlay_keys::sync(&handle);
            if let Ok(hwnd) = window.hwnd() {
                sync_overlay_no_activate_children(hwnd.0);
                unsafe {
                    ShowWindow(hwnd.0, SW_SHOWNOACTIVATE);
                    SetWindowPos(
                        hwnd.0,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
            }
            log::info!(
                "插件窗口显示（非抢焦）：{}（{}）",
                focused.plugin_id,
                focused.window
            );
            notify_shown(&handle, &focused);
            return;
        }
        #[cfg(target_os = "macos")]
        if focused.presentation == "overlay" && focused.skip_taskbar {
            let ignore_cursor = focused.window_options.ignore_cursor_events == Some(true);
            super::overlay_keys::sync(&handle);
            crate::platform::show_overlay_panel_on_main_thread(&window, ignore_cursor);
            if !ignore_cursor {
                focus_session_webview(&handle, &focused);
            }
            sync_overlay_backdrops(&handle);
            log::info!(
                "插件窗口显示（非激活面板）：{}（{}）",
                focused.plugin_id,
                focused.window
            );
            notify_shown(&handle, &focused);
            return;
        }
        // 托盘最小化使用 hide 而非系统最小化；只在真正处于系统最小化时还原，
        // 避免对隐藏窗口调用 SW_RESTORE 触发系统放大动画。
        if window.is_minimized().unwrap_or(false) {
            let _ = window.unminimize();
        }
        if reposition && focused.presentation == "detached" {
            let _ = crate::window::position_detached(
                &handle,
                &window,
                focused.window_options.center.unwrap_or(false),
                true,
            );
        }
        #[cfg(target_os = "macos")]
        if matches!(focused.presentation.as_str(), "detached" | "settings") {
            sync_macos_standalone_state(&handle, Some(&focused.window), true);
        }
        if window.show().is_err() {
            return;
        }
        if focused.presentation == "detached" {
            mark_launcher_return_shown(&handle, &focused);
        }
        if focused.presentation == "overlay" {
            sync_overlay_tool_window(&window, focused.skip_taskbar);
            super::overlay_keys::sync(&handle);
        } else {
            // 从嵌入面板迁移来的内容页在分离窗口首次显示前一直处于隐藏状态；
            // 偏好弹层打开时内容页保持隐藏，由外壳承载弹层。
            let dialog_open = handle
                .state::<AppState>()
                .plugins
                .preference_dialogs
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .contains_key(&focused.id);
            if !dialog_open
                && let Some(view) = focused
                    .webview
                    .as_deref()
                    .and_then(|label| handle.get_webview(label))
            {
                let _ = view.show();
            }
        }
        log::info!("插件窗口显示：{}（{}）", focused.plugin_id, focused.window);
        crate::window::bring_to_front_on_main_thread(&window);
        focus_session_webview(&handle, &focused);
        crate::window::focus_window(&handle, &focused.window);
        notify_shown(&handle, &focused);
    });
}

/// 显示会话窗口并同步回贴目标、焦点与可见性；不修改主窗口导航状态。
pub(crate) fn present(app: &AppHandle, session: &Session) -> HostResult<()> {
    present_with_options(app, session, false)
}

fn present_with_options(app: &AppHandle, session: &Session, reposition: bool) -> HostResult<()> {
    let current = get(app, &session.id)?;
    let overlay_return_window = if session.presentation == "overlay" && session.skip_taskbar {
        app.windows()
            .into_iter()
            .find(|(_, window)| crate::window::is_focused(window))
            .map(|(label, _)| label)
    } else {
        None
    };
    // 复用窗口（如快捷键切换显隐）时同步最新回贴目标，避免会话停留在上次唤起时的快照。
    // 先取 clipboard_target 快照再单独锁 sessions，不嵌套持锁。
    let paste_target = app
        .state::<AppState>()
        .clipboard_target
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let window = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("IO_ERROR", "插件窗口不存在"))?;
    if session.window == "main" {
        window
            .unminimize()
            .and_then(|_| window.show())
            .map_err(|_| HostError::new("IO_ERROR", "插件窗口无法显示"))?;
        // 新打开或从搜索/设置返回时由 PluginPanel 在窗口尺寸校准后显示内容页；
        // 主窗口仅被暂存隐藏并恢复时，保留内容页的已就绪状态，可直接恢复显示。
        if session.presentation == "embedded"
            && current.shell_ready
            && let Some(view) = session
                .webview
                .as_deref()
                .and_then(|label| app.get_webview(label))
        {
            let _ = view.show();
        }
    }
    if let Some(current) = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .get_mut(&session.id)
    {
        current.visible = true;
        current.minimized = false;
        current.shown = true;
        current.idle.reset();
        if overlay_return_window.as_ref() != Some(&current.window) {
            current.overlay_return_window = overlay_return_window;
        }
        if let Some(target) = paste_target {
            current.paste_target = Some(target);
        }
    }
    if session.window == "main" {
        crate::window::focus_window(app, &session.window);
    }
    event(app, session, "visibility", &json!(true));
    if session.window == "main" {
        notify_shown(app, session);
    } else {
        present_shell_window_with(app, session, reposition);
    }
    emit_running(app);
    Ok(())
}

/// 快捷动作再次按下时切换命令已有独立窗口的显隐；返回 false 表示没有可切换的窗口。
pub fn toggle_quick_window(app: &AppHandle, command_id: &str) -> bool {
    let candidates: Vec<_> = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|session| {
            session.command_id.as_deref() == Some(command_id)
                && session.presentation == "detached"
                && !session.created_window()
                && session.window != "main"
                && !session.precreated
                && !session.idle.disposing
        })
        .cloned()
        .collect();
    let session = candidates
        .iter()
        .find(|session| {
            app.get_window(&session.window)
                .is_some_and(|window| window.is_visible().unwrap_or(false))
        })
        .or_else(|| candidates.first())
        .cloned();
    let Some(session) = session else {
        return false;
    };
    let Some(window) = app.get_window(&session.window) else {
        return false;
    };
    let visible = window.is_visible().unwrap_or(false);
    let focused = crate::window::is_focused(&window)
        || super::confirm::is_focused_for_owner(app, &session.window);
    let minimized = window.is_minimized().unwrap_or(false);
    if crate::window::window_should_hide(visible, focused, minimized)
        && !crate::window::needs_monitor_move(app, &window)
    {
        super::screen::window_hidden(app, &session.window);
        if window.hide().is_err() {
            return false;
        }
        super::confirm::cancel_for_owner(app, &session.window);
        if let Some(current) = app
            .state::<AppState>()
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .get_mut(&session.id)
        {
            current.visible = false;
            current.minimized = false;
            current.launcher_return = None;
        }
        event(app, &session, "visibility", &json!(false));
        #[cfg(target_os = "macos")]
        sync_macos_standalone_state(app, None, false);
    } else {
        // 显示已存在的分离窗口：只收起搜索态启动器，设置页保留。
        crate::navigation::hide_launcher_for_detached(app, "shortcut");
        if show_from(app, &session, Some("shortcut")).is_err() {
            return false;
        }
    }
    true
}

/// 从启动器或插件管理运行插件时，分离设置窗口先退到后台；快捷键直接切换插件窗口不收起设置。
fn hide_settings_for_launcher(app: &AppHandle, session: &Session, trigger: &str) {
    if trigger == "launcher" && session.presentation != "settings" {
        crate::window::hide_settings_window(app);
    }
}

/// 从启动器打开独立窗口时收起启动器并把窗口还原到最前。
fn reveal_from_launcher(app: &AppHandle, session: &Session, trigger: &str) {
    if !matches!(trigger, "launcher" | "shortcut") || session.window == "main" {
        return;
    }
    crate::navigation::hide_launcher_for_detached(app, trigger);
    // 非抢焦 overlay 在启动器隐藏后会被任务栏抢回最顶层，重新置顶到任务栏之上且不抢焦点。
    if session.presentation == "overlay" && session.skip_taskbar {
        if let Some(window) = app.get_window(&session.window) {
            raise_overlay_above_taskbar(app, &window);
        }
        return;
    }
    // 首次创建独立窗口仍在等待外壳挂载时，由 show_shell_now 在显示后统一接管焦点。
    if app
        .get_window(&session.window)
        .is_some_and(|window| window.is_visible().unwrap_or(false))
    {
        crate::window::focus_window(app, &session.window);
    }
}

fn activate_precreated(app: &AppHandle, session: &Session) -> HostResult<()> {
    let window = app
        .get_window("main")
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "启动器不存在"))?;
    let view = session
        .webview
        .as_ref()
        .and_then(|label| app.get_webview(label))
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "预创建页面不存在"))?;
    let (sender, receiver) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = sender.send(view.reparent(&window));
    })
    .map_err(|_| HostError::new("IO_ERROR", "无法安排页面迁移"))?;
    if !matches!(receiver.recv(), Ok(Ok(()))) {
        return Err(HostError::new("IO_ERROR", "预创建页面迁移失败"));
    }
    let state = app.state::<AppState>();
    let mut sessions = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let current = sessions
        .entries
        .get_mut(&session.id)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "预创建会话已关闭"))?;
    current.window = "main".into();
    drop(sessions);
    if let Some(window) = app.get_window(&session.window) {
        let _ = window.close();
    }
    Ok(())
}

pub fn remove(app: &AppHandle, id: &str, reason: &str) {
    crate::tray::hide_plugin(app, id);
    remove_current(app, id, None, None, reason)
}

pub fn remove_child(app: &AppHandle, id: &str, parent: &super::command_calls::Parent) {
    crate::tray::hide_plugin(app, id);
    remove_current(app, id, None, Some(parent), "closed")
}

fn close_ui(app: &AppHandle, session: &Session) {
    // 先立即隐藏独立窗口，再投递到主线程下一轮消息循环执行销毁，
    // 避免在 plugin_bridge IPC 回调或持有 mutation 锁期间同步 close WebView2 引发死锁。
    // 独立窗口调用 window.close() 会连带销毁其子 WebView2，无需重复 view.close() 引发竞态。
    if session.window != "main"
        && let Some(window) = app.get_window(&session.window)
    {
        if session.presentation == "overlay" {
            hide_overlay_window(&window);
        } else {
            let _ = window.hide();
        }
    }
    if session.presentation == "overlay" {
        super::overlay_keys::sync(app);
        sync_overlay_backdrops(app);
    }
    let handle = app.clone();
    let webview_label = (session.window == "main")
        .then(|| session.webview.clone())
        .flatten();
    let window_label = (session.window != "main").then(|| session.window.clone());
    let _ = app.run_on_main_thread(move || {
        if let Some(label) = webview_label
            && let Some(view) = handle.get_webview(&label)
        {
            let _ = view.close();
        }
        if let Some(label) = window_label
            && let Some(window) = handle.get_window(&label)
        {
            let _ = window.close();
        }
    });
}

fn remove_current(
    app: &AppHandle,
    id: &str,
    context: Option<&Value>,
    parent: Option<&super::command_calls::Parent>,
    reason: &str,
) {
    let session = {
        let state = app.state::<AppState>();
        let mut sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if context.is_some_and(|expected| {
            sessions
                .entries
                .get(id)
                .is_none_or(|s| s.context != *expected)
        }) || parent.is_some_and(|expected| {
            sessions
                .entries
                .get(id)
                .is_none_or(|session| session.parent.as_ref() != Some(expected))
        }) {
            return;
        }
        sessions.entries.remove(id)
    };
    if let Some(session) = session {
        log::info!(
            "结束插件会话：{}（{}，原因：{}）",
            session.plugin_id,
            session.presentation,
            reason
        );
        app.state::<AppState>()
            .plugins
            .preference_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        super::command_calls::cancel_children(app, id, None, None);
        super::assets::revoke(app, id);
        super::screen::revoke(app, id);
        super::input_listen::revoke(id);
        app.state::<AppState>()
            .plugins
            .files
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .revoke_session(id);
        session.entered.send_replace(Some(false));
        if !session.idle.disposing {
            event(app, &session, "leave", &json!(reason));
            event(app, &session, "dispose", &Value::Null);
        }
        if let Some(cancel) = app
            .state::<AppState>()
            .plugins
            .processes
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get_mut(id)
            .and_then(|process| process.cancel.take())
        {
            let _ = cancel.send(());
        }
        close_ui(app, &session);
        if session.window == "main" {
            crate::navigation::session_removed(app, id);
        }
    }
    emit_running(app);
}

pub async fn remove_plugin(app: &AppHandle, plugin_id: &str) -> HostResult<()> {
    super::scroll::ensure_quiescent(app, Some(plugin_id))?;
    super::record::ensure_quiescent(app, Some(plugin_id))?;
    force_remove_plugin(app, plugin_id).await
}

pub async fn force_remove_plugin(app: &AppHandle, plugin_id: &str) -> HostResult<()> {
    super::scroll::remove_plugin(app, plugin_id);
    super::record::force_remove_plugin(app, plugin_id).await;
    let processes: Vec<_> = app
        .state::<AppState>()
        .plugins
        .processes
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .values()
        .filter(|process| process.plugin_id == plugin_id)
        .map(|process| process.finished.clone())
        .collect();
    let ids: Vec<_> = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|session| session.plugin_id == plugin_id)
        .map(|session| session.id.clone())
        .collect();
    for id in ids {
        remove(app, &id, "disabled");
    }
    for mut process in processes {
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            process.wait_for(|done| *done),
        )
        .await
        .map_err(|_| HostError::new("TIMEOUT", "helper 尚未退出，保留已安装版本"))?
        .map_err(|_| HostError::new("IO_ERROR", "无法确认 helper 结束"))?;
    }
    Ok(())
}

/// 结束插件当前所有运行实例（插件管理“结束运行”）。保留安装、配置与历史。
/// 录制/长图等原生任务未结束或未保存时拒绝，避免丢失结果。
pub async fn stop(app: &AppHandle, plugin_id: &str) -> HostResult<()> {
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    super::scroll::ensure_quiescent(app, Some(plugin_id))?;
    super::record::ensure_quiescent(app, Some(plugin_id))?;
    super::scroll::remove_plugin(app, plugin_id);
    let ids: Vec<String> = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|session| session.plugin_id == plugin_id)
        .map(|session| session.id.clone())
        .collect();
    for id in ids {
        remove(app, &id, "closed");
    }
    Ok(())
}

pub fn detach(app: &AppHandle, session: &Session) -> HostResult<()> {
    let (_, command) = super::command(
        app,
        session
            .command_id
            .as_deref()
            .ok_or_else(|| HostError::new("INVALID_CONTEXT", "此窗口不可分离"))?,
    )?;
    if session.presentation != "embedded" || command.command.detachable != Some(true) {
        return Err(HostError::new("INVALID_CONTEXT", "当前页面不可分离"));
    }
    move_detached(app, session, true)
}

pub fn attach(app: &AppHandle, session: &Session) -> HostResult<()> {
    if !info(app, session)?.attachable {
        return Err(HostError::new("INVALID_CONTEXT", "此页面不可取消分离"));
    }
    let original = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "分离窗口不存在"))?;
    let target = app
        .get_window("main")
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "主窗口不存在"))?;
    let view = session
        .webview
        .as_ref()
        .and_then(|label| app.get_webview(label))
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "内容页面不存在"))?;
    // Explicitly attaching also cancels automatic detachment, including the idle observer.
    if super::preferences::get(app, &session.plugin_id).auto_detach {
        super::preferences::change(app, &session.plugin_id, "autoDetach")?;
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let previous = original.clone();
    app.run_on_main_thread(move || {
        let result = view.hide().and_then(|()| view.reparent(&target));
        if result.is_err() {
            let _ = view.reparent(&previous);
            let _ = view.show();
        }
        let _ = sender.send(result);
    })
    .map_err(|_| HostError::new("IO_ERROR", "无法安排取消分离"))?;
    if !matches!(receiver.recv(), Ok(Ok(()))) {
        return Err(HostError::new("IO_ERROR", "取消分离失败，保留独立窗口"));
    }
    let moved = {
        let state = app.state::<AppState>();
        let mut sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let current = sessions
            .entries
            .get_mut(&session.id)
            .ok_or_else(|| HostError::new("INVALID_CONTEXT", "会话已销毁"))?;
        current.window = "main".into();
        current.presentation = "embedded".into();
        current.shell_ready = false;
        current.visible = true;
        current.minimized = false;
        current.launcher_return = None;
        current.idle.reset();
        current.clone()
    };
    event(app, &moved, "presentation", &json!("embedded"));
    crate::navigation::plugin_attached(app, &moved)?;
    original
        .close()
        .map_err(|_| HostError::new("IO_ERROR", "无法关闭原独立窗口"))?;
    #[cfg(target_os = "macos")]
    sync_macos_standalone_state(app, None, false);
    Ok(())
}

fn move_detached(app: &AppHandle, session: &Session, return_to_search: bool) -> HostResult<()> {
    let mut moved = session.clone();
    moved.window = format!("plugin-window-{}", session.id);
    moved.presentation = "detached".into();
    let original = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "原窗口不存在"))?;
    let view = session
        .webview
        .as_ref()
        .and_then(|label| app.get_webview(label))
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "内容页面不存在"))?;
    // 同一会话重复分离会复用窗口标签；创建新外壳前先清掉旧外壳的就绪标记，
    // 避免新页面尚未挂载 Header 就提前显示。
    if let Some(current) = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .get_mut(&session.id)
    {
        current.shell_ready = false;
    }
    let target = shell(app, &moved)?;
    let geometry = (|| -> tauri::Result<()> {
        target.set_position(original.outer_position()?)?;
        target.set_size(original.inner_size()?)?;
        Ok(())
    })();
    if geometry.is_err() {
        let _ = target.close();
        return Err(HostError::new("IO_ERROR", "无法设置分离窗口位置与尺寸"));
    }
    // 在消息泵线程完成迁移，避免后台 reparent 持有窗口锁等待主线程处理焦点事件。
    // 外壳页此时还没挂载 Header，先保持窗口隐藏，等内容与标题栏都能同时完成首帧再显示。
    let (sender, receiver) = std::sync::mpsc::channel();
    let destination = target.clone();
    app.run_on_main_thread(move || {
        let result = view.reparent(&destination);
        if result.is_err() {
            let _ = view.reparent(&original);
        }
        let _ = sender.send(result);
    })
    .map_err(|_| HostError::new("IO_ERROR", "无法安排页面迁移"))?;
    if !matches!(receiver.recv(), Ok(Ok(()))) {
        let _ = target.close();
        return Err(HostError::new("IO_ERROR", "页面分离失败，保留原面板"));
    }
    let moved = {
        let state = app.state::<AppState>();
        let mut sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(current) = sessions.entries.get_mut(&session.id) else {
            drop(sessions);
            let _ = target.close();
            return Err(HostError::new("INVALID_CONTEXT", "会话已销毁"));
        };
        current.window = moved.window;
        current.presentation = "detached".into();
        current.minimized = false;
        current.launcher_return = None;
        current.idle.reset();
        current.clone()
    };
    log::info!("插件窗口分离：{}（{}）", moved.plugin_id, moved.window);
    event(app, &moved, "presentation", &json!("detached"));
    present_shell_window(app, &moved);
    let _ = app.emit_to(&moved.window, "plugin:header", info(app, &moved)?);
    if return_to_search {
        // 分离后主窗口只重置视图，不再抢焦点展示搜索框；独立窗口接管交互。
        crate::navigation::plugin_detached(app);
    }
    Ok(())
}

#[tauri::command]
pub async fn plugins_settings_open(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
) -> HostResult<()> {
    super::host_only(&webview)?;
    open_settings(&app, plugin_id).await
}

async fn open_settings(app: &AppHandle, plugin_id: String) -> HostResult<()> {
    let state = app.state::<AppState>();
    let mutation = state.plugins.mutation.lock().await;
    let plugin = super::installed(app, &plugin_id)?;
    super::ensure_compatible(&plugin)?;
    if !plugin.enabled {
        return Err(HostError::new("INVALID_CONTEXT", "插件已禁用"));
    }
    let Some(entry) = plugin.package.manifest.settings_entry.as_deref() else {
        return manage_plugin(app, &plugin_id);
    };
    // 先读语言（settings 锁）再锁 sessions：加锁顺序固定为 settings → sessions。
    let locale = super::active_locale(app);
    let (session, create) = {
        let state = app.state::<AppState>();
        let mut sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(existing) = sessions
            .entries
            .values()
            .find(|s| s.presentation == "settings" && s.plugin_id == plugin_id)
        {
            (existing.clone(), false)
        } else {
            let id = super::id("session");
            let session = Session {
                plugin_id: plugin_id.clone(),
                command_id: None,
                window: format!("plugin-window-{id}"),
                webview: Some(format!("plugin-{id}")),
                id: id.clone(),
                presentation: "settings".into(),
                header: "host".into(),
                chrome: "host".into(),
                title: {
                    let name = super::manifest::localize(
                        &plugin.package.manifest.name,
                        &locale,
                        &plugin.package.manifest.languages,
                    );
                    if locale.starts_with("zh") {
                        format!("{name} 设置")
                    } else {
                        format!("{name} Settings")
                    }
                },
                window_options: Default::default(),
                window_size: None,
                escape_enabled: true,
                launcher_return: None,
                context: Value::Null,
                ready: false,
                precreated: false,
                shown: false,
                shell_ready: false,
                entered: tokio::sync::watch::channel(None).0,
                visible: true,
                minimized: false,
                skip_taskbar: false,
                idle: Default::default(),
                terminal: None,
                sub_input: Value::Null,
                input_resources: Default::default(),
                parent: None,
                call_chain: Vec::new(),
                paste_target: None,
                overlay_return_window: None,
                origin: plugin
                    .development
                    .as_ref()
                    .and_then(|registration| registration.origin.clone()),
            };
            sessions.entries.insert(id, session.clone());
            (session, true)
        }
    };
    if create && let Err(error) = create_ui(app, entry, &session) {
        remove(app, &session.id, "closed");
        return Err(error);
    }
    drop(mutation);
    await_enter(app, &session).await?;
    show(app, &session)
}

fn manage_plugin(app: &AppHandle, plugin_id: &str) -> HostResult<()> {
    crate::window::show_settings_section(app, "plugins")?;
    let target = if app
        .state::<AppState>()
        .settings_detached
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        "settings"
    } else {
        "main"
    };
    app.emit_to(target, "nav:plugins", json!({"pluginId":plugin_id}))
        .map_err(|_| HostError::new("IO_ERROR", "无法打开插件管理"))
}

async fn reload(app: &AppHandle, expected: &Session) -> HostResult<()> {
    if !matches!(
        expected.presentation.as_str(),
        "embedded" | "detached" | "settings"
    ) {
        return Err(HostError::new("INVALID_CONTEXT", "此会话不能重新加载"));
    }
    let state = app.state::<AppState>();
    let mutation = state.plugins.mutation.lock().await;
    let original = get(app, &expected.id)?;
    if original.context != expected.context || original.window != expected.window {
        return Err(HostError::new("INVALID_CONTEXT", "页面已被替换或迁移"));
    }
    let plugin = super::installed(app, &original.plugin_id)?;
    if !plugin.enabled {
        return Err(HostError::new("INVALID_CONTEXT", "插件已禁用"));
    }
    let entry = if original.presentation == "settings" {
        plugin.package.manifest.settings_entry.clone()
    } else {
        super::command(app, original.command_id.as_deref().unwrap_or_default())?
            .1
            .command
            .entry
    }
    .ok_or_else(|| HostError::new("INVALID_CONTEXT", "页面入口不存在"))?;
    let owner = app
        .get_window(&original.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "原窗口不存在"))?;
    let io = |_: tauri::Error| HostError::new("IO_ERROR", "无法重新加载页面，保留原页面");
    let geometry = if original.window != "main" {
        Some((
            owner.outer_position().map_err(io)?,
            owner.inner_size().map_err(io)?,
            owner.is_always_on_top().map_err(io)?,
        ))
    } else {
        None
    };
    let mut next = original.clone();
    next.id = super::id("session");
    next.webview = Some(format!("plugin-{}", next.id));
    next.window = if original.window == "main" {
        "main".into()
    } else {
        format!("plugin-window-{}", next.id)
    };
    next.ready = false;
    next.shown = false;
    next.visible = false;
    next.minimized = false;
    next.precreated = false;
    next.shell_ready = false;
    next.entered = tokio::sync::watch::channel(None).0;
    next.idle = Default::default();
    next.terminal = None;
    next.sub_input = Value::Null;
    next.parent = None;
    next.call_chain = original.command_id.clone().into_iter().collect();
    let (input, resources) = super::input::forward_from_session(
        app,
        &next.plugin_id,
        &next.id,
        original
            .context
            .get("input")
            .filter(|input| !input.is_null()),
        &original,
    )?;
    next.input_resources = resources;
    if original.command_id.is_some() {
        next.context["sessionId"] = json!(next.id);
        next.context["invocationId"] = json!(super::id("invocation"));
        next.context["input"] = json!(input);
    }
    store(app, next.clone());
    let prepared = (|| -> HostResult<()> {
        create_ui(app, &entry, &next)?;
        if let Some(view) = next
            .webview
            .as_ref()
            .and_then(|label| app.get_webview(label))
        {
            view.hide().map_err(io)?;
        }
        if let Some((position, size, pinned)) = geometry {
            let window = app
                .get_window(&next.window)
                .ok_or_else(|| HostError::new("IO_ERROR", "重载窗口不存在"))?;
            window.set_position(position).map_err(io)?;
            window.set_size(size).map_err(io)?;
            window.set_always_on_top(pinned).map_err(io)?;
        }
        Ok(())
    })();
    if let Err(error) = prepared {
        remove(app, &next.id, "closed");
        return Err(error);
    }
    drop(mutation);
    if let Err(error) = await_enter(app, &next).await {
        remove_current(app, &next.id, Some(&next.context), None, "closed");
        return Err(error);
    }
    let _mutation = state.plugins.mutation.lock().await;
    if !get(app, &original.id).is_ok_and(|current| {
        current.context == original.context && current.window == original.window
    }) || !get(app, &next.id).is_ok_and(|current| current.context == next.context)
    {
        remove_current(app, &next.id, Some(&next.context), None, "closed");
        return Err(HostError::new(
            "INVALID_CONTEXT",
            "重载期间页面已关闭或替换",
        ));
    }
    if let Some(view) = next
        .webview
        .as_ref()
        .and_then(|label| app.get_webview(label))
        && view.show().is_err()
    {
        remove(app, &next.id, "closed");
        return Err(HostError::new("IO_ERROR", "无法显示重载页面"));
    }
    if let Err(error) = show(app, &next) {
        remove(app, &next.id, "closed");
        let _ = show(app, &original);
        return Err(error);
    }
    if let Some(current) = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .get_mut(&original.id)
    {
        current.visible = false;
        current.minimized = false;
    }
    remove(app, &original.id, "replaced");
    Ok(())
}

#[tauri::command]
pub async fn plugins_run(
    app: AppHandle,
    webview: tauri::Webview,
    request: RunRequest,
) -> HostResult<Value> {
    super::host_only(&webview)?;
    start(&app, request, "launcher").await
}

#[tauri::command]
pub fn plugin_session(
    app: AppHandle,
    webview: tauri::Webview,
    session_id: String,
) -> HostResult<Info> {
    let session = get(&app, &session_id)?;
    shell_source(&webview, &session)?;
    info(&app, &session)
}

/// 外壳页 Header 挂载完成后调用；分离窗口在此之前保持隐藏，避免标题栏晚到。
#[tauri::command]
pub fn plugin_shell_ready(
    app: AppHandle,
    webview: tauri::Webview,
    session_id: String,
) -> HostResult<()> {
    let session = get(&app, &session_id)?;
    shell_source(&webview, &session)?;
    // 按调用窗口判断：主窗口内的嵌入页面无需等待，分离期间会话可能尚未写回新窗口。
    if webview.window().label() != "main" {
        mark_shell_ready(&app, &session_id);
    }
    Ok(())
}

pub fn shell_source(webview: &tauri::Webview, session: &Session) -> HostResult<()> {
    if webview.window().label() != session.window
        || !(webview.label() == "main" || webview.label() == format!("plugin-shell-{}", session.id))
    {
        return Err(HostError::new("INVALID_CONTEXT", "窗口与会话不一致"));
    }
    Ok(())
}

#[tauri::command]
pub async fn plugin_control(
    app: AppHandle,
    webview: tauri::Webview,
    session_id: String,
    action: String,
    value: Option<Value>,
) -> HostResult<()> {
    let state = app.state::<AppState>();
    let mutation = state.plugins.mutation.lock().await;
    let session = get(&app, &session_id)?;
    shell_source(&webview, &session)?;
    if action == "reload" {
        drop(mutation);
        return reload(&app, &session).await;
    }
    if action == "plugin-settings" {
        drop(mutation);
        return open_settings(&app, session.plugin_id).await;
    }
    if matches!(action.as_str(), "close" | "escape" | "back") {
        drop(mutation);
        let reason = if action == "back" { "back" } else { "returned" };
        return request_close(&app, &session, None, action == "escape", reason).await;
    }
    match action.as_str() {
        "host-settings" => crate::window::show_settings(&app)?,
        "plugin-manage" => manage_plugin(&app, &session.plugin_id)?,
        "preferences" => {
            let open = value
                .and_then(|value| value.as_bool())
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "偏好弹层状态必须为布尔值"))?;
            let view = session
                .webview
                .as_ref()
                .and_then(|label| app.get_webview(label))
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "页面不存在"))?;
            if open {
                let mut dialogs = state
                    .plugins
                    .preference_dialogs
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                dialogs
                    .entry(session.id.clone())
                    .or_insert_with(|| super::bridge::DialogGuard::new(&app, &session.window));
                view.hide()
                    .map_err(|_| HostError::new("IO_ERROR", "无法显示偏好弹层"))?;
                if app
                    .get_window(&session.window)
                    .is_some_and(|window| crate::window::is_focused(&window))
                {
                    crate::window::focus_active_webview(&app, &session.window);
                }
            } else {
                state
                    .plugins
                    .preference_dialogs
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&session.id);
                if session.visible {
                    view.show()
                        .map_err(|_| HostError::new("IO_ERROR", "无法恢复插件页面"))?;
                    if app
                        .get_window(&session.window)
                        .is_some_and(|window| crate::window::is_focused(&window))
                    {
                        crate::window::focus_active_webview(&app, &session.window);
                    }
                }
            }
        }
        "detach" => detach(&app, &session)?,
        "attach" => attach(&app, &session)?,
        "minimize" => minimize_window(&app, &session)?,
        "pin" => {
            if session.presentation != "detached" {
                return Err(HostError::new("INVALID_CONTEXT", "仅独立窗口可以固定"));
            }
            let window = app
                .get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?;
            let pinned = value
                .as_ref()
                .and_then(Value::as_bool)
                .unwrap_or_else(|| !window.is_always_on_top().unwrap_or(false));
            window
                .set_always_on_top(pinned)
                .map_err(|_| HostError::new("IO_ERROR", "固定窗口失败"))?;
            super::confirm::sync_owner_layer(&app, &session.window, pinned);
            app.emit_to(&session.window, "plugin:header", info(&app, &session)?)
                .map_err(|_| HostError::new("IO_ERROR", "Header 更新失败"))?;
            event(
                &app,
                &session,
                "window-state",
                &state_snapshot(&app, &session)?,
            );
        }
        "sub-input" => event(&app, &session, "sub-input", &value.unwrap_or(Value::Null)),
        "header-key" => event(&app, &session, "header-key", &value.unwrap_or(Value::Null)),
        "default-action" => {
            let value = value.unwrap_or(Value::Null);
            let action = value["action"]
                .as_str()
                .filter(|action| matches!(*action, "escape" | "toggleDetached"))
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "未知的默认动作"))?;
            if action == "escape" && !session.escape_enabled {
                return Ok(());
            }
            event(
                &app,
                &session,
                "default-action",
                &json!({"action": action, "source": "header"}),
            );
        }
        "visibility" => {
            if session.presentation != "embedded" {
                return Err(HostError::new(
                    "INVALID_CONTEXT",
                    "仅嵌入面板可改变内容可见性",
                ));
            }
            let visible = value
                .and_then(|value| value.as_bool())
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "可见性必须为布尔值"))?;
            // 旧面板的异步初始化可能在切页或隐藏后才完成，不能再把旧内容显示出来。
            if visible
                && session.window == "main"
                && !crate::navigation::is_active_embedded(&app, &session.id)
            {
                return Ok(());
            }
            let view = session
                .webview
                .as_ref()
                .and_then(|label| app.get_webview(label))
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "页面不存在"))?;
            if visible { view.show() } else { view.hide() }
                .map_err(|_| HostError::new("IO_ERROR", "页面可见性更新失败"))?;
            {
                let state = app.state::<AppState>();
                let mut sessions = state
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(current) = sessions.entries.get_mut(&session.id) {
                    current.visible = visible;
                    current.shell_ready = visible;
                    current.minimized = false;
                    if visible {
                        current.idle.reset();
                    }
                }
            }
            if visible
                && app
                    .get_window(&session.window)
                    .is_some_and(|window| crate::window::is_focused(&window))
            {
                crate::window::focus_active_webview(&app, &session.window);
            }
        }
        "hide" => {
            if try_return_detached_to_launcher(&app, &session)? {
                return Ok(());
            }
            super::screen::window_hidden(&app, &session.window);
            if session.window == "main" {
                crate::navigation::hide_main(&app, crate::navigation::HideKind::Dismissed);
            } else {
                app.get_window(&session.window)
                    .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?
                    .hide()
                    .map_err(|_| HostError::new("IO_ERROR", "隐藏窗口失败"))?;
                super::confirm::cancel_for_owner(&app, &session.window);
                // 分离窗口收起后保留会话与分离状态：再次打开同一指令会恢复该窗口。
                // 启动器刚打开时已在上面优先返回启动器并还原搜索。
                if let Some(current) = state
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .entries
                    .get_mut(&session.id)
                {
                    current.visible = false;
                    current.minimized = false;
                    current.launcher_return = None;
                    current.idle.reset();
                }
                event(&app, &session, "visibility", &json!(false));
            }
        }
        _ => return Err(HostError::new("INVALID_ARGUMENT", "窗口动作无效")),
    }
    Ok(())
}

pub(crate) async fn request_close(
    app: &AppHandle,
    session: &Session,
    request: Option<&super::bridge::Request>,
    escaped: bool,
    reason: &str,
) -> HostResult<()> {
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    let current = get(app, &session.id)?;
    if escaped && !current.escape_enabled {
        return Ok(());
    }
    if current.window != session.window || current.context != session.context {
        return Err(HostError::new("INVALID_CONTEXT", "页面已被替换或迁移"));
    }
    if let Some(request) = request {
        super::bridge::ensure_active(app, &session.id, request)?;
    }
    let main_embedded = current.presentation == "embedded" && current.window == "main";
    let active = main_embedded && crate::navigation::is_active_embedded(app, &current.id);
    if main_embedded && !active && (escaped || reason == "back") {
        return Ok(());
    }
    if active && (escaped || reason == "back") {
        crate::navigation::back_embedded(app, &current)?;
    } else if escaped {
        escape(app, &current)?;
    } else if active {
        // 显式关闭回到搜索，会话保留给保活时长回收。
        return_embedded_to_search(app, &current)?;
    } else {
        remove_current(app, &current.id, Some(&current.context), None, reason);
    }
    Ok(())
}
/// 隐藏嵌入页面的内容 WebView 并同步会话可见性；会话保留给保活时长回收。
fn hide_embedded_view<R: tauri::Runtime>(app: &AppHandle<R>, session: &Session) {
    super::confirm::cancel_for_owner(app, &session.window);
    if let Some(view) = session
        .webview
        .as_ref()
        .and_then(|label| app.get_webview(label))
    {
        let _ = view.hide();
    }
    let state = app.state::<AppState>();
    if let Some(current) = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .get_mut(&session.id)
    {
        current.visible = false;
        current.shell_ready = false;
        current.minimized = false;
        current.idle.reset();
    }
}

/// 隐藏指定会话的嵌入内容；供导航控制器切换视图时使用。
pub(crate) fn hide_embedded_session<R: tauri::Runtime>(app: &AppHandle<R>, id: &str) {
    let session = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .get(id)
        .filter(|session| session.window == "main" && session.presentation == "embedded")
        .cloned();
    if let Some(session) = session {
        hide_embedded_view(app, &session);
    }
}

/// 查找命令对应的嵌入会话（包含已被视图切换隐藏的会话）。
pub(crate) fn embedded_session<R: tauri::Runtime>(
    app: &AppHandle<R>,
    command_id: &str,
) -> Option<Session> {
    app.state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .values()
        .find(|session| {
            session.command_id.as_deref() == Some(command_id)
                && session.window == "main"
                && session.presentation == "embedded"
                && !session.precreated
                && !session.idle.disposing
        })
        .cloned()
}

/// 隐藏嵌入页面并回到搜索（显式关闭、执行后返回等）。
fn return_embedded_to_search(app: &AppHandle, session: &Session) -> HostResult<()> {
    hide_embedded_view(app, session);
    crate::navigation::return_to_search(app);
    Ok(())
}

fn try_return_detached_to_launcher(app: &AppHandle, session: &Session) -> HostResult<bool> {
    if session.presentation != "detached" {
        return Ok(false);
    }
    let Some(query) = take_recent_launcher_return(app, session) else {
        return Ok(false);
    };
    hide_window_inner(app, session, false)?;
    crate::navigation::show_search(app, Some(query));
    Ok(true)
}

fn escape(app: &AppHandle, session: &Session) -> HostResult<()> {
    match session.presentation.as_str() {
        // 启动器刚打开的分离窗口在短时间内返回并还原搜索；其余情况保持最小化。
        "detached" => {
            if try_return_detached_to_launcher(app, session)? {
                Ok(())
            } else {
                minimize_window(app, session)
            }
        }
        // 插件自己的设置页与覆盖层保持 ESC 关闭。
        "settings" | "overlay" => {
            remove(app, &session.id, "returned");
            Ok(())
        }
        _ => Ok(()),
    }
}

fn content_clip_radii(presentation: &str, chrome: &str) -> (f64, f64) {
    if presentation == "overlay" || matches!(chrome, "system" | "none") {
        (0., 0.)
    } else {
        // 插件页面距窗口边缘 1px（宿主边框内缘），圆角取窗口半径 12 - 1。
        (0., 11.)
    }
}

fn apply_content_clip(view: &tauri::Webview, presentation: &str, chrome: &str) -> HostResult<()> {
    let (top, bottom) = content_clip_radii(presentation, chrome);
    let size = view
        .size()
        .map_err(|_| HostError::new("IO_ERROR", "无法读取插件内容尺寸"))?;
    if size.width == 0 || size.height == 0 {
        return Ok(());
    }
    let scale = view
        .window()
        .scale_factor()
        .map_err(|_| HostError::new("IO_ERROR", "无法读取插件窗口缩放"))?;
    view.eval(format!(
        "globalThis.__SOL_SET_CLIP__({top},{bottom},{},{});",
        size.width as f64 / scale,
        size.height as f64 / scale,
    ))
    .map_err(|_| HostError::new("IO_ERROR", "页面圆角更新失败"))
}

#[tauri::command]
pub async fn plugin_bounds(
    app: AppHandle,
    webview: tauri::Webview,
    session_id: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> HostResult<()> {
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    let session = get(&app, &session_id)?;
    shell_source(&webview, &session)?;
    if [x, y, width, height].iter().any(|value| !value.is_finite())
        || x < 0.
        || y < 0.
        || width <= 0.
        || height <= 0.
    {
        return Err(HostError::new("INVALID_ARGUMENT", "页面边界无效"));
    }
    let view = session
        .webview
        .and_then(|label| app.get_webview(&label))
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "页面不存在"))?;
    view.set_bounds(tauri::Rect {
        position: LogicalPosition::new(x, y).into(),
        size: LogicalSize::new(width, height).into(),
    })
    .map_err(|_| HostError::new("IO_ERROR", "页面尺寸调整失败"))?;
    apply_content_clip(&view, &session.presentation, &session.chrome)?;
    // 内嵌插件与启动器共享主窗口：给主窗口设置区域会在插件关闭后继续按插件
    // 尺寸裁剪窗口，导致随后打开的设置页被裁掉。圆角只由独立插件外壳使用。
    let window = view.window();
    if window.label() != crate::window::MAIN_LABEL && session.chrome == "host" {
        super::rounded::update(&window)?;
    }
    Ok(())
}

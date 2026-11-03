use std::collections::{HashMap, HashSet};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Position, Rect, Size, Webview,
    WebviewUrl, WebviewWindowBuilder,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use crate::error::{HostError, HostResult, PLUGIN_CONFLICT, PLUGIN_INVALID, PLUGIN_NOT_FOUND};
use crate::state::AppState;
use crate::usage::UsageRecordRequest;

use super::manifest::{AfterSuccess, Presentation};
use super::{
    PanelBoundsRequest, PluginRunRequest, PluginRunResult, PluginSessionInfo, ResolvedCommand,
    SubInputRequest, now_millis, require_enabled_command,
};

static SEQUENCE: AtomicU64 = AtomicU64::new(1);
static SCRIPT_PROCESSES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

const READY_TIMEOUT: Duration = Duration::from_secs(20);
const ACTION_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_CALL_DEPTH: u32 = 4;
const MAX_SCRIPT_PROCESSES: usize = 4;

struct ScriptSlot;

impl ScriptSlot {
    fn acquire() -> Option<Self> {
        let mut current = SCRIPT_PROCESSES.load(Ordering::SeqCst);
        loop {
            if current >= MAX_SCRIPT_PROCESSES {
                return None;
            }
            match SCRIPT_PROCESSES.compare_exchange(
                current,
                current + 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return Some(Self),
                Err(actual) => current = actual,
            }
        }
    }
}

impl Drop for ScriptSlot {
    fn drop(&mut self) {
        SCRIPT_PROCESSES.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Clone, Debug)]
pub struct InvocationData {
    pub invocation_id: String,
    pub session_id: String,
    pub command_id: String,
    pub command_code: String,
    pub variant_id: Option<String>,
    pub query: String,
    pub input: Option<Value>,
    pub args: Option<Value>,
    pub trigger: String,
    pub handler: Option<String>,
}

impl InvocationData {
    fn context(&self) -> Value {
        json!({
            "invocationId": self.invocation_id,
            "sessionId": self.session_id,
            "commandId": self.command_id,
            "commandCode": self.command_code,
            "variantId": self.variant_id,
            "query": self.query,
            "input": self.input,
            "args": self.args,
            "trigger": self.trigger,
            "handler": self.handler
        })
    }
}

#[derive(Clone, Debug)]
pub struct SessionMeta {
    pub session_id: String,
    pub plugin_id: String,
    pub command_id: String,
    pub name: String,
    pub command_name: String,
    pub icon_url: Option<String>,
    pub kind: String,
    pub presentation: String,
    pub detachable: bool,
    pub multiple: bool,
    pub webview_label: String,
    pub parent_window: String,
    pub shell_window: Option<String>,
    pub detached: bool,
    pub sub_input: Option<Value>,
}

pub struct Session {
    pub meta: SessionMeta,
    pub invocation: InvocationData,
    pub ready_tx: Option<tokio::sync::oneshot::Sender<Result<(), BridgeFailure>>>,
    pub complete_tx: Option<tokio::sync::oneshot::Sender<Result<Value, BridgeFailure>>>,
    pub chain: Vec<String>,
    pub call_depth: u32,
}

#[derive(Default)]
pub struct SessionStore {
    pub items: HashMap<String, Session>,
    pub by_label: HashMap<String, String>,
    pub by_command: HashMap<String, String>,
}

impl SessionStore {
    fn insert(&mut self, session: Session) {
        let id = session.meta.session_id.clone();
        self.by_label
            .insert(session.meta.webview_label.clone(), id.clone());
        if !session.meta.multiple {
            self.by_command
                .insert(session.meta.command_id.clone(), id.clone());
        }
        self.items.insert(id, session);
    }

    fn remove(&mut self, session_id: &str) -> Option<Session> {
        let session = self.items.remove(session_id)?;
        self.by_label.remove(&session.meta.webview_label);
        if self.by_command.get(&session.meta.command_id) == Some(&session.meta.session_id) {
            self.by_command.remove(&session.meta.command_id);
        }
        Some(session)
    }

    fn session_for_label(&self, label: &str) -> Option<String> {
        self.by_label.get(label).cloned()
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeFailure {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl BridgeFailure {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            details: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeRequest {
    pub request_id: String,
    pub invocation_id: Option<String>,
    pub method: String,
    pub params: Option<Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BridgeResponse {
    request_id: String,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<BridgeFailure>,
}

fn next_id(prefix: &str) -> String {
    let sequence = SEQUENCE.fetch_add(1, Ordering::SeqCst);
    format!("{prefix}-{}-{sequence}", now_millis())
}

fn sessions<'a, R: tauri::Runtime>(
    app: &'a AppHandle<R>,
) -> std::sync::MutexGuard<'a, SessionStore> {
    app.state::<AppState>()
        .inner()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn meta_for<R: tauri::Runtime>(app: &AppHandle<R>, session_id: &str) -> Option<SessionMeta> {
    sessions(app)
        .items
        .get(session_id)
        .map(|session| session.meta.clone())
}

fn activate_panel(app: &AppHandle, active: &SessionMeta) {
    if active.detached || active.presentation == "overlay" {
        return;
    }
    let views: Vec<SessionMeta> = sessions(app)
        .items
        .values()
        .filter(|session| {
            session.meta.kind == "ui"
                && !session.meta.detached
                && session.meta.presentation != "overlay"
        })
        .map(|session| session.meta.clone())
        .collect();
    for meta in views {
        if let Some(view) = app.get_webview(&meta.webview_label) {
            let _ = if meta.session_id == active.session_id {
                view.show()
            } else {
                view.hide()
            };
        }
    }
}

fn dispatch<R: tauri::Runtime>(
    app: &AppHandle<R>,
    label: &str,
    payload: Value,
) -> Result<(), BridgeFailure> {
    let Some(webview) = app.get_webview(label) else {
        return Err(BridgeFailure::new("INVALID_CONTEXT", "插件页面已销毁"));
    };
    let script = format!(
        "window.__SOL_PLUGIN_DISPATCH__ && window.__SOL_PLUGIN_DISPATCH__({});",
        serde_json::to_string(&payload)
            .map_err(|_| BridgeFailure::new("INVALID_ARGUMENT", "无法序列化插件消息"))?
    );
    webview.eval(script).map_err(|error| {
        BridgeFailure::new("INVALID_CONTEXT", format!("无法发送插件消息：{error}"))
    })
}

pub fn dispatch_all(app: &AppHandle, payload: Value) {
    let labels: Vec<String> = sessions(app)
        .items
        .values()
        .map(|session| session.meta.webview_label.clone())
        .collect();
    for label in labels {
        let _ = dispatch(app, &label, payload.clone());
    }
}

pub fn dispatch_all_by_plugin(app: &AppHandle, plugin_id: &str, payload: Value) {
    let labels: Vec<String> = sessions(app)
        .items
        .values()
        .filter(|session| session.meta.plugin_id == plugin_id)
        .map(|session| session.meta.webview_label.clone())
        .collect();
    for label in labels {
        let _ = dispatch(app, &label, payload.clone());
    }
}

fn theme_init_script(app: &AppHandle) -> String {
    let appearance = serde_json::to_string(super::current_appearance(app))
        .unwrap_or_else(|_| "\"light\"".into());
    format!("window.__SOL_HOST_THEME__ = {appearance};")
}

pub fn sync_theme(app: &AppHandle, appearance: &str) {
    let Ok(appearance) = serde_json::to_string(appearance) else {
        return;
    };
    let script = format!(
        "window.__SOL_HOST_THEME__ = {appearance}; window.__SOL_SET_THEME__ && window.__SOL_SET_THEME__({appearance});"
    );
    let labels: Vec<String> = sessions(app)
        .items
        .values()
        .map(|session| session.meta.webview_label.clone())
        .collect();
    for label in labels {
        if let Some(webview) = app.get_webview(&label) {
            let _ = webview.eval(script.clone());
        }
    }
}

fn session_info(meta: &SessionMeta) -> PluginSessionInfo {
    PluginSessionInfo {
        session_id: meta.session_id.clone(),
        plugin_id: meta.plugin_id.clone(),
        command_id: meta.command_id.clone(),
        name: meta.name.clone(),
        command_name: meta.command_name.clone(),
        icon_url: meta.icon_url.clone(),
        presentation: meta.presentation.clone(),
        detached: meta.detached,
        detachable: meta.detachable,
        sub_input: meta.sub_input.clone(),
    }
}

pub fn session_ids<R: tauri::Runtime>(app: &AppHandle<R>) -> Vec<String> {
    sessions(app).items.keys().cloned().collect()
}

pub fn session_info_by_id(app: &AppHandle, session_id: &str) -> HostResult<PluginSessionInfo> {
    meta_for(app, session_id)
        .map(|meta| session_info(&meta))
        .ok_or_else(|| HostError::new(PLUGIN_NOT_FOUND, "插件会话不存在"))
}

pub fn validate_panel_owner(
    app: &AppHandle,
    owner: &tauri::Window,
    session_id: &str,
) -> HostResult<()> {
    let meta = meta_for(app, session_id)
        .ok_or_else(|| HostError::new(PLUGIN_NOT_FOUND, "插件会话不存在"))?;
    if meta.parent_window != owner.label() {
        return Err(HostError::new(PLUGIN_CONFLICT, "插件不在当前窗口"));
    }
    Ok(())
}

const MENU_PREFIX: &str = "sol-plugin-menu:";

pub fn show_menu(
    app: &AppHandle,
    owner: tauri::Window,
    session_id: &str,
    x: f64,
    y: f64,
) -> HostResult<()> {
    use tauri::menu::{ContextMenu, Menu, MenuItem, PredefinedMenuItem};
    validate_panel_owner(app, &owner, session_id)?;
    let meta = meta_for(app, session_id)
        .ok_or_else(|| HostError::new(PLUGIN_NOT_FOUND, "插件会话不存在"))?;
    let state = app.state::<AppState>();
    if state.native_menu_open.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    // popup_at 在原生菜单关闭后才返回；此期间不因菜单切焦点而隐藏宿主。
    let result = (|| -> tauri::Result<()> {
        let prefix = format!("{MENU_PREFIX}{session_id}:{}:", owner.label());
        let reload = MenuItem::with_id(
            app,
            format!("{prefix}reload"),
            "重新加载",
            true,
            None::<&str>,
        )?;
        let detach = MenuItem::with_id(
            app,
            format!("{prefix}detach"),
            if meta.detached {
                "收回主窗口"
            } else {
                "分离窗口"
            },
            meta.detachable,
            None::<&str>,
        )?;
        let hide = MenuItem::with_id(app, format!("{prefix}hide"), "隐藏窗口", true, None::<&str>)?;
        let close = MenuItem::with_id(
            app,
            format!("{prefix}close"),
            "关闭并返回搜索",
            true,
            None::<&str>,
        )?;
        let separator = PredefinedMenuItem::separator(app)?;
        let menu = if meta.detached {
            Menu::with_items(app, &[&reload, &detach, &separator, &close])?
        } else {
            Menu::with_items(app, &[&reload, &detach, &hide, &separator, &close])?
        };
        menu.popup_at(owner.clone(), LogicalPosition::new(x, y))
    })();
    state.native_menu_open.store(false, Ordering::SeqCst);
    if !owner.is_focused().unwrap_or(false) {
        crate::window::schedule_blur_hide(app, owner.label());
    }
    result.map_err(|error| HostError::with_detail("plugin_menu_failed", "无法显示系统菜单", error))
}

fn parse_menu_id(id: &str) -> Option<(&str, &str, &str)> {
    let mut parts = id.strip_prefix(MENU_PREFIX)?.split(':');
    let session = parts.next()?;
    let owner = parts.next()?;
    let action = parts.next()?;
    if session.is_empty()
        || owner.is_empty()
        || parts.next().is_some()
        || !matches!(action, "reload" | "detach" | "hide" | "close")
    {
        return None;
    }
    Some((session, owner, action))
}

pub fn handle_menu_event(app: &AppHandle, id: &str) {
    let Some((session_id, owner, action)) = parse_menu_id(id) else {
        return;
    };
    let session_id = session_id.to_string();
    let owner = owner.to_string();
    let action = action.to_string();
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(meta) = meta_for(&app, &session_id) else {
            return;
        };
        // 执行时再检查归属，丢弃窗口迁移或会话销毁后的旧菜单事件。
        if meta.parent_window != owner {
            return;
        }
        let result = match action.as_str() {
            "reload" => reload_view(&app, &session_id),
            "detach" if meta.detachable => {
                if meta.detached {
                    attach_view(&app, &session_id)
                } else {
                    detach_view(&app, &session_id)
                }
            }
            "close" => close_view(&app, &session_id, "returned"),
            "hide" if !meta.detached => {
                if let Some(owner) = app.get_window(&meta.parent_window) {
                    let _ = owner.hide();
                }
                Ok(())
            }
            _ => return,
        };
        if let Err(error) = result {
            log::warn!("插件菜单操作失败：{error}");
        }
    });
}

#[cfg(test)]
mod native_menu_tests {
    use super::parse_menu_id;

    #[test]
    fn native_actions_are_bound_to_their_plugin_session_and_owner() {
        assert_eq!(
            parse_menu_id("sol-plugin-menu:ps-1:plugin-window-win-2:detach"),
            Some(("ps-1", "plugin-window-win-2", "detach"))
        );
        for id in [
            "quit",
            "sol-plugin-menu::main:close",
            "sol-plugin-menu:ps-1::close",
            "sol-plugin-menu:ps-1:main:quit",
            "sol-plugin-menu:ps-1:main:close:extra",
        ] {
            assert_eq!(parse_menu_id(id), None);
        }
    }
}

fn plugin_url(plugin_dir: &std::path::Path, plugin_id: &str, relative: &str) -> Option<WebviewUrl> {
    let path = plugin_dir.join(relative);
    let canonical = std::fs::canonicalize(path).ok()?;
    if !canonical.starts_with(plugin_dir) || !canonical.is_file() {
        return None;
    }
    let relative = canonical
        .strip_prefix(plugin_dir)
        .ok()?
        .to_string_lossy()
        .replace('\\', "/");
    let url = super::manifest::plugin_scheme_url(plugin_id, &relative);
    let url = tauri::Url::parse(&url).ok()?;
    Some(WebviewUrl::CustomProtocol(url))
}

/// 插件页面只能停留在自己的包路径；外链和跨插件导航一律拒绝。
pub fn allowed_navigation(url: &tauri::Url, plugin_id: &str) -> bool {
    let first = url.path_segments().and_then(|mut segments| segments.next());
    if first != Some(plugin_id) {
        return false;
    }
    match url.scheme() {
        "sol-plugin" => url.host_str() == Some("localhost"),
        "http" | "https" => url.host_str() == Some("sol-plugin.localhost"),
        _ => false,
    }
}

fn record_usage(app: &AppHandle, command: &ResolvedCommand) {
    let request = UsageRecordRequest {
        key: format!("command:{}", command.info.id),
        kind: "command".into(),
        title: command.info.name.clone(),
        target: command.info.id.clone(),
    };
    if let Err(error) = app.state::<AppState>().record_usage(&request) {
        log::warn!("插件命令使用记录写入失败：{error}");
    }
}

fn hide_after_success(app: &AppHandle, result: &PluginRunResult) {
    if result.after_success == AfterSuccess::Hide.as_str() {
        crate::window::hide_main(app);
    }
}

pub async fn run_command(
    app: &AppHandle,
    request: &PluginRunRequest,
    trigger: &str,
    call_depth: u32,
    chain: &[String],
) -> HostResult<PluginRunResult> {
    let command = require_enabled_command(app, &request.command_id)?;
    let Some((plugin, _)) = app
        .state::<AppState>()
        .plugins
        .find_command(&request.command_id)
    else {
        return Err(HostError::new(PLUGIN_NOT_FOUND, "插件命令不存在"));
    };
    let invocation = InvocationData {
        invocation_id: next_id("inv"),
        session_id: String::new(),
        command_id: command.info.id.clone(),
        command_code: command.info.code.clone(),
        variant_id: command.info.variant_id.clone(),
        query: request.query.clone(),
        input: request.input.clone(),
        args: None,
        trigger: trigger.to_string(),
        handler: command.handler.clone(),
    };
    if command.info.plugin_type == "ui" {
        open_view(
            app,
            &plugin,
            &command,
            invocation,
            trigger != "plugin",
            call_depth,
            chain,
        )
        .await
    } else {
        let started = Instant::now();
        let data = execute_action(
            app,
            &plugin,
            &command,
            invocation.clone(),
            call_depth,
            chain,
        )
        .await?;
        let result = PluginRunResult {
            command_id: command.info.id.clone(),
            plugin_id: command.info.plugin_id.clone(),
            plugin_type: "script".into(),
            invocation_id: invocation.invocation_id,
            session_id: invocation.session_id,
            after_success: command.info.after_success.clone(),
            duration_ms: started.elapsed().as_millis() as u64,
            data,
            reused: None,
        };
        if trigger != "plugin" {
            record_usage(app, &command);
            hide_after_success(app, &result);
        }
        Ok(result)
    }
}

#[allow(clippy::too_many_arguments)]
async fn open_view(
    app: &AppHandle,
    plugin: &super::InstalledPlugin,
    command: &ResolvedCommand,
    mut invocation: InvocationData,
    top_level: bool,
    call_depth: u32,
    chain: &[String],
) -> HostResult<PluginRunResult> {
    // 子 WebView 必须挂到可见父窗口；后台快捷动作唤起 view 时先显示启动器。
    crate::window::show_main(app);
    let started = Instant::now();
    // 先释放 session 锁，再通过 meta_for 读取同一会话，避免重入死锁。
    let reusable = if command.info.multiple {
        None
    } else {
        let existing = {
            let guard = sessions(app);
            guard.by_command.get(&command.info.id).cloned()
        };
        existing.and_then(|id| meta_for(app, &id))
    };
    if let Some(existing) = reusable {
        activate_panel(app, &existing);
        let new_invocation = next_id("inv");
        {
            let mut guard = sessions(app);
            let Some(session) = guard.items.get_mut(&existing.session_id) else {
                return Err(HostError::new(PLUGIN_NOT_FOUND, "插件页面已销毁"));
            };
            invocation.invocation_id = new_invocation.clone();
            invocation.session_id = session.meta.session_id.clone();
            session.invocation = invocation.clone();
        }
        dispatch(
            app,
            &existing.webview_label,
            json!({ "type": "enter", "context": invocation.context() }),
        )
        .map_err(|error| HostError::new(error.code, error.message))?;
        if existing.detached
            && let Some(shell) = existing.shell_window.as_deref()
            && let Some(window) = app.get_window(shell)
        {
            let _ = window.show();
            let _ = window.set_focus();
        }
        if existing.presentation == "overlay"
            && let Some(window) = app.get_window(&existing.webview_label)
        {
            crate::window::hide_main(app);
            let _ = window.show();
            let _ = window.set_focus();
        }
        if top_level {
            record_usage(app, command);
        }
        let info = super::PluginSessionInfo {
            session_id: existing.session_id.clone(),
            plugin_id: existing.plugin_id.clone(),
            command_id: existing.command_id.clone(),
            name: existing.name.clone(),
            command_name: existing.command_name.clone(),
            icon_url: existing.icon_url.clone(),
            presentation: existing.presentation.clone(),
            detached: existing.detached,
            detachable: existing.detachable,
            sub_input: existing.sub_input.clone(),
        };
        let _ = app.emit_to(crate::window::MAIN_LABEL, "plugin:view-opened", &info);
        return Ok(PluginRunResult {
            command_id: command.info.id.clone(),
            plugin_id: command.info.plugin_id.clone(),
            plugin_type: "ui".into(),
            invocation_id: new_invocation,
            session_id: existing.session_id,
            after_success: command.info.after_success.clone(),
            duration_ms: started.elapsed().as_millis() as u64,
            data: None,
            reused: Some(true),
        });
    }

    let session_id = next_id("ps");
    let mut webview_label = format!("plugin-view-{}", next_id("web"));
    invocation.session_id = session_id.clone();
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
    let presentation = match command.info.presentation.as_str() {
        "detached" => Presentation::Detached,
        "overlay" => Presentation::Overlay,
        _ => Presentation::Embedded,
    };
    let mut meta = SessionMeta {
        session_id: session_id.clone(),
        plugin_id: plugin.id().to_string(),
        command_id: command.info.id.clone(),
        name: plugin.validated.manifest.name.clone(),
        command_name: command.info.name.clone(),
        icon_url: command.info.icon_url.clone(),
        kind: "ui".into(),
        presentation: presentation.as_str().into(),
        detachable: command.info.detachable,
        multiple: command.info.multiple,
        webview_label: webview_label.clone(),
        parent_window: crate::window::MAIN_LABEL.into(),
        shell_window: None,
        detached: false,
        sub_input: None,
    };

    let entry = command
        .entry
        .as_ref()
        .ok_or_else(|| HostError::new(PLUGIN_INVALID, "view 入口缺失"))?;
    let relative = entry
        .strip_prefix(&plugin.validated.dir)
        .map_err(|_| HostError::new(PLUGIN_INVALID, "view 入口越界"))?
        .to_string_lossy();
    let url = plugin_url(&plugin.validated.dir, plugin.id(), &relative)
        .ok_or_else(|| HostError::new(PLUGIN_INVALID, "view 入口不可用"))?;

    if presentation == Presentation::Detached {
        let shell_label = format!("plugin-window-{}", next_id("win"));
        let shell = WebviewWindowBuilder::new(
            app,
            &shell_label,
            WebviewUrl::App("index.html".into()),
        )
        .title(&plugin.validated.manifest.name)
        .inner_size(900.0, 620.0)
        .visible(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .initialization_script(format!(
            "window.__SOL_WINDOW__ = {{ view: 'plugin', detached: true, session: '{session_id}' }};"
        ))
        .build()
        .map_err(|error| {
            HostError::with_detail("plugin_window_failed", "无法创建插件窗口", error)
        })?;
        center_shell(app, &shell);
        meta.parent_window = shell_label.clone();
        meta.shell_window = Some(shell_label.clone());
        meta.detached = true;
        {
            let mut guard = sessions(app);
            guard.insert(Session {
                meta: meta.clone(),
                invocation: invocation.clone(),
                ready_tx: Some(ready_tx),
                complete_tx: None,
                chain: chain.to_vec(),
                call_depth,
            });
        }
        let window = app
            .get_window(&shell_label)
            .ok_or_else(|| HostError::new("plugin_window_failed", "插件窗口不可用"))?;
        let (x, y, width, height) = shell_content_bounds(&window);
        let navigation_id = plugin.id().to_string();
        let child = window.add_child(
            tauri::webview::WebviewBuilder::new(&webview_label, url)
                .initialization_script(theme_init_script(app))
                .initialization_script(include_str!("host-keyboard.js"))
                .on_navigation(move |url| allowed_navigation(url, &navigation_id)),
            LogicalPosition::new(x, y),
            LogicalSize::new(width, height),
        );
        if let Err(error) = child {
            remove_session(app, &session_id);
            let _ = shell.destroy();
            return Err(HostError::with_detail(
                "plugin_window_failed",
                "无法创建插件页面",
                error,
            ));
        }
    } else if presentation == Presentation::Overlay {
        let overlay_label = format!("plugin-overlay-{}", next_id("web"));
        webview_label = overlay_label.clone();
        meta.webview_label = overlay_label.clone();
        meta.parent_window = overlay_label.clone();
        meta.shell_window = None;
        meta.detached = false;
        {
            let mut guard = sessions(app);
            guard.insert(Session {
                meta: meta.clone(),
                invocation: invocation.clone(),
                ready_tx: Some(ready_tx),
                complete_tx: None,
                chain: chain.to_vec(),
                call_depth,
            });
        }
        let (x, y, width, height) = overlay_bounds(app);
        let navigation_id = plugin.id().to_string();
        let overlay = WebviewWindowBuilder::new(app, &overlay_label, url)
            .title("")
            .position(x, y)
            .inner_size(width, height)
            .visible(false)
            .focused(true)
            .decorations(false)
            .transparent(true)
            // 覆盖层铺满显示器，原生阴影会沿屏幕矩形露出，保持关闭。
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .initialization_script(theme_init_script(app))
            .initialization_script(include_str!("host-keyboard.js"))
            .on_navigation(move |url| allowed_navigation(url, &navigation_id))
            .build();
        if let Err(error) = overlay {
            remove_session(app, &session_id);
            return Err(HostError::with_detail(
                "plugin_overlay_failed",
                "无法创建插件覆盖层",
                error,
            ));
        }
    } else {
        {
            let mut guard = sessions(app);
            guard.insert(Session {
                meta: meta.clone(),
                invocation: invocation.clone(),
                ready_tx: Some(ready_tx),
                complete_tx: None,
                chain: chain.to_vec(),
                call_depth,
            });
        }
        let Some(main) = app.get_window(crate::window::MAIN_LABEL) else {
            remove_session(app, &session_id);
            return Err(HostError::new("plugin_window_failed", "主窗口不存在"));
        };
        let navigation_id = plugin.id().to_string();
        if let Err(error) = main.add_child(
            tauri::webview::WebviewBuilder::new(&webview_label, url)
                .initialization_script(theme_init_script(app))
                .initialization_script(include_str!("host-keyboard.js"))
                .on_navigation(move |url| allowed_navigation(url, &navigation_id)),
            LogicalPosition::new(2.0, 58.0),
            LogicalSize::new(716.0, 358.0),
        ) {
            remove_session(app, &session_id);
            return Err(HostError::with_detail(
                "plugin_window_failed",
                "无法创建插件页面",
                error,
            ));
        }
    }

    match tokio::time::timeout(READY_TIMEOUT, ready_rx).await {
        Err(_) => {
            destroy_session(app, &session_id, "failed", true);
            return Err(HostError::new(
                "plugin_handshake_timeout",
                "插件未在限定时间内完成握手",
            ));
        }
        Ok(Err(_)) => {
            destroy_session(app, &session_id, "failed", true);
            return Err(HostError::new(PLUGIN_CONFLICT, "插件运行时已关闭"));
        }
        Ok(Ok(Err(error))) => {
            destroy_session(app, &session_id, "failed", true);
            return Err(HostError::new(error.code, error.message));
        }
        Ok(Ok(Ok(()))) => {}
    }
    dispatch(
        app,
        &webview_label,
        json!({ "type": "enter", "context": invocation.context() }),
    )
    .map_err(|error| HostError::new(error.code, error.message))?;
    if top_level {
        record_usage(app, command);
    }
    if presentation == Presentation::Overlay {
        crate::window::hide_main(app);
        if let Some(window) = app.get_window(&webview_label) {
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
    activate_panel(app, &meta);
    let info = session_info_by_id(app, &session_id)?;
    let _ = app.emit_to(crate::window::MAIN_LABEL, "plugin:view-opened", &info);
    if let Some(shell) = meta.shell_window.as_deref() {
        let _ = app.emit_to(shell, "plugin:view-opened", &info);
        if let Some(window) = app.get_window(shell) {
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
    Ok(PluginRunResult {
        command_id: command.info.id.clone(),
        plugin_id: command.info.plugin_id.clone(),
        plugin_type: "ui".into(),
        invocation_id: invocation.invocation_id,
        session_id,
        after_success: command.info.after_success.clone(),
        duration_ms: started.elapsed().as_millis() as u64,
        data: None,
        reused: Some(false),
    })
}

async fn execute_action(
    app: &AppHandle,
    plugin: &super::InstalledPlugin,
    command: &ResolvedCommand,
    mut invocation: InvocationData,
    call_depth: u32,
    chain: &[String],
) -> HostResult<Option<Value>> {
    if call_depth > MAX_CALL_DEPTH {
        return Err(HostError::new(PLUGIN_INVALID, "跨插件调用层级过深"));
    }
    let _slot = ScriptSlot::acquire()
        .ok_or_else(|| HostError::new(PLUGIN_CONFLICT, "脚本插件并发进程已达上限，请稍后重试"))?;
    let entry = plugin
        .validated
        .runtime
        .clone()
        .ok_or_else(|| HostError::new(PLUGIN_INVALID, "script runtime 缺失"))?;
    let label = format!("plugin-runtime-{}", next_id("runtime"));
    let session_id = next_id("rt");
    invocation.session_id = session_id.clone();
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
    let (complete_tx, complete_rx) = tokio::sync::oneshot::channel();
    let meta = SessionMeta {
        session_id: session_id.clone(),
        plugin_id: plugin.id().to_string(),
        command_id: command.info.id.clone(),
        name: plugin.validated.manifest.name.clone(),
        command_name: command.info.name.clone(),
        icon_url: command.info.icon_url.clone(),
        kind: "script".into(),
        presentation: "script".into(),
        detachable: false,
        multiple: false,
        webview_label: label.clone(),
        parent_window: crate::window::MAIN_LABEL.into(),
        shell_window: None,
        detached: false,
        sub_input: None,
    };
    {
        let mut guard = sessions(app);
        guard.insert(Session {
            meta,
            invocation: invocation.clone(),
            ready_tx: Some(ready_tx),
            complete_tx: Some(complete_tx),
            chain: chain.to_vec(),
            call_depth,
        });
    }

    let mut child = match spawn_script_process() {
        Ok(child) => child,
        Err(error) => {
            remove_session(app, &session_id);
            return Err(error);
        }
    };
    let (Some(mut stdin), Some(stdout), stderr) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        remove_session(app, &session_id);
        let _ = child.start_kill();
        return Err(HostError::new("plugin_runtime_failed", "无法连接插件进程"));
    };

    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            if stdin.write_all(line.as_bytes()).await.is_err()
                || stdin.write_all(b"\n").await.is_err()
                || stdin.flush().await.is_err()
            {
                break;
            }
        }
    });
    let plugin_id = plugin.id().to_string();
    if let Some(stderr) = stderr {
        let plugin_id = plugin_id.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                log::warn!("[plugin:{plugin_id}] {}", redact_script_log(&line));
            }
        });
    }

    let reader_app = app.clone();
    let reader_label = label.clone();
    let reader_session = session_id.clone();
    let reader_tx = tx.clone();
    let reader_plugin_id = plugin_id.clone();
    let reader = tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(frame) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            match frame.get("type").and_then(Value::as_str) {
                Some("bridge") => {
                    let raw = frame.get("request").cloned().unwrap_or(Value::Null);
                    let request_id = raw
                        .get("requestId")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let response = match serde_json::from_value::<BridgeRequest>(raw) {
                        Ok(request) => {
                            match handle_bridge_script(&reader_app, &reader_label, &request).await {
                                Ok(result) => json!({
                                    "requestId": request.request_id,
                                    "ok": true,
                                    "result": result
                                }),
                                Err(error) => json!({
                                    "requestId": request.request_id,
                                    "ok": false,
                                    "error": error
                                }),
                            }
                        }
                        Err(error) => json!({
                            "requestId": request_id,
                            "ok": false,
                            "error": {
                                "code": "INVALID_ARGUMENT",
                                "message": format!("桥请求格式无效：{error}")
                            }
                        }),
                    };
                    let _ = reader_tx.send(response.to_string());
                }
                Some("log") => {
                    let level = frame.get("level").and_then(Value::as_str).unwrap_or("info");
                    let message = frame.get("message").and_then(Value::as_str).unwrap_or("");
                    log::log!(
                        match level {
                            "error" => log::Level::Error,
                            "warn" => log::Level::Warn,
                            "debug" => log::Level::Debug,
                            _ => log::Level::Info,
                        },
                        "[plugin:{reader_plugin_id}] {}",
                        redact_script_log(message)
                    );
                }
                Some("error") => {
                    fail_script_session(&reader_app, &reader_session, script_error(&frame));
                }
                _ => {}
            }
        }
        fail_script_session(
            &reader_app,
            &reader_session,
            BridgeFailure::new("INVALID_CONTEXT", "插件进程已退出"),
        );
    });

    let init = json!({
        "type": "init",
        "pluginId": plugin_id,
        "pluginDir": plugin.validated.dir.to_string_lossy(),
        "entry": entry.to_string_lossy(),
        "apiVersion": super::manifest::PLUGIN_API_VERSION
    });
    let _ = tx.send(init.to_string());

    let ready = tokio::time::timeout(READY_TIMEOUT, ready_rx).await;
    let ready_error = match ready {
        Err(_) => Some(HostError::new(
            "plugin_handshake_timeout",
            "插件未在限定时间内完成握手",
        )),
        Ok(Err(_)) => Some(HostError::new(PLUGIN_CONFLICT, "插件进程已退出")),
        Ok(Ok(Err(error))) => Some(HostError::new(error.code, error.message)),
        Ok(Ok(Ok(()))) => None,
    };
    if let Some(error) = ready_error {
        let _ = tx.send(json!({ "type": "shutdown" }).to_string());
        let _ = child.start_kill();
        let _ = child.wait().await;
        drop(tx);
        reader.abort();
        writer.abort();
        remove_session(app, &session_id);
        return Err(error);
    }

    let _ = tx.send(json!({ "type": "invoke", "context": invocation.context() }).to_string());
    let outcome = tokio::time::timeout(ACTION_TIMEOUT, complete_rx).await;
    let _ = tx.send(json!({ "type": "shutdown" }).to_string());
    let _ = child.start_kill();
    let _ = child.wait().await;
    drop(tx);
    reader.abort();
    writer.abort();
    remove_session(app, &session_id);
    match outcome {
        Err(_) => Err(HostError::new("plugin_timeout", "插件执行超时")),
        Ok(Err(_)) => Err(HostError::new(PLUGIN_CONFLICT, "插件进程已退出")),
        Ok(Ok(Ok(data))) => Ok(if data.is_null() { None } else { Some(data) }),
        Ok(Ok(Err(error))) => {
            let detail = serde_json::to_string(&error.details).unwrap_or_default();
            Err(HostError::with_detail(error.code, error.message, detail))
        }
    }
}

fn spawn_script_process() -> HostResult<tokio::process::Child> {
    let executable = std::env::current_exe().map_err(|error| {
        HostError::with_detail("plugin_runtime_failed", "无法定位插件运行时", error)
    })?;
    let mut command = tokio::process::Command::new(executable);
    command
        .arg("--sol-script-runtime")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.as_std_mut().creation_flags(0x08000000);
    }
    command
        .spawn()
        .map_err(|error| HostError::with_detail("plugin_runtime_failed", "无法启动插件进程", error))
}

fn fail_script_session(app: &AppHandle, session_id: &str, error: BridgeFailure) {
    let (ready, complete) = {
        let mut guard = sessions(app);
        let Some(session) = guard.items.get_mut(session_id) else {
            return;
        };
        (session.ready_tx.take(), session.complete_tx.take())
    };
    if let Some(ready) = ready {
        let _ = ready.send(Err(error.clone()));
    }
    if let Some(complete) = complete {
        let _ = complete.send(Err(error));
    }
}

fn script_error(frame: &Value) -> BridgeFailure {
    let error = frame.get("error");
    BridgeFailure {
        code: error
            .and_then(|error| error.get("code"))
            .and_then(Value::as_str)
            .unwrap_or("INVALID_CONTEXT")
            .to_string(),
        message: error
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("插件执行失败")
            .to_string(),
        details: None,
    }
}

fn redact_script_log(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    if lower.contains("secret")
        || lower.contains("token")
        || lower.contains("authorization")
        || lower.contains("password")
        || lower.contains("api_key")
        || lower.contains("apikey")
    {
        return "[redacted log line]".into();
    }
    line.chars().take(2000).collect()
}

fn remove_session<R: tauri::Runtime>(app: &AppHandle<R>, session_id: &str) {
    sessions(app).remove(session_id);
}

fn destroy_session<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: &str,
    reason: &str,
    emit_closed: bool,
) {
    let removed = sessions(app).remove(session_id);
    let Some(session) = removed else {
        return;
    };
    let _ = dispatch(
        app,
        &session.meta.webview_label,
        json!({ "type": "leave", "reason": reason }),
    );
    let _ = dispatch(
        app,
        &session.meta.webview_label,
        json!({ "type": "dispose" }),
    );
    // 先排入原生销毁，再通知宿主返回搜索；延时销毁会与下一次 WebView 创建交错。
    if let Some(webview) = app.get_webview(&session.meta.webview_label) {
        let _ = webview.hide();
        let _ = webview.close();
    }
    if let Some(shell) = session.meta.shell_window.as_deref()
        && let Some(window) = app.get_window(shell)
    {
        let _ = window.destroy();
    }
    if session.meta.presentation == "overlay"
        && let Some(window) = app.get_window(&session.meta.webview_label)
    {
        let _ = window.destroy();
    }
    if emit_closed {
        let _ = app.emit_to(
            crate::window::MAIN_LABEL,
            "plugin:view-closed",
            &session.meta.session_id,
        );
    }
}

pub fn reload_view(app: &AppHandle, session_id: &str) -> HostResult<()> {
    let meta = meta_for(app, session_id)
        .ok_or_else(|| HostError::new(PLUGIN_NOT_FOUND, "插件会话不存在"))?;
    let Some(webview) = app.get_webview(&meta.webview_label) else {
        return Err(HostError::new(PLUGIN_NOT_FOUND, "插件页面已销毁"));
    };
    webview
        .eval("window.location.reload();")
        .map_err(|error| HostError::with_detail("plugin_window_failed", "无法刷新插件页面", error))
}

pub fn close_window_sessions<R: tauri::Runtime>(app: &AppHandle<R>, window_label: &str) {
    let ids: Vec<String> = sessions(app)
        .items
        .values()
        .filter(|session| {
            session.meta.shell_window.as_deref() == Some(window_label)
                || session.meta.webview_label == window_label
        })
        .map(|session| session.meta.session_id.clone())
        .collect();
    for id in ids {
        destroy_session(app, &id, "closed", true);
    }
}

pub fn close_plugin_sessions<R: tauri::Runtime>(app: &AppHandle<R>, plugin_id: &str, reason: &str) {
    let ids: Vec<String> = sessions(app)
        .items
        .values()
        .filter(|session| session.meta.plugin_id == plugin_id)
        .map(|session| session.meta.session_id.clone())
        .collect();
    for id in ids {
        destroy_session(app, &id, reason, true);
    }
}

fn clamp_panel_bounds(webview: &Webview, request: &PanelBoundsRequest) -> (f64, f64, f64, f64) {
    let window = webview.window();
    let scale = window.scale_factor().unwrap_or(1.0);
    let (max_width, max_height) = window
        .inner_size()
        .ok()
        .map(|size| (size.width as f64 / scale, size.height as f64 / scale))
        .filter(|(width, height)| *width >= 2.0 && *height >= 2.0)
        .unwrap_or((
            request.x + request.width.max(1.0),
            request.y + request.height.max(1.0),
        ));
    let x = request.x.clamp(0.0, (max_width - 1.0).max(0.0));
    let y = request.y.clamp(0.0, (max_height - 1.0).max(0.0));
    let width = request.width.max(1.0).min((max_width - x).max(1.0));
    let height = request.height.max(1.0).min((max_height - y).max(1.0));
    (x, y, width, height)
}

fn shell_content_bounds(window: &tauri::Window) -> (f64, f64, f64, f64) {
    let scale = window.scale_factor().unwrap_or(1.0);
    let size = window
        .inner_size()
        .unwrap_or(tauri::PhysicalSize::new(0, 0));
    let width = if size.width > 0 {
        size.width as f64 / scale
    } else {
        900.0
    };
    let height = if size.height > 0 {
        size.height as f64 / scale
    } else {
        620.0
    };
    let width = width.max(4.0);
    let height = height.max(4.0);
    (2.0, 58.0, (width - 4.0).max(1.0), (height - 60.0).max(1.0))
}

pub fn set_panel_bounds(app: &AppHandle, request: &PanelBoundsRequest) -> HostResult<()> {
    let meta = meta_for(app, &request.session_id)
        .ok_or_else(|| HostError::new(PLUGIN_NOT_FOUND, "插件会话不存在"))?;
    let Some(webview) = app.get_webview(&meta.webview_label) else {
        return Err(HostError::new(PLUGIN_NOT_FOUND, "插件页面已销毁"));
    };
    let (x, y, width, height) = clamp_panel_bounds(&webview, request);
    webview
        .set_bounds(Rect {
            position: Position::Logical(LogicalPosition::new(x, y)),
            size: Size::Logical(LogicalSize::new(width, height)),
        })
        .map_err(|error| {
            HostError::with_detail("plugin_window_failed", "无法调整插件页面", error)
        })?;
    #[cfg(windows)]
    {
        let scale = webview.window().scale_factor().unwrap_or(1.0);
        let radius = (request.radius.max(0.0) * scale).round() as i32;
        webview
            .with_webview(move |platform| unsafe {
                use windows_sys::Win32::Graphics::Gdi::{
                    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, RGN_OR,
                    SetWindowRgn,
                };
                use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
                let mut hwnd = Default::default();
                if platform.controller().ParentWindow(&mut hwnd).is_err() {
                    return;
                }
                let mut rect = std::mem::zeroed();
                if GetClientRect(hwnd.0 as _, &mut rect) == 0 {
                    return;
                }
                let width = rect.right - rect.left;
                let height = rect.bottom - rect.top;
                let radius = radius.min(width / 2).min(height / 2);
                let rounded = CreateRoundRectRgn(0, 0, width, height, radius * 2, radius * 2);
                let top = CreateRectRgn(0, 0, width, (height - radius).max(0));
                if rounded.is_null() || top.is_null() {
                    if !rounded.is_null() {
                        DeleteObject(rounded);
                    }
                    if !top.is_null() {
                        DeleteObject(top);
                    }
                    return;
                }
                CombineRgn(rounded, rounded, top, RGN_OR);
                DeleteObject(top);
                if SetWindowRgn(hwnd.0 as _, rounded, 1) == 0 {
                    DeleteObject(rounded);
                }
            })
            .map_err(|error| {
                HostError::with_detail("plugin_window_failed", "无法裁剪插件圆角", error)
            })?;
    }
    Ok(())
}

pub fn forward_sub_input(
    app: &AppHandle,
    session_id: &str,
    event: &str,
    value: &str,
) -> HostResult<()> {
    if !matches!(event, "change" | "submit") {
        return Err(HostError::new(PLUGIN_INVALID, "未知的子输入事件"));
    }
    let meta = meta_for(app, session_id)
        .ok_or_else(|| HostError::new(PLUGIN_NOT_FOUND, "插件会话不存在"))?;
    dispatch(
        app,
        &meta.webview_label,
        json!({ "type": "sub-input", "event": { "value": value, "event": event } }),
    )
    .map_err(|error| HostError::new(error.code, error.message))
}

pub fn sub_input(app: &AppHandle, request: &SubInputRequest) -> HostResult<()> {
    forward_sub_input(app, &request.session_id, &request.event, &request.value)
}

pub fn emit_toast(app: &AppHandle, session_id: &str, message: &str, _tone: &str) -> HostResult<()> {
    use tauri_plugin_notification::NotificationExt;
    let title = meta_for(app, session_id)
        .map(|meta| meta.name)
        .unwrap_or_else(|| "Sol".into());
    app.notification()
        .builder()
        .title(title)
        .body(message)
        .show()
        .map_err(|error| HostError::with_detail("notification_failed", "无法发送系统通知", error))
}

pub fn close_view<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: &str,
    reason: &str,
) -> HostResult<()> {
    if meta_for(app, session_id).is_none() {
        return Err(HostError::new(PLUGIN_NOT_FOUND, "插件会话不存在"));
    }
    destroy_session(app, session_id, reason, true);
    Ok(())
}

fn overlay_bounds(app: &AppHandle) -> (f64, f64, f64, f64) {
    if let Ok(Some(monitor)) = app.primary_monitor() {
        let scale = monitor.scale_factor();
        let position = monitor.position();
        let size = monitor.size();
        (
            position.x as f64 / scale,
            position.y as f64 / scale,
            size.width as f64 / scale,
            size.height as f64 / scale,
        )
    } else {
        (0.0, 0.0, 1280.0, 720.0)
    }
}

fn center_shell(app: &AppHandle, shell: &tauri::WebviewWindow) {
    if let Some(main) = app.get_window(crate::window::MAIN_LABEL)
        && let Ok(Some(monitor)) = main.current_monitor()
        && let Ok(size) = shell.outer_size()
    {
        let area = monitor.work_area();
        let x = area.position.x + (area.size.width as i32 - size.width as i32) / 2;
        let y = area.position.y + (area.size.height as i32 - size.height as i32) / 2;
        let _ = shell.set_position(tauri::PhysicalPosition::new(
            x.max(area.position.x),
            y.max(area.position.y),
        ));
    } else {
        let _ = shell.center();
    }
}

fn create_shell_window(app: &AppHandle, session_id: &str, title: &str) -> HostResult<String> {
    let shell_label = format!("plugin-window-{}", next_id("win"));
    let shell = WebviewWindowBuilder::new(app, &shell_label, WebviewUrl::App("index.html".into()))
        .title(title)
        .inner_size(900.0, 620.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .visible(false)
        .initialization_script(format!(
            "window.__SOL_WINDOW__ = {{ view: 'plugin', detached: true, session: '{session_id}' }};"
        ))
        .build()
        .map_err(|error| {
            HostError::with_detail("plugin_window_failed", "无法创建插件窗口", error)
        })?;
    center_shell(app, &shell);
    Ok(shell_label)
}

pub fn detach_view(app: &AppHandle, session_id: &str) -> HostResult<()> {
    let meta = meta_for(app, session_id)
        .ok_or_else(|| HostError::new(PLUGIN_NOT_FOUND, "插件会话不存在"))?;
    if meta.detached {
        return Ok(());
    }
    if !meta.detachable {
        return Err(HostError::new(PLUGIN_INVALID, "该插件页面不支持分离"));
    }
    let shell_label = create_shell_window(app, session_id, &meta.name)?;
    app.state::<AppState>()
        .blur_suppressed
        .store(true, Ordering::SeqCst);
    let result = (|| -> HostResult<()> {
        let Some(webview) = app.get_webview(&meta.webview_label) else {
            return Err(HostError::new(PLUGIN_NOT_FOUND, "插件页面已销毁"));
        };
        let Some(shell) = app.get_window(&shell_label) else {
            return Err(HostError::new("plugin_window_failed", "插件窗口不可用"));
        };
        let Some(shell_window) = app.get_window(&shell_label) else {
            return Err(HostError::new("plugin_window_failed", "插件窗口不可用"));
        };
        webview.reparent(&shell_window).map_err(|error| {
            HostError::with_detail("plugin_detach_failed", "无法分离插件页面", error)
        })?;
        let (x, y, width, height) = shell_content_bounds(&shell);
        webview
            .set_bounds(Rect {
                position: Position::Logical(LogicalPosition::new(x, y)),
                size: Size::Logical(LogicalSize::new(width, height)),
            })
            .map_err(|error| {
                HostError::with_detail("plugin_detach_failed", "无法调整插件页面", error)
            })?;
        {
            let mut guard = sessions(app);
            if let Some(session) = guard.items.get_mut(session_id) {
                session.meta.detached = true;
                session.meta.shell_window = Some(shell_label.clone());
                session.meta.parent_window = shell_label.clone();
                session.meta.presentation = "detached".into();
            }
        }
        let _ = dispatch(
            app,
            &meta.webview_label,
            json!({ "type": "presentation", "presentation": "detached" }),
        );
        let info = session_info_by_id(app, session_id)?;
        let _ = app.emit_to(crate::window::MAIN_LABEL, "plugin:view-detached", &info);
        let _ = app.emit_to(&shell_label, "plugin:view-opened", &info);
        crate::window::hide_main(app);
        let _ = shell.show();
        let _ = shell.set_focus();
        // reparent 后需要重新显示/聚焦子 WebView，并确保启动器不留在分离窗口后面。
        let _ = webview.show();
        let _ = webview.set_focus();
        Ok(())
    })();
    {
        // 窗口迁移期间抑制失焦隐藏，迁移完成后再恢复用户策略。
        let handle = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            handle
                .state::<AppState>()
                .blur_suppressed
                .store(false, Ordering::SeqCst);
        });
    }
    if result.is_err()
        && let Some(window) = app.get_window(&shell_label)
    {
        let _ = window.destroy();
    }
    result
}

pub fn attach_view(app: &AppHandle, session_id: &str) -> HostResult<()> {
    app.state::<AppState>()
        .blur_suppressed
        .store(true, Ordering::SeqCst);
    let meta = meta_for(app, session_id)
        .ok_or_else(|| HostError::new(PLUGIN_NOT_FOUND, "插件会话不存在"))?;
    if !meta.detached {
        return Ok(());
    }
    let Some(main) = app.get_window(crate::window::MAIN_LABEL) else {
        return Err(HostError::new("plugin_window_failed", "主窗口不存在"));
    };
    let Some(webview) = app.get_webview(&meta.webview_label) else {
        return Err(HostError::new(PLUGIN_NOT_FOUND, "插件页面已销毁"));
    };
    webview.reparent(&main).map_err(|error| {
        HostError::with_detail("plugin_attach_failed", "无法收回插件页面", error)
    })?;
    {
        let mut guard = sessions(app);
        if let Some(session) = guard.items.get_mut(session_id) {
            session.meta.detached = false;
            session.meta.shell_window = None;
            session.meta.presentation = "embedded".into();
            session.meta.parent_window = crate::window::MAIN_LABEL.into();
        }
    }
    if let Some(shell) = meta.shell_window.as_deref()
        && let Some(window) = app.get_window(shell)
    {
        let _ = window.destroy();
    }
    let _ = dispatch(
        app,
        &meta.webview_label,
        json!({ "type": "presentation", "presentation": "embedded" }),
    );
    let info = session_info_by_id(app, session_id)?;
    crate::window::show_main(app);
    if let Some(meta) = meta_for(app, session_id) {
        activate_panel(app, &meta);
    }
    let _ = app.emit_to(crate::window::MAIN_LABEL, "plugin:view-attached", &info);
    {
        let handle = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            handle
                .state::<AppState>()
                .blur_suppressed
                .store(false, Ordering::SeqCst);
        });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 插件桥

fn failure(code: &str, message: impl Into<String>) -> BridgeFailure {
    BridgeFailure::new(code, message)
}

fn plugin_for_session(
    app: &AppHandle,
    session_id: &str,
) -> Result<super::InstalledPlugin, BridgeFailure> {
    let meta =
        meta_for(app, session_id).ok_or_else(|| failure("INVALID_CONTEXT", "插件会话不存在"))?;
    let plugin = super::plugin_by_id(app, &meta.plugin_id)
        .ok_or_else(|| failure("NOT_FOUND", "插件未安装"))?;
    if !plugin.enabled {
        return Err(failure("INVALID_CONTEXT", "插件已禁用"));
    }
    Ok(plugin)
}

fn require_permission(
    plugin: &super::InstalledPlugin,
    permission: &str,
) -> Result<(), BridgeFailure> {
    if plugin.has_permission(permission) {
        Ok(())
    } else {
        Err(failure(
            "PERMISSION_DENIED",
            format!("缺少 {permission} 权限"),
        ))
    }
}

fn params_value(params: &Option<Value>) -> Value {
    params.clone().unwrap_or_else(|| json!({}))
}

fn string_param(params: &Value, key: &str) -> Option<String> {
    params.get(key).and_then(Value::as_str).map(str::to_string)
}

fn invocation_id_for(request: &BridgeRequest, params: &Value) -> Option<String> {
    string_param(params, "invocationId").or_else(|| request.invocation_id.clone())
}

#[tauri::command]
pub async fn plugin_bridge(app: AppHandle, webview: Webview, request: Value) -> Value {
    let request_id = request
        .get("requestId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let parsed: BridgeRequest = match serde_json::from_value(request) {
        Ok(parsed) => parsed,
        Err(error) => {
            return serde_json::to_value(BridgeResponse {
                request_id,
                ok: false,
                result: None,
                error: Some(failure(
                    "INVALID_ARGUMENT",
                    format!("桥请求格式无效：{error}"),
                )),
            })
            .unwrap_or(Value::Null);
        }
    };
    let outcome = handle_bridge(&app, webview.label(), &parsed).await;
    let response = match outcome {
        Ok(result) => BridgeResponse {
            request_id: parsed.request_id,
            ok: true,
            result: Some(result),
            error: None,
        },
        Err(error) => BridgeResponse {
            request_id: parsed.request_id,
            ok: false,
            result: None,
            error: Some(error),
        },
    };
    serde_json::to_value(response).unwrap_or(Value::Null)
}

fn bridge_context(
    app: &AppHandle,
    label: &str,
    request: &BridgeRequest,
) -> Result<(String, SessionMeta, super::InstalledPlugin, Value), BridgeFailure> {
    let session_id = sessions(app)
        .session_for_label(label)
        .ok_or_else(|| failure("INVALID_CONTEXT", "调用方不是已注册的插件页面"))?;
    let meta =
        meta_for(app, &session_id).ok_or_else(|| failure("INVALID_CONTEXT", "插件会话不存在"))?;
    let plugin = plugin_for_session(app, &session_id)?;
    if !matches!(request.method.as_str(), "cancel" | "commands.ready")
        && let Some(invocation_id) = &request.invocation_id
    {
        let current = sessions(app)
            .items
            .get(&session_id)
            .map(|session| session.invocation.invocation_id.clone());
        if current.as_deref() != Some(invocation_id.as_str()) {
            return Err(failure("INVALID_CONTEXT", "调用已被替换"));
        }
    }
    let params = params_value(&request.params);
    let needs_invocation = matches!(
        request.method.as_str(),
        "commands.open"
            | "commands.call"
            | "clipboard.read"
            | "clipboard.write"
            | "clipboard.write-text"
            | "clipboard.write-image"
            | "clipboard.write-paths"
            | "clipboard.paste"
            | "http.request"
            | "process.terminate"
            | "system.run"
            | "screen.select"
            | "screen.capture"
            | "screen.scroll.start"
            | "screen.record.start"
            | "ocr.recognize"
    );
    if needs_invocation && request.invocation_id.is_none() {
        return Err(failure("INVALID_CONTEXT", "业务调用必须携带 invocationId"));
    }
    Ok((session_id, meta, plugin, params))
}

async fn handle_bridge(
    app: &AppHandle,
    label: &str,
    request: &BridgeRequest,
) -> Result<Value, BridgeFailure> {
    match request.method.as_str() {
        "commands.open" => {
            let (_, meta, plugin, params) = bridge_context(app, label, request)?;
            commands_open(app, &meta, &plugin, &params).await
        }
        "commands.call" => {
            let (_, meta, plugin, params) = bridge_context(app, label, request)?;
            commands_call(app, &meta, &plugin, &params).await
        }
        _ => handle_bridge_common(app, label, request).await,
    }
}

async fn handle_bridge_script(
    app: &AppHandle,
    label: &str,
    request: &BridgeRequest,
) -> Result<Value, BridgeFailure> {
    if matches!(request.method.as_str(), "commands.open" | "commands.call") {
        return Err(failure(
            "UNSUPPORTED_PLATFORM",
            "script 跨插件 open/call 暂未开放",
        ));
    }
    handle_bridge_common(app, label, request).await
}

async fn handle_bridge_common(
    app: &AppHandle,
    label: &str,
    request: &BridgeRequest,
) -> Result<Value, BridgeFailure> {
    let (session_id, meta, plugin, params) = bridge_context(app, label, request)?;

    match request.method.as_str() {
        "cancel" => Ok(Value::Null),
        "commands.ready" => ready(app, &session_id, &meta, &plugin, &params),
        "commands.complete" => complete(app, &session_id, request, &params),
        "host.info" => Ok(host_info(app, &meta)),
        "host.capabilities" => Ok(host_capabilities(&plugin, &meta, &params)),
        "host.request-os-permission" => Ok(json!({
            "feature": string_param(&params, "feature").unwrap_or_default(),
            "supported": false,
            "authorized": false,
            "osPermission": "denied",
            "reason": "M3 尚未开放系统权限申请"
        })),
        "settings.get" => Ok(json!({
            "revision": plugin.document.revision,
            "values": plugin.document.values
        })),
        "settings.set" => settings_set(app, &plugin, &params),
        "settings.reset" => settings_reset(app, &plugin, &params),
        "settings.has-secret" => {
            let field = string_param(&params, "field").unwrap_or_default();
            let value = super::secret_has(
                app,
                &super::PluginSecretRequest {
                    plugin_id: plugin.id().to_string(),
                    field,
                    value: None,
                },
            )
            .map_err(host_error)?;
            Ok(Value::Bool(value))
        }
        "settings.set-secret" => {
            super::secret_set(
                app,
                &super::PluginSecretRequest {
                    plugin_id: plugin.id().to_string(),
                    field: string_param(&params, "field").unwrap_or_default(),
                    value: string_param(&params, "value"),
                },
            )
            .map_err(host_error)?;
            Ok(Value::Null)
        }
        "settings.get-secret" => {
            require_permission(&plugin, "secrets:read")?;
            let value = super::secret_get(
                app,
                &super::PluginSecretRequest {
                    plugin_id: plugin.id().to_string(),
                    field: string_param(&params, "field").unwrap_or_default(),
                    value: None,
                },
            )
            .map_err(host_error)?;
            Ok(value.map(Value::String).unwrap_or(Value::Null))
        }
        "settings.remove-secret" => {
            super::secret_remove(
                app,
                &super::PluginSecretRequest {
                    plugin_id: plugin.id().to_string(),
                    field: string_param(&params, "field").unwrap_or_default(),
                    value: None,
                },
            )
            .map_err(host_error)?;
            Ok(Value::Null)
        }
        "storage.get" => {
            let key = string_param(&params, "key").unwrap_or_default();
            with_store(app, |store| store.storage_get(plugin.id(), &key))
                .map(|value| value.unwrap_or(Value::Null))
        }
        "storage.set" => {
            let key = string_param(&params, "key").unwrap_or_default();
            let value = params.get("value").cloned().unwrap_or(Value::Null);
            with_store(app, |store| store.storage_set(plugin.id(), &key, &value))?;
            Ok(Value::Null)
        }
        "storage.remove" => {
            let key = string_param(&params, "key").unwrap_or_default();
            with_store(app, |store| store.storage_remove(plugin.id(), &key))?;
            Ok(Value::Null)
        }
        "storage.keys" => {
            let prefix = string_param(&params, "prefix").unwrap_or_default();
            with_store(app, |store| store.storage_keys(plugin.id(), &prefix))
                .map(|keys| json!(keys))
        }
        "ui.set-sub-input" => {
            if meta.kind != "ui" || meta.presentation == "overlay" {
                return Err(failure(
                    "INVALID_CONTEXT",
                    "script/overlay 没有 Header 子输入",
                ));
            }
            let options = params.get("options").cloned().unwrap_or(Value::Null);
            {
                let mut guard = sessions(app);
                if let Some(session) = guard.items.get_mut(&session_id) {
                    session.meta.sub_input = Some(options.clone());
                }
            }
            let payload = json!({ "sessionId": session_id, "options": options });
            let _ = app.emit_to(&meta.parent_window, "plugin:sub-input", &payload);
            if meta.parent_window != crate::window::MAIN_LABEL {
                let _ = app.emit_to(crate::window::MAIN_LABEL, "plugin:sub-input", &payload);
            }
            Ok(Value::Null)
        }
        "ui.toast" => {
            let options = params.get("options").cloned().unwrap_or_else(|| json!({}));
            emit_toast(
                app,
                &session_id,
                options.get("message").and_then(Value::as_str).unwrap_or(""),
                options
                    .get("tone")
                    .and_then(Value::as_str)
                    .unwrap_or("info"),
            )
            .map_err(host_error)?;
            Ok(Value::Null)
        }
        "ui.confirm" => ui_confirm(app, &meta, &params).await,
        "window.hide" | "window.show" => {
            if meta.kind != "ui" || meta.presentation == "overlay" {
                return Err(failure(
                    "INVALID_CONTEXT",
                    "script/overlay 不能操作普通页面显示",
                ));
            }
            if let Some(webview) = app.get_webview(&meta.webview_label) {
                let visible = request.method == "window.show";
                let _ = if visible {
                    webview.show()
                } else {
                    webview.hide()
                };
                let _ = dispatch(
                    app,
                    &meta.webview_label,
                    json!({ "type": "visibility", "visible": visible }),
                );
            }
            Ok(Value::Null)
        }
        "window.close" => {
            if meta.kind != "ui" {
                return Err(failure("INVALID_CONTEXT", "script 没有可关闭页面"));
            }
            close_view(app, &session_id, "closed").map_err(host_error)?;
            Ok(Value::Null)
        }
        "window.detach" => {
            if meta.kind != "ui" || meta.presentation != "embedded" {
                return Err(failure("INVALID_CONTEXT", "只有 embedded 页面可以分离"));
            }
            detach_view(app, &session_id).map_err(host_error)?;
            Ok(Value::Null)
        }
        "window.set-always-on-top" => {
            if meta.kind != "ui" || meta.presentation != "detached" {
                return Err(failure("INVALID_CONTEXT", "只有 detached 窗口可以设置置顶"));
            }
            let Some(shell) = meta.shell_window.as_deref() else {
                return Err(failure("INVALID_CONTEXT", "只有独立窗口可以设置置顶"));
            };
            let Some(window) = app.get_window(shell) else {
                return Err(failure("INVALID_CONTEXT", "独立窗口不存在"));
            };
            let value = params
                .get("value")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            window
                .set_always_on_top(value)
                .map_err(|error| failure("IO_ERROR", format!("无法设置置顶：{error}")))?;
            Ok(Value::Null)
        }
        "window.pin-image" => Err(failure("UNSUPPORTED_PLATFORM", "M3 尚未开放图片置顶")),
        "icons.resolve" => icon_resolve(&plugin, &params),
        "clipboard.read" => {
            crate::clipboard::clipboard_read(app.clone())
                .await
                .map_err(|error| failure("IO_ERROR", error.to_string()))?;
            clipboard_read(app).map(|value| value.unwrap_or(Value::Null))
        }
        "clipboard.write-text" => {
            require_permission(&plugin, "clipboard:write")?;
            let text = string_param(&params, "text").unwrap_or_default();
            write_text(&text).map_err(|error| failure("IO_ERROR", error))?;
            Ok(Value::Null)
        }
        "clipboard.write" => {
            require_permission(&plugin, "clipboard:write")?;
            let content = params.get("content").cloned().unwrap_or(Value::Null);
            let Some(text) = content
                .get("primary")
                .and_then(|primary| primary.get("text"))
                .and_then(Value::as_str)
            else {
                return Err(failure("UNSUPPORTED_FORMAT", "M3 只支持写入纯文本剪贴板"));
            };
            write_text(text).map_err(|error| failure("IO_ERROR", error))?;
            Ok(Value::Null)
        }
        "log.write" => {
            redacted_log(&plugin, &params);
            Ok(Value::Null)
        }
        method
            if method.starts_with("assets.")
                || method.starts_with("network.")
                || method.starts_with("process.")
                || method.starts_with("screen.")
                || method.starts_with("ocr.")
                || method.starts_with("http.")
                || method.starts_with("system.")
                || method == "browser.open"
                || method == "clipboard.paste"
                || method.starts_with("clipboard.history")
                || method == "clipboard.write-image"
                || method == "clipboard.write-paths" =>
        {
            Err(failure(
                "UNSUPPORTED_PLATFORM",
                format!("M3 尚未开放 {method}"),
            ))
        }
        method => Err(failure(
            "INVALID_ARGUMENT",
            format!("未知的插件桥方法 {method}"),
        )),
    }
}

fn host_error(error: HostError) -> BridgeFailure {
    BridgeFailure {
        code: if error.code.contains(':') {
            error.code.clone()
        } else {
            match error.code.as_str() {
                "plugin_not_found" => "NOT_FOUND".into(),
                "plugin_conflict" => "CONFLICT".into(),
                "plugin_invalid" => "INVALID_ARGUMENT".into(),
                "plugin_disabled" => "INVALID_CONTEXT".into(),
                other => other.into(),
            }
        },
        message: error.message,
        details: error.detail.map(Value::String),
    }
}

fn host_info(app: &AppHandle, meta: &SessionMeta) -> Value {
    let state = app.state::<AppState>();
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let appearance = match settings.value.theme.as_str() {
        "dark" => "dark",
        "light" => "light",
        _ => match app
            .get_window(crate::window::MAIN_LABEL)
            .and_then(|window| window.theme().ok())
        {
            Some(tauri::Theme::Dark) => "dark",
            _ => "light",
        },
    };
    json!({
        "platform": std::env::consts::OS,
        "locale": settings.value.language,
        "theme": {
            "appearance": appearance,
            "reducedMotion": !settings.value.animations_enabled,
            "fontScale": 1.0
        },
        "presentation": if meta.kind == "ui" { meta.presentation.clone() } else { "script".into() },
        "apiVersion": super::manifest::PLUGIN_API_VERSION,
        "hostVersion": app.package_info().version.to_string()
    })
}

fn host_capabilities(plugin: &super::InstalledPlugin, meta: &SessionMeta, params: &Value) -> Value {
    let features = params
        .get("features")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let supported = [
        "clipboard:read",
        "clipboard:write",
        "secrets:read",
        "commands:call",
    ];
    Value::Array(
        features
            .iter()
            .filter_map(Value::as_str)
            .map(|feature| {
                let script_blocked = meta.kind == "script" && feature == "commands:call";
                let is_supported = supported.contains(&feature) && !script_blocked;
                json!({
                    "feature": feature,
                    "supported": is_supported,
                    "authorized": is_supported && plugin.has_permission(feature),
                    "osPermission": "not-required",
                    "reason": if is_supported {
                        None
                    } else if script_blocked {
                        Some("script 跨插件 open/call 暂未开放")
                    } else {
                        Some("M3 尚未开放该能力")
                    }
                })
            })
            .collect(),
    )
}

pub(super) fn check_protocol(params: &Value) -> Result<(), BridgeFailure> {
    if let Some(version) = params.get("apiVersion")
        && version.as_u64() != Some(super::manifest::PLUGIN_API_VERSION as u64)
    {
        return Err(failure(
            "INVALID_CONTEXT",
            format!(
                "插件协议 {version} 与宿主协议 {} 不兼容，请升级插件或 Sol",
                super::manifest::PLUGIN_API_VERSION
            ),
        ));
    }
    Ok(())
}

fn ready(
    app: &AppHandle,
    session_id: &str,
    meta: &SessionMeta,
    plugin: &super::InstalledPlugin,
    params: &Value,
) -> Result<Value, BridgeFailure> {
    if let Err(error) = check_protocol(params) {
        return fail_ready(app, session_id, error);
    }
    let handlers: Vec<String> = params
        .get("handlers")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let declared: HashSet<&str> = plugin
        .commands
        .iter()
        .filter_map(|command| command.handler.as_deref())
        .collect();
    for handler in &handlers {
        if !declared.contains(handler.as_str()) {
            return fail_ready(
                app,
                session_id,
                failure(
                    "INVALID_ARGUMENT",
                    format!("handler {handler} 未在清单声明"),
                ),
            );
        }
    }
    if meta.kind == "script" {
        let expected = {
            let guard = sessions(app);
            guard
                .items
                .get(session_id)
                .and_then(|session| session.invocation.handler.clone())
        };
        if let Some(expected) = expected
            && !handlers.iter().any(|handler| handler == &expected)
        {
            return fail_ready(
                app,
                session_id,
                failure("INVALID_CONTEXT", format!("缺少声明的 handler {expected}")),
            );
        }
    }
    let tx = {
        let mut guard = sessions(app);
        let Some(session) = guard.items.get_mut(session_id) else {
            return Err(failure("INVALID_CONTEXT", "插件会话不存在"));
        };
        session.ready_tx.take()
    };
    if let Some(tx) = tx {
        let _ = tx.send(Ok(()));
    } else if meta.kind == "ui" {
        let context = {
            let guard = sessions(app);
            guard
                .items
                .get(session_id)
                .map(|session| session.invocation.context())
        };
        if let Some(context) = context {
            dispatch(
                app,
                &meta.webview_label,
                json!({ "type": "enter", "context": context }),
            )?;
        }
    }
    Ok(Value::Null)
}

fn fail_ready(
    app: &AppHandle,
    session_id: &str,
    error: BridgeFailure,
) -> Result<Value, BridgeFailure> {
    let tx = {
        let mut guard = sessions(app);
        guard
            .items
            .get_mut(session_id)
            .and_then(|session| session.ready_tx.take())
    };
    if let Some(tx) = tx {
        let _ = tx.send(Err(error.clone()));
    }
    Err(error)
}

fn complete(
    app: &AppHandle,
    session_id: &str,
    request: &BridgeRequest,
    params: &Value,
) -> Result<Value, BridgeFailure> {
    let invocation_id = invocation_id_for(request, params)
        .ok_or_else(|| failure("INVALID_CONTEXT", "缺少 invocationId"))?;
    let (tx, current, kind) = {
        let mut guard = sessions(app);
        let Some(session) = guard.items.get_mut(session_id) else {
            return Err(failure("INVALID_CONTEXT", "插件会话不存在"));
        };
        if session.invocation.invocation_id != invocation_id {
            return Err(failure("INVALID_CONTEXT", "调用已被替换"));
        }
        (
            session.complete_tx.take(),
            session.invocation.invocation_id.clone(),
            session.meta.kind.clone(),
        )
    };
    if let Some(error) = params.get("error") {
        let failure = BridgeFailure {
            code: error
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("INVALID_CONTEXT")
                .to_string(),
            message: error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("插件执行失败")
                .to_string(),
            details: error.get("details").cloned(),
        };
        if kind == "ui" {
            let _ = app.emit_to(
                crate::window::MAIN_LABEL,
                "plugin:view-failed",
                json!({ "sessionId": session_id, "invocationId": current, "error": failure }),
            );
            return Ok(Value::Null);
        }
        if let Some(tx) = tx {
            let _ = tx.send(Err(failure));
        }
        return Ok(Value::Null);
    }
    let data = params.get("data").cloned().filter(|value| !value.is_null());
    if kind == "ui" {
        let detached = sessions(app)
            .items
            .get(session_id)
            .map(|session| session.meta.detached)
            .unwrap_or(false);
        let _ = app.emit_to(
            crate::window::MAIN_LABEL,
            "plugin:view-complete",
            json!({ "sessionId": session_id, "invocationId": current, "data": data }),
        );
        if detached {
            // 独立窗口显式完成后回到搜索；稍后关闭以免打断本次桥响应。
            let handle = app.clone();
            let sid = session_id.to_string();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(120));
                let _ = close_view(&handle, &sid, "returned");
                crate::window::show_main(&handle);
            });
        }
        return Ok(Value::Null);
    }
    if let Some(tx) = tx {
        let _ = tx.send(Ok(data.unwrap_or(Value::Null)));
    }
    Ok(Value::Null)
}

async fn commands_open(
    app: &AppHandle,
    meta: &SessionMeta,
    plugin: &super::InstalledPlugin,
    params: &Value,
) -> Result<Value, BridgeFailure> {
    require_permission(plugin, "commands:call")?;
    let command_id = string_param(params, "commandId")
        .ok_or_else(|| failure("INVALID_ARGUMENT", "缺少目标命令"))?;
    ensure_scope(plugin, &command_id)?;
    let command = require_enabled_command(app, &command_id).map_err(host_error)?;
    if command.info.plugin_type != "ui" {
        return Err(failure("INVALID_ARGUMENT", "commands.open 只接受 ui 指令"));
    }
    let request = PluginRunRequest {
        command_id,
        query: string_param(params, "query").unwrap_or_default(),
        input: params
            .get("input")
            .cloned()
            .filter(|value| !value.is_null()),
        trigger: Some("plugin".into()),
    };
    let mut chain = {
        let guard = sessions(app);
        guard
            .items
            .get(&meta.session_id)
            .map(|session| session.chain.clone())
            .unwrap_or_default()
    };
    if chain.contains(&request.command_id) {
        return Err(failure("INVALID_ARGUMENT", "跨插件调用出现循环"));
    }
    chain.push(request.command_id.clone());
    let result = run_command(
        app,
        &request,
        "plugin",
        meta_depth(app, &meta.session_id) + 1,
        &chain,
    )
    .await
    .map_err(host_error)?;
    Ok(json!({
        "invocationId": result.invocation_id,
        "sessionId": result.session_id,
        "reused": result.reused.unwrap_or(false)
    }))
}

async fn commands_call(
    app: &AppHandle,
    meta: &SessionMeta,
    plugin: &super::InstalledPlugin,
    params: &Value,
) -> Result<Value, BridgeFailure> {
    require_permission(plugin, "commands:call")?;
    if meta.kind == "script" {
        return Err(failure("UNSUPPORTED_PLATFORM", "script 跨插件调用暂未开放"));
    }
    let command_id = string_param(params, "commandId")
        .ok_or_else(|| failure("INVALID_ARGUMENT", "缺少目标命令"))?;
    ensure_scope(plugin, &command_id)?;
    let (target_plugin, command) = app
        .state::<AppState>()
        .plugins
        .find_command(&command_id)
        .ok_or_else(|| failure("NOT_FOUND", "目标命令不存在"))?;
    if !target_plugin.enabled {
        return Err(failure("NOT_FOUND", "目标插件已禁用"));
    }
    if command.info.plugin_type != "script" {
        return Err(failure(
            "INVALID_ARGUMENT",
            "commands.call 只接受 script 指令",
        ));
    }
    let (Some(args_schema), Some(result_schema)) =
        (command.args_schema.as_ref(), command.result_schema.as_ref())
    else {
        return Err(failure(
            "INVALID_ARGUMENT",
            "目标 action 未声明 argsSchema/resultSchema",
        ));
    };
    let args = params.get("args").cloned().unwrap_or(Value::Null);
    if contains_transfer_handle(&args) {
        return Err(failure(
            "UNSUPPORTED_PLATFORM",
            "资产与路径转授在 M4 SDK 接入后才可用",
        ));
    }
    let mut issues = Vec::new();
    super::schema::validate_value(args_schema, &args, "args", &mut issues);
    if !issues.is_empty() {
        return Err(failure("INVALID_ARGUMENT", issues.join("；")));
    }
    let mut chain = {
        let guard = sessions(app);
        guard
            .items
            .get(&meta.session_id)
            .map(|session| session.chain.clone())
            .unwrap_or_default()
    };
    if chain.contains(&command_id) {
        return Err(failure("INVALID_ARGUMENT", "跨插件调用出现循环"));
    }
    chain.push(command_id.clone());
    let depth = meta_depth(app, &meta.session_id) + 1;
    let invocation = InvocationData {
        invocation_id: next_id("inv"),
        session_id: String::new(),
        command_id: command.info.id.clone(),
        command_code: command.info.code.clone(),
        variant_id: command.info.variant_id.clone(),
        query: string_param(params, "query").unwrap_or_default(),
        input: params
            .get("input")
            .cloned()
            .filter(|value| !value.is_null()),
        args: Some(args),
        trigger: "plugin".into(),
        handler: command.handler.clone(),
    };
    let data = execute_action(app, &target_plugin, &command, invocation, depth, &chain)
        .await
        .map_err(host_error)?;
    if let Some(data) = &data {
        let mut issues = Vec::new();
        super::schema::validate_value(result_schema, data, "result", &mut issues);
        if !issues.is_empty() {
            return Err(failure("INVALID_ARGUMENT", issues.join("；")));
        }
    }
    Ok(json!({ "data": data }))
}

/// 跨插件调用不得携带私有资产或路径句柄；当前尚未开放转授流程。
pub fn contains_transfer_handle(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(key, entry)| {
            matches!(key.as_str(), "assetId" | "pathToken" | "snapshotAssetId")
                || contains_transfer_handle(entry)
        }),
        Value::Array(items) => items.iter().any(contains_transfer_handle),
        _ => false,
    }
}

fn meta_depth(app: &AppHandle, session_id: &str) -> u32 {
    sessions(app)
        .items
        .get(session_id)
        .map(|session| session.call_depth)
        .unwrap_or(0)
}

fn ensure_scope(plugin: &super::InstalledPlugin, command_id: &str) -> Result<(), BridgeFailure> {
    let allowed = plugin
        .validated
        .manifest
        .scopes
        .as_ref()
        .is_some_and(|scopes| scopes.commands.iter().any(|target| target == command_id));
    if allowed {
        Ok(())
    } else {
        Err(failure("PERMISSION_DENIED", "目标命令不在插件声明范围内"))
    }
}

fn settings_set(
    app: &AppHandle,
    plugin: &super::InstalledPlugin,
    params: &Value,
) -> Result<Value, BridgeFailure> {
    let values = params.get("values").cloned().unwrap_or(Value::Null);
    let expected_revision = params
        .get("expectedRevision")
        .and_then(Value::as_u64)
        .unwrap_or_default();
    let details = super::save_settings(
        app,
        &super::PluginSettingsSaveRequest {
            plugin_id: plugin.id().to_string(),
            values,
            expected_revision,
        },
    )
    .map_err(host_error)?;
    Ok(json!({ "revision": details.revision, "values": details.values }))
}

fn settings_reset(
    app: &AppHandle,
    plugin: &super::InstalledPlugin,
    params: &Value,
) -> Result<Value, BridgeFailure> {
    let expected_revision = params
        .get("expectedRevision")
        .and_then(Value::as_u64)
        .unwrap_or_default();
    let details = super::reset_settings(
        app,
        &super::PluginSettingsResetRequest {
            plugin_id: plugin.id().to_string(),
            expected_revision,
        },
    )
    .map_err(host_error)?;
    Ok(json!({ "revision": details.revision, "values": details.values }))
}

fn with_store<T>(
    app: &AppHandle,
    action: impl FnOnce(&crate::usage::UsageStore) -> HostResult<T>,
) -> Result<T, BridgeFailure> {
    let state = app.state::<AppState>();
    let guard = state
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let store = guard
        .as_ref()
        .ok_or_else(|| failure("IO_ERROR", "插件数据存储不可用"))?;
    action(store).map_err(host_error)
}

async fn ui_confirm(
    app: &AppHandle,
    meta: &SessionMeta,
    params: &Value,
) -> Result<Value, BridgeFailure> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
    let options = params.get("options").cloned().unwrap_or_else(|| json!({}));
    let title = options
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Sol")
        .to_string();
    let message = options
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let confirm = options
        .get("confirmLabel")
        .and_then(Value::as_str)
        .unwrap_or("确定")
        .to_string();
    let cancel = options
        .get("cancelLabel")
        .and_then(Value::as_str)
        .unwrap_or("取消")
        .to_string();
    let owner = app.get_window(&meta.parent_window);
    let dialog_owner = owner.clone();
    app.state::<AppState>()
        .active_dialogs
        .fetch_add(1, Ordering::SeqCst);
    let handle = app.clone();
    let answer = tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = handle
            .dialog()
            .message(message)
            .title(title)
            .buttons(MessageDialogButtons::OkCancelCustom(confirm, cancel));
        if let Some(owner) = &dialog_owner {
            dialog = dialog.parent(owner);
        }
        dialog.blocking_show()
    })
    .await;
    if let Some(owner) = owner {
        let _ = owner.set_focus();
    }
    app.state::<AppState>()
        .active_dialogs
        .fetch_sub(1, Ordering::SeqCst);
    let answer =
        answer.map_err(|error| failure("IO_ERROR", format!("无法显示确认弹层：{error}")))?;
    Ok(Value::Bool(answer))
}

fn icon_resolve(plugin: &super::InstalledPlugin, params: &Value) -> Result<Value, BridgeFailure> {
    let source = params
        .get("request")
        .and_then(|request| request.get("source"));
    let Some(kind) = source
        .and_then(|source| source.get("kind"))
        .and_then(Value::as_str)
    else {
        return Err(failure("INVALID_ARGUMENT", "缺少图标来源"));
    };
    if kind == "plugin" {
        let plugin_id = source
            .and_then(|source| source.get("pluginId"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if plugin_id != plugin.id() {
            return Err(failure("PERMISSION_DENIED", "不能读取其他插件资源"));
        }
        return Ok(json!({
            "assetId": plugin.icon_url().unwrap_or_default(),
            "width": 96,
            "height": 96,
            "source": "plugin"
        }));
    }
    Err(failure("UNSUPPORTED_PLATFORM", "M3 仅开放插件自带图标"))
}

fn clipboard_read(app: &AppHandle) -> Result<Option<Value>, BridgeFailure> {
    let state = app.state::<AppState>();
    let snapshot = state
        .clipboard
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    if !snapshot.files.is_empty() {
        let items: Vec<Value> = snapshot
            .files
            .iter()
            .zip(snapshot.file_tokens.iter())
            .map(|(path, token)| {
                let kind = if std::path::Path::new(path).is_dir() {
                    "folder"
                } else {
                    "file"
                };
                json!({
                    "kind": kind,
                    "pathToken": token,
                    "name": std::path::Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or(path),
                    "displayPath": path,
                    "availability": "available"
                })
            })
            .collect();
        return Ok(Some(json!({
            "primary": { "kind": "paths", "items": items },
            "alternatives": []
        })));
    }
    let text = snapshot.text.or_else(|| snapshot.html.clone());
    Ok(text.map(|text| {
        json!({
            "primary": { "kind": "text", "text": text },
            "alternatives": []
        })
    }))
}

fn write_text(text: &str) -> Result<(), String> {
    use clipboard_rs::{Clipboard, ClipboardContext};
    let context = ClipboardContext::new().map_err(|error| error.to_string())?;
    context
        .set_text(text.to_string())
        .map_err(|error| error.to_string())
}

fn redacted_log(plugin: &super::InstalledPlugin, params: &Value) {
    let level = params
        .get("level")
        .and_then(Value::as_str)
        .unwrap_or("info");
    let raw = params.get("message").and_then(Value::as_str).unwrap_or("");
    let message: String = raw.chars().take(2000).collect();
    let mut fields = params.get("fields").cloned().unwrap_or(Value::Null);
    redact(&mut fields);
    log::log!(
        match level {
            "error" => log::Level::Error,
            "warn" => log::Level::Warn,
            "debug" => log::Level::Debug,
            _ => log::Level::Info,
        },
        "[plugin:{}] {} {:?}",
        plugin.id(),
        message,
        fields
    );
}

fn redact(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, entry) in map.iter_mut() {
                let lower = key.to_ascii_lowercase();
                if lower.contains("key")
                    || lower.contains("secret")
                    || lower.contains("token")
                    || lower.contains("authorization")
                    || lower.contains("password")
                {
                    *entry = Value::String("[redacted]".into());
                } else {
                    redact(entry);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact),
        Value::String(text) if text.len() > 512 => {
            *text = format!("{}…", text.chars().take(512).collect::<String>());
        }
        _ => {}
    }
}

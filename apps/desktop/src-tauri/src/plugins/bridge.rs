use super::sessions::{self, Session};
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager};

#[derive(Default)]
pub struct PendingCalls(std::collections::HashMap<String, std::collections::HashMap<String, bool>>);

impl PendingCalls {
    pub fn begin(&mut self, session: &str, request: &str) -> HostResult<()> {
        if request.is_empty() || request.len() > 128 {
            return Err(HostError::new("INVALID_ARGUMENT", "请求 ID 无效"));
        }
        let calls = self.0.entry(session.into()).or_default();
        if calls.contains_key(request) {
            return Err(HostError::new("CONFLICT", "请求 ID 已在执行"));
        }
        if calls.len() >= 128 {
            return Err(HostError::new("QUOTA_EXCEEDED", "会话待处理请求过多"));
        }
        calls.insert(request.into(), false);
        Ok(())
    }
    pub fn cancel(&mut self, session: &str, request: &str) {
        if let Some(cancelled) = self
            .0
            .get_mut(session)
            .and_then(|calls| calls.get_mut(request))
        {
            *cancelled = true;
        }
    }
    pub fn check(&self, session: &str, request: &str) -> HostResult<()> {
        if self.0.get(session).and_then(|calls| calls.get(request)) == Some(&false) {
            Ok(())
        } else {
            Err(HostError::new("CANCELLED", "请求已取消或结束"))
        }
    }
    fn finish(&mut self, session: &str, request: &str) {
        if let Some(calls) = self.0.get_mut(session) {
            calls.remove(request);
            if calls.is_empty() {
                self.0.remove(session);
            }
        }
    }
}

pub(super) struct PendingGuard {
    app: AppHandle,
    session: String,
    request: String,
}

pub(super) fn track(app: &AppHandle, session: &str, request: &str) -> HostResult<PendingGuard> {
    app.state::<AppState>()
        .plugins
        .calls
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .begin(session, request)?;
    Ok(PendingGuard {
        app: app.clone(),
        session: session.into(),
        request: request.into(),
    })
}
impl Drop for PendingGuard {
    fn drop(&mut self) {
        self.app
            .state::<AppState>()
            .plugins
            .calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .finish(&self.session, &self.request);
    }
}

pub fn ensure_active(app: &AppHandle, session_id: &str, request: &Request) -> HostResult<()> {
    let session = sessions::get(app, session_id)?;
    if let Some(parent) = &session.parent {
        super::command_calls::check_parent(app, parent)?;
    }
    let plugin = super::installed(app, &session.plugin_id)?;
    if !plugin.enabled {
        return Err(HostError::new("INVALID_CONTEXT", "插件已禁用"));
    }
    authorize(&session, &plugin.permissions, request)?;
    app.state::<AppState>()
        .plugins
        .calls
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .check(session_id, &request.request_id)
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub request_id: String,
    pub timeout_ms: Option<u64>,
    pub invocation_id: Option<String>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

pub(crate) fn string<'a>(params: &'a Value, key: &str) -> HostResult<&'a str> {
    params[key]
        .as_str()
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", format!("{key}: 必须是字符串")))
}

pub fn authorize(session: &Session, permissions: &[String], request: &Request) -> HostResult<()> {
    if session.idle.disposing {
        return Err(HostError::new("INVALID_CONTEXT", "会话正在销毁"));
    }
    // UTF-8 文本经 JSON 转义后可能膨胀六倍；文本本身仍由 files 校验 4 MiB 上限。
    let parameter_limit = if matches!(
        request.method.as_str(),
        "files.writeText"
            | "clipboard.write"
            | "clipboard.writeText"
            | "clipboard.pasteText"
            | "storage.fileWrite"
    ) {
        4 * 1024 * 1024 * 6 + 4096
    } else if request.method == "http.request" {
        // 对话请求体会随上下文增长，单独放宽（响应仍受 http 自身的限额约束）。
        16 * 1024 * 1024
    } else {
        256 * 1024
    };
    if request.request_id.is_empty()
        || request.request_id.len() > 128
        || request.method.is_empty()
        || request.method.len() > 80
        || serde_json::to_vec(&request.params).map_or(true, |params| params.len() > parameter_limit)
    {
        return Err(HostError::new("INVALID_ARGUMENT", "桥请求超出限额"));
    }
    if (!session.ready || session.precreated)
        && !matches!(
            request.method.as_str(),
            "commands.ready" | "host.getInfo" | "host.reportError" | "settings.get"
        )
    {
        return Err(HostError::new("INVALID_CONTEXT", "会话尚未就绪"));
    }
    let method = request.method.as_str();
    if request
        .invocation_id
        .as_deref()
        .is_some_and(|id| Some(id) != session.context["invocationId"].as_str())
    {
        return Err(HostError::new("INVALID_CONTEXT", "调用已被替换"));
    }
    let business = method.starts_with("files.")
        || method.starts_with("developer.")
        || matches!(
            method,
            "notification.show"
                | "commands.open"
                | "commands.call"
                | "http.request"
                | "http.authorize"
                | "host.requestOsPermission"
                | "network.getLocalIp"
                | "process.terminate"
                | "process.exec"
                | "system.run"
                | "system.openUrl"
                | "workspace.recent"
                | "workspace.open"
                | "ocr.recognize"
                | "screen.createSelection"
                | "screen.capture"
                | "screen.scroll.start"
                | "screen.record.start"
                | "commands.complete"
                | "commands.fail"
        )
        || method.starts_with("clipboard.write")
        || method == "clipboard.paste"
        || method == "clipboard.pasteText"
        || method == "clipboard.pasteImage";
    if business
        && !(matches!(
            method,
            "http.request" | "http.authorize" | "host.requestOsPermission" | "notification.show"
        ) && session.presentation == "settings")
        && (request.invocation_id.is_none()
            || request.invocation_id.as_deref() != session.context["invocationId"].as_str()
            || (session.terminal.is_some()
                && !matches!(method, "commands.complete" | "commands.fail")))
    {
        return Err(HostError::new(
            "INVALID_CONTEXT",
            "调用已替换、结束或未绑定 invocation",
        ));
    }
    if session.presentation == "script"
        && (method.starts_with("window.")
            || matches!(
                method,
                "ui.setSubInput"
                    | "assets.getUrl"
                    | "commands.complete"
                    | "commands.fail"
                    | "screen.createSelection"
            ))
    {
        return Err(HostError::new("INVALID_CONTEXT", "此 API 需要页面会话"));
    }
    let required = if method == "system.run" {
        Some(super::system::permission(string(
            &request.params,
            "action",
        )?)?)
    } else if method == "host.requestOsPermission" {
        Some(capability_permission(string(&request.params, "feature")?))
    } else {
        permission(method)
    };
    if required.is_some_and(|required| !permissions.iter().any(|granted| granted == required))
        && !(matches!(method, "screen.sources" | "screen.createSelection")
            && permissions.iter().any(|granted| granted == "screen:record"))
    {
        return Err(HostError::new("PERMISSION_DENIED", "插件未获此能力授权"));
    }
    if (method == "clipboard.paste"
        || (method == "host.requestOsPermission" && request.params["feature"] == "clipboard:paste"))
        && !permissions
            .iter()
            .any(|permission| permission == "clipboard:history")
    {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "回贴需要剪贴板历史授权",
        ));
    }
    Ok(())
}

pub fn plugin_error(value: &Value) -> HostError {
    let code = value["code"]
        .as_str()
        .filter(|code| {
            matches!(
                *code,
                "PERMISSION_DENIED"
                    | "OS_PERMISSION_DENIED"
                    | "CONFIRM_REQUIRED"
                    | "INVALID_ARGUMENT"
                    | "INVALID_CONTEXT"
                    | "NOT_FOUND"
                    | "CONFLICT"
                    | "CANCELLED"
                    | "TIMEOUT"
                    | "UNSUPPORTED_PLATFORM"
                    | "UNSUPPORTED_FORMAT"
                    | "NETWORK_ERROR"
                    | "PROVIDER_ERROR"
                    | "QUOTA_EXCEEDED"
                    | "IO_ERROR"
                    | "TARGET_CHANGED"
                    | "EDITOR_NOT_FOUND"
                    | "TARGET_UNAVAILABLE"
            )
        })
        .unwrap_or("PROVIDER_ERROR");
    HostError::new(code, "插件执行失败")
}

/// 在会话锁内调用，防止重复提交或迟到回调重新发布旧会话。
pub fn commit_terminal(session: &mut Session, request: &Request) -> HostResult<bool> {
    if request.invocation_id.as_deref() != session.context["invocationId"].as_str() {
        return Err(HostError::new("INVALID_CONTEXT", "调用已被替换"));
    }
    let ended = || HostError::new("INVALID_CONTEXT", "调用已提交不同的终结结果");
    if session
        .terminal
        .as_ref()
        .is_some_and(|previous| previous["method"] != request.method)
    {
        return Err(ended());
    }
    let payload = if request.method == "commands.complete" {
        let result = completion_result(&request.params).map_err(|error| {
            if session.terminal.is_some() {
                ended()
            } else {
                error
            }
        })?;
        json!({"result":result})
    } else {
        if request
            .params
            .as_object()
            .is_none_or(|params| params.len() != 1 || !params.contains_key("error"))
            || !request.params["error"]["code"].is_string()
            || !request.params["error"]["message"].is_string()
        {
            return Err(if session.terminal.is_some() {
                ended()
            } else {
                HostError::new("INVALID_ARGUMENT", "失败结果须包含 SolError")
            });
        }
        request.params.clone()
    };
    let result = json!({"method":request.method,"payload":payload});
    if let Some(previous) = &session.terminal {
        return if previous == &result {
            Ok(false)
        } else {
            Err(HostError::new(
                "INVALID_CONTEXT",
                "调用已提交不同的终结结果",
            ))
        };
    }
    session.terminal = Some(result);
    Ok(true)
}

pub fn completion_result(params: &Value) -> HostResult<Value> {
    if !params.is_null()
        && params
            .as_object()
            .is_none_or(|params| params.keys().any(|key| key != "result"))
    {
        return Err(HostError::new("INVALID_ARGUMENT", "完成参数只允许 result"));
    }
    let result = params.get("result").cloned().unwrap_or(json!({}));
    if result
        .as_object()
        .is_none_or(|result| result.keys().any(|key| key != "data"))
    {
        return Err(HostError::new("INVALID_ARGUMENT", "结果须为 ActionResult"));
    }
    Ok(result)
}

pub(crate) struct DialogGuard {
    app: AppHandle,
    window: String,
    restore_focus: bool,
}
impl DialogGuard {
    pub(crate) fn new(app: &AppHandle, window: &str) -> Self {
        let state = app.state::<AppState>();
        let mut sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *sessions.dialogs.entry(window.into()).or_default() += 1;
        for session in sessions
            .entries
            .values_mut()
            .filter(|session| session.window == window)
        {
            session.idle.reset();
        }
        app.state::<AppState>()
            .active_dialogs
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self {
            app: app.clone(),
            window: window.into(),
            restore_focus: true,
        }
    }
}
impl Drop for DialogGuard {
    fn drop(&mut self) {
        {
            let state = self.app.state::<AppState>();
            let mut sessions = state
                .plugins
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(count) = sessions.dialogs.get_mut(&self.window) {
                *count -= 1;
                if *count == 0 {
                    sessions.dialogs.remove(&self.window);
                }
            }
            for session in sessions
                .entries
                .values_mut()
                .filter(|session| session.window == self.window)
            {
                session.idle.reset();
            }
        }
        self.app
            .state::<AppState>()
            .active_dialogs
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        if self.restore_focus
            && let Some(window) = self.app.get_window(&self.window)
            && window.is_visible().unwrap_or(false)
        {
            let _ = window.set_focus();
        }
    }
}

/// 插件内容区之外由宿主占用的高度：Header 行 + 窗口边框内缘。
/// 与前端 `PluginPanel.vue` 的 `--header-height` 和 `syncBounds` inset 保持一致；
/// 插件上报 `contentHeight` 时用会话的 chrome/header 精确换算，无需自行猜测。
fn plugin_chrome_height(header: &str, chrome: &str, presentation: &str) -> f64 {
    let header = if header == "none" || presentation == "overlay" {
        0.0
    } else if chrome == "system" && cfg!(target_os = "macos") {
        52.0
    } else {
        56.0
    };
    let inset = if chrome == "host" { 2.0 } else { 0.0 };
    header + inset
}

/// 窗口最小高度 = 宿主 chrome + 插件内容区最小高度（与前端 MIN_CONTENT_HEIGHT 一致）。
/// 固定 120 会让紧凑列表（对齐搜索结果的 48px 行 + 58px chrome = 106px）被夹到 120px，
/// 插件视口比内容高 14px，底部出现留白。
fn min_window_height(chrome_height: f64) -> f64 {
    chrome_height + 32.
}

/// 内容高度换算为窗口总高度，并保持窗口尺寸的合法边界。
fn content_window_height(content: f64, header: &str, chrome: &str, presentation: &str) -> f64 {
    let chrome_height = plugin_chrome_height(header, chrome, presentation);
    (content + chrome_height).clamp(min_window_height(chrome_height), 900.)
}

fn permission(method: &str) -> Option<&'static str> {
    if method.starts_with("clipboard.history.") {
        return Some("clipboard:history");
    }
    if method.starts_with("clipboard.write") {
        return Some("clipboard:write");
    }
    if method.starts_with("developer.") || method == "process.exec" {
        return Some("developer:manage");
    }
    if method.starts_with("screen.record.") {
        return Some("screen:record");
    }
    if method.starts_with("screen.") && method != "screen.pickColor" {
        return Some("screen:capture");
    }
    match method {
        "clipboard.read" => Some("clipboard:read"),
        "clipboard.paste" | "clipboard.pasteText" | "clipboard.pasteImage" => {
            Some("clipboard:paste")
        }
        "http.request" => Some("http"),
        "http.getStatus" | "http.authorize" => Some("http"),
        "settings.getSecret" => Some("secrets:read"),
        "notification.show" => Some("notifications:show"),
        "files.list" | "files.readText" | "files.reveal" => Some("files:read"),
        "files.writeText" => Some("files:write"),
        "icons.resolve" => Some("icons:read"),
        "window.pinImage" => Some("screen:capture"),
        "assets.export" => Some("assets:export"),
        "network.interfaces" | "network.getLocalIp" => Some("network:interfaces"),
        "process.list" => Some("process:list"),
        "process.terminate" => Some("process:terminate"),
        "system.openUrl" => Some("system:open-url"),
        "workspace.recent" => Some("workspace:read"),
        "workspace.open" => Some("workspace:open"),
        "ocr.recognize" => Some("ocr:recognize"),
        "commands.open" | "commands.call" => Some("commands:call"),
        _ => None,
    }
}

fn require_page_session(webview: Option<&str>) -> HostResult<()> {
    if webview.is_none() {
        return Err(HostError::new(
            "INVALID_CONTEXT",
            "仅页面会话可以请求网络授权",
        ));
    }
    Ok(())
}

pub(super) fn capability_permission(feature: &str) -> &str {
    match feature {
        "screen:scroll-auto" | "screen:scroll-manual" => "screen:capture",
        "record:mp4"
        | "record:gif"
        | "record:system-audio"
        | "record:microphone"
        | "record:pause" => "screen:record",
        _ => feature,
    }
}

/// `host.getInfo` 只上报桥接协议版本，不再有独立的 `apiVersion`。
fn host_info(
    platform: &str,
    host_version: String,
    locale: &str,
    presentation: &str,
    theme: Value,
) -> Value {
    json!({"platform":platform,"sdkVersion":super::manifest::HOST_SDK_VERSION,"hostVersion":host_version,"locale":locale,"presentation":presentation,"theme":theme})
}

pub async fn dispatch(app: &AppHandle, session_id: &str, request: Request) -> Value {
    let request_id = request.request_id.clone();
    let pending = if request.method == "bridge.cancel" {
        Ok(None)
    } else {
        app.state::<AppState>()
            .plugins
            .calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .begin(session_id, &request_id)
            .map(|()| {
                Some(PendingGuard {
                    app: app.clone(),
                    session: session_id.into(),
                    request: request_id.clone(),
                })
            })
    };
    let result = match pending {
        Ok(_guard) => execute(app, session_id, request).await,
        Err(error) => Err(error),
    };
    match result {
        Ok(result) => json!({"requestId":request_id,"ok":true,"result":result}),
        Err(error) => {
            let mut payload = json!({"code":error.code,"message":error.message});
            if let Some(data) = error.data {
                payload["details"] = data;
            }
            json!({"requestId":request_id,"ok":false,"error":payload})
        }
    }
}

async fn execute(app: &AppHandle, session_id: &str, request: Request) -> HostResult<Value> {
    let session = sessions::get(app, session_id)?;
    if let Some(parent) = &session.parent {
        super::command_calls::check_parent(app, parent)?;
    }
    let plugin = super::installed(app, &session.plugin_id)?;
    if !plugin.enabled {
        return Err(HostError::new("INVALID_CONTEXT", "插件已禁用"));
    }
    authorize(&session, &plugin.permissions, &request)?;
    let params = &request.params;
    match request.method.as_str() {
        "notification.show" => super::notification::execute(app, &session, &request),
        "system.run" => super::system::execute(app, &session, &request).await,
        "system.openUrl" => {
            crate::files::open_url(string(params, "url")?.to_owned())?;
            Ok(Value::Null)
        }
        "workspace.recent" => super::workspace::recent().await,
        "workspace.open" => super::workspace::open(&request).await,
        "commands.open" | "commands.call" => {
            super::command_calls::execute(app, &session, &request).await
        }
        "process.list" | "process.terminate" => {
            super::process::execute(app, &session, &request).await
        }
        "http.request" => super::http::execute(app, &session, &request).await,
        "http.getStatus" => Ok(super::http::summary(&plugin)),
        "http.authorize" => {
            require_page_session(session.webview.as_deref())?;
            let window = app
                .get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "授权窗口不存在"))?;
            super::http::authorize(app, &session.plugin_id, &window).await
        }
        "window.pinImage" => super::image_pin::create(app, &session, &request).await,
        "ocr.recognize" => super::ocr::execute(app, &session, &request).await,
        "screen.record.devices" => super::audio::execute(app, &session, &request).await,
        "screen.record.start"
        | "screen.record.getCurrent"
        | "screen.record.get"
        | "screen.record.setAudio"
        | "screen.record.setAnnotations"
        | "screen.record.pause"
        | "screen.record.resume"
        | "screen.record.stop"
        | "screen.record.cancel" => super::record::execute(app, &session, &request).await,
        "screen.scroll.start"
        | "screen.scroll.get"
        | "screen.scroll.finish"
        | "screen.scroll.cancel" => super::scroll::execute(app, &session, &request).await,
        "screen.sources" | "screen.createSelection" | "screen.capture" => {
            super::screen::execute(app, &session, &request).await
        }
        "network.interfaces" | "network.getLocalIp" => {
            super::network::execute(app, &session, &request).await
        }
        "assets.info" | "assets.retain" | "assets.release" | "assets.getUrl"
        | "assets.releaseUrl" | "assets.export" | "assets.editImage" | "screen.pickColor" => {
            super::assets::execute(app, &session, &request).await
        }
        "files.select" => super::files::select(app, &session, &request).await,
        "files.restore" => super::files::restore(app, &session, &request),
        "process.exec" => super::exec::execute(app, &session, &request).await,
        method if method.starts_with("developer.") => {
            super::developer::execute(app, &session, &request).await
        }
        "files.list" | "files.readText" | "files.writeText" | "files.remove" | "files.reveal" => {
            let token = string(params, "pathToken")?;
            let write = matches!(request.method.as_str(), "files.writeText" | "files.remove");
            let path = {
                let state = app.state::<AppState>();
                let grants = state
                    .plugins
                    .files
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if request.method == "files.reveal" {
                    grants.selected(&session.plugin_id, &session.id, token)?
                } else {
                    grants.resolve(
                        &session.plugin_id,
                        &session.id,
                        token,
                        string(params, "relativePath")?,
                        write,
                    )?
                }
            };
            if request.method == "files.remove" {
                super::files::remove(&path)?;
                Ok(Value::Null)
            } else if write {
                let overwrite = params["overwrite"].as_bool().ok_or_else(|| {
                    HostError::new("INVALID_ARGUMENT", "overwrite 必须为 boolean")
                })?;
                super::files::write_text(&path, string(params, "text")?, overwrite)?;
                Ok(Value::Null)
            } else if request.method == "files.reveal" {
                crate::platform::reveal_path(&path)
                    .map_err(|_| HostError::new("IO_ERROR", "无法定位获准文件"))?;
                Ok(Value::Null)
            } else if request.method == "files.list" {
                super::files::list(&path)
            } else {
                Ok(json!(super::files::read_text(&path)?))
            }
        }
        "commands.ready" => {
            let ready = {
                let state = app.state::<AppState>();
                let mut sessions = state
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                let current = sessions
                    .entries
                    .get_mut(session_id)
                    .ok_or_else(|| HostError::new("INVALID_CONTEXT", "会话已销毁"))?;
                if current.ready {
                    return Ok(Value::Null);
                }
                current.ready = true;
                current.clone()
            };
            if ready.presentation == "settings" || ready.precreated {
                ready.entered.send_replace(Some(true));
            } else if ready.webview.is_some() {
                sessions::event(app, &ready, "enter", &ready.context);
            }
            Ok(Value::Null)
        }
        "commands.entered" => {
            if session.webview.is_none() || request.invocation_id.is_none() {
                return Err(HostError::new("INVALID_CONTEXT", "缺少页面调用"));
            }
            session.entered.send_replace(Some(true));
            Ok(Value::Null)
        }
        "host.reportError" => {
            // 插件页面把未捕获异常转给宿主，白屏时能从日志里看到真实原因。
            let message = string(&request.params, "message").unwrap_or_default();
            let stack = request.params["stack"].as_str().unwrap_or_default();
            log::warn!(
                "插件页面错误（{}）：{}{}",
                session.plugin_id,
                message,
                if stack.is_empty() {
                    String::new()
                } else {
                    format!(" | {stack}")
                }
            );
            Ok(Value::Null)
        }
        "host.getInfo" => {
            let state = app.state::<AppState>();
            let settings = state
                .settings
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .value
                .clone();
            Ok(host_info(
                std::env::consts::OS,
                app.package_info().version.to_string(),
                &settings.language,
                &session.presentation,
                super::theme::current(app, None).snapshot,
            ))
        }
        "host.getCapabilities" | "host.requestOsPermission" => {
            let requested = if request.method == "host.requestOsPermission" {
                Some(vec![json!(
                    super::os_permissions::request(app, &session, &plugin, &request).await?
                )])
            } else {
                None
            };
            let features = requested
                .as_ref()
                .or_else(|| params["features"].as_array())
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "features 必须为数组"))?;
            let ocr = if features.iter().any(|feature| feature == "ocr:recognize") {
                let job = super::images::job()?;
                Some(
                    tauri::async_runtime::spawn_blocking(move || {
                        let _job = job;
                        super::ocr::probe()
                    })
                    .await
                    .map_err(|_| HostError::new("IO_ERROR", "OCR 能力探测失败"))?,
                )
            } else {
                None
            };
            let paste = if features
                .iter()
                .any(|feature| feature.as_str() == Some("clipboard:paste"))
            {
                Some(
                    tauri::async_runtime::spawn_blocking(
                        crate::clipboard::native::paste_capability,
                    )
                    .await
                    .map_err(|_| HostError::new("IO_ERROR", "回贴能力查询失败"))?,
                )
            } else {
                None
            };
            let clipboard = if features.iter().any(|feature| {
                matches!(
                    feature.as_str(),
                    Some("clipboard:read" | "clipboard:write" | "clipboard:history")
                )
            }) {
                Some(
                    tauri::async_runtime::spawn_blocking(crate::clipboard::context::probe)
                        .await
                        .map_err(|_| HostError::new("IO_ERROR", "剪贴板能力查询失败"))?,
                )
            } else {
                None
            };
            let media_features: Vec<_> = features
                .iter()
                .filter_map(Value::as_str)
                .filter(|feature| super::media_capabilities::is_media(feature))
                .map(str::to_owned)
                .collect();
            let media = if media_features.is_empty() {
                std::collections::HashMap::new()
            } else {
                let job = super::images::job()?;
                tauri::async_runtime::spawn_blocking(move || {
                    let _job = job;
                    super::media_capabilities::probe(&media_features)
                })
                .await
                .map_err(|_| HostError::new("IO_ERROR", "媒体能力探测失败"))?
            };
            ensure_active(app, session_id, &request)?;
            let statuses = json!(features.iter().filter_map(Value::as_str).map(|feature| {
                let supported=matches!(feature,"http"|"files:read"|"files:write"|"developer:manage"|"assets:export"|"commands:call"|"notifications:show"|"icons:read"|"system:open-url") || (cfg!(windows) && matches!(feature,"clipboard:paste"|"secrets:read"|"network:interfaces"|"process:list"|"process:terminate"|"system:lock"|"system:sleep"|"system:empty-recycle-bin"));
                let supported = supported || (matches!(std::env::consts::OS, "macos" | "linux") && matches!(feature, "network:interfaces" | "secrets:read" | "process:list" | "process:terminate" | "system:lock" | "system:sleep" | "system:empty-recycle-bin" | "system:open-url")) || (feature == "ocr:recognize" && ocr.as_ref().is_some_and(Result::is_ok));
                let media_result = if feature == "clipboard:paste" { paste.as_ref() } else if matches!(feature, "clipboard:read" | "clipboard:write" | "clipboard:history") { clipboard.as_ref() } else { media.get(feature) };
                let os_denied = media_result.is_some_and(|result| result.as_ref().is_err_and(|error| error.code == "OS_PERMISSION_DENIED"));
                let supported = supported || os_denied || media_result.is_some_and(Result::is_ok);
                let permission = capability_permission(feature);
                let authorized=plugin.permissions.iter().any(|granted|granted==permission) && (feature != "clipboard:paste" || plugin.permissions.iter().any(|permission| permission == "clipboard:history"));
                let reason = if let Some(Err(error)) = media_result { Some(error.message.as_str()) } else if supported { None } else if feature == "ocr:recognize" {
                    ocr.as_ref().and_then(|result| result.as_ref().err()).map(|error| error.message.as_str())
                } else { Some("此版本尚未提供该原生能力") };
                let os_permission = if os_denied { "denied" } else if (feature == "record:microphone" || (feature == "clipboard:paste" && cfg!(target_os = "macos"))) && supported { "granted" } else { "not-required" };
                let mut status = json!({"feature":feature,"supported":supported,"authorized":authorized,"osPermission":os_permission});
                if let Some(reason) = reason {
                    status["reason"] = json!(reason);
                }
                status
            }).collect::<Vec<_>>());
            Ok(if requested.is_some() {
                statuses[0].clone()
            } else {
                statuses
            })
        }
        "settings.get" => {
            Ok(json!({"revision":plugin.document.revision,"values":plugin.document.values}))
        }
        "settings.set" | "settings.reset" => {
            let values = if request.method == "settings.reset" {
                &plugin.package.manifest.settings_defaults
            } else {
                &params["values"]
            };
            let expected = params["expectedRevision"]
                .as_u64()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "缺少 expectedRevision"))?;
            super::save_settings(app, &session.plugin_id, values, expected)
        }
        "settings.hasSecret" | "settings.getSecret" => {
            super::secrets::read(
                app,
                &session.plugin_id,
                string(params, "field")?,
                request.method == "settings.getSecret",
            )
            .await
        }
        "settings.setSecret" | "settings.removeSecret" => {
            ensure_active(app, session_id, &request)?;
            let value = if request.method == "settings.setSecret" {
                Some(string(params, "value")?)
            } else {
                None
            };
            super::secrets::change(app, &session.plugin_id, string(params, "field")?, value)?;
            Ok(Value::Null)
        }
        method if method.starts_with("storage.file") => {
            super::plugin_files::execute(app, &session.plugin_id, &request)
        }
        method if method.starts_with("storage.") => {
            let key = if method == "storage.keys" {
                params["prefix"].as_str().unwrap_or("")
            } else {
                string(params, "key")?
            };
            let state = app.state::<AppState>();
            let store = state
                .usage
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            store
                .as_ref()
                .ok_or_else(|| HostError::new("IO_ERROR", "数据存储不可用"))?
                .plugin_storage(&session.plugin_id, method, key, &params["value"])
        }
        method if method.starts_with("clipboard.") => {
            crate::clipboard::api::dispatch(app, &session, &request).await
        }
        "icons.resolve" => super::icons::execute(app, &session, &request).await,
        "ui.toast" => {
            let options = &params["options"];
            if session.window == "main" {
                // 主窗口内的插件直接用宿主页内 Toaster。
                app.emit_to("main", "plugin:toast", options)
                    .map_err(|_| HostError::new("IO_ERROR", "提示无法显示"))?;
                return Ok(Value::Null);
            }
            // 插件窗口运行的是插件自身页面，没有宿主 Toaster；页内 toast 会
            // 静默丢失。这里转系统通知，并复用 notification.show 的频控。
            let message = options["message"].as_str().unwrap_or_default().trim();
            if message.is_empty() {
                return Ok(Value::Null);
            }
            let body = match options["tone"].as_str() {
                Some("error") => format!("【错误】{message}"),
                Some("success") => format!("【成功】{message}"),
                _ => message.to_owned(),
            };
            let title = if session.title.trim().is_empty() {
                session.plugin_id.clone()
            } else {
                session.title.clone()
            };
            let state = app.state::<AppState>();
            state
                .plugins
                .notifications
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .reserve(&session.plugin_id, std::time::Instant::now())?;
            super::notification::show_system(app, &title, &body)?;
            Ok(Value::Null)
        }
        "ui.confirm" => {
            use tauri_plugin_dialog::DialogExt;
            let title = string(&params["options"], "title")?;
            let message = string(&params["options"], "message")?;
            let owner = app
                .get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "确认框所属窗口不存在"))?;
            let _guard = DialogGuard::new(app, &session.window);
            let (sender, receiver) = tokio::sync::oneshot::channel();
            app.dialog()
                .message(message)
                .title(title)
                .parent(&owner)
                .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel)
                .show(move |answer| {
                    let _ = sender.send(answer);
                });
            let answer = receiver.await;
            ensure_active(app, session_id, &request)?;
            Ok(json!(answer.map_err(|_| HostError::new(
                "CANCELLED",
                "确认框已关闭"
            ))?))
        }
        "ui.setWindowSize" => {
            if matches!(session.presentation.as_str(), "script" | "settings") {
                return Err(HostError::new(
                    "INVALID_CONTEXT",
                    "当前会话不能调整窗口尺寸",
                ));
            }
            let width = params["width"].as_f64();
            let height = params["height"].as_f64();
            let content_height = params["contentHeight"].as_f64();
            if width.is_none() && height.is_none() && content_height.is_none() {
                return Err(HostError::new("INVALID_ARGUMENT", "必须提供尺寸参数"));
            }
            if [width, height, content_height]
                .into_iter()
                .flatten()
                .any(|value| !value.is_finite())
            {
                return Err(HostError::new("INVALID_ARGUMENT", "窗口尺寸无效"));
            }
            let window = app
                .get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?;
            let scale = window.scale_factor().unwrap_or(1.0);
            let current = window
                .inner_size()
                .map_err(|_| HostError::new("IO_ERROR", "无法读取窗口尺寸"))?;
            let width = width
                .unwrap_or(current.width as f64 / scale)
                .clamp(420., 1400.);
            // 插件上报内容区实测高度时，由宿主按会话的 Header/边框精确换算窗口总高度。
            // 插件不再需要读取窗口状态反推 chrome，窗口尺寸变化也不会出现竞态或留白。
            let chrome_height =
                plugin_chrome_height(&session.header, &session.chrome, &session.presentation);
            let height = if let Some(content) = content_height {
                content_window_height(
                    content,
                    &session.header,
                    &session.chrome,
                    &session.presentation,
                )
            } else {
                // 直接指定窗口总高时也按 chrome 取下限；旧的固定 240 会把紧凑列表
                // 夹出大片留白（例如对齐搜索结果的单行结果只需要 106px）。
                height
                    .unwrap_or(current.height as f64 / scale)
                    .clamp(min_window_height(chrome_height), 900.)
            };
            // 记录会话级权威尺寸：宿主外壳的初始布局读取 `info()` 时以它为准，
            // 不会再用清单默认值覆盖插件的动态高度。
            sessions::set_window_size(app, session_id, (width, height));
            window
                .set_size(LogicalSize::new(width, height))
                .map_err(|_| HostError::new("IO_ERROR", "窗口尺寸调整失败"))?;
            // 外壳若晚于本次调用完成初始布局，收到事件后按新尺寸重新应用。
            app.emit_to(
                &session.window,
                "plugin:window-size",
                json!({"sessionId": session.id, "width": width, "height": height}),
            )
            .map_err(|_| HostError::new("IO_ERROR", "窗口尺寸事件发送失败"))?;
            Ok(Value::Null)
        }
        "ui.setSubInput" => {
            if matches!(session.presentation.as_str(), "script" | "overlay") {
                return Err(HostError::new("INVALID_CONTEXT", "当前会话没有普通 Header"));
            }
            let mut updated = session.clone();
            updated.sub_input = params["options"].clone();
            app.state::<AppState>()
                .plugins
                .sessions
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .entries
                .insert(session.id.clone(), updated.clone());
            if params["options"]["focus"].as_bool() == Some(true)
                && let Some(view) = updated
                    .webview
                    .as_ref()
                    .and_then(|label| app.get_webview(label))
            {
                let _ = view.set_focus();
            }
            app.emit_to(
                &session.window,
                "plugin:header",
                sessions::info(app, &updated)?,
            )
            .map_err(|_| HostError::new("IO_ERROR", "Header 更新失败"))?;
            if params["options"]["focusHeader"].as_bool() == Some(true) {
                if let Some(view) = shell_webview(app, &updated) {
                    let _ = view.set_focus();
                }
                let _ = app.emit_to(&session.window, "plugin:focus-sub-input", ());
            }
            Ok(Value::Null)
        }
        "window.setEscapeEnabled" => {
            let value = params["value"]
                .as_bool()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "value 必须为布尔值"))?;
            if let Some(view) = session
                .webview
                .as_ref()
                .and_then(|label| app.get_webview(label))
            {
                view.eval(format!("globalThis.__SOL_SET_ESCAPE_ENABLED__({value});"))
                    .map_err(|_| HostError::new("IO_ERROR", "无法更新页面 Esc 行为"))?;
            }
            let updated = {
                let state = app.state::<AppState>();
                let mut sessions = state
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let current = sessions
                    .entries
                    .get_mut(&session.id)
                    .ok_or_else(|| HostError::new("INVALID_CONTEXT", "会话已关闭"))?;
                current.escape_enabled = value;
                current.clone()
            };
            app.emit_to(
                &updated.window,
                "plugin:header",
                sessions::info(app, &updated)?,
            )
            .map_err(|_| HostError::new("IO_ERROR", "Header 更新失败"))?;
            Ok(Value::Null)
        }
        "window.getState" => sessions::state_snapshot(app, &session),
        "window.minimize"
        | "window.maximize"
        | "window.unmaximize"
        | "window.setFullscreen"
        | "window.setResizable" => {
            if session.presentation != "detached" {
                return Err(HostError::new(
                    "INVALID_CONTEXT",
                    "仅独立窗口支持最小化、最大化和全屏控制",
                ));
            }
            let window = app
                .get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?;
            match request.method.as_str() {
                "window.minimize" => window.minimize(),
                "window.maximize" => window.maximize(),
                "window.unmaximize" => window.unmaximize(),
                "window.setFullscreen" => window.set_fullscreen(
                    params["value"]
                        .as_bool()
                        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "value 必须为布尔值"))?,
                ),
                "window.setResizable" => window.set_resizable(
                    params["value"]
                        .as_bool()
                        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "value 必须为布尔值"))?,
                ),
                _ => unreachable!(),
            }
            .map_err(|_| HostError::new("IO_ERROR", "窗口状态更新失败"))?;
            Ok(Value::Null)
        }
        "window.setBounds" => {
            if session.presentation != "detached" {
                return Err(HostError::new("INVALID_CONTEXT", "仅独立窗口可以调整边界"));
            }
            let bounds = &params["bounds"];
            let x = bounds["x"]
                .as_f64()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "bounds.x 必须是数字"))?;
            let y = bounds["y"]
                .as_f64()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "bounds.y 必须是数字"))?;
            let width = bounds["width"]
                .as_f64()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "bounds.width 必须是数字"))?;
            let height = bounds["height"]
                .as_f64()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "bounds.height 必须是数字"))?;
            if [x, y, width, height].iter().any(|value| !value.is_finite())
                || width < 160.
                || height < 120.
                || width > 4096.
                || height > 4096.
            {
                return Err(HostError::new("INVALID_ARGUMENT", "窗口边界无效"));
            }
            let window = app
                .get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?;
            window
                .set_position(LogicalPosition::new(x, y))
                .and_then(|()| window.set_size(LogicalSize::new(width, height)))
                .map_err(|_| HostError::new("IO_ERROR", "窗口边界更新失败"))?;
            Ok(Value::Null)
        }
        "window.startDragging" => {
            if matches!(session.presentation.as_str(), "embedded" | "script") {
                return Err(HostError::new(
                    "INVALID_CONTEXT",
                    "当前页面没有独立窗口拖动区",
                ));
            }
            app.get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?
                .start_dragging()
                .map_err(|_| HostError::new("IO_ERROR", "窗口拖动失败"))?;
            Ok(Value::Null)
        }
        "window.startResize" => {
            if session.presentation != "detached" || session.chrome != "host" {
                return Err(HostError::new(
                    "INVALID_CONTEXT",
                    "当前窗口不支持自定义边缘缩放",
                ));
            }
            use tauri_runtime::ResizeDirection;
            let direction = match string(params, "direction")? {
                "East" => ResizeDirection::East,
                "North" => ResizeDirection::North,
                "NorthEast" => ResizeDirection::NorthEast,
                "NorthWest" => ResizeDirection::NorthWest,
                "South" => ResizeDirection::South,
                "SouthEast" => ResizeDirection::SouthEast,
                "SouthWest" => ResizeDirection::SouthWest,
                "West" => ResizeDirection::West,
                _ => {
                    return Err(HostError::new("INVALID_ARGUMENT", "窗口缩放方向无效"));
                }
            };
            app.get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?
                .start_resize_dragging(direction)
                .map_err(|_| HostError::new("IO_ERROR", "窗口缩放失败"))?;
            Ok(Value::Null)
        }
        "window.setTitle" => {
            if session.presentation != "detached" {
                return Err(HostError::new("INVALID_CONTEXT", "仅独立窗口可以设置标题"));
            }
            let title = string(params, "title")?;
            if title.len() > 200 {
                return Err(HostError::new("INVALID_ARGUMENT", "窗口标题过长"));
            }
            app.get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?
                .set_title(title)
                .map_err(|_| HostError::new("IO_ERROR", "窗口标题更新失败"))?;
            let updated = {
                let state = app.state::<AppState>();
                let mut sessions = state
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                let current = sessions
                    .entries
                    .get_mut(&session.id)
                    .ok_or_else(|| HostError::new("INVALID_CONTEXT", "会话已关闭"))?;
                current.title = title.into();
                current.clone()
            };
            app.emit_to(
                &updated.window,
                "plugin:header",
                sessions::info(app, &updated)?,
            )
            .map_err(|_| HostError::new("IO_ERROR", "Header 更新失败"))?;
            sessions::event(
                app,
                &updated,
                "window-state",
                &sessions::state_snapshot(app, &updated)?,
            );
            Ok(Value::Null)
        }
        "window.setHeader" => {
            if session.presentation != "detached" {
                return Err(HostError::new(
                    "INVALID_CONTEXT",
                    "仅独立窗口可以动态切换 Header",
                ));
            }
            let visible = params["visible"]
                .as_bool()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "visible 必须为布尔值"))?;
            let updated = {
                let state = app.state::<AppState>();
                let mut sessions = state
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                let current = sessions
                    .entries
                    .get_mut(&session.id)
                    .ok_or_else(|| HostError::new("INVALID_CONTEXT", "会话已关闭"))?;
                current.header = if visible { "host" } else { "none" }.into();
                if let Some(title) = params["title"].as_str()
                    && title.len() <= 200
                {
                    current.title = title.into();
                }
                current.clone()
            };
            app.get_window(&updated.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?
                .set_title(&updated.title)
                .map_err(|_| HostError::new("IO_ERROR", "窗口标题更新失败"))?;
            app.emit_to(
                &updated.window,
                "plugin:header",
                sessions::info(app, &updated)?,
            )
            .map_err(|_| HostError::new("IO_ERROR", "Header 更新失败"))?;
            sessions::event(
                app,
                &updated,
                "window-state",
                &sessions::state_snapshot(app, &updated)?,
            );
            Ok(Value::Null)
        }
        "window.detach" => {
            sessions::detach(app, &session)?;
            Ok(Value::Null)
        }
        "window.toggleDetached" => {
            if session.presentation == "embedded" {
                sessions::detach(app, &session)?;
            } else if sessions::info(app, &session)?.attachable {
                sessions::attach(app, &session)?;
            }
            Ok(Value::Null)
        }
        "window.close" => {
            sessions::request_close(app, &session, Some(&request), false, "closed").await?;
            Ok(Value::Null)
        }
        "window.escape" => {
            sessions::request_close(app, &session, Some(&request), true, "returned").await?;
            Ok(Value::Null)
        }
        "window.hide" | "window.show" => {
            let state = app.state::<AppState>();
            let _mutation = state.plugins.mutation.lock().await;
            let session = sessions::get(app, &session.id)?;
            if session.presentation == "overlay" {
                return Err(HostError::new("INVALID_CONTEXT", "覆盖层只允许关闭自身"));
            }
            let owner = app
                .get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?;
            if request.method == "window.hide" {
                super::screen::window_hidden(app, &session.window);
                if session.window == "main" {
                    crate::navigation::hide_main(app, crate::navigation::HideKind::Dismissed);
                    return Ok(Value::Null);
                }
                owner
                    .hide()
                    .map_err(|_| HostError::new("IO_ERROR", "窗口操作失败"))?;
            } else {
                sessions::show(app, &session)?;
                return Ok(Value::Null);
            }
            Ok(Value::Null)
        }
        "window.setAlwaysOnTop" => {
            if session.presentation != "detached" {
                return Err(HostError::new("INVALID_CONTEXT", "仅独立窗口可以设置置顶"));
            }
            let value = params["value"]
                .as_bool()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "value 必须为布尔值"))?;
            app.get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?
                .set_always_on_top(value)
                .map_err(|_| HostError::new("IO_ERROR", "窗口置顶失败"))?;
            app.emit_to(
                &session.window,
                "plugin:header",
                sessions::info(app, &session)?,
            )
            .map_err(|_| HostError::new("IO_ERROR", "Header 更新失败"))?;
            sessions::event(
                app,
                &session,
                "window-state",
                &sessions::state_snapshot(app, &session)?,
            );
            Ok(Value::Null)
        }
        "commands.complete" | "commands.fail" => {
            let (_, command) = super::command(
                app,
                session
                    .command_id
                    .as_deref()
                    .ok_or_else(|| HostError::new("INVALID_CONTEXT", "设置页没有指令调用"))?,
            )?;
            let validation = if request.method == "commands.complete"
                && let Some(schema) = &command.command.result_schema
            {
                completion_result(params)
                    .and_then(|result| super::manifest::validate_schema(schema, &result["data"]))
            } else {
                Ok(())
            };
            let state = app.state::<AppState>();
            let mut sessions = state
                .plugins
                .sessions
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let current = sessions
                .entries
                .get_mut(&session.id)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "会话已销毁"))?;
            if current.terminal.is_none()
                && request.invocation_id.as_deref() == current.context["invocationId"].as_str()
            {
                validation?;
            }
            let first = commit_terminal(current, &request)?;
            let show_error = first && request.method == "commands.fail" && current.parent.is_none();
            let completed = current.clone();
            drop(sessions);
            if first && request.method == "commands.complete" {
                sessions::return_after_complete(app, &completed);
            }
            if show_error {
                let error = plugin_error(&params["error"]);
                let _ = app.emit_to(
                    &session.window,
                    "plugin:error",
                    json!({"sessionId":session.id,"message":error.message}),
                );
            }
            Ok(Value::Null)
        }
        "bridge.cancel" => {
            app.state::<AppState>()
                .plugins
                .calls
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .cancel(session_id, string(params, "requestId")?);
            Ok(Value::Null)
        }
        "log.write" => super::logging::write(app, &session, &request),
        _ => Err(HostError::new(
            "UNSUPPORTED_PLATFORM",
            "此版本尚未实现该能力",
        )),
    }
}

fn shell_webview(app: &AppHandle, session: &Session) -> Option<tauri::Webview> {
    let label = if session.window == crate::window::MAIN_LABEL {
        crate::window::MAIN_LABEL.to_string()
    } else {
        format!("plugin-shell-{}", session.id)
    };
    app.get_webview(&label)
        .or_else(|| app.get_webview(&session.window))
        .or_else(|| app.get_webview(crate::window::MAIN_LABEL))
}

#[tauri::command]
pub async fn plugin_bridge(app: AppHandle, webview: tauri::Webview, request: Request) -> Value {
    let session = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .find(|session| session.webview.as_deref() == Some(webview.label()))
        .cloned();
    if let Some(session) = session
        && webview.url().is_ok_and(|url| {
            sessions::valid_url(&url, &session.plugin_id, session.origin.as_deref())
        })
    {
        return dispatch(&app, &session.id, request).await;
    }
    json!({"requestId":request.request_id,"ok":false,"error":{"code":"INVALID_CONTEXT","message":"实际 WebView 来源与会话不一致"}})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_height_maps_to_window_height_with_host_chrome() {
        // 宿主 Header 56 + inset 2：10 行、1 行、空结果都能贴合，不留下空白。
        assert_eq!(
            content_window_height(640., "search", "host", "embedded"),
            698.
        );
        assert_eq!(
            content_window_height(64., "search", "host", "embedded"),
            122.
        );
        assert_eq!(
            content_window_height(236., "search", "host", "embedded"),
            294.
        );
        // 结果项对齐搜索结果列表（48px）后，单行结果必须精确贴合 106px，
        // 不能被旧的固定 120 下限夹出 14px 留白。
        assert_eq!(
            content_window_height(48., "search", "host", "embedded"),
            106.
        );
        // 下限按 chrome 动态计算，上限防止超出工作区。
        assert_eq!(min_window_height(58.), 90.);
        assert_eq!(min_window_height(2.), 34.);
        assert_eq!(content_window_height(0., "search", "host", "embedded"), 90.);
        assert_eq!(content_window_height(48., "none", "host", "embedded"), 50.);
        assert_eq!(
            content_window_height(2000., "search", "host", "embedded"),
            900.
        );
    }

    #[test]
    fn content_height_excludes_header_when_hidden_or_overlay() {
        assert_eq!(plugin_chrome_height("none", "host", "embedded"), 2.);
        assert_eq!(plugin_chrome_height("search", "host", "overlay"), 2.);
        assert_eq!(plugin_chrome_height("search", "none", "embedded"), 56.);
        assert_eq!(
            content_window_height(640., "none", "host", "embedded"),
            642.
        );
    }

    #[test]
    fn http_bridge_methods_require_http_permission() {
        assert_eq!(permission("http.getStatus"), Some("http"));
        assert_eq!(permission("http.authorize"), Some("http"));
    }

    #[test]
    fn host_authorize_requires_a_page_session() {
        assert!(require_page_session(None).is_err());
        assert!(require_page_session(Some("view")).is_ok());
    }

    #[test]
    fn host_info_reports_sdk_version_without_api_version() {
        let info = host_info(
            "windows",
            "9.9.9".into(),
            "en-US",
            "embedded",
            json!({"appearance":"dark"}),
        );
        assert_eq!(info["sdkVersion"], super::super::manifest::HOST_SDK_VERSION);
        assert!(info.get("apiVersion").is_none());
        assert_eq!(info["locale"], json!("en-US"));
        assert_eq!(info["hostVersion"], json!("9.9.9"));
    }
}

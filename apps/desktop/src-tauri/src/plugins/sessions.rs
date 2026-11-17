use super::CommandInfo;
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl};

#[derive(Clone, Debug)]
pub struct Session {
    pub id: String,
    pub plugin_id: String,
    pub command_id: Option<String>,
    pub window: String,
    pub webview: Option<String>,
    pub presentation: String,
    pub context: Value,
    pub ready: bool,
    pub precreated: bool,
    pub shown: bool,
    pub entered: tokio::sync::watch::Sender<Option<bool>>,
    pub visible: bool,
    pub escape_enabled: bool,
    pub idle: super::idle::Idle,
    pub terminal: Option<Value>,
    pub sub_input: Value,
    pub input_resources: super::input::Resources,
    pub parent: Option<super::command_calls::Parent>,
    pub call_chain: Vec<String>,
    pub paste_target: Option<crate::clipboard::native::Target>,
}

#[derive(Default)]
pub struct Sessions {
    pub entries: HashMap<String, Session>,
    pub dialogs: HashMap<String, usize>,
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
    pub escape_enabled: bool,
    pub behavior_availability: super::preferences::Availability,
    pub sub_input: Value,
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

pub fn event(app: &AppHandle, session: &Session, kind: &str, payload: &Value) {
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

pub fn info(app: &AppHandle, session: &Session) -> HostResult<Info> {
    let plugin = super::installed(app, &session.plugin_id)?;
    let (settings, recent) = super::preferences::availability_inputs(app);
    let command = plugin
        .commands
        .iter()
        .find(|command| session.command_id.as_ref() == Some(&command.id));
    Ok(Info {
        session_id: session.id.clone(),
        plugin_id: session.plugin_id.clone(),
        name: plugin.package.manifest.name.clone(),
        icon_url: super::package_url(&session.plugin_id, &plugin.package.manifest.icon),
        presentation: session.presentation.clone(),
        detachable: command.is_some_and(|command| command.command.detachable == Some(true)),
        attachable: session.presentation == "detached"
            && command.is_some_and(|command| {
                command.command.detachable == Some(true)
                    && command
                        .command
                        .presentation
                        .as_deref()
                        .unwrap_or("embedded")
                        == "embedded"
            }),
        escape_enabled: session.escape_enabled,
        behavior_availability: super::preferences::availability(
            &plugin.commands,
            &settings,
            &recent,
        ),
        sub_input: session.sub_input.clone(),
    })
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
    mut request: RunRequest,
    trigger: &str,
    origin: Option<super::command_calls::Origin>,
) -> HostResult<Value> {
    if origin.is_none() && trigger != "startup" {
        crate::clipboard::native::remember_target(app);
    }
    let state = app.state::<AppState>();
    let mutation = state.plugins.mutation.lock().await;
    if let Some(origin) = &origin {
        super::command_calls::check_parent(app, &origin.parent)?;
    }
    let paste_target = if let Some(origin) = &origin {
        get(app, &origin.parent.session)?.paste_target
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
    if precreated
        && (command.kind != "ui"
            || !preference.launch_at_startup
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
    if !is_script {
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
                    session.command_id.as_ref() == Some(&command.id)
                        && (session.precreated
                            || command.command.instance.as_deref() != Some("multiple"))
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
                    current.context =
                        context(&session.id, &invocation, &command, &request, trigger);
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
            if replace && session.ready {
                if !was_precreated {
                    event(app, &session, "leave", &json!("replaced"));
                }
                event(app, &session, "enter", &session.context);
            }
            await_enter(app, &session).await?;
            show(app, &session)?;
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
    } else if (auto_detach || origin.as_ref().is_some_and(|origin| origin.wait_result))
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
        context: context(&id, &invocation, &command, &request, trigger),
        ready: false,
        precreated,
        shown: false,
        entered: tokio::sync::watch::channel(None).0,
        visible: !precreated,
        escape_enabled: true,
        idle: Default::default(),
        terminal: None,
        sub_input: Value::Null,
        input_resources,
        paste_target,
        parent: origin.as_ref().map(|origin| origin.parent.clone()),
        call_chain: origin
            .as_ref()
            .map_or_else(|| vec![command.id.clone()], |origin| origin.chain.clone()),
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
    await_enter(app, &session).await?;
    if precreated {
        return Ok(Value::Null);
    }
    show(app, &session)?;
    if matches!(trigger, "launcher" | "shortcut") {
        record_usage(app, &command)?;
    }
    Ok(json!({"type":"ui","sessionId":id,"invocationId":invocation,"reused":false}))
}

fn context(
    id: &str,
    invocation: &str,
    command: &CommandInfo,
    request: &RunRequest,
    trigger: &str,
) -> Value {
    json!({"sessionId":id,"invocationId":invocation,"commandId":command.id,"commandCode":command.command.code,"variantId":command.variant_id,"query":request.query,"input":request.input,"args":request.args,"trigger":trigger})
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

pub(super) fn shell(app: &AppHandle, session: &Session) -> HostResult<tauri::Window> {
    let window = tauri::WindowBuilder::new(app, &session.window)
        .title("Sol")
        .always_on_top(session.context.get("imagePin").is_some())
        .transparent(true)
        .background_color(tauri::webview::Color(0, 0, 0, 0))
        .inner_size(900., 620.)
        .decorations(false)
        .shadow(false)
        .visible(false)
        .build()
        .map_err(|_| HostError::new("IO_ERROR", "无法创建插件窗口"))?;
    super::record::protect_window(&window)?;
    super::rounded::install(&window)?;
    let handle = app.clone();
    let id = session.id.clone();
    let label = session.window.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            // 删除/迁移会话先于程序化关窗；只保护仍归属该窗口的原生关闭。
            if let Ok(session) = get(&handle, &id)
                && session.window == label
                && super::record::has_recording_session(&handle, &session)
            {
                api.prevent_close();
                let app = handle.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = request_close(&app, &session, None, false, "closed").await {
                        log::warn!("录制页面关闭未完成：{error:?}");
                    }
                });
            }
        }
        if matches!(event, tauri::WindowEvent::Destroyed) {
            // 分离失败而关闭临时窗口时，会话仍属于原窗口。
            let state = handle.state::<AppState>();
            let mut sessions = state
                .plugins
                .sessions
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if sessions
                .entries
                .get(&id)
                .is_some_and(|session| session.window == label)
                && let Some(session) = sessions.entries.remove(&id)
            {
                state
                    .plugins
                    .files
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .revoke_session(&id);
                super::assets::revoke(&handle, &id);
                super::screen::revoke(&handle, &id);
                session.entered.send_replace(Some(false));
            }
            drop(sessions);
            state
                .plugins
                .preference_dialogs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
            state
                .plugins
                .menu_dialogs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
        }
    });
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
            LogicalSize::new(900., 620.),
        )
        .map_err(|_| HostError::new("IO_ERROR", "无法创建插件窗口外壳"))?;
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
    let url = super::package_url(&session.plugin_id, entry);
    let id = session.plugin_id.clone();
    let theme = super::theme::current(app, None);
    let view = tauri::webview::WebviewBuilder::new(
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
        "globalThis.__SOL_APPLY_THEME__({});",
        theme.payload()
    ))
    .on_navigation(move |url| valid_url(url, &id))
    .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
    .on_download(|_, _| false)
    .background_color(tauri::webview::Color(0, 0, 0, 0));
    window
        .add_child(
            view,
            LogicalPosition::new(1., 58.),
            LogicalSize::new(718., 440.),
        )
        .map_err(|_| HostError::new("IO_ERROR", "无法创建插件内容 WebView"))?;
    if session.presentation == "overlay" {
        window
            .set_always_on_top(true)
            .map_err(|_| HostError::new("IO_ERROR", "无法设置捕获窗口"))?;
    }
    Ok(())
}

async fn await_enter(app: &AppHandle, session: &Session) -> HostResult<()> {
    let mut receiver = session.entered.subscribe();
    match tokio::time::timeout(
        std::time::Duration::from_secs(5),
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

pub fn valid_url(url: &tauri::Url, plugin_id: &str) -> bool {
    matches!(
        (url.scheme(), url.host_str()),
        ("sol-plugin", Some("localhost")) | ("http", Some("sol-plugin.localhost"))
    ) && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path().starts_with(&format!("/{plugin_id}/"))
}

pub fn show(app: &AppHandle, session: &Session) -> HostResult<()> {
    get(app, &session.id)?;
    crate::clipboard::native::remember_target(app);
    if session.window == "main" {
        app.emit_to("main", "nav:plugin", info(app, session)?)
            .map_err(|_| HostError::new("IO_ERROR", "插件导航失败"))?;
    }
    let window = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("IO_ERROR", "插件窗口不存在"))?;
    window
        .show()
        .and_then(|_| window.set_focus())
        .map_err(|_| HostError::new("IO_ERROR", "插件窗口无法显示"))?;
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
        current.shown = true;
        current.idle.reset();
    }
    event(app, session, "visibility", &json!(true));
    return_after_complete(app, session);
    Ok(())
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

pub fn return_after_complete(app: &AppHandle, session: &Session) {
    let app = app.clone();
    let expected = session.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let mutation = state.plugins.mutation.lock().await;
        if !state
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .value
            .return_to_search_after_execute
        {
            return;
        }
        let Ok(current) = get(&app, &expected.id) else {
            return;
        };
        if state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .dialogs
            .get(&current.window)
            .is_some_and(|count| *count > 0)
        {
            return;
        }
        if current.context != expected.context
            || current.presentation != "embedded"
            || !current.visible
            || !current.shown
            || current.precreated
            || current.context["trigger"] == "plugin"
            || current
                .terminal
                .as_ref()
                .is_none_or(|terminal| terminal["method"] != "commands.complete")
        {
            return;
        }
        if let Some(view) = current
            .webview
            .as_ref()
            .and_then(|label| app.get_webview(label))
        {
            let _ = view.hide();
        }
        if let Some(current) = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .get_mut(&expected.id)
        {
            current.visible = false;
        }
        let _ = app.emit_to("main", "nav:search", ());
        drop(mutation);
        // 先兑现 IPC，避免关闭 WebView 中断 complete 的 Promise。
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let _mutation = state.plugins.mutation.lock().await;
        if get(&app, &expected.id).is_ok_and(|current| {
            current.context == expected.context
                && current.presentation == "embedded"
                && !current.visible
        }) {
            remove_current(
                &app,
                &expected.id,
                Some(&expected.context),
                None,
                "returned",
            );
        }
    });
}

pub fn remove(app: &AppHandle, id: &str, reason: &str) {
    remove_current(app, id, None, None, reason)
}

pub fn remove_child(app: &AppHandle, id: &str, parent: &super::command_calls::Parent) {
    remove_current(app, id, None, Some(parent), "closed")
}

fn close_ui(app: &AppHandle, session: &Session) {
    if let Some(view) = session
        .webview
        .as_ref()
        .and_then(|label| app.get_webview(label))
    {
        let _ = view.close();
    }
    if session.window != "main"
        && let Some(window) = app.get_window(&session.window)
    {
        let _ = window.close();
    }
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
        super::menus::close(app, &session);
        app.state::<AppState>()
            .plugins
            .preference_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        super::command_calls::cancel_children(app, id, None, None);
        super::assets::revoke(app, id);
        super::screen::revoke(app, id);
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
        if session.window == "main" && session.presentation == "embedded" && session.visible {
            let _ = app.emit_to("main", "nav:search", ());
        }
    }
}

pub async fn remove_plugin(app: &AppHandle, plugin_id: &str) -> HostResult<()> {
    super::scroll::ensure_quiescent(app, Some(plugin_id))?;
    super::record::ensure_quiescent(app, Some(plugin_id))?;
    super::scroll::remove_plugin(app, plugin_id);
    super::record::remove_plugin(app, plugin_id);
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
    super::menus::close(app, session);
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
        current.visible = true;
        current.idle.reset();
        current.clone()
    };
    event(app, &moved, "presentation", &json!("embedded"));
    crate::window::show_main(app);
    app.emit_to("main", "nav:plugin", info(app, &moved)?)
        .map_err(|_| HostError::new("IO_ERROR", "无法恢复插件面板"))?;
    original
        .close()
        .map_err(|_| HostError::new("IO_ERROR", "无法关闭原独立窗口"))?;
    Ok(())
}

fn move_detached(app: &AppHandle, session: &Session, return_to_search: bool) -> HostResult<()> {
    super::menus::close(app, session);
    let mut moved = session.clone();
    moved.window = format!("plugin-window-{}", session.id);
    let original = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "原窗口不存在"))?;
    let view = session
        .webview
        .as_ref()
        .and_then(|label| app.get_webview(label))
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "内容页面不存在"))?;
    let target = shell(app, &moved)?;
    let geometry = target
        .set_position(
            original
                .outer_position()
                .map_err(|_| HostError::new("IO_ERROR", "无法读取原窗口位置"))?,
        )
        .and_then(|_| target.set_size(original.inner_size()?));
    if geometry.is_err() {
        let _ = target.close();
        return Err(HostError::new("IO_ERROR", "无法保留原窗口位置与尺寸"));
    }
    // 在消息泵线程完成迁移，避免后台 reparent 持有窗口锁等待主线程处理焦点事件。
    let (sender, receiver) = std::sync::mpsc::channel();
    let destination = target.clone();
    app.run_on_main_thread(move || {
        let move_view = || -> tauri::Result<()> {
            view.reparent(&destination)?;
            destination.show()?;
            destination.set_focus()
        };
        let result = move_view();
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
        current.idle.reset();
        current.clone()
    };
    event(app, &moved, "presentation", &json!("detached"));
    let _ = app.emit_to(&moved.window, "plugin:header", info(app, &moved)?);
    if return_to_search {
        let _ = app.emit_to("main", "nav:search", ());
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
    if !plugin.enabled {
        return Err(HostError::new("INVALID_CONTEXT", "插件已禁用"));
    }
    let Some(entry) = plugin.package.manifest.settings_entry.as_deref() else {
        return manage_plugin(app, &plugin_id);
    };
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
                plugin_id,
                command_id: None,
                window: format!("plugin-window-{id}"),
                webview: Some(format!("plugin-{id}")),
                id: id.clone(),
                presentation: "settings".into(),
                escape_enabled: true,
                context: Value::Null,
                ready: false,
                precreated: false,
                shown: false,
                entered: tokio::sync::watch::channel(None).0,
                visible: true,
                idle: Default::default(),
                terminal: None,
                sub_input: Value::Null,
                input_resources: Default::default(),
                parent: None,
                call_chain: Vec::new(),
                paste_target: None,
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
    ) || expected.context.get("imagePin").is_some()
    {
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
    next.precreated = false;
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
    if action == "escape" && super::menus::dismiss(&app, &session)? {
        return Ok(());
    }
    if matches!(action.as_str(), "close" | "escape") {
        drop(mutation);
        return request_close(&app, &session, None, action == "escape", "returned").await;
    }
    match action.as_str() {
        "host-settings" => crate::window::show_settings(&app)?,
        "menu" => super::menus::show_at(&app, &session, &value.unwrap_or(Value::Null))?,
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
                }
                return_after_complete(&app, &session);
            }
        }
        "detach" => detach(&app, &session)?,
        "attach" => attach(&app, &session)?,
        "sub-input" => event(&app, &session, "sub-input", &value.unwrap_or(Value::Null)),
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
            let view = session
                .webview
                .as_ref()
                .and_then(|label| app.get_webview(label))
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "页面不存在"))?;
            if visible { view.show() } else { view.hide() }
                .map_err(|_| HostError::new("IO_ERROR", "页面可见性更新失败"))?;
            let state = app.state::<AppState>();
            let mut sessions = state
                .plugins
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(current) = sessions.entries.get_mut(&session.id) {
                current.visible = visible;
                if visible {
                    current.idle.reset();
                }
            }
        }
        "hide" => {
            super::screen::window_hidden(&app, &session.window);
            app.get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?
                .hide()
                .map_err(|_| HostError::new("IO_ERROR", "隐藏窗口失败"))?;
            if session.window == "main" {
                let _ = app.emit("window:hidden", ());
            }
        }
        _ => return Err(HostError::new("INVALID_ARGUMENT", "窗口动作无效")),
    }
    Ok(())
}

pub(super) async fn request_close(
    app: &AppHandle,
    session: &Session,
    request: Option<&super::bridge::Request>,
    escaped: bool,
    reason: &str,
) -> HostResult<()> {
    let state = app.state::<AppState>();
    loop {
        let mutation = state.plugins.mutation.lock().await;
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
        if super::record::has_recording_session(app, &current) {
            drop(mutation);
            if super::record::close_session(app, &current, request).await? {
                return Ok(());
            }
            continue;
        }
        if escaped {
            escape(app, &current)?;
        } else {
            remove_current(app, &current.id, Some(&current.context), None, reason);
        }
        return Ok(());
    }
}
fn escape(app: &AppHandle, session: &Session) -> HostResult<()> {
    let hide = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .value
        .plugin_escape_behavior
        == "hide";
    if session.presentation == "embedded" && hide {
        app.get_window("main")
            .ok_or_else(|| HostError::new("INVALID_CONTEXT", "窗口不存在"))?
            .hide()
            .map_err(|_| HostError::new("IO_ERROR", "隐藏窗口失败"))?;
        let _ = app.emit("window:hidden", ());
    } else {
        remove(app, &session.id, "returned");
    }
    Ok(())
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
    let top = if session.presentation == "overlay" {
        12.
    } else {
        0.
    };
    let size = view
        .size()
        .map_err(|_| HostError::new("IO_ERROR", "无法读取插件内容尺寸"))?;
    let scale = view
        .window()
        .scale_factor()
        .map_err(|_| HostError::new("IO_ERROR", "无法读取插件窗口缩放"))?;
    view.eval(format!(
        "globalThis.__SOL_SET_CLIP__({top},10,{},{});",
        size.width as f64 / scale,
        size.height as f64 / scale,
    ))
    .map_err(|_| HostError::new("IO_ERROR", "页面圆角更新失败"))?;
    super::rounded::update(&view.window())
}

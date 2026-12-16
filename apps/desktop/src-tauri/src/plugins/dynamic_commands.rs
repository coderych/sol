use super::{
    CommandInfo, bridge, command_calls, manifest,
    sessions::{self, RunRequest, Session},
};
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

type PendingQueryMap = HashMap<String, (String, tokio::sync::oneshot::Sender<Vec<Value>>)>;
type PendingSelectMap = HashMap<String, (String, tokio::sync::oneshot::Sender<bool>)>;

#[derive(Default)]
pub struct SearchCoordinator {
    pending_queries: Mutex<PendingQueryMap>,
    pending_selects: Mutex<PendingSelectMap>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DynamicCommandInput {
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub handler: Option<String>,
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub presentation: Option<String>,
    #[serde(default)]
    pub suggest: Option<bool>,
    #[serde(default)]
    pub matches: Option<Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpsertParams {
    command: DynamicCommandInput,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ListParams {
    #[serde(default)]
    codes: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DispatchParams {
    target: Value,
    #[serde(default)]
    call: DispatchCall,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct DispatchCall {
    #[serde(default)]
    query: String,
    input: Option<Value>,
    args: Option<Value>,
}

fn to_command_info(
    plugin: &super::Installed,
    input: &DynamicCommandInput,
) -> HostResult<CommandInfo> {
    if input.code.trim().is_empty()
        || input.code.len() > 64
        || !input
            .code
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_alphanumeric() || (i > 0 && (b == b'-' || b == b'_')))
    {
        return Err(HostError::new("INVALID_ARGUMENT", "动态指令 code 格式无效"));
    }
    if input.name.trim().is_empty() {
        return Err(HostError::new("INVALID_ARGUMENT", "动态指令 name 不能为空"));
    }
    if let Some(rules) = &input.matches {
        for rule in rules {
            manifest::validate_match(rule)?;
        }
    }
    let remote_ui = plugin
        .development
        .as_ref()
        .is_some_and(|registration| registration.origin.is_some());
    if let Some(entry) = &input.entry {
        manifest::validate_entry(&plugin.package.root, entry, "html", remote_ui)?;
    }
    if let Some(presentation) = &input.presentation {
        if !matches!(presentation.as_str(), "embedded" | "detached" | "overlay") {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "动态指令 presentation 无效",
            ));
        }
        if presentation == "overlay"
            && !plugin
                .permissions
                .iter()
                .any(|p| matches!(p.as_str(), "screen:capture" | "screen:record"))
        {
            return Err(HostError::new(
                "PERMISSION_DENIED",
                "overlay 形态需要捕获或录制权限",
            ));
        }
    }
    if let Some(icon) = &input.icon {
        manifest::validate_icon(&plugin.package.root, icon)?;
    }
    let plugin_id = &plugin.package.manifest.id;
    let id = format!("{plugin_id}:dynamic:{}", input.code);
    let kind = if input.handler.is_some() && input.entry.is_none() {
        "script"
    } else {
        "ui"
    };
    let template = plugin
        .package
        .manifest
        .commands
        .iter()
        .find(|c| c.kind == kind)
        .or_else(|| plugin.package.manifest.commands.first())
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "插件清单缺少可用指令模板"))?;

    let command = manifest::Command {
        code: input.code.clone(),
        name: manifest::LocalizedText::Plain(input.name.clone()),
        kind: kind.into(),
        icon: input.icon.clone().or_else(|| template.icon.clone()),
        runtime: template.runtime.clone(),
        handler: input.handler.clone().or_else(|| template.handler.clone()),
        entry: input.entry.clone().or_else(|| template.entry.clone()),
        presentation: input
            .presentation
            .clone()
            .or_else(|| template.presentation.clone()),
        window: template.window.clone(),
        instance: template.instance.clone(),
        detachable: template.detachable,
        after_success: template.after_success.clone(),
        suggest: input.suggest,
        matches: input.matches.clone(),
        args_schema: None,
        result_schema: None,
        items_setting: None,
        icon_from: None,
    };
    let minimizable = super::command_minimizable(&command);

    let icon_url = input
        .icon
        .as_deref()
        .and_then(|rel| super::icon_data_url(&plugin.package.root, rel))
        .unwrap_or_else(|| {
            super::icon_data_url(&plugin.package.root, &plugin.package.manifest.icon)
                .unwrap_or_else(|| "/app-icon.png".into())
        });

    Ok(CommandInfo {
        id,
        plugin_id: plugin_id.clone(),
        name: input.name.clone(),
        kind: kind.into(),
        matches: input.matches.clone(),
        icon_url,
        variant_id: Some("dynamic".into()),
        development: plugin.development.is_some(),
        minimizable,
        command,
    })
}

pub fn execute<'a>(
    app: &'a AppHandle,
    session: &'a Session,
    request: &'a bridge::Request,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = HostResult<Value>> + Send + 'a>> {
    Box::pin(async move {
        match request.method.as_str() {
            "commands.upsertDynamic" => {
                let p: UpsertParams = serde_json::from_value(request.params.clone())
                    .map_err(|_| HostError::new("INVALID_ARGUMENT", "动态指令参数无效"))?;
                let state = app.state::<AppState>();
                let mut installed = state
                    .plugins
                    .installed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let plugin = installed
                    .get_mut(&session.plugin_id)
                    .ok_or_else(|| HostError::new("NOT_FOUND", "插件不存在"))?;
                let info = to_command_info(plugin, &p.command)?;
                let dynamic_count = plugin
                    .commands
                    .iter()
                    .filter(|c| c.variant_id.as_deref() == Some("dynamic"))
                    .count();
                if !plugin.commands.iter().any(|c| c.id == info.id) && dynamic_count >= 256 {
                    return Err(HostError::new("QUOTA_EXCEEDED", "动态指令数量已达上限"));
                }
                plugin.commands.retain(|c| c.id != info.id);
                plugin.commands.push(info.clone());
                drop(installed);
                let _ = app.emit("plugins:changed", ());
                Ok(json!({
                    "commandId": info.id,
                    "code": p.command.code,
                    "name": p.command.name,
                    "icon": p.command.icon,
                    "handler": p.command.handler,
                    "entry": p.command.entry,
                    "presentation": p.command.presentation,
                    "suggest": p.command.suggest,
                    "matches": p.command.matches,
                }))
            }
            "commands.listDynamic" => {
                let p: ListParams = serde_json::from_value(request.params.clone())
                    .map_err(|_| HostError::new("INVALID_ARGUMENT", "查询参数无效"))?;
                let plugin = super::installed(app, &session.plugin_id)?;
                let items: Vec<Value> = plugin
                    .commands
                    .iter()
                    .filter(|c| c.variant_id.as_deref() == Some("dynamic"))
                    .filter(|c| {
                        p.codes
                            .as_ref()
                            .is_none_or(|codes| codes.iter().any(|code| code == &c.command.code))
                    })
                    .map(|c| {
                        json!({
                            "commandId": c.id,
                            "code": c.command.code,
                            "name": c.name,
                            "icon": c.command.icon,
                            "handler": c.command.handler,
                            "entry": c.command.entry,
                            "presentation": c.command.presentation,
                            "suggest": c.command.suggest,
                            "matches": c.matches,
                        })
                    })
                    .collect();
                Ok(json!(items))
            }
            "commands.removeDynamic" => {
                let code = bridge::string(&request.params, "code")?;
                let state = app.state::<AppState>();
                let mut installed = state
                    .plugins
                    .installed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let removed = if let Some(plugin) = installed.get_mut(&session.plugin_id) {
                    let target_id = format!("{}:dynamic:{code}", session.plugin_id);
                    let before = plugin.commands.len();
                    plugin.commands.retain(|c| c.id != target_id);
                    plugin.commands.len() != before
                } else {
                    false
                };
                drop(installed);
                if removed {
                    let _ = app.emit("plugins:changed", ());
                }
                Ok(json!(removed))
            }
            "commands.dispatch" => {
                let p: DispatchParams = serde_json::from_value(request.params.clone())
                    .map_err(|_| HostError::new("INVALID_ARGUMENT", "调度参数无效"))?;
                let parent = command_calls::Parent {
                    session: session.id.clone(),
                    invocation: request
                        .invocation_id
                        .clone()
                        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "缺少调用身份"))?,
                    request: request.request_id.clone(),
                };
                let current = command_calls::check_parent(app, &parent)?;
                let caller_plugin = super::installed(app, &session.plugin_id)?;
                let command_id = if let Some(id) = p.target["commandId"].as_str() {
                    id.to_owned()
                } else if let Some(keyword) = p.target["keyword"].as_str() {
                    let plugin_filter = p.target["pluginId"].as_str();
                    let allowed: std::collections::HashSet<&str> = caller_plugin.scopes["commands"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect();
                    let state = app.state::<AppState>();
                    let installed = state
                        .plugins
                        .installed
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let matched = installed
                        .values()
                        .filter(|plug| {
                            plug.enabled
                                && plug.compatible
                                && plugin_filter.is_none_or(|pid| pid == plug.package.manifest.id)
                        })
                        .flat_map(|plug| plug.commands.iter())
                        .filter(|cmd| allowed.contains(cmd.id.as_str()))
                        .find(|cmd| {
                            cmd.name.eq_ignore_ascii_case(keyword)
                                || cmd.command.code.eq_ignore_ascii_case(keyword)
                                || cmd.matches.as_ref().is_some_and(|rules| {
                                    rules.iter().any(|r| {
                                        r["type"] == "keyword"
                                            && r["value"]
                                                .as_str()
                                                .is_some_and(|v| v.eq_ignore_ascii_case(keyword))
                                    })
                                })
                        })
                        .map(|cmd| cmd.id.clone());
                    matched.ok_or_else(|| {
                        HostError::new("NOT_FOUND", format!("未找到匹配指令：{keyword}"))
                    })?
                } else {
                    return Err(HostError::new(
                        "INVALID_ARGUMENT",
                        "target 须提供 commandId 或 keyword",
                    ));
                };

                command_calls::target_scope(&caller_plugin.scopes, &command_id)?;
                let (_, target) = super::command(app, &command_id)?;
                command_calls::validate_target(&target, false)?;
                let mut chain = current.call_chain.clone();
                if chain.contains(&target.id) {
                    return Err(HostError::new("INVALID_CONTEXT", "指令调用链不允许循环"));
                }
                if chain.len() >= 8 {
                    return Err(HostError::new("QUOTA_EXCEEDED", "指令调用链最多 8 级"));
                }
                chain.push(target.id.clone());
                let run_request = RunRequest {
                    command_id: target.id.clone(),
                    query: p.call.query,
                    input: p.call.input,
                    args: p.call.args,
                };
                sessions::start_from(
                    app,
                    run_request,
                    "plugin",
                    Some(command_calls::Origin {
                        parent,
                        chain,
                        wait_result: false,
                    }),
                )
                .await
            }
            "commands.getShortcut" => {
                let command_id = bridge::string(&request.params, "commandId")?;
                let prefix = format!("{}:", session.plugin_id);
                if !command_id.starts_with(&prefix) {
                    return Err(HostError::new(
                        "PERMISSION_DENIED",
                        "仅允许查询当前插件自身指令的快捷键",
                    ));
                }
                let state = app.state::<AppState>();
                let settings = state.settings.lock().unwrap_or_else(|e| e.into_inner());
                let shortcut = settings
                    .value
                    .quick_actions
                    .iter()
                    .find(|qa| qa.enabled && qa.command_id.as_deref() == Some(command_id))
                    .map(|qa| qa.accelerator.clone());
                Ok(json!(shortcut))
            }
            "commands.openShortcutSettings" => {
                let _command_id = request.params["commandId"].as_str();
                crate::window::show_settings(app)?;
                let _ = app.emit("nav:settings-section", "shortcuts");
                Ok(Value::Null)
            }
            "search.respond" => {
                let query_id = bridge::string(&request.params, "queryId")?;
                let suggestions = request.params["suggestions"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let state = app.state::<AppState>();
                let mut pending = state
                    .plugins
                    .search
                    .pending_queries
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if pending
                    .get(query_id)
                    .is_some_and(|(owner, _)| owner != &session.id)
                {
                    return Err(HostError::new(
                        "PERMISSION_DENIED",
                        "该搜索请求不属于当前会话",
                    ));
                }
                if let Some((_, tx)) = pending.remove(query_id) {
                    let _ = tx.send(suggestions);
                }
                Ok(Value::Null)
            }
            "search.selectResult" => {
                let select_id = bridge::string(&request.params, "selectId")?;
                let enter = request.params["enter"].as_bool().unwrap_or(true);
                let state = app.state::<AppState>();
                let mut pending = state
                    .plugins
                    .search
                    .pending_selects
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if pending
                    .get(select_id)
                    .is_some_and(|(owner, _)| owner != &session.id)
                {
                    return Err(HostError::new(
                        "PERMISSION_DENIED",
                        "该选择回调不属于当前会话",
                    ));
                }
                if let Some((_, tx)) = pending.remove(select_id) {
                    let _ = tx.send(enter);
                }
                Ok(Value::Null)
            }
            _ => Err(HostError::new("NOT_FOUND", "未知指令调度接口")),
        }
    })
}

/// 宿主搜索栏调用：向已开启 `suggest: true` 的活动 UI 插件会话查询实时候选。
#[tauri::command]
pub async fn search_plugin_suggestions(
    app: AppHandle,
    webview: tauri::Webview,
    command_id: String,
    query: String,
) -> HostResult<Vec<Value>> {
    super::host_only(&webview)?;
    let (_, command) = super::command(&app, &command_id)?;
    if command.command.suggest != Some(true) {
        return Ok(Vec::new());
    }
    let session = {
        let state = app.state::<AppState>();
        let sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        sessions
            .entries
            .values()
            .find(|s| s.plugin_id == command.plugin_id && s.ready && s.webview.is_some())
            .cloned()
    };
    let Some(session) = session else {
        return Ok(Vec::new());
    };
    let query_id = super::id("sq");
    let (tx, rx) = tokio::sync::oneshot::channel();
    {
        let state = app.state::<AppState>();
        state
            .plugins
            .search
            .pending_queries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(query_id.clone(), (session.id.clone(), tx));
    }
    sessions::event(
        &app,
        &session,
        "search-query",
        &json!({
            "queryId": query_id,
            "commandId": command.id,
            "commandCode": command.command.code,
            "query": query,
        }),
    );
    match tokio::time::timeout(std::time::Duration::from_millis(600), rx).await {
        Ok(Ok(items)) => Ok(items),
        _ => {
            let state = app.state::<AppState>();
            state
                .plugins
                .search
                .pending_queries
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&query_id);
            Ok(Vec::new())
        }
    }
}

/// 宿主搜索栏调用：通知插件用户选中了某条动态建议，返回是否需要进入插件页面。
#[tauri::command]
pub async fn select_plugin_suggestion(
    app: AppHandle,
    webview: tauri::Webview,
    command_id: String,
    query: String,
    suggestion: Value,
) -> HostResult<bool> {
    super::host_only(&webview)?;
    let (_, command) = super::command(&app, &command_id)?;
    let session = {
        let state = app.state::<AppState>();
        let sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        sessions
            .entries
            .values()
            .find(|s| s.plugin_id == command.plugin_id && s.ready && s.webview.is_some())
            .cloned()
    };
    let Some(session) = session else {
        return Ok(true);
    };
    let select_id = super::id("ss");
    let (tx, rx) = tokio::sync::oneshot::channel();
    {
        let state = app.state::<AppState>();
        state
            .plugins
            .search
            .pending_selects
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(select_id.clone(), (session.id.clone(), tx));
    }
    sessions::event(
        &app,
        &session,
        "search-select",
        &json!({
            "selectId": select_id,
            "commandId": command.id,
            "commandCode": command.command.code,
            "query": query,
            "suggestion": suggestion,
        }),
    );
    match tokio::time::timeout(std::time::Duration::from_millis(800), rx).await {
        Ok(Ok(enter)) => Ok(enter),
        _ => {
            let state = app.state::<AppState>();
            state
                .plugins
                .search
                .pending_selects
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&select_id);
            Ok(true)
        }
    }
}

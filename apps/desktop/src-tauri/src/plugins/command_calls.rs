use super::{
    bridge, manifest,
    sessions::{self, RunRequest, Session},
};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{future::Future, pin::Pin, time::Duration};
use tauri::{AppHandle, Manager};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parent {
    pub session: String,
    pub invocation: String,
    pub request: String,
}

#[derive(Clone)]
pub struct Origin {
    pub parent: Parent,
    pub chain: Vec<String>,
    pub wait_result: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Parameters {
    command_id: String,
    #[serde(default)]
    call: Call,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    #[serde(default)]
    query: String,
    input: Option<Value>,
    args: Option<Value>,
}

pub fn validate_scopes(manifest: &manifest::Manifest) -> HostResult<()> {
    if let Some(scopes) = manifest.scopes.get("commands") {
        let scopes = scopes
            .as_array()
            .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "commands scope 必须是数组"))?;
        if !manifest
            .permissions
            .iter()
            .any(|permission| permission == "commands:call")
            || scopes.len() > 256
            || scopes.iter().any(|scope| {
                scope
                    .as_str()
                    .is_none_or(|id| !crate::settings::is_plugin_command(id))
            })
            || scopes
                .iter()
                .enumerate()
                .any(|(index, scope)| scopes[..index].contains(scope))
        {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "commands scope 须声明授权能力并使用唯一的完整指令 ID，最多 256 项",
            ));
        }
    }
    Ok(())
}

pub(crate) fn target_scope(scopes: &Value, command: &str) -> HostResult<()> {
    if scopes["commands"]
        .as_array()
        .is_some_and(|scopes| scopes.iter().any(|scope| scope.as_str() == Some(command)))
    {
        Ok(())
    } else {
        Err(HostError::new(
            "PERMISSION_DENIED",
            "目标不在已授权指令范围内",
        ))
    }
}

pub fn validate_target(target: &super::CommandInfo, wait_result: bool) -> HostResult<()> {
    if !wait_result && target.kind != "ui" {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "commands.open 只接受 UI 指令",
        ));
    }
    if wait_result
        && (target.command.args_schema.is_none() || target.command.result_schema.is_none())
    {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "目标须声明 argsSchema 和 resultSchema",
        ));
    }
    Ok(())
}

pub fn check_parent(app: &AppHandle, parent: &Parent) -> HostResult<Session> {
    let source = sessions::get(app, &parent.session)?;
    if source.context["invocationId"].as_str() != Some(&parent.invocation)
        || source.terminal.is_some()
    {
        return Err(HostError::new("INVALID_CONTEXT", "调用方已替换或结束"));
    }
    if !super::installed(app, &source.plugin_id)?.enabled {
        return Err(HostError::new("INVALID_CONTEXT", "调用方已禁用"));
    }
    app.state::<AppState>()
        .plugins
        .calls
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .check(&parent.session, &parent.request)?;
    if let Some(parent) = &source.parent {
        check_parent(app, parent)?;
    }
    Ok(source)
}

pub fn watch_parent(app: &AppHandle, id: &str, parent: &Parent) {
    let app = app.clone();
    let id = id.to_owned();
    let parent = parent.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            if sessions::get(&app, &id)
                .map_or(true, |session| session.parent.as_ref() != Some(&parent))
            {
                return;
            }
            if check_parent(&app, &parent).is_err() {
                sessions::remove_child(&app, &id, &parent);
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    });
}

pub fn cancel_children(
    app: &AppHandle,
    session: &str,
    invocation: Option<&str>,
    request: Option<&str>,
) {
    let ids: Vec<_> = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .values()
        .filter(|child| {
            child.parent.as_ref().is_some_and(|parent| {
                parent.session == session
                    && invocation.is_none_or(|id| parent.invocation == id)
                    && request.is_none_or(|id| parent.request == id)
            })
        })
        .map(|child| (child.id.clone(), child.parent.clone().unwrap()))
        .collect();
    for (id, parent) in ids {
        sessions::remove_child(app, &id, &parent);
    }
}

struct CallGuard {
    app: AppHandle,
    parent: Parent,
    armed: bool,
}
impl Drop for CallGuard {
    fn drop(&mut self) {
        if self.armed {
            cancel_children(
                &self.app,
                &self.parent.session,
                Some(&self.parent.invocation),
                Some(&self.parent.request),
            );
        }
    }
}

pub fn execute<'a>(
    app: &'a AppHandle,
    source: &'a Session,
    request: &'a bridge::Request,
) -> Pin<Box<dyn Future<Output = HostResult<Value>> + Send + 'a>> {
    Box::pin(async move {
        let parameters: Parameters = serde_json::from_value(request.params.clone())
            .map_err(|_| HostError::new("INVALID_ARGUMENT", "指令调用参数无效"))?;
        let parent = Parent {
            session: source.id.clone(),
            invocation: request
                .invocation_id
                .clone()
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "缺少调用身份"))?,
            request: request.request_id.clone(),
        };
        let current = check_parent(app, &parent)?;
        let plugin = super::installed(app, &source.plugin_id)?;
        target_scope(&plugin.scopes, &parameters.command_id)?;
        let (_, target) = super::command(app, &parameters.command_id)?;
        let wait_result = request.method == "commands.call";
        validate_target(&target, wait_result)?;
        let mut call = parameters.call;
        if wait_result {
            let args = call.args.take().unwrap_or(Value::Null);
            manifest::validate_schema(target.command.args_schema.as_ref().unwrap(), &args)?;
            call.args = Some(args);
        }
        let mut chain = current.call_chain.clone();
        if chain.contains(&target.id) {
            return Err(HostError::new("INVALID_CONTEXT", "指令调用链不允许循环"));
        }
        if chain.len() >= 8 {
            return Err(HostError::new("QUOTA_EXCEEDED", "指令调用链最多 8 级"));
        }
        chain.push(target.id.clone());
        let origin = Origin {
            parent: parent.clone(),
            chain,
            wait_result,
        };
        let mut guard = CallGuard {
            app: app.clone(),
            parent: parent.clone(),
            armed: true,
        };
        let handle = app.clone();
        let run = RunRequest {
            command_id: parameters.command_id,
            query: call.query,
            input: call.input,
            args: call.args,
        };
        // 独立启动任务在调用方进程中断后仍能完成 helper 的终止与等待，不能丢弃其清理 future。
        let mut launched = tauri::async_runtime::spawn(async move {
            sessions::start_from(&handle, run, "plugin", Some(origin)).await
        });
        let deadline = tokio::time::Instant::now()
            + Duration::from_millis(request.timeout_ms.unwrap_or(30_000).min(120_000));
        let result = loop {
            tokio::select! {
                result = &mut launched => break result.map_err(|_| HostError::new("IO_ERROR", "目标启动任务失败"))?,
                _ = tokio::time::sleep(Duration::from_millis(25)) => {
                    let error = if tokio::time::Instant::now() >= deadline { Some(HostError::new("TIMEOUT", "指令调用超时")) }
                        else { check_parent(app, &parent).err() };
                    if let Some(error) = error {
                        cancel_children(app, &parent.session, Some(&parent.invocation), Some(&parent.request));
                        let _ = tokio::time::timeout(Duration::from_secs(5), &mut launched).await;
                        return Err(error);
                    }
                }
            }
        }?;
        check_parent(app, &parent)?;
        if result["type"] == "script" {
            guard.armed = false;
            return Ok(result["result"].clone());
        }
        let id = result["sessionId"]
            .as_str()
            .ok_or_else(|| HostError::new("IO_ERROR", "目标缺少会话"))?;
        let invocation = result["invocationId"]
            .as_str()
            .ok_or_else(|| HostError::new("IO_ERROR", "目标缺少调用"))?;
        if !wait_result {
            let state = app.state::<AppState>();
            let mut sessions = state
                .plugins
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(target) = sessions.entries.get_mut(id)
                && target.parent.as_ref() == Some(&parent)
            {
                target.parent = None;
            }
            guard.armed = false;
            return Ok(json!({"sessionId":id,"invocationId":invocation,"reused":result["reused"]}));
        }
        loop {
            check_parent(app, &parent)?;
            let target = sessions::get(app, id)
                .map_err(|_| HostError::new("CANCELLED", "目标页面已关闭"))?;
            if target.context["invocationId"].as_str() != Some(invocation)
                || target.parent.as_ref() != Some(&parent)
            {
                return Err(HostError::new("INVALID_CONTEXT", "目标调用已被替换"));
            }
            if let Some(terminal) = target.terminal {
                guard.armed = false;
                let state = app.state::<AppState>();
                if let Some(target) = state
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .entries
                    .get_mut(id)
                    && target.parent.as_ref() == Some(&parent)
                {
                    target.parent = None;
                }
                return if terminal["method"] == "commands.fail" {
                    Err(bridge::plugin_error(&terminal["payload"]["error"]))
                } else {
                    Ok(terminal["payload"]["result"].clone())
                };
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(HostError::new("TIMEOUT", "指令调用超时"));
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
}

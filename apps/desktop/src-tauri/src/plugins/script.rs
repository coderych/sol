use super::{CommandInfo, Installed};
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};

const SOURCE_LIMIT: u64 = 4 * 1024 * 1024;
const FRAME_LIMIT: usize = 256 * 1024;

pub struct Process {
    pub plugin_id: String,
    pub cancel: Option<tokio::sync::oneshot::Sender<()>>,
    pub finished: tokio::sync::watch::Receiver<bool>,
}

fn read_frame(reader: &mut impl BufRead, limit: u64) -> std::io::Result<String> {
    let mut line = String::new();
    reader.take(limit + 1).read_line(&mut line)?;
    if line.len() as u64 > limit || !line.ends_with('\n') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "协议帧超出限额或不完整",
        ));
    }
    Ok(line)
}

pub fn run_helper() -> i32 {
    match helper() {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

fn helper() -> Result<(), Box<dyn std::error::Error>> {
    let input = std::sync::Arc::new(std::sync::Mutex::new(std::io::BufReader::new(
        std::io::stdin(),
    )));
    let initial = read_frame(&mut *input.lock().unwrap(), 6 * 1024 * 1024)?;
    let initial: Value = serde_json::from_str(&initial)?;
    if initial["type"] != "init" {
        return Err("初始化帧无效".into());
    }
    let runtime = rquickjs::Runtime::new()?;
    runtime.set_memory_limit(64 * 1024 * 1024);
    runtime.set_max_stack_size(1024 * 1024);
    let context = rquickjs::Context::full(&runtime)?;
    context.with(|ctx| -> rquickjs::Result<()> {
        let reader = input.clone();
        ctx.globals().set(
            "__sol_recv",
            rquickjs::Function::new(ctx.clone(), move || {
                read_frame(&mut *reader.lock().unwrap(), 1024 * 1024)
                    .map_err(|_| rquickjs::Error::Unknown)
            })?,
        )?;
        ctx.globals().set(
            "__sol_send",
            rquickjs::Function::new(ctx.clone(), |line: String| -> rquickjs::Result<()> {
                if line.len() > FRAME_LIMIT || line.contains('\n') {
                    return Err(rquickjs::Error::Unknown);
                }
                let mut output = std::io::stdout().lock();
                writeln!(output, "{line}")
                    .and_then(|_| output.flush())
                    .map_err(|_| rquickjs::Error::Unknown)
            })?,
        )?;
        ctx.globals().set(
            "__sol_now",
            rquickjs::Function::new(ctx.clone(), || super::now() as f64)?,
        )?;
        let reader = input.clone();
        let binary_ctx = ctx.clone();
        ctx.globals().set(
            "__sol_recv_bytes",
            rquickjs::Function::new(ctx.clone(), move |length: usize| {
                if length > super::assets::READ_LIMIT {
                    return Err(rquickjs::Error::Unknown);
                }
                let mut bytes = vec![0; length];
                reader
                    .lock()
                    .unwrap()
                    .read_exact(&mut bytes)
                    .map_err(|_| rquickjs::Error::Unknown)?;
                rquickjs::ArrayBuffer::new(binary_ctx.clone(), bytes)
            })?,
        )?;
        ctx.globals().set(
            "__sol_send_bytes",
            rquickjs::Function::new(
                ctx.clone(),
                |bytes: rquickjs::TypedArray<u8>| -> rquickjs::Result<()> {
                    // 不执行 JS 或调用 QuickJS；此同步写入期间 ArrayBuffer 不会被分离。
                    let bytes = unsafe { bytes.as_bytes() }.ok_or(rquickjs::Error::Unknown)?;
                    if bytes.len() > super::assets::READ_LIMIT {
                        return Err(rquickjs::Error::Unknown);
                    }
                    let mut output = std::io::stdout().lock();
                    output
                        .write_all(bytes)
                        .and_then(|_| output.flush())
                        .map_err(|_| rquickjs::Error::Unknown)
                },
            )?,
        )?;
        ctx.eval::<(), _>(include_str!("script-shim.js"))?;
        ctx.eval::<(), _>(initial["source"].as_str().ok_or(rquickjs::Error::Unknown)?)?;
        Ok(())
    })?;
    while runtime.is_job_pending() {
        runtime
            .execute_pending_job()
            .map_err(|_| "入口 Promise 失败")?;
    }
    let invoke = read_frame(&mut *input.lock().unwrap(), 1024 * 1024)?;
    let invoke: Value = serde_json::from_str(&invoke)?;
    if invoke["type"] != "invoke" {
        return Err("调用帧无效".into());
    }
    context.with(|ctx| {
        ctx.eval::<(), _>(format!(
            "__SOL_DELIVER__({});",
            json!({"type":"invoke","payload":invoke["payload"]})
        ))
    })?;
    let mut idle_polls: u32 = 0;
    loop {
        let mut progressed = false;
        while runtime.is_job_pending() {
            progressed = true;
            runtime
                .execute_pending_job()
                .map_err(|_| "handler Promise 失败")?;
        }
        let done = context.with(|ctx| -> rquickjs::Result<bool> {
            ctx.eval::<(), _>("__SOL_TICK__();")?;
            ctx.globals().get("__SOL_DONE__")
        })?;
        if done {
            break;
        }
        if progressed {
            idle_polls = 0;
        } else {
            idle_polls = idle_polls.saturating_add(1);
        }
        let sleep_ms = if idle_polls < 10 { 1 } else { 5 };
        std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
    }
    Ok(())
}

async fn send(
    stdin: &mut tokio::process::ChildStdin,
    frame: &Value,
    deadline: tokio::time::Instant,
) -> HostResult<()> {
    let mut bytes =
        serde_json::to_vec(frame).map_err(|_| HostError::new("INVALID_ARGUMENT", "协议帧无效"))?;
    bytes.push(b'\n');
    tokio::time::timeout_at(deadline, stdin.write_all(&bytes))
        .await
        .map_err(|_| HostError::new("TIMEOUT", "helper 未在时限内读取输入"))?
        .map_err(|_| HostError::new("IO_ERROR", "插件进程连接已关闭"))
}

pub async fn run(
    app: &AppHandle,
    plugin: &Installed,
    command: &CommandInfo,
    session: &super::sessions::Session,
    cancelled: tokio::sync::oneshot::Receiver<()>,
) -> HostResult<Value> {
    {
        static LIMIT: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
        let _permit = LIMIT
            .get_or_init(|| tokio::sync::Semaphore::new(8))
            .try_acquire()
            .map_err(|_| HostError::new("QUOTA_EXCEEDED", "并发 script 调用达到上限"))?;
        let path = super::manifest::resolve(
            &plugin.package.root,
            command.command.runtime.as_deref().unwrap_or_default(),
        )?;
        let mut source = String::new();
        std::fs::File::open(path)
            .and_then(|file| file.take(SOURCE_LIMIT + 1).read_to_string(&mut source))
            .map_err(|_| HostError::new("IO_ERROR", "script bundle 无法读取"))?;
        if source.len() as u64 > SOURCE_LIMIT {
            return Err(HostError::new("QUOTA_EXCEEDED", "script bundle 超过 4 MiB"));
        }
        let mut process = tokio::process::Command::new(
            std::env::current_exe()
                .map_err(|_| HostError::new("IO_ERROR", "宿主程序位置不可用"))?,
        );
        process
            .arg("--sol-script-host")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        process.creation_flags(0x08000000);
        let mut child = process
            .spawn()
            .map_err(|_| HostError::new("IO_ERROR", "无法创建插件 helper"))?;
        let result = async {
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| HostError::new("IO_ERROR", "helper 输入不可用"))?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| HostError::new("IO_ERROR", "helper 输出不可用"))?;
            let mut reader = tokio::io::BufReader::new(stdout);
            let mut ready = false;
            let mut deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
            send(
                &mut stdin,
                &json!({"type":"init", "source":source}),
                deadline,
            )
            .await?;
            let mut frames = 0;
            loop {
                let mut line = Vec::new();
                tokio::time::timeout_at(
                    deadline,
                    (&mut reader)
                        .take((FRAME_LIMIT + 1) as u64)
                        .read_until(b'\n', &mut line),
                )
                .await
                .map_err(|_| {
                    HostError::new(
                        "TIMEOUT",
                        if ready {
                            "script 执行超时"
                        } else {
                            "script 握手超时"
                        },
                    )
                })?
                .map_err(|_| HostError::new("IO_ERROR", "helper 输出无效"))?;
                if line.is_empty() {
                    return Err(HostError::new("IO_ERROR", "插件进程异常退出"));
                }
                frames += 1;
                if line.len() > FRAME_LIMIT || frames > 1000 {
                    return Err(HostError::new("QUOTA_EXCEEDED", "helper 输出超过限额"));
                }
                if line.last() != Some(&b'\n') {
                    return Err(HostError::new("IO_ERROR", "helper 协议帧不完整"));
                }
                let frame: Value = serde_json::from_slice(&line)
                    .map_err(|_| HostError::new("IO_ERROR", "helper 协议帧无效"))?;
                match frame["type"].as_str() {
                    Some("ready") => {
                        if ready
                            || !frame["request"]["params"]["handlers"]
                                .as_array()
                                .is_some_and(|handlers| {
                                    handlers.iter().any(|handler| {
                                        handler.as_str() == command.command.handler.as_deref()
                                    })
                                })
                        {
                            return Err(HostError::new(
                                "INVALID_CONTEXT",
                                "script ready 与清单不一致",
                            ));
                        }
                        ready = true;
                        if let Some(current) = app
                            .state::<AppState>()
                            .plugins
                            .sessions
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .entries
                            .get_mut(&session.id)
                        {
                            current.ready = true;
                        }
                        send(&mut stdin, &json!({"type":"bridge-result", "response":{"requestId":frame["request"]["requestId"],"ok":true,"result":null}}), deadline).await?;
                        send(&mut stdin, &json!({"type":"invoke", "payload":{"handler":command.command.handler,"context":session.context}}), deadline).await?;
                        deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
                    }
                    Some("bridge") if ready => {
                        let request: super::bridge::Request =
                            serde_json::from_value(frame["request"].clone())
                                .map_err(|_| HostError::new("INVALID_ARGUMENT", "桥参数无效"))?;
                        let response = tokio::time::timeout_at(
                            deadline,
                            super::bridge::dispatch(app, &session.id, request),
                        )
                        .await
                        .map_err(|_| HostError::new("TIMEOUT", "script 执行超时"))?;
                        send(
                            &mut stdin,
                            &json!({"type":"bridge-result","response":response}),
                            deadline,
                        )
                        .await?;
                    }
                    Some("binary") if ready => {
                        let request: super::bridge::Request =
                            serde_json::from_value(frame["request"].clone()).map_err(|_| {
                                HostError::new("INVALID_ARGUMENT", "二进制桥参数无效")
                            })?;
                        let size = frame["byteLength"]
                            .as_u64()
                            .filter(|size| *size <= super::assets::READ_LIMIT as u64)
                            .ok_or_else(|| HostError::new("QUOTA_EXCEEDED", "二进制帧超过限额"))?
                            as usize;
                        let mut bytes = vec![0; size];
                        tokio::time::timeout_at(deadline, reader.read_exact(&mut bytes))
                            .await
                            .map_err(|_| HostError::new("TIMEOUT", "二进制帧读取超时"))?
                            .map_err(|_| HostError::new("IO_ERROR", "二进制帧不完整"))?;
                        match super::assets::binary(app, &session.id, &request, &bytes) {
                            Ok(result)
                                if matches!(
                                    request.method.as_str(),
                                    "assets.read" | "files.readBinary"
                                ) =>
                            {
                                send(&mut stdin, &json!({"type":"binary-result","byteLength":result.len(),"response":{"requestId":request.request_id,"ok":true}}), deadline).await?;
                                tokio::time::timeout_at(deadline, stdin.write_all(&result))
                                    .await
                                    .map_err(|_| HostError::new("TIMEOUT", "二进制帧发送超时"))?
                                    .map_err(|_| HostError::new("IO_ERROR", "helper 已关闭"))?;
                            }
                            result => {
                                let response = match result {
                                    Ok(bytes) => {
                                        json!({"requestId":request.request_id,"ok":true,"result":serde_json::from_slice::<Value>(&bytes).map_err(|_| HostError::new("IO_ERROR", "资产响应无效"))?})
                                    }
                                    Err(error) => {
                                        json!({"requestId":request.request_id,"ok":false,"error":{"code":error.code,"message":error.message}})
                                    }
                                };
                                send(
                                    &mut stdin,
                                    &json!({"type":"binary-result","response":response}),
                                    deadline,
                                )
                                .await?;
                            }
                        }
                    }
                    Some("complete")
                        if ready && frame["invocationId"] == session.context["invocationId"] =>
                    {
                        let result =
                            super::bridge::completion_result(&json!({"result":frame["result"]}))?;
                        if let Some(schema) = &command.command.result_schema {
                            super::manifest::validate_schema(schema, &result["data"])?;
                        }
                        return Ok(result);
                    }
                    Some("error")
                        if ready && frame["invocationId"] == session.context["invocationId"] =>
                    {
                        return Err(super::bridge::plugin_error(&frame["error"]));
                    }
                    _ => return Err(HostError::new("INVALID_CONTEXT", "helper 帧不符合当前调用")),
                }
            }
        };
        let outcome = tokio::select! { result = result => result, _ = cancelled => Err(HostError::new("CANCELLED", "script 调用已取消")) };
        let _ = child.kill().await;
        child
            .wait()
            .await
            .map_err(|_| HostError::new("IO_ERROR", "无法确认 helper 已退出"))?;
        outcome
    }
}

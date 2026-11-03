use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use rquickjs::{Context, Function, Runtime};
use serde_json::{Value, json};

const SHIM: &str = include_str!("script_shim.js");

fn control_inbox() -> &'static Mutex<VecDeque<String>> {
    static INBOX: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
    INBOX.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn read_stdin_line() -> Option<String> {
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line).ok()?;
    if read == 0 {
        return None;
    }
    Some(line.trim_end_matches(['\r', '\n']).to_string())
}

fn is_control_frame(value: &Value) -> bool {
    matches!(
        value.get("type").and_then(Value::as_str),
        Some("invoke" | "shutdown")
    )
}

fn read_frame() -> Option<Value> {
    let line = read_stdin_line()?;
    serde_json::from_str(&line).ok()
}

fn next_control_frame() -> Option<Value> {
    loop {
        if let Some(line) = control_inbox()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pop_front()
        {
            return serde_json::from_str(&line).ok();
        }
        let line = read_stdin_line()?;
        let value = serde_json::from_str::<Value>(&line).ok()?;
        if is_control_frame(&value) {
            return Some(value);
        }
    }
}

fn sol_recv() -> String {
    loop {
        let line = match read_stdin_line() {
            Some(line) => line,
            None => return String::new(),
        };
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            return line;
        };
        if is_control_frame(&value) {
            control_inbox()
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push_back(line);
            continue;
        }
        return line;
    }
}

fn sol_send(frame: String) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{frame}");
    let _ = stdout.flush();
}

fn sol_log(level: String, message: String) {
    let level = match level.as_str() {
        "error" | "warn" | "debug" => level,
        _ => "info".into(),
    };
    let message: String = message.chars().take(2000).collect();
    sol_send(json!({ "type": "log", "level": level, "message": message }).to_string());
}

fn send_error(code: &str, message: impl Into<String>) {
    sol_send(
        json!({
            "type": "error",
            "error": { "code": code, "message": message.into() }
        })
        .to_string(),
    );
}

struct Init {
    plugin_dir: PathBuf,
    entry: PathBuf,
}

fn parse_init(frame: &Value) -> Result<Init, String> {
    let plugin_dir = frame
        .get("pluginDir")
        .and_then(Value::as_str)
        .ok_or_else(|| "init 缺少 pluginDir".to_string())?;
    let entry = frame
        .get("entry")
        .and_then(Value::as_str)
        .ok_or_else(|| "init 缺少 entry".to_string())?;
    let plugin_dir =
        std::fs::canonicalize(plugin_dir).map_err(|error| format!("插件目录无效：{error}"))?;
    let entry = std::fs::canonicalize(entry).map_err(|error| format!("脚本入口无效：{error}"))?;
    if !entry.starts_with(&plugin_dir) {
        return Err("脚本入口越出插件目录".into());
    }
    if !entry.is_file() {
        return Err("脚本入口必须是文件".into());
    }
    Ok(Init { plugin_dir, entry })
}

fn load_source(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("无法读取脚本入口：{error}"))
}

fn eval(ctx: &rquickjs::Ctx<'_>, source: &str) -> rquickjs::Result<()> {
    ctx.eval::<(), _>(source)
}

fn pump(ctx: &rquickjs::Ctx<'_>) -> rquickjs::Result<()> {
    while ctx.execute_pending_job() {}
    Ok(())
}

/// 以隐藏参数启动的脚本 helper：读取 init、加载单文件 bundle、执行一次 handler。
pub fn run_script_runtime() -> i32 {
    let Some(init_frame) = read_frame() else {
        send_error("INVALID_CONTEXT", "脚本运行时未收到初始化帧");
        return 2;
    };
    let init = match parse_init(&init_frame) {
        Ok(init) => init,
        Err(message) => {
            send_error("INVALID_CONTEXT", message);
            return 2;
        }
    };
    let source = match load_source(&init.entry) {
        Ok(source) => source,
        Err(message) => {
            send_error("IO_ERROR", message);
            return 2;
        }
    };
    let _ = init.plugin_dir;

    let runtime = match Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            send_error("INVALID_CONTEXT", format!("无法创建 JS 运行时：{error}"));
            return 2;
        }
    };
    let context = match Context::full(&runtime) {
        Ok(context) => context,
        Err(error) => {
            send_error("INVALID_CONTEXT", format!("无法创建 JS 上下文：{error}"));
            return 2;
        }
    };

    let initialized = context.with(|ctx| -> rquickjs::Result<()> {
        let globals = ctx.globals();
        globals.set(
            "__sol_send",
            Function::new(ctx.clone(), move |frame: String| sol_send(frame))?,
        )?;
        globals.set("__sol_recv", Function::new(ctx.clone(), sol_recv)?)?;
        globals.set(
            "__sol_log",
            Function::new(ctx.clone(), |level: String, message: String| {
                sol_log(level, message)
            })?,
        )?;
        globals.set(
            "__sol_now",
            Function::new(ctx.clone(), || {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_millis() as f64)
                    .unwrap_or(0.0)
            })?,
        )?;
        eval(&ctx, SHIM)?;
        eval(&ctx, &source)?;
        pump(&ctx)
    });

    if let Err(error) = initialized {
        send_error("INVALID_CONTEXT", format!("脚本加载失败：{error}"));
        return 2;
    }

    let Some(invoke) = next_control_frame() else {
        return 0;
    };
    if invoke.get("type").and_then(Value::as_str) == Some("shutdown") {
        return 0;
    }
    let context_json = invoke
        .get("context")
        .cloned()
        .unwrap_or(Value::Null)
        .to_string();

    let outcome = context.with(|ctx| -> rquickjs::Result<String> {
        let run: Function = ctx.globals().get("__SOL_SCRIPT_RUN__")?;
        run.call::<_, ()>((context_json,))?;
        pump(&ctx)?;
        ctx.globals()
            .get::<_, String>("__SOL_SCRIPT_STATE__")
            .or(Ok("error".into()))
    });

    match outcome {
        Ok(state) if state == "done" => 0,
        Ok(_) => {
            let message = context
                .with(|ctx| ctx.globals().get::<_, String>("__SOL_SCRIPT_ERROR__"))
                .unwrap_or_else(|_| "插件执行失败".into());
            send_error("INVALID_CONTEXT", message);
            1
        }
        Err(error) => {
            send_error("INVALID_CONTEXT", format!("插件执行失败：{error}"));
            1
        }
    }
}

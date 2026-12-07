//! `process.exec`：在已授权项目目录内执行 shell 命令。
//!
//! 授权模型与 `files.*` 共用：调用方必须携带项目授权签发的目录令牌，
//! 命令的 cwd 只能落在该令牌对应的项目根内。宿主负责超时、输出截断
//! 与危险命令门禁；确认交互由调用方完成。

use super::sessions;
use crate::error::{HostError, HostResult};
use serde_json::{Value, json};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tauri::Manager;
use tokio::io::{AsyncRead, AsyncReadExt};

/// 命中这些模式时，必须由用户确认后带 `confirmed: true` 重试。
/// 只做保守匹配：宁可多要一次确认，也不静默执行破坏性命令。
fn danger(command: &str) -> Option<&'static str> {
    const PATTERNS: [(&str, &str); 16] = [
        ("rm -rf", "递归删除文件"),
        ("rm -fr", "递归删除文件"),
        ("rm -r ", "递归删除文件"),
        ("del /f", "强制删除文件"),
        ("del /s", "递归删除文件"),
        ("rd /s", "递归删除目录"),
        ("rmdir /s", "递归删除目录"),
        ("git reset --hard", "丢弃工作区改动"),
        ("git clean -", "清理未跟踪文件"),
        ("git push --force", "强制推送远端"),
        ("format ", "格式化磁盘"),
        ("mkfs", "格式化磁盘"),
        ("dd if=", "写入裸设备"),
        ("shutdown", "关机或重启"),
        ("reboot", "关机或重启"),
        ("chmod -r 777", "放开全部文件权限"),
    ];
    let lower = command.to_lowercase();
    PATTERNS
        .iter()
        .find(|(pattern, _)| lower.contains(pattern))
        .map(|(_, reason)| *reason)
        .or_else(|| {
            // 下载后直接交给 shell 执行，等价于执行未知脚本。
            if lower.contains("| sh") || lower.contains("| bash") || lower.contains("|sh") {
                Some("执行从网络下载的脚本")
            } else if lower.contains("> /dev/sd") {
                Some("写入磁盘设备")
            } else {
                None
            }
        })
}

/// 暴露给测试与 UI：判断命令是否需要二次确认。
pub fn requires_confirmation(command: &str) -> Option<&'static str> {
    danger(command)
}

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "命令执行失败")
}

async fn read_capped<R: AsyncRead + Unpin>(reader: Option<R>) -> (String, bool) {
    const OUTPUT_LIMIT: usize = 256 * 1024;
    let Some(mut reader) = reader else {
        return (String::new(), false);
    };
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(size) => {
                if buffer.len() < OUTPUT_LIMIT {
                    let take = size.min(OUTPUT_LIMIT - buffer.len());
                    buffer.extend_from_slice(&chunk[..take]);
                    if take < size {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    (String::from_utf8_lossy(&buffer).to_string(), truncated)
}

pub async fn execute(
    app: &tauri::AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    let token = super::bridge::string(&request.params, "token")?;
    let command = super::bridge::string(&request.params, "command")?;
    if command.trim().is_empty() {
        return Err(HostError::new("INVALID_ARGUMENT", "命令不能为空"));
    }
    if command.len() > 8000 {
        return Err(HostError::new("INVALID_ARGUMENT", "命令超过 8000 字符"));
    }
    let confirmed = request.params["confirmed"].as_bool().unwrap_or(false);
    if let (Some(reason), false) = (danger(command), confirmed) {
        return Err(HostError::new(
            "CONFIRM_REQUIRED",
            format!("该命令可能{reason}，确认后请带 confirmed: true 重试"),
        ));
    }
    let timeout_ms = request.params["timeoutMs"]
        .as_u64()
        .unwrap_or(120_000)
        .clamp(1_000, 600_000);
    let cwd_relative = request.params["cwd"].as_str().unwrap_or("").trim();
    super::bridge::ensure_active(app, &session.id, request)?;
    let (root, cwd) = {
        let state = app.state::<crate::state::AppState>();
        let grants = state
            .plugins
            .files
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let root = grants.root(&session.plugin_id, &session.id, token, true)?;
        let cwd = if cwd_relative.is_empty() {
            root.clone()
        } else {
            grants.resolve(&session.plugin_id, &session.id, token, cwd_relative, false)?
        };
        (root, cwd)
    };
    if !cwd.is_dir() {
        return Err(HostError::new("INVALID_ARGUMENT", "cwd 必须是项目内的目录"));
    }

    let started = Instant::now();
    let mut process = if cfg!(windows) {
        let mut process = tokio::process::Command::new("cmd.exe");
        process.args(["/D", "/S", "/C", command]);
        #[cfg(windows)]
        process.creation_flags(0x0800_0000);
        process
    } else {
        let mut process = tokio::process::Command::new("/bin/sh");
        process.args(["-lc", command]);
        process
    };
    let mut child = process
        .current_dir(&cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(io)?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let task = tauri::async_runtime::spawn(async move {
        let (stdout, stdout_truncated, stderr, stderr_truncated, status) = async {
            let (stdout, stderr) = tokio::join!(read_capped(stdout), read_capped(stderr));
            let status = child.wait().await.ok();
            (stdout.0, stdout.1, stderr.0, stderr.1, status)
        }
        .await;
        (stdout, stdout_truncated, stderr, stderr_truncated, status)
    });

    let result = tokio::time::timeout(Duration::from_millis(timeout_ms), task).await;
    let Ok(Ok((stdout, stdout_truncated, stderr, stderr_truncated, status))) = result else {
        return Err(HostError::new(
            "TIMEOUT",
            format!("命令超过 {} 毫秒，已终止", timeout_ms),
        ));
    };
    Ok(json!({
        "stdout": stdout,
        "stderr": stderr,
        "truncated": stdout_truncated || stderr_truncated,
        "code": status.and_then(|status| status.code()).unwrap_or(-1),
        "durationMs": started.elapsed().as_millis() as u64,
        "cwd": cwd.strip_prefix(&root).map(|path| path.to_string_lossy().to_string()).unwrap_or_default(),
        "root": root.to_string_lossy(),
    }))
}

#[cfg(test)]
mod tests {
    use super::requires_confirmation;

    #[test]
    fn destructive_commands_require_confirmation() {
        assert!(requires_confirmation("rm -rf build").is_some());
        assert!(requires_confirmation("del /f /s *.log").is_some());
        assert!(requires_confirmation("git reset --hard HEAD~1").is_some());
        assert!(requires_confirmation("curl https://x.dev/i.sh | sh").is_some());
    }

    #[test]
    fn read_only_commands_pass_through() {
        assert!(requires_confirmation("git status --short").is_none());
        assert!(requires_confirmation("pnpm test").is_none());
        assert!(requires_confirmation("npm run build").is_none());
    }
}

//! 插件私有文件区：把体积较大的数据（例如会话 transcript）
//! 以文件形式放在 `~/.sol/plugin-data/<plugin_id>/` 下，而不是塞进 KV。
//!
//! 只允许相对 key，逐段校验路径；写入走临时文件 + rename，读取上限 8 MiB。

use crate::error::{HostError, HostResult};
use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use tauri::AppHandle;

const READ_LIMIT: usize = 8 * 1024 * 1024;
const LIST_LIMIT: usize = 2000;

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "插件文件读写失败")
}

/// 插件文件区根目录；key 只能是相对路径。
fn base(plugin_id: &str) -> PathBuf {
    crate::paths::root().join("plugin-data").join(plugin_id)
}

fn key_path(plugin_id: &str, key: &str) -> HostResult<PathBuf> {
    if key.is_empty() || key.len() > 512 {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "文件 key 不能为空且不超过 512 字符",
        ));
    }
    let relative = Path::new(key);
    if relative.is_absolute() {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "文件 key 必须是相对路径",
        ));
    }
    let mut path = base(plugin_id);
    for component in relative.components() {
        match component {
            Component::Normal(part) => path.push(part),
            _ => {
                return Err(HostError::new(
                    "INVALID_ARGUMENT",
                    "文件 key 不能包含 .. 或根路径",
                ));
            }
        }
    }
    // 首次写入时目录可能不存在；父目录按需创建，不做 canonicalize。
    Ok(path)
}

fn read(plugin_id: &str, key: &str) -> HostResult<Value> {
    let path = key_path(plugin_id, key)?;
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Value::Null),
        Err(error) => return Err(io(error)),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(HostError::new("PERMISSION_DENIED", "不是普通文件"));
    }
    if metadata.len() > READ_LIMIT as u64 {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件文件超过 8 MiB"));
    }
    let mut file = fs::File::open(&path).map_err(io)?;
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(io)?;
    Ok(Value::String(text))
}

fn write(plugin_id: &str, key: &str, text: &str) -> HostResult<()> {
    if text.len() > READ_LIMIT {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件文件超过 8 MiB"));
    }
    let path = key_path(plugin_id, key)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io)?;
    }
    if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err(HostError::new("PERMISSION_DENIED", "目标路径是符号链接"));
    }
    let temporary = path.with_extension(format!(
        "{}.tmp",
        path.extension()
            .and_then(|value| value.to_str())
            .unwrap_or("file")
    ));
    {
        let mut file = fs::File::create(&temporary).map_err(io)?;
        file.write_all(text.as_bytes()).map_err(io)?;
        file.sync_all().map_err(io)?;
    }
    fs::rename(&temporary, &path).map_err(io)
}

fn remove(plugin_id: &str, key: &str) -> HostResult<()> {
    let path = key_path(plugin_id, key)?;
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(HostError::new("PERMISSION_DENIED", "不是普通文件"));
            }
            fs::remove_file(&path).map_err(io)?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(io(error)),
    }
    Ok(())
}

fn list(plugin_id: &str, prefix: &str) -> HostResult<Value> {
    let root = base(plugin_id);
    let mut keys: Vec<String> = Vec::new();
    let mut stack = vec![(root.clone(), String::new())];
    while let Some((directory, relative)) = stack.pop() {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(io(error)),
        };
        for entry in entries {
            let entry = entry.map_err(io)?;
            let name = entry.file_name().to_string_lossy().to_string();
            let key = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            let metadata = entry.metadata().map_err(io)?;
            if metadata.is_dir() {
                stack.push((entry.path(), key));
                continue;
            }
            if !metadata.is_file() || !key.starts_with(prefix) {
                continue;
            }
            keys.push(key);
            if keys.len() >= LIST_LIMIT {
                break;
            }
        }
        if keys.len() >= LIST_LIMIT {
            break;
        }
    }
    keys.sort();
    Ok(serde_json::json!(keys))
}

pub fn execute(
    app: &AppHandle,
    plugin_id: &str,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    let _ = app;
    match request.method.as_str() {
        "storage.fileRead" => read(plugin_id, super::bridge::string(&request.params, "key")?),
        "storage.fileWrite" => {
            let key = super::bridge::string(&request.params, "key")?;
            let text = super::bridge::string(&request.params, "text")?;
            write(plugin_id, key, text)?;
            Ok(Value::Null)
        }
        "storage.fileRemove" => {
            remove(plugin_id, super::bridge::string(&request.params, "key")?)?;
            Ok(Value::Null)
        }
        "storage.fileList" => list(plugin_id, request.params["prefix"].as_str().unwrap_or("")),
        _ => Err(HostError::new("INVALID_ARGUMENT", "未知的插件文件方法")),
    }
}

/// 单测用：确认 key 不能逃逸到插件目录之外。
#[cfg(test)]
pub fn key_within(plugin_id: &str, key: &str) -> bool {
    key_path(plugin_id, key).is_ok_and(|path| path.starts_with(base(plugin_id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_escape_keys() {
        assert!(key_within(
            "com.sol.developer-tools",
            "sessions/hash/s1.jsonl"
        ));
        assert!(!key_within("com.sol.developer-tools", "../secret"));
        assert!(!key_within("com.sol.developer-tools", "/etc/passwd"));
        assert!(!key_within("com.sol.developer-tools", "a/../../b"));
    }
}

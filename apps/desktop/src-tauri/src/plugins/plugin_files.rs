//! 插件私有文件区：把体积较大的数据（例如会话 transcript）
//! 以文件形式放在 `~/.sol/data/files/<plugin_id>/` 下，而不是塞进 KV。
//!
//! 只允许相对 key，逐段校验路径；写入走临时文件 + rename，读取上限 8 MiB。

use crate::error::{HostError, HostResult};
use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use tauri::AppHandle;

const READ_LIMIT: usize = 8 * 1024 * 1024;
const TOTAL_QUOTA: u64 = 64 * 1024 * 1024;
const FILE_COUNT_LIMIT: usize = 500;
const LIST_LIMIT: usize = 2000;

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "插件文件读写失败")
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn is_temp_file_name(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(".tmp")
}

fn validate_scope(scope: Option<&str>) -> HostResult<&'static str> {
    match scope {
        None | Some("global") => Ok("global"),
        Some("device") => Ok("device"),
        Some("local") => Ok("local"),
        Some(_) => Err(HostError::new(
            "INVALID_ARGUMENT",
            "文件存储作用域必须是 global、device 或 local",
        )),
    }
}

pub(crate) fn base_dir_for_scope(root: &Path, scope: &str) -> PathBuf {
    match scope {
        "device" => crate::paths::plugin_device_data_dir(root),
        "local" => crate::paths::plugin_local_data_dir(root),
        _ => crate::paths::plugin_data_dir(root),
    }
}

/// 插件文件区根目录；key 只能是相对路径。
fn base(plugin_id: &str, scope: &str) -> PathBuf {
    base_dir_for_scope(&crate::paths::root(), scope).join(plugin_id)
}

fn check_no_symlink_ancestors(root: &Path, path: &Path) -> HostResult<()> {
    let mut current = root.to_path_buf();
    if let Ok(meta) = fs::symlink_metadata(&current)
        && is_link(&meta)
    {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "插件文件目录不允许链接",
        ));
    }
    if let Ok(rel) = path.strip_prefix(root) {
        for component in rel.components() {
            current.push(component);
            match fs::symlink_metadata(&current) {
                Ok(meta) if is_link(&meta) => {
                    return Err(HostError::new(
                        "PERMISSION_DENIED",
                        "插件文件路径不允许链接",
                    ));
                }
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
                Err(err) => return Err(io(err)),
            }
        }
    }
    Ok(())
}

fn measure_usage(root: &Path, exclude: Option<&Path>) -> HostResult<(u64, usize)> {
    let mut total_bytes = 0u64;
    let mut file_count = 0usize;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(io(err)),
        };
        for entry in entries {
            let entry = entry.map_err(io)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_temp_file_name(&name) {
                continue;
            }
            let entry_path = entry.path();
            let meta = fs::symlink_metadata(&entry_path).map_err(io)?;
            if is_link(&meta) {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry_path);
            } else if meta.is_file() {
                if exclude.is_some_and(|ex| ex == entry_path) {
                    continue;
                }
                total_bytes = total_bytes.saturating_add(meta.len());
                file_count += 1;
            }
        }
    }
    Ok((total_bytes, file_count))
}

/// 卸载并清除数据时删除 `~/.sol/data/{files,device-files,local-files}/<plugin_id>/`。
pub(crate) fn remove_plugin_dir(root: &Path, plugin_id: &str) -> HostResult<()> {
    for scope in ["global", "device", "local"] {
        let dir = base_dir_for_scope(root, scope).join(plugin_id);
        match fs::symlink_metadata(&dir) {
            Ok(meta) => {
                if is_link(&meta) {
                    return Err(HostError::new(
                        "PERMISSION_DENIED",
                        "插件文件目录不允许链接",
                    ));
                }
                let base_canonical = super::files::checked(&dir)?;
                for entry in walkdir::WalkDir::new(&dir).follow_links(false) {
                    let entry = entry.map_err(io)?;
                    if !super::files::checked(entry.path())?.starts_with(&base_canonical) {
                        return Err(HostError::new(
                            "PERMISSION_DENIED",
                            "插件文件目录包含越界路径",
                        ));
                    }
                }
                fs::remove_dir_all(&dir).map_err(io)?;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(io(err)),
        }
    }
    Ok(())
}

fn key_path(plugin_id: &str, scope: &str, key: &str) -> HostResult<PathBuf> {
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
    let mut path = base(plugin_id, scope);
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

fn read(plugin_id: &str, scope: &str, key: &str) -> HostResult<Value> {
    let root = base(plugin_id, scope);
    let path = key_path(plugin_id, scope, key)?;
    check_no_symlink_ancestors(&root, &path)?;
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Value::Null),
        Err(error) => return Err(io(error)),
    };
    if is_link(&metadata) || !metadata.is_file() {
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

fn write(plugin_id: &str, scope: &str, key: &str, text: &str) -> HostResult<()> {
    if text.len() > READ_LIMIT {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件文件超过 8 MiB"));
    }
    let root = base(plugin_id, scope);
    let path = key_path(plugin_id, scope, key)?;
    check_no_symlink_ancestors(&root, &path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io)?;
        check_no_symlink_ancestors(&root, parent)?;
    }
    let existing_meta = match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if is_link(&meta) || !meta.is_file() {
                return Err(HostError::new("PERMISSION_DENIED", "目标路径不是普通文件"));
            }
            Some(meta)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(io(err)),
    };
    let (other_bytes, other_count) =
        measure_usage(&root, existing_meta.as_ref().map(|_| path.as_path()))?;
    if other_bytes.saturating_add(text.len() as u64) > TOTAL_QUOTA {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            "插件文件区总容量超过 64 MiB",
        ));
    }
    if other_count >= FILE_COUNT_LIMIT {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            "插件文件数量超过 500 个上限",
        ));
    }
    let parent = path.parent().ok_or_else(|| io("parent"))?;
    let stem = path.file_name().and_then(|v| v.to_str()).unwrap_or("file");
    let temporary = parent.join(format!(".{stem}.{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> HostResult<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(io)?;
        file.write_all(text.as_bytes()).map_err(io)?;
        file.sync_all().map_err(io)?;
        drop(file);
        fs::rename(&temporary, &path).map_err(io)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn remove(plugin_id: &str, scope: &str, key: &str) -> HostResult<()> {
    let root = base(plugin_id, scope);
    let path = key_path(plugin_id, scope, key)?;
    check_no_symlink_ancestors(&root, &path)?;
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if is_link(&metadata) || !metadata.is_file() {
                return Err(HostError::new("PERMISSION_DENIED", "不是普通文件"));
            }
            fs::remove_file(&path).map_err(io)?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(io(error)),
    }
    Ok(())
}

fn list(plugin_id: &str, scope: &str, prefix: &str) -> HostResult<Value> {
    let root = base(plugin_id, scope);
    check_no_symlink_ancestors(&root, &root)?;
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
            if is_temp_file_name(&name) {
                continue;
            }
            let key = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            let metadata = fs::symlink_metadata(entry.path()).map_err(io)?;
            if is_link(&metadata) {
                continue;
            }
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
    let scope = validate_scope(request.params["scope"].as_str())?;
    match request.method.as_str() {
        "storage.fileRead" => read(
            plugin_id,
            scope,
            super::bridge::string(&request.params, "key")?,
        ),
        "storage.fileWrite" => {
            let key = super::bridge::string(&request.params, "key")?;
            let text = super::bridge::string(&request.params, "text")?;
            write(plugin_id, scope, key, text)?;
            if scope != "local" {
                crate::workspace::notify_local_change(app);
            }
            Ok(Value::Null)
        }
        "storage.fileRemove" => {
            remove(
                plugin_id,
                scope,
                super::bridge::string(&request.params, "key")?,
            )?;
            if scope != "local" {
                crate::workspace::notify_local_change(app);
            }
            Ok(Value::Null)
        }
        "storage.fileList" => list(
            plugin_id,
            scope,
            request.params["prefix"].as_str().unwrap_or(""),
        ),
        _ => Err(HostError::new("INVALID_ARGUMENT", "未知的插件文件方法")),
    }
}

/// 单测用：确认 key 不能逃逸到插件目录之外。
#[cfg(test)]
pub fn key_within(plugin_id: &str, key: &str) -> bool {
    key_path(plugin_id, "global", key).is_ok_and(|path| path.starts_with(base(plugin_id, "global")))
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

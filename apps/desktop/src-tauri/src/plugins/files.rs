use super::manifest;
use crate::error::{HostError, HostResult};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

const TEXT_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Access {
    Read,
    ReadWrite,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub mode: String,
    #[serde(default)]
    pub multiple: bool,
    pub access: Access,
}

pub async fn select(
    app: &AppHandle,
    session: &super::sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    use tauri_plugin_dialog::DialogExt;
    if session.webview.is_none() || session.presentation == "overlay" {
        return Err(HostError::new(
            "INVALID_CONTEXT",
            "文件选择需要普通页面会话",
        ));
    }
    let selection: Selection = serde_json::from_value(request.params["options"].clone())
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "文件选择参数无效"))?;
    if !matches!(selection.mode.as_str(), "file" | "directory") {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "选择模式必须为 file 或 directory",
        ));
    }
    let owner = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "选择器所属窗口不存在"))?;
    log::info!(
        "文件选择开始：{}（{}，窗口 {}）",
        session.plugin_id,
        selection.mode,
        session.window
    );
    let _guard = super::bridge::DialogGuard::new(app, &session.window);
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let dialog = app.dialog().file().set_parent(&owner);
    let directory = selection.mode == "directory";
    match (directory, selection.multiple) {
        (true, true) => dialog.pick_folders(move |paths| {
            let _ = sender.send(paths);
        }),
        (false, true) => dialog.pick_files(move |paths| {
            let _ = sender.send(paths);
        }),
        (true, false) => dialog.pick_folder(move |path| {
            let _ = sender.send(path.map(|path| vec![path]));
        }),
        (false, false) => dialog.pick_file(move |path| {
            let _ = sender.send(path.map(|path| vec![path]));
        }),
    }
    let picked = receiver
        .await
        .map_err(|_| HostError::new("CANCELLED", "文件选择器已关闭"))?;
    let paths = picked.unwrap_or_default();
    log::info!("文件选择结束：{} 项", paths.len());
    // 用户打开对话框期间可能替换调用或禁用插件；返回后重新确认身份。
    super::bridge::ensure_active(app, &session.id, request)?;
    let current = super::sessions::get(app, &session.id)?;
    if current.context != session.context || current.terminal.is_some() {
        return Err(HostError::new(
            "INVALID_CONTEXT",
            "选择文件的调用已结束或替换",
        ));
    }
    let state = app.state::<crate::state::AppState>();
    let sessions = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if sessions
        .entries
        .get(&session.id)
        .is_none_or(|current| current.context != session.context || current.terminal.is_some())
    {
        return Err(HostError::new("INVALID_CONTEXT", "文件选择会话已改变"));
    }
    let mut grants = state
        .plugins
        .files
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut items = Vec::new();
    for path in paths {
        let path = path.into_path().map_err(io)?;
        let token = grants.grant(
            &session.plugin_id,
            &session.id,
            &path,
            directory,
            selection.access,
        )?;
        // 用户亲自确认的选择记入授权记忆，下次会话可免重选恢复。
        remember(
            &session.plugin_id,
            &path,
            directory,
            selection.access == Access::ReadWrite,
        );
        items.push(json!({"pathToken":token,"displayPath":path.to_string_lossy(),"kind":if directory {"folder"} else {"file"},"name":path.file_name().unwrap_or_default().to_string_lossy(),"availability":"available"}));
    }
    Ok(json!(items))
}

/* ---------- 授权记忆：跨会话记住用户通过系统对话框选过的路径 ---------- */

const MEMORY_LIMIT: usize = 64;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct MemoryEntry {
    path: String,
    directory: bool,
    write: bool,
}

/// 记忆文件放在宿主私有区（grants/），插件的 storage API 只能写 plugin-data/<id>/，无法伪造。
fn memory_file(plugin_id: &str) -> PathBuf {
    let safe: String = plugin_id
        .chars()
        .map(|char| {
            if char.is_ascii_alphanumeric() || char == '.' || char == '-' || char == '_' {
                char
            } else {
                '_'
            }
        })
        .collect();
    crate::paths::root().join("grants").join(format!("{safe}.json"))
}

fn read_memory(plugin_id: &str) -> Vec<MemoryEntry> {
    let data = match std::fs::read(memory_file(plugin_id)) {
        Ok(data) => data,
        Err(_) => return Vec::new(),
    };
    serde_json::from_slice(&data).unwrap_or_default()
}

fn write_memory(plugin_id: &str, entries: &[MemoryEntry]) {
    let file = memory_file(plugin_id);
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(data) = serde_json::to_vec(entries) {
        if let Err(error) = std::fs::write(&file, data) {
            log::warn!("保存插件授权记忆失败（{}）：{error}", file.display());
        }
    }
}

/// 归一化路径分隔符与末尾多余斜杠（保留根目录 `/` 或 `C:\`），Windows 下忽略大小写。
fn normalize_memory_path(raw: &str) -> String {
    #[cfg(windows)]
    {
        let replaced = raw.replace('/', "\\");
        let trimmed = replaced.trim_end_matches('\\');
        if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
            format!("{trimmed}\\")
        } else if trimmed.is_empty() && !replaced.is_empty() {
            "\\".into()
        } else {
            trimmed.into()
        }
    }
    #[cfg(not(windows))]
    {
        let trimmed = raw.trim_end_matches('/');
        if trimmed.is_empty() && !raw.is_empty() {
            "/".into()
        } else {
            trimmed.into()
        }
    }
}

/// Windows 路径大小写不敏感；其余平台按字节比较。
fn paths_equal(a: &str, b: &str) -> bool {
    let left = normalize_memory_path(a);
    let right = normalize_memory_path(b);
    #[cfg(windows)]
    {
        left.eq_ignore_ascii_case(&right)
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

/// 插件卸载时清除其授权记忆。
pub(crate) fn forget(plugin_id: &str) {
    let _ = std::fs::remove_file(memory_file(plugin_id));
}

fn remember(plugin_id: &str, selected: &Path, directory: bool, write: bool) {
    let path_text = selected.to_string_lossy().into_owned();
    let mut entries = read_memory(plugin_id);
    entries.retain(|entry| !paths_equal(&entry.path, &path_text));
    entries.push(MemoryEntry {
        path: path_text,
        directory,
        write,
    });
    if entries.len() > MEMORY_LIMIT {
        entries.drain(..entries.len() - MEMORY_LIMIT);
    }
    write_memory(plugin_id, &entries);
}

/// 凭授权记忆重新发放令牌：路径必须仍在记忆中且类型未变。
pub fn restore(
    app: &AppHandle,
    session: &super::sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    let _ = app;
    let display_path = super::bridge::string(&request.params, "displayPath")?;
    let want_write = request.params["write"].as_bool().unwrap_or(false);
    let entries = read_memory(&session.plugin_id);
    let entry = entries
        .iter()
        .find(|entry| paths_equal(&entry.path, display_path) && (!want_write || entry.write))
        .ok_or_else(|| HostError::new("PERMISSION_DENIED", "该路径没有可恢复的授权"))?;
    let path = PathBuf::from(&entry.path);
    if path.is_dir() != entry.directory || (!entry.directory && !path.is_file()) {
        return Err(HostError::new(
            "TARGET_CHANGED",
            "获准路径已不存在或类型改变",
        ));
    }
    let state = app.state::<crate::state::AppState>();
    let mut grants = state
        .plugins
        .files
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let token = grants.grant(
        &session.plugin_id,
        &session.id,
        &path,
        entry.directory,
        if want_write {
            Access::ReadWrite
        } else {
            Access::Read
        },
    )?;
    Ok(json!({
        "pathToken": token,
        "displayPath": entry.path,
        "kind": if entry.directory { "folder" } else { "file" },
        "name": path.file_name().unwrap_or_default().to_string_lossy(),
        "availability": "available",
    }))
}

struct Grant {
    plugin: String,
    session: String,
    selected: PathBuf,
    root: PathBuf,
    directory: bool,
    access: Access,
}

#[derive(Default)]
pub struct Grants {
    entries: HashMap<String, Grant>,
}

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "获准文件操作失败")
}

// Windows 目录 junction 也是重解析点，不能只检查 Unix 风格 symlink。
fn is_link(metadata: &std::fs::Metadata) -> bool {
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

pub(crate) fn checked(path: &Path) -> HostResult<PathBuf> {
    if is_link(&std::fs::symlink_metadata(path).map_err(io)?) {
        return Err(HostError::new("PERMISSION_DENIED", "获准路径不允许链接"));
    }
    path.canonicalize().map_err(io)
}

impl Grants {
    pub fn observe(
        &mut self,
        plugin: &str,
        session: &str,
        path: &Path,
        directory: bool,
    ) -> HostResult<String> {
        if let Some((token, _)) = self.entries.iter().find(|(_, grant)| {
            grant.plugin == plugin
                && grant.session == session
                && grant.selected == path
                && grant.directory == directory
                && grant.access == Access::Read
                && checked(path).is_ok_and(|root| root == grant.root)
        }) {
            return Ok(token.clone());
        }
        self.grant(plugin, session, path, directory, Access::Read)
    }
    pub fn grant(
        &mut self,
        plugin: &str,
        session: &str,
        selected: &Path,
        directory: bool,
        access: Access,
    ) -> HostResult<String> {
        let root = checked(selected)?;
        if self
            .entries
            .values()
            .filter(|grant| grant.session == session)
            .count()
            >= 256
        {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "当前会话文件令牌超过 256 项",
            ));
        }
        if root.is_dir() != directory || (!directory && !root.is_file()) {
            return Err(HostError::new("TARGET_CHANGED", "选择的文件类型已改变"));
        }
        let token = super::id("file");
        self.entries.insert(
            token.clone(),
            Grant {
                plugin: plugin.into(),
                session: session.into(),
                selected: selected.into(),
                root,
                directory,
                access,
            },
        );
        Ok(token)
    }

    fn get(&self, plugin: &str, session: &str, token: &str, write: bool) -> HostResult<&Grant> {
        let grant = self
            .entries
            .get(token)
            .filter(|grant| grant.plugin == plugin && grant.session == session)
            .ok_or_else(|| HostError::new("PERMISSION_DENIED", "文件令牌不属于当前会话"))?;
        if write && grant.access != Access::ReadWrite {
            return Err(HostError::new(
                "PERMISSION_DENIED",
                "目录或文件仅获读取授权",
            ));
        }
        if checked(&grant.selected)? != grant.root || grant.root.is_dir() != grant.directory {
            return Err(HostError::new(
                "TARGET_CHANGED",
                "获准根路径已改变，请重新选择",
            ));
        }
        Ok(grant)
    }

    pub fn root(
        &self,
        plugin: &str,
        session: &str,
        token: &str,
        write: bool,
    ) -> HostResult<PathBuf> {
        let grant = self.get(plugin, session, token, write)?;
        if !grant.directory {
            return Err(HostError::new("INVALID_ARGUMENT", "此操作需要目录令牌"));
        }
        Ok(grant.root.clone())
    }

    pub fn selected(&self, plugin: &str, session: &str, token: &str) -> HostResult<PathBuf> {
        Ok(self.get(plugin, session, token, false)?.root.clone())
    }

    pub fn resolve(
        &self,
        plugin: &str,
        session: &str,
        token: &str,
        relative: &str,
        write: bool,
    ) -> HostResult<PathBuf> {
        let grant = self.get(plugin, session, token, write)?;
        if relative.is_empty() {
            return Ok(grant.root.clone());
        }
        if !grant.directory {
            return Err(HostError::new(
                "PERMISSION_DENIED",
                "文件令牌不能访问其他路径",
            ));
        }
        let relative = manifest::relative_path(relative)?;
        let mut path = grant.root.clone();
        for part in relative.components() {
            path.push(part);
            match std::fs::symlink_metadata(&path) {
                Ok(_) => {
                    if !checked(&path)?.starts_with(&grant.root) {
                        return Err(HostError::new("PERMISSION_DENIED", "文件路径超出获准目录"));
                    }
                }
                Err(error) if write && error.kind() == std::io::ErrorKind::NotFound => {
                    // 仅允许末端新文件；父目录必须存在并已逐层验证。
                    if path != grant.root.join(&relative) {
                        return Err(HostError::new("NOT_FOUND", "目标父目录不存在"));
                    }
                }
                Err(error) => return Err(io(error)),
            }
        }
        Ok(path)
    }

    pub fn revoke_session(&mut self, session: &str) {
        self.entries.retain(|_, grant| grant.session != session);
    }
    pub fn revoke(&mut self, session: &str, token: &str) {
        if self
            .entries
            .get(token)
            .is_some_and(|grant| grant.session == session)
        {
            self.entries.remove(token);
        }
    }
}

pub fn list(path: &Path) -> HostResult<Value> {
    let metadata = std::fs::symlink_metadata(path).map_err(io)?;
    if !metadata.is_dir() {
        return Err(HostError::new("INVALID_ARGUMENT", "目标不是目录"));
    }
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(path).map_err(io)?.take(1000) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let metadata = match std::fs::symlink_metadata(entry.path()) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if is_link(&metadata) {
            continue;
        }
        let name = match entry.file_name().into_string() {
            Ok(name) => name,
            Err(_) => continue,
        };
        let kind = if metadata.is_dir() {
            "directory"
        } else if metadata.is_file() {
            "file"
        } else {
            continue;
        };
        entries.push(json!({
            "name": name,
            "kind": kind,
            "size": (kind == "file").then_some(metadata.len()),
        }));
    }
    entries.sort_by(|left, right| {
        let left_dir = left["kind"] == "directory";
        let right_dir = right["kind"] == "directory";
        right_dir.cmp(&left_dir).then_with(|| {
            left["name"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase()
                .cmp(&right["name"].as_str().unwrap_or_default().to_lowercase())
        })
    });
    Ok(Value::Array(entries))
}

pub fn read_text(path: &Path) -> HostResult<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(io)?
        .take(TEXT_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() > TEXT_LIMIT {
        return Err(HostError::new("QUOTA_EXCEEDED", "文本超过 4 MiB"));
    }
    String::from_utf8(bytes)
        .map_err(|_| HostError::new("UNSUPPORTED_FORMAT", "文件不是 UTF-8 文本"))
}

pub fn write_text(path: &Path, text: &str, overwrite: bool) -> HostResult<()> {
    if text.len() > TEXT_LIMIT {
        return Err(HostError::new("QUOTA_EXCEEDED", "文本超过 4 MiB"));
    }
    let parent = path.parent().ok_or_else(|| io("parent"))?;
    let temporary = parent.join(super::id(".sol-write"));
    let result = (|| -> HostResult<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(io)?;
        file.write_all(text.as_bytes()).map_err(io)?;
        file.sync_all().map_err(io)?;
        drop(file);
        if overwrite {
            std::fs::rename(&temporary, path).map_err(io)?;
        } else {
            // create_new 的无覆盖语义与原子发布同时成立；避免 exists + rename 的竞态。
            std::fs::hard_link(&temporary, path).map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    HostError::new("CONFLICT", "目标已存在，未覆盖原文件")
                } else {
                    io(error)
                }
            })?;
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(&temporary);
    result
}

pub fn remove(path: &Path) -> HostResult<()> {
    let metadata = std::fs::symlink_metadata(path).map_err(io)?;
    if !metadata.file_type().is_file() {
        return Err(HostError::new("INVALID_ARGUMENT", "只能删除普通文件"));
    }
    std::fs::remove_file(path).map_err(io)
}

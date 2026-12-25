use std::path::{Component, Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use walkdir::WalkDir;

use crate::error::{HostError, HostResult};
use crate::state::AppState;

pub const FILE_NOT_FOUND: &str = "file_not_found";
pub const FILE_UNAVAILABLE: &str = "file_unavailable";
const MAX_ENTRIES: usize = 50_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FileSearchHit {
    pub path: String,
    pub name: String,
    pub is_directory: bool,
    pub parent: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileIndexSnapshot {
    pub roots: Vec<String>,
    pub count: usize,
    pub indexing: bool,
    pub revision: u64,
    pub scanned_at: Option<u64>,
    pub error: Option<String>,
    pub truncated: bool,
}

/// 扫描期间的临时条目；发布后由 SQLite 保存。
#[derive(Debug, Clone)]
pub struct FileEntry {
    pub path: Box<str>,
    pub is_directory: bool,
}

#[derive(Default)]
pub struct FileIndex {
    pub entries: crate::search_index::IndexStore,
    pub roots: Vec<String>,
    pub indexing: bool,
    pub revision: u64,
    pub scanned_at: Option<u64>,
    pub error: Option<String>,
    pub truncated: bool,
}

impl FileIndex {
    fn replace_entries(&mut self, revision: u64, entries: Vec<FileEntry>) -> bool {
        if self.revision != revision {
            return false;
        }
        let hits: Vec<_> = entries.iter().map(entry_hit).collect();
        let metadata = serde_json::json!({
            "roots": self.roots, "scannedAt": now_millis(), "truncated": self.truncated
        });
        match self.entries.replace(&hits, &metadata) {
            Ok(_) => true,
            Err(error) => {
                self.error = Some(error.to_string());
                self.indexing = false;
                false
            }
        }
    }

    pub fn snapshot(&self) -> FileIndexSnapshot {
        FileIndexSnapshot {
            roots: self.roots.clone(),
            count: self.entries.len(),
            indexing: self.indexing,
            revision: self.revision,
            scanned_at: self.scanned_at,
            error: self.error.clone(),
            truncated: self.truncated,
        }
    }
}

fn now_millis() -> u64 {
    crate::util::now_millis()
}

/// 数据源只来自用户显式配置；默认不扫描任何目录。
pub fn resolve_roots(configured: &[String]) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for root in configured {
        let path = PathBuf::from(root);
        if path.is_dir() && !roots.contains(&path) {
            roots.push(path);
        }
    }
    roots
}

fn ignored(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "node_modules"
            | "target"
            | ".git"
            | ".svn"
            | "$recycle.bin"
            | "system volume information"
            | "appdata"
            | ".cache"
    )
}

fn normalize_lexical(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    Some(out)
}

fn resolve_for_scope(path: &Path) -> Option<PathBuf> {
    let normalized = normalize_lexical(path)?;
    if let Ok(canon) = normalized.canonicalize() {
        return Some(crate::platform::plain_path(&canon));
    }
    let mut tail = Vec::new();
    let mut cursor = normalized.as_path();
    while let Some(name) = cursor.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cursor.parent() else {
            break;
        };
        if let Ok(canon_parent) = parent.canonicalize() {
            let mut resolved = crate::platform::plain_path(&canon_parent);
            for part in tail.into_iter().rev() {
                resolved.push(part);
            }
            return Some(resolved);
        }
        cursor = parent;
    }
    normalized.is_absolute().then_some(normalized)
}

pub(crate) fn within_roots(roots: &[String], path: &Path) -> bool {
    let Some(candidate) = resolve_for_scope(path) else {
        return false;
    };
    roots.iter().any(|root| {
        resolve_for_scope(Path::new(root))
            .is_some_and(|resolved_root| candidate.starts_with(resolved_root))
    })
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn file_parent(path: &str) -> &str {
    path.rfind(['\\', '/'])
        .map(|index| &path[..index])
        .unwrap_or("")
}

fn entry_hit(entry: &FileEntry) -> FileSearchHit {
    let path = &*entry.path;
    FileSearchHit {
        path: path.to_string(),
        name: file_name(path).to_string(),
        is_directory: entry.is_directory,
        parent: file_parent(path).to_string(),
    }
}

fn scan(roots: &[PathBuf]) -> (Vec<FileEntry>, bool, Vec<String>) {
    let mut entries = Vec::new();
    let mut truncated = false;
    let mut errors = Vec::new();

    'roots: for root in roots {
        let walker = WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|entry| {
                entry.depth() == 0
                    || entry
                        .file_name()
                        .to_str()
                        .map(|name| !ignored(name) && !name.starts_with('.'))
                        .unwrap_or(false)
            });
        for entry in walker {
            match entry {
                Ok(item) => {
                    if item.depth() == 0 {
                        continue;
                    }
                    let path = item.path().to_string_lossy().into_owned();
                    entries.push(FileEntry {
                        path: path.into_boxed_str(),
                        is_directory: item.file_type().is_dir(),
                    });
                    if entries.len() >= MAX_ENTRIES {
                        truncated = true;
                        break 'roots;
                    }
                }
                Err(error) => {
                    if errors.len() < 3 {
                        errors.push(format!("{error}"));
                    }
                }
            }
        }
    }

    entries.sort_by_cached_key(|entry| file_name(&entry.path).to_lowercase());
    (entries, truncated, errors)
}

fn request_scan_with<R: tauri::Runtime>(app: &AppHandle<R>, roots: Vec<PathBuf>) {
    let revision = {
        let state = app.state::<AppState>();
        let mut index = state
            .files
            .write()
            .unwrap_or_else(|error| error.into_inner());
        // 新扫描或关闭数据源使旧扫描失效，旧线程不能重新填回索引。
        index.revision += 1;
        index.indexing = true;
        index.error = None;
        index.revision
    };
    let _ = app.emit("files:indexed", ());
    let handle = app.clone();
    std::thread::spawn(move || {
        let started = Instant::now();
        let (entries, truncated, errors) = scan(&roots);
        let elapsed = started.elapsed().as_millis() as u64;
        let state = handle.state::<AppState>();
        {
            let mut index = state
                .files
                .write()
                .unwrap_or_else(|error| error.into_inner());
            if index.revision != revision {
                return;
            }
            let previous_roots = index.roots.clone();
            let previous_truncated = index.truncated;
            index.roots = roots
                .iter()
                .map(|root| root.to_string_lossy().into_owned())
                .collect();
            index.truncated = truncated;
            if !index.replace_entries(revision, entries) {
                index.roots = previous_roots;
                index.truncated = previous_truncated;
                drop(index);
                let _ = handle.emit("files:indexed", ());
                return;
            }
            index.indexing = false;
            index.revision += 1;
            index.scanned_at = Some(now_millis());
            index.truncated = truncated;
            index.error = if errors.is_empty() {
                None
            } else {
                Some(format!("部分目录无法读取：{}", errors.join("；")))
            };
        }
        state
            .metrics
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .file_index_ms = Some(elapsed);
        log::info!("文件索引完成：{elapsed} ms");
        let _ = handle.emit("files:indexed", ());
    });
}

pub fn start_monitor(app: &AppHandle) {
    let (enabled, roots) = {
        let state = app.state::<AppState>();
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        (
            settings.value.file_search_enabled,
            resolve_roots(&settings.value.file_search_directories),
        )
    };
    if enabled {
        request_scan_with(app, roots);
    } else {
        clear_index(
            &mut app
                .state::<AppState>()
                .files
                .write()
                .unwrap_or_else(|e| e.into_inner()),
        );
    }
}

fn clear_index(index: &mut FileIndex) {
    if let Err(error) = index
        .entries
        .replace::<FileSearchHit>(&[], &serde_json::json!({}))
    {
        log::warn!("清空文件索引失败：{error}");
    }
    index.roots.clear();
    index.indexing = false;
    index.revision += 1;
    index.scanned_at = None;
    index.truncated = false;
    index.error = None;
}

pub fn scan_requested_roots(app: &AppHandle) {
    let (enabled, roots) = {
        let state = app.state::<AppState>();
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        (
            settings.value.file_search_enabled,
            resolve_roots(&settings.value.file_search_directories),
        )
    };
    if !enabled {
        let state = app.state::<AppState>();
        let mut index = state
            .files
            .write()
            .unwrap_or_else(|error| error.into_inner());
        clear_index(&mut index);
        drop(index);
        let _ = app.emit("files:indexed", ());
        return;
    }
    request_scan_with(app, roots);
}

pub(crate) fn require_known(state: &AppState, path: &str) -> HostResult<()> {
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if !settings.value.file_search_enabled
        || !within_roots(&settings.value.file_search_directories, Path::new(path))
    {
        return Err(HostError::new(
            FILE_UNAVAILABLE,
            "该路径不在文件搜索数据源范围内",
        ));
    }
    drop(settings);
    if !Path::new(path).exists() {
        return Err(HostError::new(FILE_NOT_FOUND, "文件或目录已不存在"));
    }
    Ok(())
}

#[tauri::command]
pub async fn files_state(app: AppHandle) -> FileIndexSnapshot {
    let state = app.state::<AppState>();
    state
        .files
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .snapshot()
}

#[tauri::command]
pub async fn files_rescan(app: AppHandle) -> FileIndexSnapshot {
    scan_requested_roots(&app);
    files_state(app).await
}

#[tauri::command]
pub async fn files_icon(app: AppHandle, path: String, size: u32) -> HostResult<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        require_known(&state, &path)?;
        crate::apps::cached_icon(&format!("file:{path}"), Path::new(&path), size, false)
    })
    .await
    .map_err(|error| HostError::with_detail(FILE_UNAVAILABLE, "无法读取文件图标", error))?
}

/// 与前端 `fileResultKey` 保持一致：仅 Windows 路径归一化小写，POSIX 路径保留大小写。
pub(crate) fn file_result_key(path: &str, is_directory: bool) -> String {
    let bytes = path.as_bytes();
    let is_windows_path = (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/'))
        || path.starts_with("\\\\");
    let prefix = if is_directory { "dir" } else { "file" };
    if is_windows_path {
        format!("{prefix}:{}", path.to_lowercase())
    } else {
        format!("{prefix}:{path}")
    }
}

#[tauri::command]
pub fn files_open(state: State<'_, AppState>, path: String) -> HostResult<()> {
    require_known(&state, &path)?;
    crate::platform::open_path(Path::new(&path))
        .map_err(|error| HostError::with_detail(FILE_UNAVAILABLE, "无法打开目标", error))?;
    let target = Path::new(&path);
    let is_directory = target.is_dir();
    let request = crate::usage::UsageRecordRequest {
        key: file_result_key(&path, is_directory),
        kind: if is_directory { "directory" } else { "file" }.into(),
        title: target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone()),
        target: path.clone(),
    };
    if let Err(error) = state.record_usage(&request) {
        log::warn!("文件使用记录写入失败：{error}");
    }
    Ok(())
}

#[tauri::command]
pub fn files_reveal(state: State<'_, AppState>, path: String) -> HostResult<()> {
    require_known(&state, &path)?;
    crate::platform::reveal_path(Path::new(&path))
        .map_err(|error| HostError::with_detail(FILE_UNAVAILABLE, "无法定位目标", error))
}

/// 结果右键菜单使用：定位应用或任意已存在路径，不要求位于文件搜索数据源内。
#[tauri::command]
pub fn reveal_target(path: String) -> HostResult<()> {
    let target = Path::new(&path);
    if !target.exists() && !path.starts_with("shell:AppsFolder\\") {
        return Err(HostError::new(FILE_NOT_FOUND, "目标已不存在"));
    }
    crate::platform::reveal_path(target)
        .map_err(|error| HostError::with_detail(FILE_UNAVAILABLE, "无法定位目标", error))
}

#[tauri::command]
pub fn open_url(url: String) -> HostResult<()> {
    let parsed = url::Url::parse(url.trim())
        .map_err(|_| HostError::new(FILE_UNAVAILABLE, "链接格式无效"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host().is_none() {
        return Err(HostError::new(
            FILE_UNAVAILABLE,
            "只允许打开 http/https 链接",
        ));
    }
    crate::platform::open_path(Path::new(parsed.as_str()))
        .map_err(|error| HostError::with_detail(FILE_UNAVAILABLE, "无法打开链接", error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_url_rejects_non_http_links() {
        for url in [
            "ftp://example.com/file",
            "file:///C:/Windows",
            "javascript:alert(1)",
        ] {
            assert!(super::open_url(url.into()).is_err());
        }
    }

    #[test]
    fn ignored_directories_are_filtered() {
        assert!(ignored("node_modules"));
        assert!(ignored("Target"));
        assert!(ignored(".git"));
        assert!(!ignored("Desktop"));
    }

    #[test]
    fn compact_entries_derive_name_and_parent_on_hits() {
        let entries = vec![
            FileEntry {
                path: "C:\\Docs\\report.pdf".into(),
                is_directory: false,
            },
            FileEntry {
                path: "/home/user/notes".into(),
                is_directory: true,
            },
        ];
        let mut index = FileIndex::default();
        assert!(index.replace_entries(0, entries));
        let hits = index.entries.all::<FileSearchHit>().unwrap();
        assert_eq!(index.snapshot().count, 2);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].name, "report.pdf");
        assert_eq!(hits[0].parent, "C:\\Docs");
        assert!(!hits[0].is_directory);
        assert_eq!(file_name("/home/user/notes"), "notes");
        assert_eq!(file_parent("/home/user/notes"), "/home/user");
    }

    #[test]
    fn roots_are_only_user_configured() {
        assert!(resolve_roots(&[]).is_empty());
        let dir = std::env::temp_dir().join(format!("sol-files-roots-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let configured = vec![dir.to_string_lossy().into_owned()];
        assert_eq!(resolve_roots(&configured), vec![dir.clone()]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn disabling_file_search_clears_entries_and_roots() {
        let mut index = FileIndex {
            roots: vec!["C:\\Docs".into()],
            scanned_at: Some(1),
            truncated: true,
            ..Default::default()
        };
        assert!(index.replace_entries(
            0,
            vec![FileEntry {
                path: "report.pdf".into(),
                is_directory: false
            }]
        ));
        clear_index(&mut index);
        assert!(index.entries.is_empty());
        assert!(index.roots.is_empty());
        assert!(index.scanned_at.is_none());
        assert!(!index.truncated);
        assert_eq!(index.revision, 1);
    }

    #[test]
    fn a_scan_started_before_disabling_cannot_publish_its_results() {
        let mut index = FileIndex {
            indexing: true,
            revision: 7,
            ..Default::default()
        };
        clear_index(&mut index);
        assert!(!index.replace_entries(
            7,
            vec![FileEntry {
                path: "old.txt".into(),
                is_directory: false
            }]
        ));
        assert!(index.entries.is_empty());
        assert!(!index.indexing);
        assert!(index.replace_entries(
            8,
            vec![FileEntry {
                path: "new.txt".into(),
                is_directory: false
            }]
        ));
        assert_eq!(
            index.entries.all::<FileSearchHit>().unwrap()[0]
                .path
                .as_str(),
            "new.txt"
        );
    }

    #[test]
    fn file_result_key_lowercases_only_windows_paths() {
        assert_eq!(
            file_result_key("C:\\Users\\Alice\\README.md", false),
            "file:c:\\users\\alice\\readme.md"
        );
        assert_eq!(
            file_result_key("\\\\Server\\Share\\Docs", true),
            "dir:\\\\server\\share\\docs"
        );
        assert_eq!(
            file_result_key("/Users/Alice/README.md", false),
            "file:/Users/Alice/README.md"
        );
        assert_eq!(
            file_result_key("/Users/Alice/Docs", true),
            "dir:/Users/Alice/Docs"
        );
    }

    #[test]
    fn scopes_reject_paths_outside_roots() {
        let dir = std::env::temp_dir().join(format!("sol-files-scope-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let roots = vec![dir.to_string_lossy().into_owned()];
        let inside = dir.join("a.txt");
        std::fs::write(&inside, "x").unwrap();
        assert!(within_roots(&roots, &inside));
        assert!(within_roots(&roots, &dir.join("missing.txt")));
        #[cfg(windows)]
        assert!(!within_roots(&roots, &dir.join("..\\outside.txt")));
        assert!(!within_roots(&roots, &dir.join("../outside.txt")));
        assert!(!within_roots(&roots, Path::new("C:\\Windows\\win.ini")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

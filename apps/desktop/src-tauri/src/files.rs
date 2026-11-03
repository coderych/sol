use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use walkdir::WalkDir;

use crate::error::{HostError, HostResult};
use crate::state::AppState;

pub const FILE_NOT_FOUND: &str = "file_not_found";
pub const FILE_UNAVAILABLE: &str = "file_unavailable";
const MAX_ENTRIES: usize = 20_000;
const MAX_DEPTH: usize = 6;
const SEARCH_BUDGET_MS: u128 = 20;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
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

/// 内存索引只保存路径与类型；名称和父路径在命中时计算，避免三份字符串常驻。
#[derive(Debug, Clone)]
pub struct FileEntry {
    pub path: Box<str>,
    pub is_directory: bool,
}

#[derive(Default)]
pub struct FileIndex {
    pub entries: Arc<Vec<FileEntry>>,
    pub roots: Vec<String>,
    pub indexing: bool,
    pub revision: u64,
    pub scanned_at: Option<u64>,
    pub error: Option<String>,
    pub truncated: bool,
}

impl FileIndex {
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
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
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

pub(crate) fn within_roots(roots: &[String], path: &Path) -> bool {
    let candidate = path.canonicalize();
    roots.iter().any(|root| {
        let root = PathBuf::from(root);
        match &candidate {
            Ok(candidate) => candidate.starts_with(root.canonicalize().unwrap_or(root)),
            Err(_) => path.starts_with(root),
        }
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
            .max_depth(MAX_DEPTH)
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

    entries.sort_by(|left, right| {
        file_name(&left.path)
            .to_lowercase()
            .cmp(&file_name(&right.path).to_lowercase())
    });
    (entries, truncated, errors)
}

fn request_scan_with<R: tauri::Runtime>(app: &AppHandle<R>, roots: Vec<PathBuf>) {
    {
        let state = app.state::<AppState>();
        let mut index = state
            .files
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if index.indexing {
            return;
        }
        index.indexing = true;
        index.error = None;
    }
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
            index.entries = Arc::new(entries);
            index.roots = roots
                .iter()
                .map(|root| root.to_string_lossy().into_owned())
                .collect();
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
    }
}

fn clear_index(index: &mut FileIndex) {
    index.entries = Arc::new(Vec::new());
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

fn score(name: &str, path: &str, query: &str) -> Option<i32> {
    let name = name.to_lowercase();
    let path = path.to_lowercase();
    if name == query {
        return Some(1000);
    }
    if name.starts_with(query) {
        return Some(900 - name.len().min(100) as i32);
    }
    if let Some(index) = name.find(query) {
        return Some(700 - index.min(200) as i32);
    }
    if path.contains(query) {
        return Some(420);
    }
    None
}

fn search_entries(entries: &[FileEntry], raw_query: &str, limit: usize) -> Vec<FileSearchHit> {
    let query = raw_query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let started = Instant::now();
    let mut hits: Vec<(i32, &FileEntry)> = Vec::new();
    for entry in entries {
        if started.elapsed().as_millis() > SEARCH_BUDGET_MS {
            break;
        }
        let path = &*entry.path;
        if let Some(score) = score(file_name(path), path, &query) {
            hits.push((score, entry));
        }
    }
    hits.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| left.1.path.len().cmp(&right.1.path.len()))
            .then_with(|| left.1.path.cmp(&right.1.path))
    });
    hits.into_iter()
        .take(limit)
        .map(|(_, entry)| entry_hit(entry))
        .collect()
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
pub fn files_state(state: State<'_, AppState>) -> FileIndexSnapshot {
    state
        .files
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .snapshot()
}

#[tauri::command]
pub fn files_search(state: State<'_, AppState>, query: String, limit: usize) -> Vec<FileSearchHit> {
    let index = state
        .files
        .read()
        .unwrap_or_else(|error| error.into_inner());
    search_entries(&index.entries, &query, limit.clamp(1, 50))
}

#[tauri::command]
pub fn files_rescan(app: AppHandle) -> FileIndexSnapshot {
    scan_requested_roots(&app);
    files_state(app.state())
}

#[tauri::command]
pub fn files_icon(
    state: State<'_, AppState>,
    path: String,
    size: u32,
) -> HostResult<Option<String>> {
    require_known(&state, &path)?;
    crate::apps::cached_icon(&format!("file:{path}"), Path::new(&path), size, false)
}

#[tauri::command]
pub fn files_open(state: State<'_, AppState>, path: String) -> HostResult<()> {
    require_known(&state, &path)?;
    crate::platform::open_path(Path::new(&path))
        .map_err(|error| HostError::with_detail(FILE_UNAVAILABLE, "无法打开目标", error))?;
    let target = Path::new(&path);
    let is_directory = target.is_dir();
    let request = crate::usage::UsageRecordRequest {
        key: format!(
            "{}:{}",
            if is_directory { "dir" } else { "file" },
            path.to_lowercase()
        ),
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
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(HostError::new(
            FILE_UNAVAILABLE,
            "只允许打开 http/https 链接",
        ));
    }
    crate::platform::open_path(Path::new(&url))
        .map_err(|error| HostError::with_detail(FILE_UNAVAILABLE, "无法打开链接", error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignored_directories_are_filtered() {
        assert!(ignored("node_modules"));
        assert!(ignored("Target"));
        assert!(ignored(".git"));
        assert!(!ignored("Desktop"));
    }

    #[test]
    fn score_prefers_exact_and_prefix() {
        assert!(score("report.pdf", "C:\\x\\report.pdf", "report").unwrap() > 800);
        assert!(score("my-report.pdf", "C:\\x\\my-report.pdf", "report").unwrap() < 800);
        assert_eq!(score("notes.txt", "C:\\x\\notes.txt", "zzz"), None);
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
        let hits = search_entries(&entries, "report", 10);
        assert_eq!(hits.len(), 1);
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
            entries: Arc::new(vec![FileEntry {
                path: "C:\\Docs\\report.pdf".into(),
                is_directory: false,
            }]),
            scanned_at: Some(1),
            truncated: true,
            ..Default::default()
        };
        clear_index(&mut index);
        assert!(index.entries.is_empty());
        assert!(index.roots.is_empty());
        assert!(index.scanned_at.is_none());
        assert!(!index.truncated);
        assert_eq!(index.revision, 1);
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
        assert!(!within_roots(&roots, Path::new("C:\\Windows\\win.ini")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

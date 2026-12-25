use std::collections::{HashMap, HashSet};
#[cfg(any(not(any(windows, target_os = "linux")), test))]
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::error::{APP_NOT_FOUND, HostError, HostResult};
use crate::platform;
use crate::state::AppState;

mod watcher;
use watcher::IndexWatcher;

#[cfg(test)]
mod test_support;

struct RefreshRequests {
    sender: SyncSender<()>,
    manual: Arc<AtomicBool>,
}

impl RefreshRequests {
    fn request(&self, manual: bool) {
        if manual {
            self.manual.store(true, Ordering::SeqCst);
        }
        let _ = self.sender.try_send(());
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    pub target: String,
    /// 快捷方式中的原始命令行参数，执行时整体交给系统，不做 shell 拼接。
    pub args: String,
    pub working_dir: Option<String>,
    pub icon_target: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppIndexSnapshot {
    pub count: usize,
    pub indexing: bool,
    pub revision: u64,
    pub scanned_at: Option<u64>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct AppIndex {
    pub apps: crate::search_index::IndexStore,
    pub indexing: bool,
    pub revision: u64,
    pub scanned_at: Option<u64>,
    pub error: Option<String>,
    refresh_requests: Option<Arc<RefreshRequests>>,
}

impl AppIndex {
    fn finish_scan(&mut self, result: Result<Vec<AppEntry>, String>) -> bool {
        let mut changed = self.scanned_at.is_none();
        match result {
            Ok(mut apps) => {
                apps.sort_by_key(|app| app.name.to_lowercase());
                match self
                    .apps
                    .replace(&apps, &serde_json::json!({"scannedAt": now_millis()}))
                {
                    Ok(updated) => {
                        changed |= updated || self.error.is_some();
                        self.error = None;
                    }
                    Err(error) => {
                        changed = true;
                        self.error = Some(error.to_string());
                    }
                }
            }
            Err(error) => {
                changed |= self.error.as_ref() != Some(&error);
                self.error = Some(error);
            }
        }
        self.indexing = false;
        self.revision += 1;
        self.scanned_at = Some(now_millis());
        log::info!(
            "应用索引完成：{} 项{}",
            self.apps.len(),
            self.error
                .as_ref()
                .map(|error| format!("，错误：{error}"))
                .unwrap_or_default()
        );
        changed
    }

    pub fn snapshot(&self) -> AppIndexSnapshot {
        AppIndexSnapshot {
            count: self.apps.len(),
            indexing: self.indexing,
            revision: self.revision,
            scanned_at: self.scanned_at,
            error: self.error.clone(),
        }
    }
}

fn now_millis() -> u64 {
    crate::util::now_millis()
}

pub(crate) fn stable_id(target: &str, args: &str) -> String {
    let mut hasher = Sha256::new();
    #[cfg(windows)]
    let target = target.to_lowercase();
    hasher.update(target.as_bytes());
    hasher.update([0u8]);
    hasher.update(args.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

const FALLBACK_REFRESH_INTERVAL: Duration = Duration::from_secs(5 * 60);
const FILE_CHANGE_DEBOUNCE: Duration = Duration::from_millis(1500);
const MAX_FILE_CHANGE_WAIT: Duration = Duration::from_secs(5);

fn run_refresh_loop(
    requests: Receiver<()>,
    manual: Arc<AtomicBool>,
    interval: Duration,
    debounce: Duration,
    mut refresh: impl FnMut(bool),
) {
    refresh(true);
    loop {
        match requests.recv_timeout(interval) {
            Ok(()) => {
                let mut force_notify = manual.swap(false, Ordering::SeqCst);
                if !force_notify {
                    let limit = Instant::now() + MAX_FILE_CHANGE_WAIT;
                    let mut deadline = (Instant::now() + debounce).min(limit);
                    loop {
                        if Instant::now() >= limit {
                            break;
                        }
                        match requests
                            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        {
                            Ok(()) => {
                                if manual.swap(false, Ordering::SeqCst) {
                                    force_notify = true;
                                    break;
                                }
                                deadline = (Instant::now() + debounce).min(limit);
                            }
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
                refresh(force_notify);
            }
            Err(RecvTimeoutError::Timeout) => refresh(false),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn start_monitor_with<R: tauri::Runtime>(
    app: &AppHandle<R>,
    interval: Duration,
    debounce: Duration,
    roots: Vec<PathBuf>,
    mut scan: impl FnMut() -> Result<Vec<AppEntry>, String> + Send + 'static,
) -> std::thread::JoinHandle<()> {
    // One pending request coalesces repeated clicks while the worker is scanning.
    let (sender, receiver) = mpsc::sync_channel(1);
    let manual = Arc::new(AtomicBool::new(false));
    let requests = Arc::new(RefreshRequests {
        sender,
        manual: manual.clone(),
    });
    let weak_requests = Arc::downgrade(&requests);
    let handle = app.clone();
    {
        let state = handle.state::<AppState>();
        let mut index = state
            .apps
            .write()
            .unwrap_or_else(|error| error.into_inner());
        index.indexing = true;
        index.error = None;
        index.refresh_requests = Some(requests);
    }

    std::thread::spawn(move || {
        let mut watcher = None;
        run_refresh_loop(receiver, manual, interval, debounce, |force_notify| {
            if watcher.is_none() && !roots.is_empty() {
                let weak = weak_requests.clone();
                match IndexWatcher::new(roots.clone(), move || {
                    if let Some(requests) = weak.upgrade() {
                        requests.request(false);
                    }
                }) {
                    Ok(created) => watcher = Some(created),
                    Err(error) => log::warn!("无法启动应用目录监听，保留兜底扫描：{error}"),
                }
            }
            if watcher.as_mut().is_some_and(|watcher| !watcher.refresh()) {
                watcher = None;
            }
            {
                let state = handle.state::<AppState>();
                state
                    .apps
                    .write()
                    .unwrap_or_else(|error| error.into_inner())
                    .indexing = true;
            }
            let scan_started = Instant::now();
            let result = scan();
            let scan_ms = scan_started.elapsed().as_millis() as u64;
            log::info!("应用扫描耗时：{scan_ms} ms");
            let (snapshot, changed) = {
                let state = handle.state::<AppState>();
                state
                    .metrics
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .app_index_ms = Some(scan_ms);
                let mut index = state
                    .apps
                    .write()
                    .unwrap_or_else(|error| error.into_inner());
                let changed = index.finish_scan(result);
                (index.snapshot(), changed)
            };
            if changed || force_notify {
                let _ = handle.emit("apps:indexed", snapshot);
            }
        })
    })
}

pub fn start_monitor(app: &AppHandle) {
    start_monitor_with(
        app,
        FALLBACK_REFRESH_INTERVAL,
        FILE_CHANGE_DEBOUNCE,
        platform::application_dirs(),
        platform::scan_apps,
    );
}

pub fn start_scan<R: tauri::Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    let mut index = state
        .apps
        .write()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(requests) = &index.refresh_requests {
        requests.request(true);
        index.indexing = true;
        index.error = None;
    }
}

pub(crate) fn find_entry(state: &AppState, id: &str) -> Option<AppEntry> {
    let index = state.apps.read().unwrap_or_else(|error| error.into_inner());
    index.apps.get(id).ok().flatten()
}

pub fn launch_entry(entry: &AppEntry) -> HostResult<()> {
    platform::launch(entry)
}

#[tauri::command]
pub async fn apps_list(app: AppHandle) -> AppIndexSnapshot {
    let state = app.state::<AppState>();
    let index = state.apps.read().unwrap_or_else(|error| error.into_inner());
    index.snapshot()
}

#[tauri::command]
pub async fn apps_rescan(app: AppHandle) -> AppIndexSnapshot {
    start_scan(&app);
    let state = app.state::<AppState>();
    let index = state.apps.read().unwrap_or_else(|error| error.into_inner());
    index.snapshot()
}

#[tauri::command]
pub async fn apps_launch(app: AppHandle, state: State<'_, AppState>, id: String) -> HostResult<()> {
    launch_id(&app, &state, &id)
}

/// 启动索引中的应用并记录使用；快捷动作与 IPC 共用同一入口。
pub(crate) fn launch_id(app: &AppHandle, state: &AppState, id: &str) -> HostResult<()> {
    let entry =
        find_entry(state, id).ok_or_else(|| HostError::new(APP_NOT_FOUND, "未找到该应用条目"))?;
    launch_entry(&entry)?;
    let _ = app.emit("apps:launched", &entry.id);
    // 只有真实启动成功后才计数；记录失败不反向影响启动结果。
    let request = crate::usage::UsageRecordRequest {
        key: format!("app:{}\u{0}{}", entry.target.to_lowercase(), entry.args),
        kind: "app".into(),
        title: entry.name.clone(),
        target: entry.target.clone(),
    };
    if let Err(error) = state.record_usage(&request) {
        log::warn!("应用使用记录写入失败：{error}");
    }
    Ok(())
}

struct IconIndex {
    dir: PathBuf,
    map: HashMap<String, String>,
}

static ICON_INDEX: OnceLock<Mutex<Option<IconIndex>>> = OnceLock::new();
static ICON_TEMP: AtomicU64 = AtomicU64::new(0);

fn icons_dir() -> HostResult<PathBuf> {
    let dir = crate::paths::cache_dir().join("icons");
    crate::paths::ensure(&dir)
        .map_err(|error| HostError::io("icon_failed", "无法创建图标缓存目录", error))?;
    Ok(dir)
}

fn icon_index_path(dir: &Path) -> PathBuf {
    dir.join("index.json")
}

fn load_icon_index(dir: &Path) -> HashMap<String, String> {
    std::fs::read_to_string(icon_index_path(dir))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_icon_index(dir: &Path, map: &HashMap<String, String>) -> HostResult<()> {
    let bytes = serde_json::to_vec(map)
        .map_err(|error| HostError::io("icon_failed", "无法序列化图标索引", error))?;
    let temp = dir.join(format!(
        ".index-{}.tmp",
        ICON_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, icon_index_path(dir))?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temp);
        return Err(HostError::io("icon_failed", "无法写入图标索引", error));
    }
    Ok(())
}

pub(crate) fn clear_icon_index() {
    if let Some(lock) = ICON_INDEX.get() {
        *lock.lock().unwrap_or_else(|error| error.into_inner()) = None;
    }
}

fn ensure_icon_index<'a>(slot: &'a mut Option<IconIndex>, dir: &Path) -> &'a mut IconIndex {
    if slot.as_ref().map(|index| index.dir != dir).unwrap_or(true) {
        *slot = Some(IconIndex {
            dir: dir.to_path_buf(),
            map: load_icon_index(dir),
        });
    }
    slot.as_mut().expect("icon index initialized")
}

fn render_icon_png(target: &Path, size: u32, _dark: bool) -> HostResult<Vec<u8>> {
    #[cfg(windows)]
    {
        let target = target
            .to_str()
            .ok_or_else(|| HostError::new("icon_failed", "图标来源路径无效"))?;
        crate::platform::icon_png(target, size, _dark)
    }
    #[cfg(target_os = "linux")]
    {
        crate::platform::icon_png(target, size, _dark)
    }
    #[cfg(target_os = "macos")]
    {
        let icon = file_icon_provider::get_file_icon(target, size.clamp(16, 1024) as u16)
            .map_err(|error| HostError::with_detail("icon_failed", "无法提取系统图标", error))?;
        let image = image::RgbaImage::from_raw(icon.width, icon.height, icon.pixels)
            .ok_or_else(|| HostError::new("icon_failed", "图标像素数据无效"))?;
        let mut output = Cursor::new(Vec::new());
        image
            .write_to(&mut output, image::ImageFormat::Png)
            .map_err(|error| HostError::with_detail("icon_failed", "无法编码图标", error))?;
        Ok(output.into_inner())
    }
}

/// 内容寻址：相同图标字节只保留一个文件，不同来源复用同一缓存。
fn store_icon_bytes(dir: &Path, bytes: &[u8]) -> HostResult<(String, PathBuf)> {
    let hash = crate::util::sha256_hex(bytes);
    let path = dir.join(format!("{hash}.png"));
    if !path.is_file() {
        let temp = dir.join(format!(
            ".icon-{hash}-{}.tmp",
            ICON_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&temp, bytes)
            .map_err(|error| HostError::io("icon_failed", "无法写入图标缓存", error))?;
        if let Err(error) = std::fs::rename(&temp, &path) {
            let _ = std::fs::remove_file(&temp);
            if !path.is_file() {
                return Err(HostError::io("icon_failed", "无法提交图标缓存", error));
            }
        }
    }
    Ok((hash, path))
}

pub(crate) fn derived_icon(bytes: &[u8]) -> HostResult<(String, PathBuf)> {
    let dir = icons_dir()?;
    let (hash, path) = store_icon_bytes(&dir, bytes)?;
    let mut guard = ICON_INDEX
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let index = ensure_icon_index(&mut guard, &dir);
    index.map.insert(format!("derived:{hash}"), hash.clone());
    save_icon_index(&dir, &index.map)?;
    Ok((hash, path))
}

pub(crate) fn cached_icon(
    key: &str,
    target: &Path,
    size: u32,
    dark: bool,
) -> HostResult<Option<String>> {
    let dir = icons_dir()?;
    let source = format!("{key}\u{0}{size}");
    {
        let mut guard = ICON_INDEX
            .get_or_init(|| Mutex::new(None))
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let index = ensure_icon_index(&mut guard, &dir);
        if let Some(hash) = index.map.get(&source).cloned() {
            let path = dir.join(format!("{hash}.png"));
            if path.is_file() {
                return Ok(Some(path.to_string_lossy().into_owned()));
            }
            index.map.remove(&source);
        }
    }

    let bytes = render_icon_png(target, size, dark)?;
    let (hash, path) = store_icon_bytes(&dir, &bytes)?;
    let mut guard = ICON_INDEX
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let index = ensure_icon_index(&mut guard, &dir);
    index.map.insert(source, hash);
    if let Err(error) = save_icon_index(&dir, &index.map) {
        log::warn!("图标索引写入失败：{error}");
    }
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// 删除索引未引用的图标文件；索引丢失时等同清空缓存，图标会按需重建。
fn prune_unreferenced_icons(dir: &Path) -> usize {
    let referenced: HashSet<String> = load_icon_index(dir).into_values().collect();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("png") {
            continue;
        }
        let Some(hash) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        if !referenced.contains(hash) && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// 启动时后台整理图标缓存：清理索引未引用的图标文件。
pub fn compact_icon_cache(dir: &Path) {
    if !dir.is_dir() {
        return;
    }
    let mut guard = ICON_INDEX
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let removed = prune_unreferenced_icons(dir);
    if removed > 0 {
        *guard = None;
        log::info!("图标缓存整理：移除 {removed} 个未引用文件");
    }
}

#[tauri::command]
pub async fn apps_icon(
    state: State<'_, AppState>,
    id: String,
    size: u32,
    dark: Option<bool>,
) -> HostResult<Option<String>> {
    let entry =
        find_entry(&state, &id).ok_or_else(|| HostError::new(APP_NOT_FOUND, "未找到该应用条目"))?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = entry.source == "store";
        let Some(icon_target) = entry.icon_target.or_else(|| store.then_some(entry.target)) else {
            return Ok(None);
        };
        let target = Path::new(&icon_target);
        let is_theme_name =
            cfg!(target_os = "linux") && !target.is_absolute() && !icon_target.contains('/');
        if !store && !is_theme_name && !target.exists() {
            return Ok(None);
        }
        let dark = dark.unwrap_or(false);
        let key = if store {
            format!("app-store:{}:{dark}", entry.id)
        } else {
            format!("app:{}:{icon_target}", entry.id)
        };
        cached_icon(&key, target, size, dark)
    })
    .await
    .map_err(|error| HostError::with_detail("icon_failed", "无法读取应用图标", error))?
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathInfo {
    pub path: String,
    pub kind: String,
    pub token: Option<String>,
}

/// 拖入路径只做状态检查，不读取内容；可读项发放显式路径句柄。
#[tauri::command]
pub fn paths_inspect(state: State<'_, AppState>, paths: Vec<String>) -> Vec<PathInfo> {
    paths
        .into_iter()
        .map(|path| {
            let metadata = std::fs::metadata(&path);
            let kind = match &metadata {
                Ok(metadata) if metadata.is_dir() => "directory",
                Ok(metadata) if metadata.is_file() => "file",
                Ok(_) => "other",
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => "missing",
                Err(_) => "unreadable",
            };
            let token =
                matches!(kind, "file" | "directory").then(|| state.grants.grant(Path::new(&path)));
            PathInfo {
                path,
                kind: kind.into(),
                token,
            }
        })
        .collect()
}

#[tauri::command]
pub async fn file_icon(
    state: State<'_, AppState>,
    token: String,
    size: u32,
) -> HostResult<Option<String>> {
    let target = state
        .grants
        .resolve(&token)
        .ok_or_else(|| HostError::new(APP_NOT_FOUND, "路径句柄无效或已释放"))?;
    tauri::async_runtime::spawn_blocking(move || {
        if !target.is_file() && !target.is_dir() {
            return Err(HostError::new(APP_NOT_FOUND, "文件或目录不存在或不可读"));
        }
        cached_icon(&format!("file:{}", target.display()), &target, size, false)
    })
    .await
    .map_err(|_| HostError::new("icon_failed", "后台提取图标失败"))?
}

const MAX_PREVIEW_INPUT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_PREVIEW_DIMENSION: u32 = 16_384;

/// 为授权路径中的图片生成受控预览图，文件胶囊也能显示实际内容。
#[tauri::command]
pub async fn image_preview(
    state: State<'_, AppState>,
    token: String,
    size: u32,
) -> HostResult<Option<String>> {
    let target = state
        .grants
        .resolve(&token)
        .ok_or_else(|| HostError::new(APP_NOT_FOUND, "路径句柄无效或已释放"))?;
    tauri::async_runtime::spawn_blocking(move || {
        let meta = std::fs::metadata(&target)
            .map_err(|_| HostError::new(APP_NOT_FOUND, "文件不存在或不可读"))?;
        if !meta.is_file() {
            return Err(HostError::new(APP_NOT_FOUND, "文件不存在或不可读"));
        }
        if meta.len() == 0 || meta.len() > MAX_PREVIEW_INPUT_BYTES {
            return Err(HostError::new(
                "image_preview_failed",
                "图片体积超出预览上限（32 MiB）",
            ));
        }
        let dir = crate::paths::cache_dir().join("previews");
        crate::paths::ensure(&dir)
            .map_err(|error| HostError::io("image_preview_failed", "无法创建预览目录", error))?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let key_str = format!("{}|{}|{}|{size}", target.display(), meta.len(), modified);
        let key_hash = crate::util::sha256_hex(key_str.as_bytes());
        let path = dir.join(format!("{key_hash}.png"));
        if !path.is_file() {
            let mut reader = image::ImageReader::open(&target)
                .map_err(|error| {
                    HostError::with_detail("image_preview_failed", "无法读取图片", error)
                })?
                .with_guessed_format()
                .map_err(|error| {
                    HostError::with_detail("image_preview_failed", "无法识别图片格式", error)
                })?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(MAX_PREVIEW_DIMENSION);
            limits.max_image_height = Some(MAX_PREVIEW_DIMENSION);
            reader.limits(limits);
            let decoded = reader.decode().map_err(|error| {
                HostError::with_detail("image_preview_failed", "无法解码图片", error)
            })?;
            let limit = size.clamp(32, 256);
            let temp = dir.join(format!(
                ".preview-{key_hash}-{}.tmp.png",
                ICON_TEMP.fetch_add(1, Ordering::Relaxed)
            ));
            let thumb = decoded.thumbnail(limit, limit);
            if let Err(error) = thumb.save_with_format(&temp, image::ImageFormat::Png) {
                let _ = std::fs::remove_file(&temp);
                return Err(HostError::io(
                    "image_preview_failed",
                    "无法写入图片预览",
                    error,
                ));
            }
            if let Err(error) = std::fs::rename(&temp, &path) {
                let _ = std::fs::remove_file(&temp);
                if !path.is_file() {
                    return Err(HostError::io(
                        "image_preview_failed",
                        "无法提交图片预览",
                        error,
                    ));
                }
            }
        }
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|_| HostError::new("image_preview_failed", "后台生成图片预览失败"))?
}

#[tauri::command]
pub fn revoke_path_token(state: State<'_, AppState>, token: String) {
    state.grants.revoke(&token);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tauri::Listener;
    use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};

    struct RefreshHarness {
        app: tauri::App<MockRuntime>,
        worker: Option<std::thread::JoinHandle<()>>,
        apps: Arc<Mutex<Vec<AppEntry>>>,
        events: Receiver<serde_json::Value>,
        scans: Receiver<()>,
    }

    impl RefreshHarness {
        fn new(apps: Vec<AppEntry>) -> Self {
            Self::with_roots(apps, Vec::new())
        }

        fn with_roots(apps: Vec<AppEntry>, roots: Vec<PathBuf>) -> Self {
            let settings = crate::settings::SettingsState {
                value: Default::default(),
                revision: 0,
                diagnostics: Vec::new(),
                file: Default::default(),
            };
            let app = mock_builder()
                .manage(AppState::new(settings, Default::default()))
                .build(mock_context(noop_assets()))
                .unwrap();
            let (events_tx, events) = mpsc::channel();
            app.listen_any("apps:indexed", move |event| {
                let _ = events_tx.send(serde_json::from_str(event.payload()).unwrap());
            });
            let apps = Arc::new(Mutex::new(apps));
            let source = apps.clone();
            let (scans_tx, scans) = mpsc::channel();
            let interval = if roots.is_empty() {
                Duration::from_millis(20)
            } else {
                Duration::from_secs(60)
            };
            let worker = start_monitor_with(
                app.handle(),
                interval,
                Duration::from_millis(30),
                roots,
                move || {
                    let result = source.lock().unwrap().clone();
                    let _ = scans_tx.send(());
                    Ok(result)
                },
            );
            Self {
                app,
                worker: Some(worker),
                apps,
                events,
                scans,
            }
        }

        fn next_apps(&self) -> serde_json::Value {
            self.next_event();
            serde_json::to_value(
                self.app
                    .state::<AppState>()
                    .apps
                    .read()
                    .unwrap()
                    .apps
                    .all::<AppEntry>()
                    .unwrap(),
            )
            .unwrap()
        }

        fn next_event(&self) -> serde_json::Value {
            self.events.recv_timeout(Duration::from_secs(5)).unwrap()
        }
    }

    impl Drop for RefreshHarness {
        fn drop(&mut self) {
            self.app
                .state::<AppState>()
                .apps
                .write()
                .unwrap()
                .refresh_requests
                .take();
            self.worker.take().unwrap().join().unwrap();
        }
    }

    fn entry(target: &str, args: &str) -> AppEntry {
        AppEntry {
            id: stable_id(target, args),
            name: "Fixture".into(),
            keywords: Vec::new(),
            target: target.into(),
            args: args.into(),
            working_dir: None,
            icon_target: None,
            source: "start-menu".into(),
        }
    }

    #[test]
    fn scans_add_new_apps_and_remove_uninstalled_apps() {
        let mut index = AppIndex::default();
        let old = entry("old.exe", "");
        let new = entry("new.exe", "");
        assert!(index.finish_scan(Ok(vec![old.clone()])));
        assert!(index.finish_scan(Ok(vec![old.clone(), new.clone()])));
        assert_eq!(index.apps.len(), 2);
        assert!(index.finish_scan(Ok(vec![new.clone()])));
        assert_eq!(index.apps.all::<AppEntry>().unwrap(), [new]);
        assert_eq!(index.revision, 3);
        assert!(!index.indexing);
    }

    #[test]
    fn unchanged_results_do_not_count_as_content_updates() {
        let mut index = AppIndex::default();
        assert!(index.finish_scan(Ok(Vec::new())));
        assert!(!index.finish_scan(Ok(Vec::new())));
        let mut first = entry("first.exe", "");
        first.name = "Alpha".into();
        let mut last = entry("last.exe", "");
        last.name = "Zulu".into();
        assert!(index.finish_scan(Ok(vec![last.clone(), first.clone()])));
        assert!(!index.finish_scan(Ok(vec![first.clone(), last.clone()])));
        assert_eq!(index.apps.all::<AppEntry>().unwrap(), [first, last]);
    }

    #[test]
    fn failed_refresh_preserves_apps_and_success_clears_the_error() {
        let mut index = AppIndex::default();
        let app = entry("app.exe", "");
        index.finish_scan(Ok(vec![app.clone()]));
        assert!(index.finish_scan(Err("unavailable".into())));
        assert_eq!(
            index.apps.all::<AppEntry>().unwrap().as_slice(),
            std::slice::from_ref(&app)
        );
        assert!(!index.indexing);
        assert!(!index.finish_scan(Err("unavailable".into())));
        assert!(index.finish_scan(Ok(vec![app])));
        assert!(index.error.is_none());
    }

    #[test]
    fn app_metadata_changes_also_refresh_the_index() {
        let mut index = AppIndex::default();
        let mut app = entry("app.exe", "");
        index.finish_scan(Ok(vec![app.clone()]));
        app.name = "Renamed app".into();
        assert!(index.finish_scan(Ok(vec![app.clone()])));
        assert_eq!(index.apps.all::<AppEntry>().unwrap(), [app]);
    }

    #[test]
    fn background_worker_automatically_publishes_install_and_uninstall_changes() {
        let old = entry("old.exe", "");
        let new = entry("new.exe", "");
        let monitor = RefreshHarness::new(vec![old.clone()]);
        assert_eq!(monitor.next_apps()[0]["target"], "old.exe");
        *monitor.apps.lock().unwrap() = vec![old, new.clone()];
        assert_eq!(monitor.next_event()["count"].as_u64().unwrap(), 2);
        *monitor.apps.lock().unwrap() = vec![new];
        assert_eq!(monitor.next_apps()[0]["target"], "new.exe");
    }

    #[test]
    fn unchanged_automatic_scans_stay_quiet_but_manual_refresh_always_completes() {
        let monitor = RefreshHarness::new(vec![entry("app.exe", "")]);
        monitor.next_event();
        // Confirm that a second scan actually ran before checking for events.
        monitor.scans.recv_timeout(Duration::from_secs(2)).unwrap();
        monitor.scans.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(
            monitor.events.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout)
        ));
        start_scan(monitor.app.handle());
        assert_eq!(monitor.next_event()["indexing"], false);
    }

    #[test]
    fn queued_manual_requests_are_coalesced_and_scans_run_serially() {
        let (requests, receiver) = mpsc::sync_channel(1);
        let manual = Arc::new(AtomicBool::new(false));
        let worker_manual = manual.clone();
        let (started_tx, started) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            run_refresh_loop(
                receiver,
                worker_manual,
                Duration::from_secs(60),
                Duration::from_millis(10),
                |manual| {
                    started_tx.send(manual).unwrap();
                    blocked.recv().unwrap();
                },
            )
        });
        assert!(started.recv_timeout(Duration::from_secs(2)).unwrap());
        manual.store(true, Ordering::SeqCst);
        requests.try_send(()).unwrap();
        assert!(matches!(
            requests.try_send(()),
            Err(mpsc::TrySendError::Full(()))
        ));
        assert!(matches!(started.try_recv(), Err(mpsc::TryRecvError::Empty)));
        release.send(()).unwrap();
        assert!(started.recv_timeout(Duration::from_secs(2)).unwrap());
        drop(requests);
        release.send(()).unwrap();
        worker.join().unwrap();
        assert!(matches!(
            started.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn real_file_changes_refresh_the_index_without_waiting_for_the_fallback_timer() {
        let temp = test_support::TestDir::new();
        let root = temp.0.join("Programs");
        std::fs::create_dir(&root).unwrap();
        let monitor = RefreshHarness::with_roots(Vec::new(), vec![root.clone()]);
        monitor.next_event();
        *monitor.apps.lock().unwrap() = vec![entry("installed.exe", "")];
        std::fs::write(root.join("Installed.lnk"), "shortcut").unwrap();
        assert_eq!(monitor.next_apps()[0]["target"], "installed.exe");
        *monitor.apps.lock().unwrap() = vec![entry("renamed.exe", "")];
        std::fs::rename(root.join("Installed.lnk"), root.join("Renamed.lnk")).unwrap();
        assert_eq!(monitor.next_apps()[0]["target"], "renamed.exe");
        monitor.apps.lock().unwrap().clear();
        std::fs::remove_file(root.join("Renamed.lnk")).unwrap();
        assert_eq!(monitor.next_event()["count"].as_u64().unwrap(), 0);
    }

    #[test]
    fn missing_and_recreated_index_directories_are_watched_again() {
        let temp = test_support::TestDir::new();
        let root = temp.0.join("Programs");
        let monitor = RefreshHarness::with_roots(Vec::new(), vec![root.clone()]);
        monitor.next_event();
        *monitor.apps.lock().unwrap() = vec![entry("first.exe", "")];
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("First.lnk"), "shortcut").unwrap();
        assert_eq!(monitor.next_apps()[0]["target"], "first.exe");
        monitor.apps.lock().unwrap().clear();
        std::fs::remove_file(root.join("First.lnk")).unwrap();
        std::fs::remove_dir(&root).unwrap();
        assert!(monitor.next_event()["count"].as_u64().unwrap() == 0);
        *monitor.apps.lock().unwrap() = vec![entry("second.exe", "")];
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("Second.lnk"), "shortcut").unwrap();
        assert_eq!(monitor.next_apps()[0]["target"], "second.exe");
    }

    #[test]
    fn file_event_bursts_are_debounced_into_one_background_scan() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let manual = Arc::new(AtomicBool::new(false));
        let (done_tx, done) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            run_refresh_loop(
                receiver,
                manual,
                Duration::from_secs(60),
                Duration::from_millis(80),
                |force| {
                    done_tx.send(force).unwrap();
                },
            )
        });
        assert!(done.recv_timeout(Duration::from_secs(2)).unwrap());
        for _ in 0..100 {
            let _ = sender.try_send(());
        }
        assert!(!done.recv_timeout(Duration::from_secs(2)).unwrap());
        assert!(matches!(
            done.recv_timeout(Duration::from_millis(150)),
            Err(RecvTimeoutError::Timeout)
        ));
        drop(sender);
        worker.join().unwrap();
    }

    #[test]
    fn manual_refresh_takes_priority_even_when_file_events_fill_the_queue() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let manual = Arc::new(AtomicBool::new(false));
        let triggers = RefreshRequests {
            sender,
            manual: manual.clone(),
        };
        let (done_tx, done) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            run_refresh_loop(
                receiver,
                manual,
                Duration::from_secs(60),
                Duration::from_secs(10),
                |force| {
                    done_tx.send(force).unwrap();
                },
            )
        });
        assert!(done.recv_timeout(Duration::from_secs(2)).unwrap());
        triggers.request(false);
        triggers.request(true);
        assert!(done.recv_timeout(Duration::from_secs(2)).unwrap());
        drop(triggers);
        worker.join().unwrap();
    }

    fn icon_png(rgba: [u8; 4]) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba(rgba));
        let mut output = Cursor::new(Vec::new());
        image
            .write_to(&mut output, image::ImageFormat::Png)
            .unwrap();
        output.into_inner()
    }

    fn png_count(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|entry| {
                entry.path().extension().and_then(|value| value.to_str()) == Some("png")
            })
            .count()
    }

    #[test]
    fn identical_icon_bytes_share_one_cache_file() {
        let temp = test_support::TestDir::new();
        let dir = temp.0.join("icons");
        std::fs::create_dir(&dir).unwrap();
        let bytes = icon_png([255, 0, 0, 255]);
        let first = store_icon_bytes(&dir, &bytes).unwrap();
        let second = store_icon_bytes(&dir, &bytes).unwrap();
        assert_eq!(first.0, second.0);
        assert_eq!(first.1, second.1);
        assert_eq!(png_count(&dir), 1);
    }

    #[test]
    fn compaction_prunes_icons_not_referenced_by_the_index() {
        let temp = test_support::TestDir::new();
        let dir = temp.0.join("icons");
        std::fs::create_dir(&dir).unwrap();
        let red = icon_png([255, 0, 0, 255]);
        let green = icon_png([0, 255, 0, 255]);
        let red_hash = crate::util::sha256_hex(&red);
        std::fs::write(dir.join(format!("{red_hash}.png")), &red).unwrap();
        std::fs::write(dir.join("orphan.png"), &green).unwrap();
        let mut index = HashMap::new();
        index.insert("app:red\u{0}96".to_string(), red_hash);
        save_icon_index(&dir, &index).unwrap();
        assert_eq!(prune_unreferenced_icons(&dir), 1);
        assert_eq!(png_count(&dir), 1);
    }

    #[test]
    fn stable_id_is_deterministic() {
        assert_eq!(
            stable_id(r"C:\App\app.exe", ""),
            stable_id(r"C:\App\app.exe", "")
        );
        assert_ne!(
            stable_id(r"C:\App\app.exe", ""),
            stable_id(r"C:\App\app.exe", "--flag")
        );
    }

    #[test]
    fn stable_id_respects_platform_path_case() {
        #[cfg(windows)]
        assert_eq!(stable_id("App.exe", ""), stable_id("app.exe", ""));
        #[cfg(target_os = "macos")]
        assert_ne!(stable_id("App.app", ""), stable_id("app.app", ""));
    }

    #[cfg(windows)]
    #[test]
    fn missing_target_is_not_launched() {
        let missing = entry(r"C:\definitely-missing-sol-fixture.exe", "");
        let error = launch_entry(&missing).unwrap_err();
        assert_eq!(error.code, APP_NOT_FOUND);
    }
}

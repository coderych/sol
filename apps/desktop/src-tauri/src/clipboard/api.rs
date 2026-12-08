use super::{history, native};
use crate::error::{HostError, HostResult};
use crate::plugins::{assets, bridge, files, sessions};
use crate::state::AppState;
#[cfg(not(target_os = "linux"))]
use clipboard_rs::Clipboard;
use clipboard_rs::ClipboardContent;
use clipboard_rs::common::RustImage;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "剪贴板参数无效")
}
fn field<'a>(value: &'a Value, key: &str) -> HostResult<&'a str> {
    value[key]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 128)
        .ok_or_else(invalid)
}
fn formats(
    text: Option<&str>,
    html: Option<&str>,
    rtf: Option<&str>,
    image: Option<Value>,
    paths: Vec<Value>,
) -> Value {
    // 旧版本可能把“单张图片文件”保存为 paths + image；展示与筛选按图片处理。
    let image_first = prefers_image(&image, &paths);
    let mut payloads = Vec::new();
    if image_first {
        if let Some(image) = image {
            payloads.push(image);
        }
        payloads.push(json!({"kind":"paths","items":paths}));
    } else {
        if !paths.is_empty() {
            payloads.push(json!({"kind":"paths","items":paths}));
        }
        if let Some(image) = image {
            payloads.push(image);
        }
    }
    if text.is_some() || html.is_some() || rtf.is_some() {
        let mut text_value = json!({"kind":"text","text":text.unwrap_or("")});
        if let Some(html) = html {
            text_value["html"] = json!(html);
        }
        if let Some(rtf) = rtf {
            text_value["rtf"] = json!(rtf);
        }
        payloads.push(text_value);
    }
    if payloads.is_empty() {
        return Value::Null;
    }
    let primary = payloads.remove(0);
    json!({"primary":primary,"alternatives":payloads})
}

fn image_name(name: &str) -> bool {
    let extension = name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "jpg"
            | "jpeg"
            | "jfif"
            | "jpe"
            | "jf"
            | "png"
            | "gif"
            | "webp"
            | "bmp"
            | "tif"
            | "tiff"
            | "ico"
            | "avif"
            | "heic"
            | "heif"
    )
}

fn prefers_image(image: &Option<Value>, paths: &[Value]) -> bool {
    image.is_some()
        && paths.len() == 1
        && paths[0]["kind"] == "file"
        && paths[0]["name"].as_str().is_some_and(image_name)
}

pub fn hydrate(
    app: &AppHandle,
    session: &sessions::Session,
    item: &history::Item,
) -> HostResult<Value> {
    let state = app.state::<AppState>();
    let mut grants = state
        .plugins
        .assets
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut paths = Vec::new();
    for path in &item.content.paths {
        let source = path
            .snapshot_asset_id
            .as_ref()
            .map(|id| history::asset_root().join(id))
            .unwrap_or_else(|| PathBuf::from(&path.path));
        let available = path.availability == "available"
            && files::checked(&source).is_ok_and(|p| {
                if path.kind == "folder" {
                    p.is_dir()
                } else {
                    p.is_file()
                }
            });
        let token = if available {
            state
                .plugins
                .files
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .observe(
                    &session.plugin_id,
                    &session.id,
                    &source,
                    path.kind == "folder",
                )?
        } else {
            String::new()
        };
        let mut value = json!({"kind":path.kind,"name":path.name,"pathToken":token,"displayPath":path.path,"availability":if path.availability=="available" && !available {"missing"} else {path.availability.as_str()}});
        let mut byte_size = path.byte_size.filter(|_| path.kind == "file");
        let mut modified_at = path.modified_at;
        if let Some(id) = &path.snapshot_asset_id {
            let (info, _) = history::with_store(app, |store| store.asset(id))?;
            if byte_size.is_none() && path.kind == "file" {
                byte_size = Some(info.byte_size);
            }
            grants.observe_history(&session.plugin_id, &session.id, id)?;
            value["snapshotAssetId"] = json!(id);
        }
        if byte_size.is_none() && path.kind == "file" {
            byte_size = std::fs::metadata(&source).ok().map(|meta| meta.len());
        }
        if modified_at.is_none() && path.kind == "file" {
            modified_at = std::fs::metadata(&source)
                .ok()
                .and_then(|meta| meta.modified().ok())
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|time| time.as_millis() as u64);
        }
        if let Some(size) = byte_size {
            value["byteSize"] = json!(size);
        }
        if let Some(modified) = modified_at {
            value["modifiedAt"] = json!(modified);
        }
        if let Some(error) = &path.error {
            value["error"] = json!(error);
        }
        paths.push(value);
    }
    let image = if let Some(image) = &item.content.image {
        let info = history::with_store(app, |store| store.asset(&image.asset_id)).ok();
        if info.is_some() {
            grants.observe_history(&session.plugin_id, &session.id, &image.asset_id)?;
        }
        let mut value = json!({"kind":"image","assetId":image.asset_id,"mimeType":image.mime_type,"width":image.width,"height":image.height});
        if let Some(name) = &image.name {
            value["name"] = json!(name);
        }
        if let Some((info, _)) = info {
            value["byteSize"] = json!(info.byte_size);
        }
        Some(value)
    } else {
        None
    };
    let mut value = json!({"id":item.id,"content":formats(item.content.text.as_deref(),item.content.html.as_deref(),item.content.rtf.as_deref(),image,paths),"preview":item.preview,"createdAt":item.created_at,"pinned":item.pinned,"snapshotState":item.snapshot_state});
    if let Some(time) = item.last_used_at {
        value["lastUsedAt"] = json!(time);
    }
    if let Some(error) = &item.snapshot_error {
        value["snapshotError"] = json!(error);
    }
    Ok(value)
}

fn hold_input(
    app: &AppHandle,
    session: &sessions::Session,
    request: &bridge::Request,
    id: &str,
) -> HostResult<()> {
    let state = app.state::<AppState>();
    let mut entries = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let current = entries
        .entries
        .get_mut(&session.id)
        .filter(|current| !current.idle.disposing)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "资产所属会话已关闭"))?;
    if request
        .invocation_id
        .as_deref()
        .is_some_and(|id| current.context["invocationId"].as_str() != Some(id))
    {
        return Err(HostError::new("INVALID_CONTEXT", "调用已被替换"));
    }
    current.input_resources.assets.push(id.into());
    Ok(())
}

fn read(
    app: &AppHandle,
    session: &sessions::Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let snapshot = super::capture_current(app, false);
    if snapshot.captured_at == 0 {
        return Err(history::io("clipboard"));
    }
    let state = app.state::<AppState>();
    // 与历史入库一致：单文件图片按图片读取，不把临时文件路径当作粘贴内容。
    let image_only = snapshot.image_path.is_some() && snapshot.file_image;
    let files = if image_only {
        &[][..]
    } else {
        snapshot.original_files.as_slice()
    };
    let mut paths = Vec::new();
    for path in files {
        let source = Path::new(path);
        let folder = source.is_dir();
        let token = state
            .plugins
            .files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .observe(&session.plugin_id, &session.id, source, folder)?;
        paths.push(json!({"kind":if folder {"folder"} else {"file"},"pathToken":token,"name":source.file_name().unwrap_or_default().to_string_lossy(),"displayPath":path,"availability":"available"}));
    }
    let image = snapshot
        .image_path
        .as_ref()
        .map(|path| {
            let info = assets::import_input(app, &session.plugin_id, &session.id, Path::new(path))?;
            if let Err(error) = hold_input(app, session, request, &info.id) {
                app.state::<AppState>()
                    .plugins
                    .assets
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .end_input(&session.plugin_id, &session.id, &info.id);
                assets::collect(app, &info.id);
                return Err(error);
            }
            Ok(
                json!({"kind":"image","assetId":info.id,"mimeType":info.mime_type,"width":info.width,"height":info.height}),
            )
        })
        .transpose()?;
    Ok(formats(
        snapshot.text.as_deref(),
        snapshot.html.as_deref(),
        snapshot.rtf.as_deref(),
        image,
        paths,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PathInput {
    kind: String,
    path_token: String,
    name: String,
    display_path: String,
    availability: String,
    snapshot_asset_id: Option<String>,
    error: Option<Value>,
    #[serde(rename = "byteSize")]
    _byte_size: Option<u64>,
    #[serde(rename = "modifiedAt")]
    _modified_at: Option<u64>,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Payload {
    Text {
        text: String,
        html: Option<String>,
        rtf: Option<String>,
    },
    Image {
        #[serde(rename = "assetId")]
        asset_id: String,
        #[serde(rename = "mimeType")]
        mime_type: String,
        width: u32,
        height: u32,
        #[serde(rename = "byteSize")]
        _byte_size: Option<u64>,
    },
    Paths {
        items: Vec<PathInput>,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContentInput {
    primary: Payload,
    alternatives: Vec<Payload>,
}

struct Prepared {
    contents: Vec<ClipboardContent>,
    lease: Option<PathBuf>,
    image_job: Option<tokio::sync::SemaphorePermit<'static>>,
}
impl Drop for Prepared {
    fn drop(&mut self) {
        if let Some(lease) = &self.lease {
            let _ = std::fs::remove_dir_all(lease);
        }
    }
}
pub(crate) fn lease_root() -> PathBuf {
    crate::paths::root().join(".clipboard-paste")
}
/// 判断路径是否属于宿主回贴时生成的租约目录。
pub(crate) fn is_paste_lease(path: &Path) -> bool {
    let root = lease_root();
    if path.starts_with(&root) {
        return true;
    }
    path.canonicalize()
        .ok()
        .zip(root.canonicalize().ok())
        .is_some_and(|(path, root)| path.starts_with(root))
}
fn create_lease() -> HostResult<PathBuf> {
    std::fs::create_dir_all(lease_root()).map_err(history::io)?;
    files::checked(&lease_root())?;
    let lease = lease_root().join(crate::plugins::id("lease"));
    std::fs::create_dir(&lease).map_err(history::io)?;
    Ok(lease)
}
pub(crate) fn safe_name(name: &str) -> HostResult<()> {
    if name.is_empty()
        || name.len() > 1024
        || name.ends_with(['.', ' '])
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        || matches!(name, "." | "..")
    {
        return Err(invalid());
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
    {
        return Err(invalid());
    }
    Ok(())
}
fn materialize(
    app: &AppHandle,
    id: &str,
    name: &str,
    index: usize,
    prepared: &mut Prepared,
) -> HostResult<String> {
    safe_name(name)?;
    if prepared.lease.is_none() {
        prepared.lease = Some(create_lease()?);
    }
    // 不同来源可有同名文件；独立子目录保持各自原名。
    let parent = prepared.lease.as_ref().unwrap().join(index.to_string());
    std::fs::create_dir(&parent).map_err(history::io)?;
    let (_, bytes) = assets::content(app, id, 128 * 1024 * 1024)?;
    let path = parent.join(name);
    let mut file = std::fs::File::create_new(&path).map_err(history::io)?;
    use std::io::Write;
    file.write_all(&bytes).map_err(history::io)?;
    file.sync_all().map_err(history::io)?;
    Ok(path.to_string_lossy().into_owned())
}
fn add_image(app: &AppHandle, id: &str, prepared: &mut Prepared) -> HostResult<()> {
    if prepared.image_job.is_none() {
        prepared.image_job = Some(crate::plugins::images::job()?);
    }
    let (info, bytes) = assets::content(app, id, 128 * 1024 * 1024)?;
    if !info.mime_type.starts_with("image/") {
        return Err(HostError::new("UNSUPPORTED_FORMAT", "此资产不是图像"));
    }
    // 解码一次同时完成格式与尺寸校验；资产记录已有尺寸时不再为取尺寸重复解码。
    let image = clipboard_rs::RustImageData::from_bytes(&bytes).map_err(history::io)?;
    if let (Some(width), Some(height)) = (info.width, info.height)
        && image.get_size() != (width, height)
    {
        return Err(HostError::new(
            "UNSUPPORTED_FORMAT",
            "图像尺寸与资产记录不符",
        ));
    }
    prepared.contents.push(ClipboardContent::Image(image));
    Ok(())
}
fn add_text(
    text: Option<&str>,
    html: Option<&str>,
    rtf: Option<&str>,
    prepared: &mut Prepared,
) -> HostResult<()> {
    if [text, html, rtf]
        .into_iter()
        .flatten()
        .any(|value| value.contains('\0'))
        || [text, html, rtf]
            .into_iter()
            .flatten()
            .map(str::len)
            .sum::<usize>()
            > 4 * 1024 * 1024
    {
        return Err(invalid());
    }
    if let Some(text) = text {
        prepared.contents.push(ClipboardContent::Text(text.into()));
    }
    if let Some(html) = html {
        prepared.contents.push(ClipboardContent::Html(html.into()));
    }
    if let Some(rtf) = rtf {
        prepared.contents.push(ClipboardContent::Rtf(rtf.into()));
    }
    Ok(())
}
fn prepare_write(
    app: &AppHandle,
    session: &sessions::Session,
    request: &bridge::Request,
) -> HostResult<Prepared> {
    let params = &request.params;
    let mut prepared = Prepared {
        contents: Vec::new(),
        lease: None,
        image_job: None,
    };
    let payloads = match request.method.as_str() {
        "clipboard.writeText" | "clipboard.pasteText" => vec![Payload::Text {
            text: params["text"].as_str().ok_or_else(invalid)?.into(),
            html: None,
            rtf: None,
        }],
        "clipboard.writeImage" | "clipboard.pasteImage" => {
            let id = field(params, "assetId")?;
            let info = assets::info(app, session, id)?;
            vec![Payload::Image {
                asset_id: id.into(),
                mime_type: info.mime_type,
                width: info.width.unwrap_or(0),
                height: info.height.unwrap_or(0),
                _byte_size: None,
            }]
        }
        "clipboard.writePaths" => vec![Payload::Paths {
            items: serde_json::from_value(params["items"].clone()).map_err(|_| invalid())?,
        }],
        _ => {
            let input: ContentInput =
                serde_json::from_value(params["content"].clone()).map_err(|_| invalid())?;
            if input.alternatives.len() > 2 {
                return Err(invalid());
            }
            std::iter::once(input.primary)
                .chain(input.alternatives)
                .collect()
        }
    };
    let mut kinds = std::collections::HashSet::new();
    for payload in payloads {
        let kind = match &payload {
            Payload::Text { .. } => "text",
            Payload::Image { .. } => "image",
            Payload::Paths { .. } => "paths",
        };
        if !kinds.insert(kind) {
            return Err(invalid());
        }
        match payload {
            Payload::Text { text, html, rtf } => {
                add_text(Some(&text), html.as_deref(), rtf.as_deref(), &mut prepared)?
            }
            Payload::Image {
                asset_id,
                mime_type,
                width,
                height,
                ..
            } => {
                let info = assets::info(app, session, &asset_id)?;
                if info.mime_type != mime_type
                    || info.width != Some(width)
                    || info.height != Some(height)
                {
                    return Err(invalid());
                }
                add_image(app, &asset_id, &mut prepared)?;
            }
            Payload::Paths { items } => {
                if items.is_empty() || items.len() > 256 {
                    return Err(invalid());
                }
                let mut paths = Vec::new();
                for (index, item) in items.into_iter().enumerate() {
                    if !matches!(item.kind.as_str(), "file" | "folder")
                        || item.availability != "available"
                        || item.error.is_some()
                        || item.display_path.len() > 32768
                    {
                        return Err(invalid());
                    }
                    if let Some(id) = item.snapshot_asset_id {
                        if item.kind != "file" {
                            return Err(invalid());
                        }
                        assets::info(app, session, &id)?;
                        paths.push(materialize(app, &id, &item.name, index, &mut prepared)?);
                    } else {
                        let state = app.state::<AppState>();
                        let path = state
                            .plugins
                            .files
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .selected(&session.plugin_id, &session.id, &item.path_token)?;
                        if path.is_dir() != (item.kind == "folder") {
                            return Err(HostError::new("TARGET_CHANGED", "文件对象类型已改变"));
                        }
                        paths.push(path.to_string_lossy().into_owned());
                    }
                }
                prepared.contents.push(ClipboardContent::Files(paths));
            }
        }
    }
    Ok(prepared)
}
fn prepare_history(app: &AppHandle, item: &history::Item) -> HostResult<Prepared> {
    if item.snapshot_state != "ready" {
        return Err(HostError::new("TARGET_UNAVAILABLE", "快照尚未完整保存"));
    }
    let mut prepared = Prepared {
        contents: Vec::new(),
        lease: None,
        image_job: None,
    };
    add_text(
        item.content.text.as_deref(),
        item.content.html.as_deref(),
        item.content.rtf.as_deref(),
        &mut prepared,
    )?;
    // 旧记录把单张图片文件同时保存为 paths 与 image；回贴时优先图片并忽略该文件。
    let prefer_image = item.content.image.is_some()
        && item.content.paths.len() == 1
        && item.content.paths[0].kind == "file"
        && image_name(&item.content.paths[0].name);
    let mut image_added = false;
    if let Some(image) = &item.content.image {
        match add_image(app, &image.asset_id, &mut prepared) {
            Ok(()) => image_added = true,
            Err(error) if prefer_image => log::warn!("历史图片不可用，改回贴文件：{error}"),
            Err(error) => return Err(error),
        }
    }
    let mut paths = Vec::new();
    for (index, path) in item.content.paths.iter().enumerate() {
        if prefer_image && image_added && path.kind == "file" {
            continue;
        }
        if path.availability != "available" {
            return Err(HostError::new("TARGET_UNAVAILABLE", "文件快照尚未完整保存"));
        }
        if path.kind == "file" {
            paths.push(materialize(
                app,
                path.snapshot_asset_id.as_deref().ok_or_else(invalid)?,
                &path.name,
                index,
                &mut prepared,
            )?);
        } else {
            let source = files::checked(Path::new(&path.path))
                .map_err(|_| HostError::new("TARGET_UNAVAILABLE", "目录引用已失效"))?;
            if !source.is_dir() {
                return Err(HostError::new("TARGET_UNAVAILABLE", "目录引用已失效"));
            }
            paths.push(source.to_string_lossy().into_owned());
        }
    }
    if !paths.is_empty() {
        prepared.contents.push(ClipboardContent::Files(paths));
    }
    if prepared.contents.is_empty() {
        return Err(HostError::new("TARGET_UNAVAILABLE", "历史内容不可用"));
    }
    Ok(prepared)
}
fn write(
    app: &AppHandle,
    session: &sessions::Session,
    request: &bridge::Request,
    mut prepared: Prepared,
) -> HostResult<()> {
    let state = app.state::<AppState>();
    let _capture = state
        .clipboard_capture
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let _mutation = state.plugins.mutation.blocking_lock();
    bridge::ensure_active(app, &session.id, request)?;
    native::write(app, &session.window, std::mem::take(&mut prepared.contents))?;
    state
        .clipboard_history
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .suppressed_sequence = Some(super::current_sequence());
    // 系统剪贴板已引用物化文件，其租约不随页面或历史项销毁。
    prepared.lease.take();
    Ok(())
}
/// 回贴目标：收起窗口后的即时前台 → 后台跟踪的最近非 Sol 前台 → 唤起时会话快照。
/// 跟踪目标存在但已失效时直接交给底层失败，避免退到更早的无关窗口造成误粘贴；
/// 只有跟踪为空（如开机后的首次唤起）才使用会话快照。
fn preferred_target<T: Clone>(
    fresh: Option<T>,
    tracked: Option<T>,
    snapshot: Option<T>,
    usable: impl Fn(&T) -> bool,
) -> Option<T> {
    if let Some(fresh) = fresh.filter(|target| usable(target)) {
        return Some(fresh);
    }
    match tracked {
        Some(tracked) => Some(tracked),
        None => snapshot
            .clone()
            .filter(|target| usable(target))
            .or(snapshot),
    }
}

/// 固定（always-on-top）的分离窗口保持可见，其余窗口在粘贴前收起。
fn hides_before_paste(is_main: bool, pinned: bool) -> bool {
    is_main || !pinned
}

/// 固定窗口粘贴期间临时取消置顶，离开作用域时恢复，保证失败路径也会还原。
struct RestoreAlwaysOnTop<'a, R: tauri::Runtime> {
    window: &'a tauri::Window<R>,
}
impl<R: tauri::Runtime> Drop for RestoreAlwaysOnTop<'_, R> {
    fn drop(&mut self) {
        if let Err(error) = self.window.set_always_on_top(true) {
            log::warn!("剪贴板回贴：恢复窗口置顶失败：{error}");
        }
    }
}

/// 宿主收起了分离窗口：同步会话可见性，插件页面据此更新自己的状态。
fn mark_owner_hidden(app: &AppHandle, session: &sessions::Session) {
    if let Some(current) = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .get_mut(&session.id)
    {
        current.visible = false;
    }
    sessions::event(app, session, "visibility", &json!(false));
}

/// 等待窗口真正收起；超时仍继续粘贴，避免用户点击后长时间无响应。
fn wait_until_hidden<R: tauri::Runtime>(window: &tauri::Window<R>) {
    let timeout = std::time::Duration::from_millis(250);
    let hidden = native::wait_until(timeout, std::time::Duration::from_millis(10), || {
        !window.is_visible().unwrap_or(false) && !crate::window::is_focused(window)
    });
    if !hidden {
        log::warn!(
            "剪贴板回贴：窗口未在 {} ms 内收起，继续粘贴",
            timeout.as_millis()
        );
    }
}

/// 回贴失败后把被收起的窗口恢复原状：主窗口回到同一插件页，独立窗口重新显示。
fn restore_after_failed_paste(app: &AppHandle, session: &sessions::Session, is_main: bool) {
    if is_main {
        crate::navigation::restore_plugin_after_hide(app, &session.id);
        return;
    }
    if let Ok(current) = sessions::get(app, &session.id)
        && let Err(error) = sessions::present(app, &current)
    {
        log::warn!("剪贴板回贴失败后恢复窗口失败：{error}");
    }
}

pub async fn dispatch(
    app: &AppHandle,
    session: &sessions::Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let app = app.clone();
    let session = session.clone();
    let request = request.clone();
    tauri::async_runtime::spawn_blocking(move || call(&app, &session, &request))
        .await
        .map_err(history::io)?
}
fn call(
    app: &AppHandle,
    session: &sessions::Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    static IO_JOBS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let _job = if matches!(
        request.method.as_str(),
        "clipboard.write"
            | "clipboard.writeImage"
            | "clipboard.writePaths"
            | "clipboard.paste"
            | "clipboard.pasteText"
            | "clipboard.pasteImage"
    ) {
        Some(IO_JOBS.try_acquire().map_err(|_| {
            HostError::new("QUOTA_EXCEEDED", "同时最多处理两个剪贴板文件或图像任务")
        })?)
    } else {
        None
    };
    bridge::ensure_active(app, &session.id, request)?;
    let params = &request.params;
    let result = match request.method.as_str() {
        "clipboard.read" => read(app, session, request)?,
        "clipboard.history.list" => {
            let query: history::Query =
                serde_json::from_value(params["query"].clone()).map_err(|_| invalid())?;
            let (items, next) = history::with_store(app, |store| {
                history::list(
                    &store.connection.lock().unwrap_or_else(|e| e.into_inner()),
                    &query,
                )
            })?;
            let items = items
                .iter()
                .map(|item| hydrate(app, session, item))
                .collect::<HostResult<Vec<_>>>()?;
            let mut page = json!({"items":items});
            if let Some(next) = next {
                page["nextCursor"] = json!(next);
            }
            page
        }
        "clipboard.history.get" => {
            let item = history::with_store(app, |store| {
                history::get(
                    &store.connection.lock().unwrap_or_else(|e| e.into_inner()),
                    field(params, "itemId")?,
                )
            })?;
            item.as_ref()
                .map(|item| hydrate(app, session, item))
                .transpose()?
                .unwrap_or(Value::Null)
        }
        "clipboard.history.remove" | "clipboard.history.pin" => {
            let state = app.state::<AppState>();
            let _mutation = state.plugins.mutation.blocking_lock();
            bridge::ensure_active(app, &session.id, request)?;
            history::with_store(app, |store| {
                let mut connection = store.connection.lock().unwrap_or_else(|e| e.into_inner());
                let transaction = connection.transaction().map_err(history::io)?;
                if request.method.ends_with("remove") {
                    let ids: Vec<String> =
                        serde_json::from_value(params["itemIds"].clone()).map_err(|_| invalid())?;
                    if ids.len() > 100 || ids.iter().any(|id| id.is_empty() || id.len() > 128) {
                        return Err(invalid());
                    }
                    for id in ids {
                        transaction.execute(
                            "INSERT OR IGNORE INTO workspace_clipboard_removal SELECT id FROM clipboard_item WHERE id=?1 AND primary_kind IN ('text','image')",
                            [&id],
                        ).map_err(history::io)?;
                        transaction
                            .execute("DELETE FROM clipboard_item WHERE id=?1", [id])
                            .map_err(history::io)?;
                    }
                } else {
                    let item_id = field(params, "itemId")?;
                    let pinned = params["pinned"].as_bool().ok_or_else(invalid)?;
                    if transaction
                        .execute(
                            "UPDATE clipboard_item SET pinned=?2 WHERE id=?1",
                            params![item_id, pinned],
                        )
                        .map_err(history::io)?
                        == 0
                    {
                        return Err(HostError::new("NOT_FOUND", "历史项已删除"));
                    }
                }
                transaction.commit().map_err(history::io)
            })?;
            drop(_mutation);
            history::changed(app);
            history::maintain(app)?;
            Value::Null
        }
        "clipboard.paste" => {
            let state = app.state::<AppState>();
            let grants = state
                .plugins
                .assets
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let item = history::with_store(app, |store| {
                history::get(
                    &store.connection.lock().unwrap_or_else(|e| e.into_inner()),
                    field(params, "itemId")?,
                )
            })?;
            let Some(item) = item else {
                bridge::ensure_active(app, &session.id, request)?;
                return Ok(
                    json!({"pasted":false,"clipboardRestored":false,"reason":"TARGET_UNAVAILABLE: 历史项已删除"}),
                );
            };
            let prepare_started = std::time::Instant::now();
            let prepared = match prepare_history(app, &item) {
                Ok(prepared) => prepared,
                Err(error) => {
                    bridge::ensure_active(app, &session.id, request)?;
                    return Ok(
                        json!({"pasted":false,"clipboardRestored":false,"reason":format!("{}: {}",error.code,error.message)}),
                    );
                }
            };
            log::info!(
                "剪贴板回贴：内容准备 {} ms（item {}）",
                prepare_started.elapsed().as_millis(),
                item.id
            );
            drop(grants);
            paste_prepared(app, session, request, prepared, Some(&item))?
        }
        "clipboard.pasteText" | "clipboard.pasteImage" => {
            let prepared = prepare_write(app, session, request)?;
            paste_prepared(app, session, request, prepared, None)?
        }
        "clipboard.write"
        | "clipboard.writeText"
        | "clipboard.writeImage"
        | "clipboard.writePaths" => {
            let prepared = prepare_write(app, session, request)?;
            write(app, session, request, prepared)?;
            Value::Null
        }
        _ => return Err(HostError::new("UNSUPPORTED_FEATURE", "未知剪贴板操作")),
    };
    bridge::ensure_active(app, &session.id, request)?;
    Ok(result)
}

/// 写入内容并模拟一次粘贴。历史项会更新使用时间；插件即时内容不进入历史。
fn paste_prepared(
    app: &AppHandle,
    session: &sessions::Session,
    request: &bridge::Request,
    prepared: Prepared,
    item: Option<&history::Item>,
) -> HostResult<Value> {
    // 缺少回贴权限时不要先收起窗口：插件需要留在前台显示授权说明。
    if let Err(error) = native::paste_capability() {
        bridge::ensure_active(app, &session.id, request)?;
        return Ok(
            json!({"pasted":false,"clipboardRestored":false,"reason":format!("{}: {}",error.code,error.message)}),
        );
    }
    // 点击后立即收起窗口，图片解码/编码与粘贴按键在后台完成，避免看起来卡顿。
    let started = std::time::Instant::now();
    bridge::ensure_active(app, &session.id, request)?;
    let owner = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "插件窗口已关闭"))?;
    let is_main = session.window == "main";
    let pinned = !is_main && owner.is_always_on_top().unwrap_or(false);
    let hide = hides_before_paste(is_main, pinned);
    // 固定窗口保持可见，只在粘贴期间取消置顶；失败时由 guard 恢复。
    let _pinned = if hide {
        // 与 bridge/sessions 的隐藏路径一致：先记账屏幕捕获的窗口可见性，再收起。
        crate::plugins::screen::window_hidden(app, &session.window);
        if is_main {
            crate::navigation::hide_main(app, crate::navigation::HideKind::Dismissed);
        } else {
            owner.hide().map_err(history::io)?;
            mark_owner_hidden(app, session);
        }
        wait_until_hidden(&owner);
        None
    } else {
        owner.set_always_on_top(false).map_err(history::io)?;
        Some(RestoreAlwaysOnTop { window: &owner })
    };
    write(app, session, request, prepared)?;
    log::info!(
        "剪贴板回贴：窗口处理完成，内容写入 {} ms",
        started.elapsed().as_millis()
    );
    if let Some(item) = item {
        history::with_store(app, |store| {
            store
                .connection
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .execute(
                    "UPDATE clipboard_item SET last_used_at=?2 WHERE id=?1",
                    params![item.id, crate::plugins::now() as i64],
                )
                .map_err(history::io)?;
            Ok(())
        })?;
    }
    // 窗口收起后，操作系统通常已把前台还给用户原来的应用；即时读取最可靠。
    // 跟踪目标已失效时直接失败，避免退到更早的无关窗口；跟踪为空才回退会话快照。
    let target = preferred_target(
        native::foreground_target(),
        native::live_target(app),
        session.paste_target.clone(),
        native::target_usable,
    );
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.blocking_lock();
    let pasted = native::paste(target);
    drop(_mutation);
    log::info!(
        "剪贴板回贴：自动粘贴完成 {} ms",
        started.elapsed().as_millis()
    );
    if item.is_some() {
        history::changed(app);
    }
    Ok(match pasted {
        Ok(()) => json!({"pasted":true,"clipboardRestored":true}),
        Err(error) => {
            // 窗口已为回贴收起：失败时恢复插件页，否则用户看不到原因也无法手动回贴。
            if hide {
                restore_after_failed_paste(app, session, is_main);
            }
            json!({"pasted":false,"clipboardRestored":true,"reason":format!("{}: {}，请手动粘贴",error.code,error.message)})
        }
    })
}

pub fn cleanup_leases() -> HostResult<()> {
    let root = lease_root();
    if !root.exists() {
        return Ok(());
    }
    let root = files::checked(&root)?;
    let context = super::context::get().map_err(history::io)?;
    let current = if context.has(clipboard_rs::ContentFormat::Files) {
        context.get_files().map_err(history::io)?
    } else {
        Vec::new()
    };
    for entry in std::fs::read_dir(&root).map_err(history::io)? {
        let entry = entry.map_err(history::io)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name
            .strip_prefix("lease-")
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
        {
            continue;
        }
        let path = files::checked(&entry.path())?;
        if !path.is_dir()
            || !path.starts_with(&root)
            || current.iter().any(|file| {
                Path::new(file)
                    .canonicalize()
                    .is_ok_and(|file| file.starts_with(&path))
            })
        {
            continue;
        }
        if path
            .metadata()
            .map_err(history::io)?
            .modified()
            .map_err(history::io)?
            .elapsed()
            .is_ok_and(|age| age.as_secs() > 86400)
        {
            std::fs::remove_dir_all(path).map_err(history::io)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_image_file_is_presented_as_image() {
        let image = Some(json!({"kind":"image"}));
        let photo = json!({"kind":"file","name":"photo.JPG"});
        let jfif = json!({"kind":"file","name":"photo.jfif"});
        let document = json!({"kind":"file","name":"notes.txt"});
        let folder = json!({"kind":"folder","name":"photo.png"});
        assert!(prefers_image(&image, std::slice::from_ref(&photo)));
        assert!(prefers_image(&image, std::slice::from_ref(&jfif)));
        assert!(!prefers_image(&image, std::slice::from_ref(&document)));
        assert!(!prefers_image(&image, std::slice::from_ref(&folder)));
        assert!(!prefers_image(&image, &[]));
        assert!(!prefers_image(&None, std::slice::from_ref(&photo)));
    }

    #[test]
    fn paste_prefers_fresh_then_tracked_then_session_targets() {
        // 收起窗口后的即时前台目标最可信。
        assert_eq!(
            preferred_target(Some(3), Some(2), Some(1), |_| true),
            Some(3)
        );
        // 即时目标不可用（为空或刚失效）时使用后台跟踪到的最近非 Sol 前台。
        assert_eq!(preferred_target(None, Some(2), Some(1), |_| true), Some(2));
        assert_eq!(
            preferred_target(Some(3), Some(2), Some(1), |target| *target != 3),
            Some(2)
        );
        // 跟踪目标已失效时直接失败，不回退到更早的会话快照造成误粘贴。
        assert_eq!(
            preferred_target(Some(3), Some(2), Some(1), |target| *target == 1),
            Some(2)
        );
        // 跟踪为空（如开机后的首次唤起）才回退会话快照。
        assert_eq!(preferred_target(None, None, Some(1), |_| true), Some(1));
        assert_eq!(
            preferred_target::<u8>(None, None, Some(1), |_| false),
            Some(1)
        );
        assert_eq!(preferred_target::<u8>(None, None, None, |_| true), None);
    }

    #[test]
    fn pinned_windows_are_not_hidden_before_paste() {
        assert!(!hides_before_paste(false, true));
        assert!(hides_before_paste(false, false));
        // main 窗口不参与固定分支：启动器总是先收起。
        assert!(hides_before_paste(true, false));
        assert!(hides_before_paste(true, true));
    }
}

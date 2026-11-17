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
use tauri::{AppHandle, Emitter, Manager};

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
    let mut payloads = Vec::new();
    if !paths.is_empty() {
        payloads.push(json!({"kind":"paths","items":paths}));
    }
    if let Some(image) = image {
        payloads.push(image);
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
        if let Some(id) = &path.snapshot_asset_id {
            history::with_store(app, |store| store.asset(id))?;
            grants.observe(&session.plugin_id, &session.id, id)?;
            value["snapshotAssetId"] = json!(id);
        }
        if let Some(error) = &path.error {
            value["error"] = json!(error);
        }
        paths.push(value);
    }
    let image = if let Some(image) = &item.content.image {
        if history::with_store(app, |store| store.asset(&image.asset_id)).is_ok() {
            grants.observe(&session.plugin_id, &session.id, &image.asset_id)?;
        }
        Some(
            json!({"kind":"image","assetId":image.asset_id,"mimeType":image.mime_type,"width":image.width,"height":image.height}),
        )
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

fn read(app: &AppHandle, session: &sessions::Session) -> HostResult<Value> {
    let snapshot = super::capture_current(app, false);
    if snapshot.captured_at == 0 {
        return Err(history::io("clipboard"));
    }
    let state = app.state::<AppState>();
    let mut paths = Vec::new();
    for path in &snapshot.original_files {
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
    let image = if paths.is_empty() || snapshot.native_image {
        snapshot.image_path.as_ref().map(|path| assets::import_input(app,&session.plugin_id,&session.id,Path::new(path)).map(|info| json!({"kind":"image","assetId":info.id,"mimeType":info.mime_type,"width":info.width,"height":info.height}))).transpose()?
    } else {
        None
    };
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
fn lease_root() -> PathBuf {
    crate::paths::root().join(".clipboard-paste")
}
fn create_lease() -> HostResult<PathBuf> {
    std::fs::create_dir_all(lease_root()).map_err(history::io)?;
    files::checked(&lease_root())?;
    let lease = lease_root().join(crate::plugins::id("lease"));
    std::fs::create_dir(&lease).map_err(history::io)?;
    Ok(lease)
}
fn safe_name(name: &str) -> HostResult<()> {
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
    assets::image_dimensions(&bytes, &info.mime_type)?;
    let image = clipboard_rs::RustImageData::from_bytes(&bytes).map_err(history::io)?;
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
        "clipboard.writeText" => vec![Payload::Text {
            text: params["text"].as_str().ok_or_else(invalid)?.into(),
            html: None,
            rtf: None,
        }],
        "clipboard.writeImage" => {
            let id = field(params, "assetId")?;
            let info = assets::info(app, session, id)?;
            vec![Payload::Image {
                asset_id: id.into(),
                mime_type: info.mime_type,
                width: info.width.unwrap_or(0),
                height: info.height.unwrap_or(0),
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
    if let Some(image) = &item.content.image {
        add_image(app, &image.asset_id, &mut prepared)?;
    }
    let mut paths = Vec::new();
    for (index, path) in item.content.paths.iter().enumerate() {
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
        "clipboard.write" | "clipboard.writeImage" | "clipboard.writePaths" | "clipboard.paste"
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
        "clipboard.read" => read(app, session)?,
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
                        transaction
                            .execute("DELETE FROM clipboard_item WHERE id=?1", [id])
                            .map_err(history::io)?;
                    }
                } else if transaction
                    .execute(
                        "UPDATE clipboard_item SET pinned=?2 WHERE id=?1",
                        params![
                            field(params, "itemId")?,
                            params["pinned"].as_bool().ok_or_else(invalid)?
                        ],
                    )
                    .map_err(history::io)?
                    == 0
                {
                    return Err(HostError::new("NOT_FOUND", "历史项已删除"));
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
            let prepared = match prepare_history(app, &item) {
                Ok(prepared) => prepared,
                Err(error) => {
                    bridge::ensure_active(app, &session.id, request)?;
                    return Ok(
                        json!({"pasted":false,"clipboardRestored":false,"reason":format!("{}: {}",error.code,error.message)}),
                    );
                }
            };
            drop(grants);
            write(app, session, request, prepared)?;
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
            let target = session.paste_target.clone();
            let _mutation = state.plugins.mutation.blocking_lock();
            bridge::ensure_active(app, &session.id, request)?;
            let owner = app
                .get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "插件窗口已关闭"))?;
            owner.hide().map_err(history::io)?;
            if session.window == "main" {
                let _ = app.emit("window:hidden", ());
            }
            let pasted = native::paste(target);
            drop(_mutation);
            history::changed(app);
            match pasted {
                Ok(()) => json!({"pasted":true,"clipboardRestored":true}),
                Err(error) => {
                    json!({"pasted":false,"clipboardRestored":true,"reason":format!("{}: {}，请手动粘贴",error.code,error.message)})
                }
            }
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

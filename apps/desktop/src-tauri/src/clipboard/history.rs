use crate::error::{HostError, HostResult};
use crate::settings::ClipboardHistorySettings;
use crate::state::AppState;
use crate::usage::UsageStore;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

#[derive(Default)]
pub struct State {
    pub suppressed_sequence: Option<u64>,
    pub pending_images: HashSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Failure {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoredPath {
    pub path: String,
    pub name: String,
    pub kind: String,
    pub availability: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot_asset_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Failure>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoredImage {
    pub asset_id: String,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
}

// 持久载荷不包含会话令牌，保留一次复制的所有原生格式。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Content {
    pub text: Option<String>,
    pub html: Option<String>,
    pub rtf: Option<String>,
    pub image: Option<StoredImage>,
    pub paths: Vec<StoredPath>,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: String,
    pub content: Content,
    pub preview: String,
    pub created_at: u64,
    pub last_used_at: Option<u64>,
    pub pinned: bool,
    pub snapshot_state: String,
    pub snapshot_error: Option<Failure>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub pinned_only: bool,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    pinned: bool,
    created_at: u64,
    id: String,
    filter: String,
}

pub fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "剪贴板历史操作失败")
}
fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "剪贴板历史参数无效")
}
fn failure(code: &str, message: &str) -> Failure {
    Failure {
        code: code.into(),
        message: message.into(),
    }
}
pub fn asset_root() -> PathBuf {
    crate::paths::root().join("assets")
}
pub fn with_store<T>(
    app: &AppHandle,
    action: impl FnOnce(&UsageStore) -> HostResult<T>,
) -> HostResult<T> {
    let state = app.state::<AppState>();
    let usage = state.usage.lock().unwrap_or_else(|e| e.into_inner());
    action(
        usage
            .as_ref()
            .filter(|store| !store.in_memory)
            .ok_or_else(|| io("database"))?,
    )
}
fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Item> {
    let content: String = row.get(1)?;
    let error: Option<String> = row.get(7)?;
    let decode = |error: serde_json::Error| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(error))
    };
    Ok(Item {
        id: row.get(0)?,
        content: serde_json::from_str(&content).map_err(decode)?,
        preview: row.get(2)?,
        created_at: row.get::<_, i64>(3)? as u64,
        last_used_at: row.get::<_, Option<i64>>(4)?.map(|time| time as u64),
        pinned: row.get(5)?,
        snapshot_state: row.get(6)?,
        snapshot_error: error
            .map(|error| serde_json::from_str(&error))
            .transpose()
            .map_err(decode)?,
    })
}
const COLUMNS: &str =
    "id,payload_json,preview,created_at,last_used_at,pinned,snapshot_state,snapshot_error";
pub fn get(connection: &Connection, id: &str) -> HostResult<Option<Item>> {
    connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM clipboard_item WHERE id=?1"),
            [id],
            row,
        )
        .optional()
        .map_err(io)
}
pub fn list(connection: &Connection, query: &Query) -> HostResult<(Vec<Item>, Option<String>)> {
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit)
        || query.query.len() > 1024
        || query.kinds.len() > 4
        || query
            .kinds
            .iter()
            .any(|kind| !matches!(kind.as_str(), "text" | "image" | "file" | "folder"))
    {
        return Err(invalid());
    }
    let filter = hash(
        &serde_json::to_vec(&json!([query.query, query.kinds, query.pinned_only])).map_err(io)?,
    );
    let cursor = query
        .cursor
        .as_ref()
        .map(|encoded| {
            if encoded.len() > 2048 || encoded.len() % 2 != 0 {
                return Err(invalid());
            }
            let bytes = (0..encoded.len())
                .step_by(2)
                .map(|i| {
                    u8::from_str_radix(encoded.get(i..i + 2).ok_or_else(invalid)?, 16)
                        .map_err(|_| invalid())
                })
                .collect::<HostResult<Vec<_>>>()?;
            let cursor: Cursor = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
            if cursor.filter != filter
                || cursor.id.len() > 128
                || cursor.created_at > i64::MAX as u64
            {
                return Err(invalid());
            }
            Ok(cursor)
        })
        .transpose()?;
    let mut statement = connection.prepare(&format!("SELECT {COLUMNS} FROM clipboard_item
        WHERE (?1=0 OR pinned=1) AND (?2='' OR instr(lower(preview),lower(?2))>0 OR instr(lower(COALESCE(json_extract(payload_json,'$.text'),'')),lower(?2))>0)
        AND (?3='[]' OR EXISTS(SELECT 1 FROM json_each(?3) q WHERE
            (q.value='text' AND json_extract(payload_json,'$.text') IS NOT NULL) OR
            (q.value='image' AND json_extract(payload_json,'$.image') IS NOT NULL) OR
            EXISTS(SELECT 1 FROM json_each(payload_json,'$.paths') p WHERE json_extract(p.value,'$.kind')=q.value)))
        AND (?4=0 OR (pinned,created_at,id)<(?5,?6,?7))
        ORDER BY pinned DESC,created_at DESC,id DESC LIMIT ?8")).map_err(io)?;
    let rows = statement
        .query_map(
            params![
                query.pinned_only,
                query.query,
                serde_json::to_string(&query.kinds).map_err(io)?,
                cursor.is_some(),
                cursor.as_ref().is_some_and(|c| c.pinned),
                cursor.as_ref().map_or(0, |c| c.created_at as i64),
                cursor.as_ref().map_or("", |c| c.id.as_str()),
                limit + 1
            ],
            row,
        )
        .map_err(io)?;
    let mut items = Vec::new();
    let mut bytes = 0;
    let mut more = false;
    for item in rows {
        let item = item.map_err(io)?;
        let size = serde_json::to_vec(&item.content).map_err(io)?.len();
        if items.len() == limit as usize || (!items.is_empty() && bytes + size > 8 * 1024 * 1024) {
            more = true;
            break;
        }
        bytes += size;
        items.push(item);
    }
    let next = if more {
        let last = items.last().unwrap();
        Some(
            serde_json::to_vec(&Cursor {
                pinned: last.pinned,
                created_at: last.created_at,
                id: last.id.clone(),
                filter,
            })
            .map_err(io)?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        )
    } else {
        None
    };
    Ok((items, next))
}

pub fn prune(
    connection: &mut Connection,
    settings: &ClipboardHistorySettings,
    now: u64,
) -> HostResult<bool> {
    let transaction = connection.transaction().map_err(io)?;
    let expired = transaction
        .execute(
            "DELETE FROM clipboard_item WHERE pinned=0 AND created_at<?1",
            [now.saturating_sub(settings.retention_days * 86400000) as i64],
        )
        .map_err(io)?;
    let excess = transaction.execute("DELETE FROM clipboard_item WHERE pinned=0 AND id NOT IN (SELECT id FROM clipboard_item WHERE pinned=0 ORDER BY created_at DESC,id DESC LIMIT ?1)",[settings.max_items as i64]).map_err(io)?;
    transaction.commit().map_err(io)?;
    Ok(expired + excess > 0)
}

fn save_item(connection: &Connection, item: &Item) -> HostResult<()> {
    connection.execute("UPDATE clipboard_item SET payload_json=?2,snapshot_state=?3,snapshot_error=?4 WHERE id=?1",params![item.id,serde_json::to_string(&item.content).map_err(io)?,item.snapshot_state,item.snapshot_error.as_ref().map(serde_json::to_string).transpose().map_err(io)?]).map_err(io)?;
    Ok(())
}
pub struct Job {
    item: Item,
    image_path: Option<String>,
    dimensions: Option<(u32, u32)>,
    file_stamps: Vec<Option<Stamp>>,
}
#[derive(Clone, PartialEq, Serialize)]
struct Stamp {
    size: u64,
    modified: Option<u128>,
    identity: (u64, u64),
}
fn stamp(file: &std::fs::File) -> HostResult<Stamp> {
    let metadata = file.metadata().map_err(io)?;
    Ok(Stamp {
        size: metadata.len(),
        modified: metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|time| time.as_nanos()),
        identity: super::native::file_identity(file)?,
    })
}
pub fn record(app: &AppHandle, snapshot: &super::ClipboardSnapshot) -> HostResult<Option<Job>> {
    let state = app.state::<AppState>();
    if state
        .clipboard_history
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .suppressed_sequence
        == Some(snapshot.sequence)
    {
        return Ok(None);
    }
    let mut content = Content {
        text: snapshot.text.clone(),
        html: snapshot.html.clone(),
        rtf: snapshot.rtf.clone(),
        ..Content::default()
    };
    for path in &snapshot.original_files {
        let folder = Path::new(path).is_dir();
        content.paths.push(StoredPath {
            path: path.clone(),
            name: Path::new(path)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            kind: if folder { "folder" } else { "file" }.into(),
            availability: if folder { "available" } else { "saving" }.into(),
            snapshot_asset_id: None,
            error: None,
        });
    }
    let image_path = (content.paths.is_empty() || snapshot.native_image)
        .then(|| snapshot.image_path.clone())
        .flatten();
    if content.text.is_none()
        && content.html.is_none()
        && content.rtf.is_none()
        && content.paths.is_empty()
        && image_path.is_none()
    {
        return Ok(None);
    }
    // 限制单项文本体积，避免后台采集把任意大的外部载荷写入数据库。
    if [&content.text, &content.html, &content.rtf]
        .into_iter()
        .flatten()
        .map(String::len)
        .sum::<usize>()
        > 4 * 1024 * 1024
        || content.paths.len() > 256
    {
        return Err(HostError::new("QUOTA_EXCEEDED", "剪贴板内容超过历史限额"));
    }
    let image_hash = image_path
        .as_ref()
        .map(|path| std::fs::read(path).map(|bytes| hash(&bytes)).map_err(io))
        .transpose()?;
    let file_stamps = content
        .paths
        .iter()
        .map(|path| {
            if path.kind == "file" {
                crate::plugins::files::checked(Path::new(&path.path))
                    .and_then(|path| std::fs::File::open(path).map_err(io))
                    .and_then(|file| stamp(&file))
                    .ok()
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    let digest = hash(&serde_json::to_vec(&json!([content, image_hash, file_stamps])).map_err(io)?);
    if image_path.is_some() {
        let dimensions = snapshot
            .image_width
            .zip(snapshot.image_height)
            .ok_or_else(|| io("dimensions"))?;
        content.image = Some(StoredImage {
            asset_id: crate::plugins::id("asset"),
            mime_type: "image/png".into(),
            width: dimensions.0,
            height: dimensions.1,
        });
    }
    let pending = image_path.is_some() || content.paths.iter().any(|path| path.kind == "file");
    let preview = if !content.paths.is_empty() {
        content
            .paths
            .iter()
            .map(|path| path.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    } else if image_path.is_some() {
        "图片".into()
    } else {
        content
            .text
            .clone()
            .or(content.html.clone())
            .or(content.rtf.clone())
            .unwrap_or_default()
    }
    .chars()
    .take(256)
    .collect::<String>();
    let item = Item {
        id: crate::plugins::id("clipboard"),
        content,
        preview,
        created_at: snapshot.captured_at,
        last_used_at: None,
        pinned: false,
        snapshot_state: if pending { "saving" } else { "ready" }.into(),
        snapshot_error: None,
    };
    let added = with_store(app, |store| {
        let mut connection = store.connection.lock().unwrap_or_else(|e| e.into_inner());
        let transaction = connection.transaction().map_err(io)?;
        let previous: Option<String> = transaction
            .query_row(
                "SELECT content_hash FROM clipboard_item ORDER BY created_at DESC,id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(io)?;
        if previous.as_deref() == Some(&digest) {
            return Ok(false);
        }
        transaction.execute("INSERT INTO clipboard_item(id,primary_kind,payload_json,preview,content_hash,snapshot_state,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![item.id,if !item.content.paths.is_empty() {"paths"} else if image_path.is_some() {"image"} else {"text"},serde_json::to_string(&item.content).map_err(io)?,item.preview,digest,item.snapshot_state,item.created_at as i64]).map_err(io)?;
        transaction.commit().map_err(io)?;
        Ok(true)
    })?;
    if !added {
        return Ok(None);
    }
    if let Some(path) = &image_path {
        state
            .clipboard_history
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_images
            .insert(path.clone());
    }
    changed(app);
    Ok(pending.then_some(Job {
        item,
        image_path,
        dimensions: snapshot.image_width.zip(snapshot.image_height),
        file_stamps,
    }))
}

struct CopiedAsset {
    id: String,
    size: u64,
    hash: String,
    path: PathBuf,
}
impl Drop for CopiedAsset {
    fn drop(&mut self) {
        if !self.id.is_empty() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}
fn copy_asset(
    root: &Path,
    source: &Path,
    limit: u64,
    reserved_id: Option<&str>,
    expected: Option<&Stamp>,
) -> HostResult<CopiedAsset> {
    let canonical = crate::plugins::files::checked(source)?;
    let mut input = std::fs::File::open(&canonical).map_err(io)?;
    let before = input.metadata().map_err(io)?;
    if !before.is_file() {
        return Err(HostError::new("TARGET_CHANGED", "快照来源不再是文件"));
    }
    if before.len() > limit {
        return Err(HostError::new("QUOTA_EXCEEDED", "文件超过快照容量限制"));
    }
    let identity = super::native::file_identity(&input)?;
    if expected.is_some_and(|expected| stamp(&input).ok().as_ref() != Some(expected)) {
        return Err(HostError::new("TARGET_CHANGED", "排队期间来源文件已改变"));
    }
    std::fs::create_dir_all(root).map_err(io)?;
    crate::plugins::files::checked(root)?;
    let id = reserved_id.map_or_else(|| crate::plugins::id("asset"), str::to_owned);
    let mut copied = CopiedAsset {
        path: root.join(&id),
        id,
        size: 0,
        hash: String::new(),
    };
    let mut output = std::fs::File::create_new(&copied.path).map_err(io)?;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let length = input.read(&mut buffer).map_err(io)?;
        if length == 0 {
            break;
        }
        copied.size += length as u64;
        if copied.size > limit {
            return Err(HostError::new("QUOTA_EXCEEDED", "文件超过快照容量限制"));
        }
        digest.update(&buffer[..length]);
        output.write_all(&buffer[..length]).map_err(io)?;
    }
    output.sync_all().map_err(io)?;
    let after = input.metadata().map_err(io)?;
    let reopened = std::fs::File::open(crate::plugins::files::checked(source)?).map_err(io)?;
    if copied.size != before.len()
        || before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
        || identity != super::native::file_identity(&reopened)?
        || canonical != crate::plugins::files::checked(source)?
    {
        return Err(HostError::new("TARGET_CHANGED", "复制期间来源文件已改变"));
    }
    copied.hash = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(copied)
}
fn attach(
    app: &AppHandle,
    item: &Item,
    copied: &mut CopiedAsset,
    role: &str,
    mime: &str,
    dimensions: Option<(u32, u32)>,
    settings: &ClipboardHistorySettings,
) -> HostResult<bool> {
    with_store(app, |store| {
        let mut connection = store.connection.lock().unwrap_or_else(|e| e.into_inner());
        let transaction = connection.transaction().map_err(io)?;
        if get(&transaction, &item.id)?.is_none() {
            return Ok(false);
        }
        if role == "file-snapshot" {
            let used: i64=transaction.query_row("SELECT COALESCE(SUM(a.byte_size),0) FROM asset a WHERE EXISTS(SELECT 1 FROM clipboard_asset c WHERE c.asset_id=a.id AND c.role='file-snapshot')",[],|row| row.get(0)).map_err(io)?;
            if (used as u64).saturating_add(copied.size) > settings.max_total_file_bytes {
                return Err(HostError::new("QUOTA_EXCEEDED", "文件快照总量超过容量限制"));
            }
        }
        transaction.execute("INSERT INTO asset(id,relative_path,mime_type,byte_size,content_hash,created_at,width,height) VALUES(?1,?1,?2,?3,?4,?5,?6,?7)",params![copied.id,mime,copied.size as i64,copied.hash,crate::plugins::now() as i64,dimensions.map(|d| d.0),dimensions.map(|d| d.1)]).map_err(io)?;
        transaction
            .execute(
                "INSERT INTO clipboard_asset VALUES(?1,?2,?3)",
                params![item.id, copied.id, role],
            )
            .map_err(io)?;
        save_item(&transaction, item)?;
        transaction.commit().map_err(io)?;
        copied.id.clear();
        Ok(true)
    })
}
pub fn finish(app: &AppHandle, mut job: Job, unavailable: bool) {
    let settings = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .value
        .clipboard_history
        .clone();
    for index in 0..job.item.content.paths.len() {
        if job.item.content.paths[index].kind == "folder" {
            continue;
        }
        let result = if unavailable {
            Err(HostError::new("QUOTA_EXCEEDED", "快照队列已满"))
        } else {
            copy_asset(
                &asset_root(),
                Path::new(&job.item.content.paths[index].path),
                settings.max_file_bytes,
                None,
                job.file_stamps[index].as_ref(),
            )
            .and_then(|mut copied| {
                job.item.content.paths[index].snapshot_asset_id = Some(copied.id.clone());
                job.item.content.paths[index].availability = "available".into();
                attach(
                    app,
                    &job.item,
                    &mut copied,
                    "file-snapshot",
                    "application/octet-stream",
                    None,
                    &settings,
                )
            })
        };
        if let Err(error) = result {
            let path = &mut job.item.content.paths[index];
            path.snapshot_asset_id = None;
            path.availability = "failed".into();
            path.error = Some(failure(&error.code, &error.message));
        }
    }
    if let Some(path) = &job.image_path {
        let result = if unavailable {
            Err(HostError::new("QUOTA_EXCEEDED", "快照队列已满"))
        } else {
            if job.dimensions.is_none_or(|(width, height)| {
                width == 0 || height == 0 || width as u64 * height as u64 > 32_000_000
            }) {
                Err(HostError::new(
                    "QUOTA_EXCEEDED",
                    "历史图像超过 32M 像素限制",
                ))
            } else {
                copy_asset(
                    &asset_root(),
                    Path::new(path),
                    128 * 1024 * 1024,
                    job.item
                        .content
                        .image
                        .as_ref()
                        .map(|image| image.asset_id.as_str()),
                    None,
                )
                .and_then(|mut copied| {
                    let dimensions = job.dimensions.ok_or_else(|| io("dimensions"))?;
                    job.item.content.image = Some(StoredImage {
                        asset_id: copied.id.clone(),
                        mime_type: "image/png".into(),
                        width: dimensions.0,
                        height: dimensions.1,
                    });
                    attach(
                        app,
                        &job.item,
                        &mut copied,
                        "image",
                        "image/png",
                        Some(dimensions),
                        &settings,
                    )
                })
            }
        };
        if let Err(error) = result {
            job.item.snapshot_error = Some(failure(&error.code, &error.message));
        }
        app.state::<AppState>()
            .clipboard_history
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_images
            .remove(path);
    }
    let errors: Vec<_> = job
        .item
        .content
        .paths
        .iter()
        .filter_map(|p| p.error.clone())
        .collect();
    if job.item.snapshot_error.is_none() {
        job.item.snapshot_error = errors.first().cloned();
    }
    job.item.snapshot_state = if job.item.snapshot_error.is_none() {
        "ready"
    } else if job
        .item
        .content
        .paths
        .iter()
        .any(|p| p.availability == "available")
        || job.item.content.text.is_some()
    {
        "partial"
    } else {
        "failed"
    }
    .into();
    if let Err(error) = with_store(app, |store| {
        save_item(
            &store.connection.lock().unwrap_or_else(|e| e.into_inner()),
            &job.item,
        )
    }) {
        log::warn!("剪贴板快照状态保存失败：{error}");
    }
    changed(app);
}
pub fn changed(app: &AppHandle) {
    let sessions: Vec<_> = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .values()
        .cloned()
        .collect();
    for session in sessions {
        if crate::plugins::installed(app, &session.plugin_id).is_ok_and(|plugin| {
            plugin.enabled && plugin.permissions.iter().any(|p| p == "clipboard:history")
        }) {
            crate::plugins::sessions::event(app, &session, "clipboard-history", &json!({}));
        }
    }
}
pub fn maintain(app: &AppHandle) -> HostResult<()> {
    if let Err(error) = super::api::cleanup_leases() {
        log::warn!("剪贴板文件租约清理失败：{error}");
    }
    let settings = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .value
        .clipboard_history
        .clone();
    let removed = with_store(app, |store| {
        prune(
            &mut store.connection.lock().unwrap_or_else(|e| e.into_inner()),
            &settings,
            crate::plugins::now(),
        )
    })?;
    if removed {
        changed(app);
    }
    // 外键及会话仍保护正在显示的资产；只尝试回收宿主历史的孤立资产。
    let ids = with_store(app, |store| {
        let connection = store.connection.lock().unwrap_or_else(|e| e.into_inner());
        let mut statement=connection.prepare("SELECT id FROM asset WHERE owner_plugin_id IS NULL AND NOT EXISTS(SELECT 1 FROM clipboard_asset c WHERE c.asset_id=asset.id)").map_err(io)?;
        statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(io)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(io)
    })?;
    for id in ids {
        crate::plugins::assets::collect(app, &id);
    }
    Ok(())
}
pub fn recover(app: &AppHandle) -> HostResult<()> {
    with_store(app, |store| {
        let connection = store.connection.lock().unwrap_or_else(|e| e.into_inner());
        let mut statement = connection
            .prepare(&format!(
                "SELECT {COLUMNS} FROM clipboard_item WHERE snapshot_state='saving'"
            ))
            .map_err(io)?;
        let items = statement
            .query_map([], row)
            .map_err(io)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(io)?;
        drop(statement);
        for mut item in items {
            let error = failure("IO_ERROR", "快照保存被中断，请重新复制来源内容");
            for path in &mut item.content.paths {
                if path.availability == "saving" {
                    path.availability = "failed".into();
                    path.error = Some(error.clone());
                }
            }
            let image_ready=item.content.image.as_ref().is_some_and(|image| connection.query_row("SELECT EXISTS(SELECT 1 FROM clipboard_asset WHERE item_id=?1 AND asset_id=?2)",params![item.id,image.asset_id],|row| row.get::<_,bool>(0)).unwrap_or(false));
            item.snapshot_state = if image_ready
                || item
                    .content
                    .paths
                    .iter()
                    .any(|p| p.availability == "available")
            {
                "partial"
            } else {
                "failed"
            }
            .into();
            item.snapshot_error = Some(error);
            save_item(&connection, &item)?;
        }
        Ok(())
    })?;
    maintain(app)
}

pub fn validate(connection: &Connection) -> HostResult<()> {
    let mut statement = connection
        .prepare(&format!(
            "SELECT {COLUMNS},primary_kind FROM clipboard_item"
        ))
        .map_err(io)?;
    for item in statement
        .query_map([], |record| Ok((row(record)?, record.get::<_, String>(8)?)))
        .map_err(io)?
    {
        let (item, primary_kind) = item.map_err(io)?;
        let content = &item.content;
        let expected_kind = if !content.paths.is_empty() {
            "paths"
        } else if content.image.is_some() {
            "image"
        } else {
            "text"
        };
        if !item
            .id
            .strip_prefix("clipboard-")
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
            || primary_kind != expected_kind
            || item.created_at > i64::MAX as u64
            || item.last_used_at.is_some_and(|time| time > i64::MAX as u64)
            || (content.paths.is_empty()
                && content.image.is_none()
                && [&content.text, &content.html, &content.rtf]
                    .iter()
                    .all(|value| value.as_ref().is_none_or(String::is_empty)))
            || content.paths.len() > 256
            || item.preview.chars().count() > 256
            || [&content.text, &content.html, &content.rtf]
                .into_iter()
                .flatten()
                .map(String::len)
                .sum::<usize>()
                > 4 * 1024 * 1024
        {
            return Err(invalid());
        }
        let mut expected = std::collections::BTreeMap::new();
        for path in &content.paths {
            if !matches!(path.kind.as_str(), "file" | "folder")
                || !matches!(
                    path.availability.as_str(),
                    "available" | "saving" | "failed" | "missing"
                )
                || path.path.is_empty()
                || path.path.len() > 32768
                || path.path.contains('\0')
                || path.name.is_empty()
                || path.name.len() > 1024
            {
                return Err(invalid());
            }
            if let Some(id) = &path.snapshot_asset_id {
                if path.kind != "file" || path.availability != "available" {
                    return Err(invalid());
                }
                expected.insert(id.clone(), "file-snapshot".to_string());
            } else if path.kind == "file" && path.availability == "available" {
                return Err(invalid());
            }
            if item.snapshot_state == "ready"
                && (path.availability != "available" || path.error.is_some())
            {
                return Err(invalid());
            }
        }
        if let Some(image) = &content.image {
            if image.width == 0
                || image.height == 0
                || image.mime_type != "image/png"
                || !image
                    .asset_id
                    .strip_prefix("asset-")
                    .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
            {
                return Err(invalid());
            }
            let attached = connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM clipboard_asset WHERE item_id=?1 AND asset_id=?2)",
                    params![item.id, image.asset_id],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(io)?;
            if (item.snapshot_state == "ready" && !attached)
                || ((attached || item.snapshot_state == "ready")
                    && image.width as u64 * image.height as u64 > 32_000_000)
            {
                return Err(invalid());
            }
            if attached {
                expected.insert(image.asset_id.clone(), "image".into());
            }
        }
        let mut refs=connection.prepare("SELECT c.asset_id,c.role,a.owner_plugin_id,a.mime_type,a.width,a.height FROM clipboard_asset c JOIN asset a ON a.id=c.asset_id WHERE c.item_id=?1").map_err(io)?;
        let actual = refs
            .query_map([&item.id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<u32>>(4)?,
                    row.get::<_, Option<u32>>(5)?,
                ))
            })
            .map_err(io)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(io)?;
        if actual.len() != expected.len() {
            return Err(invalid());
        }
        for (id, role, owner, mime, width, height) in actual {
            if owner.is_some() || expected.get(&id) != Some(&role) {
                return Err(invalid());
            }
            if role == "image"
                && content.image.as_ref().is_none_or(|image| {
                    mime != image.mime_type
                        || width != Some(image.width)
                        || height != Some(image.height)
                })
            {
                return Err(invalid());
            }
        }
        if item.snapshot_state == "ready" && item.snapshot_error.is_some() {
            return Err(invalid());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Directory(PathBuf);
    impl Directory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(crate::plugins::id("sol-history-test"));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn insert(connection: &Connection, time: i64, pinned: bool, text: &str) -> String {
        let id = crate::plugins::id("clipboard");
        let content = Content {
            text: Some(text.into()),
            ..Content::default()
        };
        connection.execute("INSERT INTO clipboard_item(id,primary_kind,payload_json,preview,content_hash,snapshot_state,created_at,pinned) VALUES(?1,'text',?2,?3,'digest','ready',?4,?5)",params![id,serde_json::to_string(&content).unwrap(),text.chars().take(256).collect::<String>(),time,pinned]).unwrap();
        id
    }
    #[test]
    fn keyset_pagination_orders_pins_and_timestamp_ties_and_binds_the_filter() {
        let store = crate::usage::test_store(Path::new(":memory:"));
        let connection = store.connection.lock().unwrap();
        let a = insert(&connection, 100, false, "Alpha");
        let b = insert(&connection, 100, false, "Beta");
        let pin = insert(&connection, 1, true, "old pin");
        let query = Query {
            limit: Some(1),
            ..Query::default()
        };
        let (first, cursor) = list(&connection, &query).unwrap();
        assert_eq!(first[0].id, pin);
        let query = Query { cursor, ..query };
        let (second, cursor) = list(&connection, &query).unwrap();
        assert_eq!(second[0].id, std::cmp::max(a.clone(), b.clone()));
        let (third, cursor) = list(
            &connection,
            &Query {
                cursor,
                ..Query {
                    limit: Some(1),
                    ..Query::default()
                }
            },
        )
        .unwrap();
        assert_eq!(third[0].id, std::cmp::min(a, b));
        assert!(cursor.is_none());
        assert!(
            list(
                &connection,
                &Query {
                    query: "other".into(),
                    ..query
                }
            )
            .is_err()
        );
        assert_eq!(
            list(
                &connection,
                &Query {
                    query: "ALP".into(),
                    ..Query::default()
                }
            )
            .unwrap()
            .0
            .len(),
            1
        );
        assert!(
            list(
                &connection,
                &Query {
                    limit: Some(101),
                    ..Query::default()
                }
            )
            .is_err()
        );
        assert!(
            list(
                &connection,
                &Query {
                    cursor: Some("💥".into()),
                    ..Query::default()
                }
            )
            .is_err()
        );
        assert!(
            list(
                &connection,
                &Query {
                    kinds: vec!["paths".into()],
                    ..Query::default()
                }
            )
            .is_err()
        );
    }
    #[test]
    fn retention_and_count_prune_only_unpinned_items() {
        let store = crate::usage::test_store(Path::new(":memory:"));
        let mut connection = store.connection.lock().unwrap();
        let pin = insert(&connection, 1, true, "pin");
        insert(&connection, 1, false, "expired");
        let now = 2 * 86400000;
        insert(&connection, now - 10, false, "older");
        let last = insert(&connection, now, false, "latest");
        assert!(
            prune(
                &mut connection,
                &ClipboardHistorySettings {
                    max_items: 1,
                    retention_days: 1,
                    ..ClipboardHistorySettings::default()
                },
                now as u64
            )
            .unwrap()
        );
        let items = list(&connection, &Query::default()).unwrap().0;
        assert_eq!(
            items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec![pin.as_str(), last.as_str()]
        );
    }

    #[test]
    fn large_payload_pages_stop_at_the_byte_budget_without_losing_the_next_item() {
        let store = crate::usage::test_store(Path::new(":memory:"));
        let connection = store.connection.lock().unwrap();
        let text = "x".repeat(3 * 1024 * 1024);
        for time in 1..=3 {
            insert(&connection, time, false, &text);
        }
        let (items, cursor) = list(&connection, &Query::default()).unwrap();
        assert_eq!(items.len(), 2);
        let (tail, cursor) = list(
            &connection,
            &Query {
                cursor,
                ..Query::default()
            },
        )
        .unwrap();
        assert_eq!(tail.len(), 1);
        assert!(cursor.is_none());
    }
    #[test]
    fn snapshot_checks_source_identity_and_capacity_and_owns_its_cleanup() {
        let directory = Directory::new();
        let source = directory.0.join("source.txt");
        let root = directory.0.join("assets");
        std::fs::write(&source, "original").unwrap();
        let captured = stamp(&std::fs::File::open(&source).unwrap()).unwrap();
        let copy = copy_asset(&root, &source, 8, None, Some(&captured)).unwrap();
        assert_eq!(std::fs::read(&copy.path).unwrap(), b"original");
        assert_eq!(copy.hash, hash(b"original"));
        let path = copy.path.clone();
        drop(copy);
        assert!(!path.exists());
        assert_eq!(
            copy_asset(&root, &source, 7, None, None)
                .err()
                .unwrap()
                .code,
            "QUOTA_EXCEEDED"
        );
        std::fs::write(&source, "changed content").unwrap();
        assert_eq!(
            copy_asset(&root, &source, 100, None, Some(&captured))
                .err()
                .unwrap()
                .code,
            "TARGET_CHANGED"
        );
        assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
    }
    #[test]
    fn backup_validation_rejects_mismatched_kind_negative_times_and_empty_payloads() {
        let store = crate::usage::test_store(Path::new(":memory:"));
        let connection = store.connection.lock().unwrap();
        let id = insert(&connection, 100, false, "text");
        validate(&connection).unwrap();
        for assignment in [
            "primary_kind='image'",
            "created_at=-1",
            "last_used_at=-1",
            "payload_json='{\"text\":null,\"html\":null,\"rtf\":null,\"image\":null,\"paths\":[]}'",
        ] {
            connection
                .execute_batch("SAVEPOINT invalid_history")
                .unwrap();
            connection
                .execute(
                    &format!("UPDATE clipboard_item SET {assignment} WHERE id=?1"),
                    [&id],
                )
                .unwrap();
            assert!(validate(&connection).is_err(), "{assignment}");
            connection
                .execute_batch("ROLLBACK TO invalid_history; RELEASE invalid_history")
                .unwrap();
        }
        validate(&connection).unwrap();
    }

    #[test]
    fn durable_asset_foreign_key_survives_startup_and_releases_after_explicit_history_removal() {
        let directory = Directory::new();
        let store = crate::usage::test_store(&directory.0.join("sol.db"));
        let root = directory.0.join("assets");
        std::fs::create_dir(&root).unwrap();
        let asset = crate::plugins::id("asset");
        std::fs::write(root.join(&asset), "bytes").unwrap();
        let item = {
            let connection = store.connection.lock().unwrap();
            let item = insert(&connection, 100, true, "file");
            let content = Content {
                paths: vec![StoredPath {
                    path: "C:\\source.txt".into(),
                    name: "source.txt".into(),
                    kind: "file".into(),
                    availability: "available".into(),
                    snapshot_asset_id: Some(asset.clone()),
                    error: None,
                }],
                ..Content::default()
            };
            connection
                .execute(
                    "UPDATE clipboard_item SET primary_kind='paths',payload_json=?2 WHERE id=?1",
                    params![item, serde_json::to_string(&content).unwrap()],
                )
                .unwrap();
            connection.execute("INSERT INTO asset(id,relative_path,mime_type,byte_size,content_hash,created_at) VALUES(?1,?1,'application/octet-stream',5,?2,100)",params![asset,hash(b"bytes")]).unwrap();
            connection
                .execute(
                    "INSERT INTO clipboard_asset VALUES(?1,?2,'file-snapshot')",
                    params![item, asset],
                )
                .unwrap();
            validate(&connection).unwrap();
            assert!(
                connection
                    .execute("DELETE FROM asset WHERE id=?1", [&asset])
                    .is_err()
            );
            item
        };
        crate::plugins::assets::recover(&store, &root).unwrap();
        assert_eq!(std::fs::read(root.join(&asset)).unwrap(), b"bytes");
        let connection = store.connection.lock().unwrap();
        connection
            .execute("UPDATE clipboard_asset SET role='image'", [])
            .unwrap();
        assert!(validate(&connection).is_err());
        connection
            .execute("DELETE FROM clipboard_item WHERE id=?1", [item])
            .unwrap();
        drop(connection);
        crate::plugins::assets::recover(&store, &root).unwrap();
        assert!(!root.join(&asset).exists());
    }
}

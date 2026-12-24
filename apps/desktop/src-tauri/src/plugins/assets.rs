use super::{bridge, sessions};
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use crate::usage::UsageStore;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

pub const READ_LIMIT: usize = 16 * 1024 * 1024;
pub(super) const ASSET_LIMIT: u64 = 128 * 1024 * 1024;
const PLUGIN_LIMIT: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub id: String,
    pub mime_type: String,
    pub byte_size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

const SESSION_ASSET_LIMIT: usize = 256;
pub(super) const SESSION_HISTORY_LIMIT: usize = 4096;

struct Access {
    plugin: String,
    holds: u32,
    input: bool,
    history: bool,
}
struct UrlLease {
    session: String,
    asset: String,
    history: bool,
}
#[derive(Default)]
pub struct Grants {
    access: HashMap<(String, String), Access>,
    urls: HashMap<String, UrlLease>,
}
impl Grants {
    pub(super) fn held_ids(&self, plugin: &str, session: &str) -> Vec<String> {
        self.access
            .iter()
            .filter(|((owner, _), access)| {
                owner == session && access.plugin == plugin && !access.history
            })
            .map(|((_, id), _)| id.clone())
            .collect()
    }
    pub fn observe(&mut self, plugin: &str, session: &str, asset: &str) -> HostResult<()> {
        if self.access.contains_key(&(session.into(), asset.into())) {
            self.check(plugin, session, asset)
        } else {
            self.grant(plugin, session, asset)
        }
    }
    /// 宿主列表观察到的资产与插件主动持有的资产分开计量。
    pub fn observe_history(&mut self, plugin: &str, session: &str, asset: &str) -> HostResult<()> {
        if self.access.contains_key(&(session.into(), asset.into())) {
            return self.check(plugin, session, asset);
        }
        if self
            .access
            .iter()
            .filter(|((owner, _), access)| owner == session && access.history)
            .count()
            >= SESSION_HISTORY_LIMIT
        {
            return Err(HostError::new("QUOTA_EXCEEDED", "会话历史资产超过 4096 项"));
        }
        self.access.insert(
            (session.into(), asset.into()),
            Access {
                plugin: plugin.into(),
                holds: 1,
                input: false,
                history: true,
            },
        );
        Ok(())
    }
    pub fn grant(&mut self, plugin: &str, session: &str, asset: &str) -> HostResult<()> {
        if self.access.contains_key(&(session.into(), asset.into())) {
            return self.retain(plugin, session, asset);
        }
        if self
            .access
            .iter()
            .filter(|((owner, _), access)| owner == session && !access.history)
            .count()
            >= SESSION_ASSET_LIMIT
        {
            return Err(HostError::new("QUOTA_EXCEEDED", "会话资产超过 256 项"));
        }
        self.access.insert(
            (session.into(), asset.into()),
            Access {
                plugin: plugin.into(),
                holds: 1,
                input: false,
                history: false,
            },
        );
        Ok(())
    }
    pub fn grant_input(&mut self, plugin: &str, session: &str, asset: &str) -> HostResult<()> {
        self.grant(plugin, session, asset)?;
        let access = self
            .access
            .get_mut(&(session.into(), asset.into()))
            .unwrap();
        access.holds -= 1;
        access.input = true;
        Ok(())
    }
    pub fn end_input(&mut self, plugin: &str, session: &str, asset: &str) {
        if let Some(access) = self.access.get_mut(&(session.into(), asset.into()))
            && access.plugin == plugin
        {
            access.input = false;
            self.prune(session, asset);
        }
    }
    pub fn check(&self, plugin: &str, session: &str, asset: &str) -> HostResult<()> {
        if self
            .access
            .get(&(session.into(), asset.into()))
            .is_some_and(|access| access.plugin == plugin)
        {
            Ok(())
        } else {
            Err(HostError::new(
                "PERMISSION_DENIED",
                "当前会话未获此资产授权",
            ))
        }
    }
    pub fn retain(&mut self, plugin: &str, session: &str, asset: &str) -> HostResult<()> {
        self.check(plugin, session, asset)?;
        let access = self
            .access
            .get_mut(&(session.into(), asset.into()))
            .unwrap();
        if access.holds >= 1024 {
            return Err(HostError::new("QUOTA_EXCEEDED", "资产持有次数超过限额"));
        }
        access.holds += 1;
        Ok(())
    }
    pub fn release(&mut self, plugin: &str, session: &str, asset: &str) -> HostResult<()> {
        self.check(plugin, session, asset)?;
        let access = self
            .access
            .get_mut(&(session.into(), asset.into()))
            .unwrap();
        if access.holds > 0 {
            access.holds -= 1;
        } else if access.input {
            access.input = false;
        } else {
            return Err(HostError::new("INVALID_CONTEXT", "资产持有次数已为零"));
        }
        self.prune(session, asset);
        Ok(())
    }
    fn prune(&mut self, session: &str, asset: &str) {
        let key = (session.into(), asset.into());
        if self
            .access
            .get(&key)
            .is_some_and(|access| access.holds == 0 && !access.input)
            && !self
                .urls
                .values()
                .any(|lease| lease.session == session && lease.asset == asset)
        {
            self.access.remove(&key);
        }
    }
    pub fn url(&mut self, plugin: &str, session: &str, asset: &str) -> HostResult<String> {
        self.check(plugin, session, asset)?;
        let history = self.access[&(session.into(), asset.into())].history;
        let used = self
            .urls
            .values()
            .filter(|lease| lease.session == session && lease.history == history)
            .count();
        let (limit, message) = if history {
            (SESSION_HISTORY_LIMIT, "会话历史媒体 URL 超过 4096 项")
        } else {
            (SESSION_ASSET_LIMIT, "会话媒体 URL 超过 256 项")
        };
        if used >= limit {
            return Err(HostError::new("QUOTA_EXCEEDED", message));
        }
        let token = super::id("asset-url");
        self.urls.insert(
            token.clone(),
            UrlLease {
                session: session.into(),
                asset: asset.into(),
                history,
            },
        );
        Ok(token)
    }
    pub fn resolve_url(&self, plugin: &str, session: &str, token: &str) -> HostResult<String> {
        let lease = self
            .urls
            .get(token)
            .filter(|lease| lease.session == session)
            .ok_or_else(|| {
                HostError::new("PERMISSION_DENIED", "媒体 URL 已失效或不属于当前会话")
            })?;
        self.check(plugin, session, &lease.asset)?;
        Ok(lease.asset.clone())
    }
    pub fn release_url(&mut self, plugin: &str, session: &str, token: &str) -> HostResult<String> {
        let asset = self.resolve_url(plugin, session, token)?;
        self.urls.remove(token);
        self.prune(session, &asset);
        Ok(asset)
    }
    pub fn revoke(&mut self, session: &str) -> Vec<String> {
        let ids = self
            .access
            .keys()
            .filter(|(owner, _)| owner == session)
            .map(|(_, asset)| asset.clone())
            .collect();
        self.access.retain(|(owner, _), _| owner != session);
        self.urls.retain(|_, lease| lease.session != session);
        ids
    }
    fn held(&self, asset: &str) -> bool {
        self.access.keys().any(|(_, id)| id == asset)
    }
}

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "资产文件操作失败")
}
pub(crate) fn directory() -> PathBuf {
    crate::paths::root().join("assets")
}
pub(super) fn with_store<T>(
    app: &AppHandle,
    action: impl FnOnce(&UsageStore) -> HostResult<T>,
) -> HostResult<T> {
    let state = app.state::<AppState>();
    let store = state
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    action(
        store
            .as_ref()
            .filter(|store| !store.in_memory)
            .ok_or_else(|| io("database"))?,
    )
}

impl UsageStore {
    pub(crate) fn asset(&self, id: &str) -> HostResult<(Info, String)> {
        self.connection
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .query_row(
                "SELECT mime_type,byte_size,width,height,content_hash FROM asset WHERE id=?1",
                [id],
                |row| {
                    Ok((
                        Info {
                            id: id.into(),
                            mime_type: row.get(0)?,
                            byte_size: row.get::<_, i64>(1)? as u64,
                            width: row.get(2)?,
                            height: row.get(3)?,
                        },
                        row.get(4)?,
                    ))
                },
            )
            .optional()
            .map_err(io)?
            .ok_or_else(|| HostError::new("NOT_FOUND", "资产不存在"))
    }
    fn remove_asset(&self, id: &str) -> HostResult<()> {
        self.connection
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .execute("DELETE FROM asset WHERE id=?1", [id])
            .map_err(io)?;
        Ok(())
    }
}

pub fn import_file(
    store: &UsageStore,
    root: &Path,
    plugin: &str,
    source: &Path,
    mime: &str,
    dimensions: Option<(u32, u32)>,
) -> HostResult<Info> {
    import_file_with(store, root, plugin, source, mime, dimensions, |_, _| Ok(()))
}

// 活动任务预留完整单资产预算；封装结果与任务状态在同一事务中交换预留。
pub(super) fn check_quota(
    connection: &rusqlite::Connection,
    plugin: &str,
    additional: u64,
) -> HostResult<()> {
    let used: i64 = connection
        .query_row(
            "SELECT COALESCE(SUM(byte_size),0) FROM asset WHERE owner_plugin_id=?1",
            [plugin],
            |row| row.get(0),
        )
        .map_err(io)?;
    let recording: u32 = connection
        .query_row(
            "SELECT COUNT(*) FROM recording_task WHERE owner_plugin_id=?1 AND state IN ('starting','recording','paused','finalizing')",
            [plugin],
            |row| row.get(0),
        )
        .map_err(io)?;
    if (used as u64)
        .saturating_add(u64::from(recording).saturating_mul(ASSET_LIMIT))
        .saturating_add(additional)
        > PLUGIN_LIMIT
    {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            "插件资产及活动录制预留超过 512 MiB，请先释放资产",
        ));
    }
    Ok(())
}

pub(super) fn import_file_with(
    store: &UsageStore,
    root: &Path,
    plugin: &str,
    source: &Path,
    mime: &str,
    dimensions: Option<(u32, u32)>,
    hold: impl FnOnce(&rusqlite::Transaction<'_>, &Info) -> HostResult<()>,
) -> HostResult<Info> {
    std::fs::create_dir_all(root).map_err(io)?;
    let id = super::id("asset");
    let path = root.join(&id);
    let result = (|| {
        let mut input = std::fs::File::open(source)
            .map_err(io)?
            .take(ASSET_LIMIT + 1);
        let mut output = std::fs::File::create_new(&path).map_err(io)?;
        let mut hash = Sha256::new();
        let mut size = 0u64;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let length = input.read(&mut buffer).map_err(io)?;
            if length == 0 {
                break;
            }
            size += length as u64;
            if size > ASSET_LIMIT {
                return Err(HostError::new("QUOTA_EXCEEDED", "资产超过 128 MiB"));
            }
            hash.update(&buffer[..length]);
            output.write_all(&buffer[..length]).map_err(io)?;
        }
        output.sync_all().map_err(io)?;
        let hash: String = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let info = Info {
            id: id.clone(),
            mime_type: mime.into(),
            byte_size: size,
            width: dimensions.map(|size| size.0),
            height: dimensions.map(|size| size.1),
        };
        let mut connection = store
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let transaction = connection.transaction().map_err(io)?;
        transaction.execute(
            "INSERT INTO asset(id,owner_plugin_id,relative_path,mime_type,byte_size,content_hash,created_at,width,height) VALUES(?1,?2,?1,?3,?4,?5,?6,?7,?8)",
            params![id,plugin,mime,size as i64,hash,super::now() as i64,info.width,info.height]).map_err(io)?;
        hold(&transaction, &info)?;
        check_quota(&transaction, plugin, 0)?;
        transaction.commit().map_err(io)?;
        Ok(info)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

pub fn publish(
    app: &AppHandle,
    session: &sessions::Session,
    request: &bridge::Request,
    source: &Path,
    mime: &str,
    dimensions: Option<(u32, u32)>,
) -> HostResult<Info> {
    bridge::ensure_active(app, &session.id, request)?;
    let info = with_store(app, |store| {
        import_file(
            store,
            &directory(),
            &session.plugin_id,
            source,
            mime,
            dimensions,
        )
    })?;
    if let Err(error) = bridge::ensure_active(app, &session.id, request) {
        collect(app, &info.id);
        return Err(error);
    }
    let plugin = match super::installed(app, &session.plugin_id) {
        Ok(plugin) if plugin.enabled => plugin,
        result => {
            collect(app, &info.id);
            return Err(result
                .err()
                .unwrap_or_else(|| HostError::new("INVALID_CONTEXT", "插件已禁用")));
        }
    };
    let state = app.state::<AppState>();
    let sessions = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let result = if let Some(current) = sessions.entries.get(&session.id) {
        let calls = state
            .plugins
            .calls
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        bridge::authorize(current, &plugin.permissions, request)
            .and_then(|()| calls.check(&session.id, &request.request_id))
            .and_then(|()| {
                state
                    .plugins
                    .assets
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .grant(&session.plugin_id, &session.id, &info.id)
            })
    } else {
        Err(HostError::new("INVALID_CONTEXT", "资产所属会话已关闭"))
    };
    drop(sessions);
    if let Err(error) = result {
        collect(app, &info.id);
        return Err(error);
    }
    Ok(info)
}

pub fn info(app: &AppHandle, session: &sessions::Session, id: &str) -> HostResult<Info> {
    app.state::<AppState>()
        .plugins
        .assets
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .check(&session.plugin_id, &session.id, id)?;
    with_store(app, |store| store.asset(id).map(|(info, _)| info))
}

pub fn forward_input(
    app: &AppHandle,
    source: &sessions::Session,
    plugin: &str,
    session: &str,
    id: &str,
) -> HostResult<Info> {
    info(app, source, id)?;
    let (metadata, expected) = with_store(app, |store| store.asset(id))?;
    let path = super::files::checked(&directory().join(id))?;
    let dimensions = metadata.width.zip(metadata.height);
    let copied = with_store(app, |store| {
        import_file(
            store,
            &directory(),
            plugin,
            &path,
            &metadata.mime_type,
            dimensions,
        )
    })?;
    let verified = with_store(app, |store| store.asset(&copied.id))
        .is_ok_and(|(copy, hash)| hash == expected && copy.byte_size == metadata.byte_size);
    if !verified {
        collect(app, &copied.id);
        return Err(HostError::new("IO_ERROR", "输入资产摘要与宿主记录不符"));
    }
    let granted = app
        .state::<AppState>()
        .plugins
        .assets
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .grant_input(plugin, session, &copied.id);
    if let Err(error) = granted {
        collect(app, &copied.id);
        return Err(error);
    }
    Ok(copied)
}

pub fn import_input(
    app: &AppHandle,
    plugin: &str,
    session: &str,
    source: &Path,
) -> HostResult<Info> {
    let _job = super::images::job()?;
    let mut bytes = Vec::new();
    std::fs::File::open(super::files::checked(source)?)
        .map_err(io)?
        .take(READ_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    let mime = match image::guess_format(&bytes) {
        Ok(image::ImageFormat::Png) => "image/png",
        Ok(image::ImageFormat::Jpeg) => "image/jpeg",
        Ok(image::ImageFormat::WebP) => "image/webp",
        _ => {
            return Err(HostError::new(
                "UNSUPPORTED_FORMAT",
                "图片输入必须为 PNG、JPEG、WebP",
            ));
        }
    };
    let dimensions = image_dimensions(&bytes, mime)?;
    std::fs::create_dir_all(directory()).map_err(io)?;
    let temporary = directory().join(super::id(".upload"));
    let result = (|| {
        std::fs::write(&temporary, bytes).map_err(io)?;
        let info = with_store(app, |store| {
            import_file(
                store,
                &directory(),
                plugin,
                &temporary,
                mime,
                Some(dimensions),
            )
        })?;
        let granted = app
            .state::<AppState>()
            .plugins
            .assets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .grant_input(plugin, session, &info.id);
        if let Err(error) = granted {
            collect(app, &info.id);
            return Err(error);
        }
        Ok(info)
    })();
    let _ = std::fs::remove_file(temporary);
    result
}

pub(crate) fn content(app: &AppHandle, id: &str, limit: u64) -> HostResult<(Info, Vec<u8>)> {
    let (info, hash) = with_store(app, |store| store.asset(id))?;
    if info.byte_size > limit {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            "资产超过此次读取限额，请使用媒体 URL 或导出",
        ));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(super::files::checked(&directory().join(id))?)
        .map_err(io)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    let actual: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if bytes.len() as u64 != info.byte_size || actual != hash {
        return Err(HostError::new("IO_ERROR", "资产内容校验失败"));
    }
    Ok((info, bytes))
}

pub fn read(app: &AppHandle, session: &sessions::Session, id: &str) -> HostResult<Vec<u8>> {
    info(app, session, id)?;
    content(app, id, READ_LIMIT as u64).map(|(_, bytes)| bytes)
}

pub fn binary(
    app: &AppHandle,
    session_id: &str,
    request: &bridge::Request,
    bytes: &[u8],
) -> HostResult<Vec<u8>> {
    let _pending = bridge::track(app, session_id, &request.request_id)?;
    bridge::ensure_active(app, session_id, request)?;
    let session = sessions::get(app, session_id)?;
    if bytes.len() > READ_LIMIT {
        return Err(HostError::new("QUOTA_EXCEEDED", "二进制传输超过 16 MiB"));
    }
    match request.method.as_str() {
        "assets.read" if bytes.is_empty() => {
            let id = request.params["assetId"]
                .as_str()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "缺少 assetId"))?;
            let result = read(app, &session, id)?;
            bridge::ensure_active(app, session_id, request)?;
            Ok(result)
        }
        "assets.createImage" => {
            let _job = super::images::job()?;
            let mime = request.params["mimeType"]
                .as_str()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "缺少图像类型"))?;
            let dimensions = image_dimensions(bytes, mime)?;
            std::fs::create_dir_all(directory()).map_err(io)?;
            let temporary = directory().join(super::id(".upload"));
            let result = (|| {
                std::fs::write(&temporary, bytes).map_err(io)?;
                let info = publish(app, &session, request, &temporary, mime, Some(dimensions))?;
                serde_json::to_vec(&json!({"kind":"image","assetId":info.id,"mimeType":mime,"width":dimensions.0,"height":dimensions.1})).map_err(io)
            })();
            let _ = std::fs::remove_file(temporary);
            result
        }
        "files.readBinary" if bytes.is_empty() => {
            let plugin = super::installed(app, &session.plugin_id)?;
            if !plugin.enabled {
                return Err(HostError::new("INVALID_CONTEXT", "插件已禁用"));
            }
            bridge::authorize(&session, &plugin.permissions, request)?;
            let token = bridge::string(&request.params, "pathToken")?;
            let relative = bridge::string(&request.params, "relativePath")?;
            let path = {
                let state = app.state::<AppState>();
                let grants = state
                    .plugins
                    .files
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                grants.resolve(&session.plugin_id, &session.id, token, relative, false)?
            };
            let result = super::files::read_binary(&path)?;
            bridge::ensure_active(app, session_id, request)?;
            Ok(result)
        }
        _ => Err(HostError::new(
            "INVALID_ARGUMENT",
            "二进制通道只接受资产读取、图像上传或文件读取",
        )),
    }
}

pub fn image_dimensions(bytes: &[u8], mime: &str) -> HostResult<(u32, u32)> {
    let image = super::images::decode(bytes, mime)?;
    Ok((image.width(), image.height()))
}

#[tauri::command]
pub async fn plugin_binary(
    app: AppHandle,
    webview: tauri::Webview,
    request: tauri::ipc::Request<'_>,
) -> HostResult<tauri::ipc::Response> {
    let session = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .find(|session| session.webview.as_deref() == Some(webview.label()))
        .cloned()
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "二进制调用不属于插件页面"))?;
    if !webview
        .url()
        .is_ok_and(|url| sessions::valid_url(&url, &session.plugin_id, session.origin.as_deref()))
    {
        return Err(HostError::new("INVALID_CONTEXT", "页面来源不符"));
    }
    let header = request
        .headers()
        .get("x-sol-request")
        .and_then(|value| value.to_str().ok())
        .filter(|value| value.len() <= 4096)
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "二进制请求头无效"))?;
    let metadata: bridge::Request = serde_json::from_str(
        &percent_encoding::percent_decode_str(header)
            .decode_utf8()
            .map_err(io)?,
    )
    .map_err(|_| HostError::new("INVALID_ARGUMENT", "二进制请求参数无效"))?;
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err(HostError::new("INVALID_ARGUMENT", "需要二进制请求体"));
    };
    if metadata.method == "screen.freezeDisplay" && bytes.is_empty() {
        #[cfg(windows)]
        let request_id = metadata.request_id.clone();
        let frame = tauri::async_runtime::spawn_blocking(move || {
            super::screen::freeze_display(&app, &session, &metadata)
        })
        .await
        .map_err(io)??;
        #[cfg(windows)]
        return super::screen::send_frame(webview, request_id, frame).await;
        #[cfg(not(windows))]
        return Ok(tauri::ipc::Response::new(frame));
    }
    binary(&app, &session.id, &metadata, bytes).map(tauri::ipc::Response::new)
}

pub fn collect(app: &AppHandle, id: &str) {
    let state = app.state::<AppState>();
    let grants = state
        .plugins
        .assets
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if grants.held(id) {
        return;
    }
    if with_store(app, |store| store.remove_asset(id)).is_ok() {
        let _ = std::fs::remove_file(directory().join(id));
    }
}

pub fn revoke(app: &AppHandle, session: &str) {
    let ids = app
        .state::<AppState>()
        .plugins
        .assets
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .revoke(session);
    for id in ids {
        collect(app, &id);
    }
}

// 启动时尚无会话；外键持有的历史/任务资产不可删除，崩溃遗留的临时资产可回收。
pub fn recover(store: &UsageStore, root: &Path) -> HostResult<()> {
    if !root.exists() {
        return Ok(());
    }
    let root = super::files::checked(root)?;
    let ids: Vec<String> = {
        let connection = store
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut query = connection.prepare("SELECT id FROM asset").map_err(io)?;
        query
            .query_map([], |row| row.get(0))
            .map_err(io)?
            .collect::<Result<_, _>>()
            .map_err(io)?
    };
    for id in ids {
        if id
            .strip_prefix("asset-")
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
            && store.remove_asset(&id).is_ok()
        {
            let _ = std::fs::remove_file(root.join(id));
        }
    }
    for entry in std::fs::read_dir(root).map_err(io)? {
        let entry = entry.map_err(io)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let generated = ["asset-", ".upload-"].iter().any(|prefix| {
            name.strip_prefix(prefix)
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
        }) || name.strip_prefix(".record-").is_some_and(|name| {
            [".mp4", ".gif"].iter().any(|suffix| {
                name.strip_suffix(suffix)
                    .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
            })
        });
        if generated && entry.file_type().map_err(io)?.is_file() {
            let connection = store
                .connection
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let exists: bool = connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM asset WHERE id=?1)",
                    [&name],
                    |row| row.get(0),
                )
                .map_err(io)?;
            if !exists {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Ok(())
}

pub fn recover_startup(app: &AppHandle) -> HostResult<()> {
    with_store(app, |store| recover(store, &directory()))
}

pub fn release(app: &AppHandle, session: &sessions::Session, id: &str) -> HostResult<()> {
    app.state::<AppState>()
        .plugins
        .assets
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .release(&session.plugin_id, &session.id, id)?;
    collect(app, id);
    Ok(())
}

pub fn write_file(path: &Path, bytes: &[u8], overwrite: bool) -> HostResult<()> {
    let temporary = path
        .parent()
        .ok_or_else(|| io("parent"))?
        .join(super::id(".sol-export"));
    let result = (|| {
        let mut output = std::fs::File::create_new(&temporary).map_err(io)?;
        output.write_all(bytes).map_err(io)?;
        output.sync_all().map_err(io)?;
        drop(output);
        if overwrite {
            std::fs::rename(&temporary, path).map_err(io)?;
        } else {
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
    let _ = std::fs::remove_file(temporary);
    result
}

pub fn url_file(
    app: &AppHandle,
    session: &sessions::Session,
    token: &str,
) -> HostResult<(Info, PathBuf)> {
    let id = app
        .state::<AppState>()
        .plugins
        .assets
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .resolve_url(&session.plugin_id, &session.id, token)?;
    let (info, _) = with_store(app, |store| store.asset(&id))?;
    if info.byte_size > ASSET_LIMIT {
        return Err(HostError::new("QUOTA_EXCEEDED", "资产超过读取限额"));
    }
    let path = super::files::checked(&directory().join(&id))?;
    let meta = std::fs::metadata(&path).map_err(io)?;
    if meta.len() != info.byte_size {
        return Err(HostError::new("IO_ERROR", "资产大小校验失败"));
    }
    Ok((info, path))
}

pub async fn execute(
    app: &AppHandle,
    session: &sessions::Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let params = &request.params;
    if request.method == "assets.releaseUrl" {
        let token = params["token"]
            .as_str()
            .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "缺少 URL token"))?;
        let id = app
            .state::<AppState>()
            .plugins
            .assets
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .release_url(&session.plugin_id, &session.id, token)?;
        collect(app, &id);
        return Ok(Value::Null);
    }
    let id = params["assetId"]
        .as_str()
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "缺少 assetId"))?;
    let metadata = info(app, session, id)?;
    match request.method.as_str() {
        "assets.info" => Ok(json!(metadata)),
        "assets.retain" => {
            app.state::<AppState>()
                .plugins
                .assets
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .retain(&session.plugin_id, &session.id, id)?;
            Ok(Value::Null)
        }
        "assets.release" => {
            release(app, session, id)?;
            Ok(Value::Null)
        }
        "assets.getUrl" => {
            let token = app
                .state::<AppState>()
                .plugins
                .assets
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .url(&session.plugin_id, &session.id, id)?;
            Ok(
                json!({"url": super::package_url(&session.plugin_id, &format!("__assets/{token}")), "token":token}),
            )
        }
        "assets.editImage" | "screen.pickColor" => {
            let job = super::images::job()?;
            let bytes = read(app, session, id)?;
            if request.method == "screen.pickColor" {
                let point = serde_json::from_value(params["point"].clone())
                    .map_err(|_| HostError::new("INVALID_ARGUMENT", "取色坐标无效"))?;
                return super::images::pick(
                    &super::images::decode(&bytes, &metadata.mime_type)?,
                    point,
                );
            }
            let edit = serde_json::from_value(params["edit"].clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "图像编辑参数无效"))?;
            let (bytes, dimensions) = tauri::async_runtime::spawn_blocking(move || {
                let _job = job;
                let image =
                    super::images::edit(super::images::decode(&bytes, &metadata.mime_type)?, edit)?;
                Ok::<_, HostError>((
                    super::images::encode(&image, image::ImageFormat::Png)?,
                    (image.width(), image.height()),
                ))
            })
            .await
            .map_err(|_| HostError::new("IO_ERROR", "图像处理失败"))??;
            bridge::ensure_active(app, &session.id, request)?;
            let temporary = directory().join(super::id(".upload"));
            let result = (|| {
                std::fs::write(&temporary, bytes).map_err(io)?;
                let info = publish(
                    app,
                    session,
                    request,
                    &temporary,
                    "image/png",
                    Some(dimensions),
                )?;
                Ok(
                    json!({"kind":"image","assetId":info.id,"mimeType":"image/png","width":dimensions.0,"height":dimensions.1}),
                )
            })();
            let _ = std::fs::remove_file(temporary);
            result
        }
        "assets.export" => {
            use tauri_plugin_dialog::DialogExt;
            if session.webview.is_none() {
                return Err(HostError::new("INVALID_CONTEXT", "导出需要页面会话"));
            }
            let name = params["options"]["suggestedName"]
                .as_str()
                .filter(|name| {
                    !name.is_empty() && name.len() <= 128 && !name.contains(['/', '\\', ':', '\0'])
                })
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "导出文件名无效"))?;
            let (_, bytes) = content(app, id, ASSET_LIMIT)?;
            let format = params["options"]["format"].as_str().map(str::to_owned);
            if !params["options"]["format"].is_null() && format.is_none() {
                return Err(HostError::new("INVALID_ARGUMENT", "导出格式无效"));
            }
            let is_video_export = metadata.mime_type.starts_with("video/");
            let job = super::images::job()?;
            let bytes = tauri::async_runtime::spawn_blocking(move || {
                let _job = job;
                super::images::export(bytes, &metadata.mime_type, format.as_deref())
            })
            .await
            .map_err(|_| HostError::new("IO_ERROR", "图像转换失败"))??;
            bridge::ensure_active(app, &session.id, request)?;
            let owner = app
                .get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "导出窗口已关闭"))?;
            let _guard = bridge::DialogGuard::new(app, &session.window);
            let (sender, receiver) = tokio::sync::oneshot::channel();
            let mut dialog = app.dialog().file().set_parent(&owner).set_file_name(name);
            if is_video_export && let Ok(video_dir) = app.path().video_dir() {
                let _ = std::fs::create_dir_all(&video_dir);
                dialog = dialog.set_directory(video_dir);
            }
            dialog.save_file(move |path| {
                let _ = sender.send(path);
            });
            let path = receiver
                .await
                .map_err(|_| HostError::new("CANCELLED", "保存对话框已关闭"))?;
            bridge::ensure_active(app, &session.id, request)?;
            let Some(path) = path else {
                return Ok(json!({"saved":false}));
            };
            let path = path.into_path().map_err(io)?;
            write_file(&path, &bytes, true)?;
            super::scroll::exported(app, &session.plugin_id, id);
            super::record::exported(app, &session.plugin_id, id)?;
            Ok(json!({"saved":true,"displayPath":path.to_string_lossy()}))
        }
        _ => Err(HostError::new("UNSUPPORTED_PLATFORM", "尚未提供该资产操作")),
    }
}

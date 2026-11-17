use super::{assets, files};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum LauncherInput {
    Text {
        text: String,
        html: Option<String>,
        rtf: Option<String>,
    },
    Image {
        #[serde(rename = "pathToken")]
        path_token: String,
    },
    Paths {
        items: Vec<PathInput>,
    },
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PathInput {
    kind: String,
    path_token: String,
    // 仅接收已有宿主 DTO；输出名称与路径从实际获准对象重新派生。
    #[serde(rename = "name")]
    _name: String,
    #[serde(rename = "displayPath")]
    _display_path: String,
    #[serde(rename = "availability")]
    _availability: String,
}

#[derive(Clone, Debug, Default)]
pub struct Resources {
    pub assets: Vec<String>,
    pub files: Vec<String>,
}
impl Resources {
    pub fn release(&self, app: &AppHandle, plugin: &str, session: &str) {
        let state = app.state::<AppState>();
        for id in &self.assets {
            state
                .plugins
                .assets
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .end_input(plugin, session, id);
            assets::collect(app, id);
        }
        let mut files = state
            .plugins
            .files
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for token in &self.files {
            files.revoke(session, token);
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum ForwardInput {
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
        items: Vec<ForwardPath>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ForwardPath {
    kind: String,
    path_token: String,
    #[serde(rename = "name")]
    _name: String,
    #[serde(rename = "displayPath")]
    _display_path: String,
    snapshot_asset_id: Option<String>,
    availability: String,
    #[serde(rename = "error")]
    _error: Option<Value>,
}

pub fn prepare_from(
    app: &AppHandle,
    plugin: &str,
    session: &str,
    input: Option<&Value>,
    parent: Option<&super::command_calls::Parent>,
) -> HostResult<(Option<Value>, Resources)> {
    let Some(parent) = parent else {
        return prepare(app, plugin, session, input);
    };
    let source = super::command_calls::check_parent(app, parent)?;
    forward_from_session(app, plugin, session, input, &source)
}

pub(super) fn forward_from_session(
    app: &AppHandle,
    plugin: &str,
    session: &str,
    input: Option<&Value>,
    source: &super::sessions::Session,
) -> HostResult<(Option<Value>, Resources)> {
    let mut resources = Resources::default();
    let result = (|| {
        let Some(input) = input else {
            return Ok(None);
        };
        if serde_json::to_vec(input).map_or(true, |bytes| bytes.len() > 256 * 1024) {
            return Err(HostError::new("QUOTA_EXCEEDED", "输入超过限额"));
        }
        let input: ForwardInput = serde_json::from_value(input.clone())
            .map_err(|_| HostError::new("INVALID_ARGUMENT", "转授输入格式无效"))?;
        Ok(Some(match input {
            ForwardInput::Text { text, html, rtf } => {
                let mut output = json!({"kind":"text","text":text});
                if let Some(html) = html {
                    output["html"] = json!(html);
                }
                if let Some(rtf) = rtf {
                    output["rtf"] = json!(rtf);
                }
                output
            }
            ForwardInput::Image {
                asset_id,
                mime_type,
                width,
                height,
            } => {
                let metadata = assets::info(app, source, &asset_id)?;
                if metadata.mime_type != mime_type
                    || metadata.width != Some(width)
                    || metadata.height != Some(height)
                    || !matches!(
                        mime_type.as_str(),
                        "image/png" | "image/jpeg" | "image/webp"
                    )
                {
                    return Err(HostError::new(
                        "INVALID_ARGUMENT",
                        "图片输入元数据与宿主资产不符",
                    ));
                }
                let copied = assets::forward_input(app, source, plugin, session, &asset_id)?;
                resources.assets.push(copied.id.clone());
                json!({"kind":"image","assetId":copied.id,"mimeType":copied.mime_type,"width":copied.width,"height":copied.height})
            }
            ForwardInput::Paths { items } => {
                if items.is_empty() || items.len() > 128 {
                    return Err(HostError::new("INVALID_ARGUMENT", "路径输入数量无效"));
                }
                let mut output = Vec::new();
                let state = app.state::<AppState>();
                for item in items {
                    if item.availability != "available" {
                        return Err(HostError::new("TARGET_UNAVAILABLE", "输入路径尚未可用"));
                    }
                    let path = state
                        .plugins
                        .files
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .selected(&source.plugin_id, &source.id, &item.path_token)?;
                    let directory = path.is_dir();
                    let kind = if directory { "folder" } else { "file" };
                    if item.kind != kind {
                        return Err(HostError::new("TARGET_CHANGED", "输入路径类型已改变"));
                    }
                    let token = state
                        .plugins
                        .files
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .grant(plugin, session, &path, directory, files::Access::Read)?;
                    resources.files.push(token.clone());
                    let mut value = json!({"kind":kind,"pathToken":token,"name":path.file_name().unwrap_or_default().to_string_lossy(),"displayPath":path.to_string_lossy(),"availability":"available"});
                    if let Some(id) = item.snapshot_asset_id {
                        let copied = assets::forward_input(app, source, plugin, session, &id)?;
                        resources.assets.push(copied.id.clone());
                        value["snapshotAssetId"] = json!(copied.id);
                    }
                    output.push(value);
                }
                json!({"kind":"paths","items":output})
            }
        }))
    })();
    match result {
        Ok(value) => Ok((value, resources)),
        Err(error) => {
            resources.release(app, plugin, session);
            Err(error)
        }
    }
}

pub fn prepare(
    app: &AppHandle,
    plugin: &str,
    session: &str,
    input: Option<&Value>,
) -> HostResult<(Option<Value>, Resources)> {
    let mut resources = Resources::default();
    let result = (|| {
        let Some(input) = input else {
            return Ok(None);
        };
        if serde_json::to_vec(input).map_or(true, |bytes| bytes.len() > 256 * 1024) {
            return Err(HostError::new("QUOTA_EXCEEDED", "输入超过限额"));
        }
        let input: LauncherInput = serde_json::from_value(input.clone())
            .map_err(|_| HostError::new("INVALID_ARGUMENT", "输入格式无效"))?;
        let state = app.state::<AppState>();
        Ok(Some(match input {
            LauncherInput::Text { text, html, rtf } => {
                let mut value = json!({"kind":"text","text":text});
                if let Some(html) = html {
                    value["html"] = html.into();
                }
                if let Some(rtf) = rtf {
                    value["rtf"] = rtf.into();
                }
                value
            }
            LauncherInput::Image { path_token } => {
                let path = state
                    .grants
                    .resolve(&path_token)
                    .ok_or_else(|| HostError::new("PERMISSION_DENIED", "图片输入句柄已失效"))?;
                let path = files::checked(&path)?;
                let cache = files::checked(&crate::paths::clipboard_dir())?;
                if !path.starts_with(cache) {
                    return Err(HostError::new("PERMISSION_DENIED", "句柄不是宿主图片输入"));
                }
                let info = assets::import_input(app, plugin, session, &path)?;
                resources.assets.push(info.id.clone());
                json!({"kind":"image","assetId":info.id,"mimeType":info.mime_type,"width":info.width,"height":info.height})
            }
            LauncherInput::Paths { items } => {
                if items.is_empty() || items.len() > 128 {
                    return Err(HostError::new("INVALID_ARGUMENT", "路径输入数量无效"));
                }
                let mut output = Vec::new();
                for item in items {
                    let selected = state
                        .grants
                        .resolve(&item.path_token)
                        .ok_or_else(|| HostError::new("PERMISSION_DENIED", "文件输入句柄已失效"))?;
                    let path = files::checked(&selected)?;
                    let directory = path.is_dir();
                    let kind = if directory { "folder" } else { "file" };
                    if item.kind != kind {
                        return Err(HostError::new("TARGET_CHANGED", "输入文件类型已改变"));
                    }
                    let token = state
                        .plugins
                        .files
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .grant(plugin, session, &selected, directory, files::Access::Read)?;
                    resources.files.push(token.clone());
                    output.push(json!({"kind":kind,"pathToken":token,"name":selected.file_name().unwrap_or_default().to_string_lossy(),"displayPath":selected.to_string_lossy(),"availability":"available"}));
                }
                json!({"kind":"paths","items":output})
            }
        }))
    })();
    match result {
        Ok(value) => Ok((value, resources)),
        Err(error) => {
            resources.release(app, plugin, session);
            Err(error)
        }
    }
}

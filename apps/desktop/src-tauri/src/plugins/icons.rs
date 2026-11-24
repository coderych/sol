use super::{assets, bridge, images, manifest, process, sessions::Session};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use image::DynamicImage;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Source {
    Application { app_id: String },
    DefaultBrowser,
    Path { path_token: String },
    FileType { name: String },
    Process { process: Value },
    Plugin { plugin_id: String },
    System { object: SystemObject },
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SystemObject {
    Text,
    Clipboard,
    File,
    Folder,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    source: Source,
    size: u32,
}

fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "图标来源无效，大小须为 1–128 CSS 像素")
}
fn valid_file_type_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0'])
        && !name.chars().any(char::is_control)
}
fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "无法读取或编码实体图标")
}
fn read(path: &Path) -> HostResult<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(io)?
        .take(assets::READ_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() > assets::READ_LIMIT {
        return Err(HostError::new("QUOTA_EXCEEDED", "图标输入超过 16 MiB"));
    }
    Ok(bytes)
}
fn file_icon(key: &str, path: &Path, size: u32, dark: bool) -> HostResult<Vec<u8>> {
    let cached = crate::apps::cached_icon(key, path, size, dark)
        .map_err(io)?
        .ok_or_else(|| HostError::new("NOT_FOUND", "系统未返回实体图标"))?;
    read(Path::new(&cached))
}
fn plugin_image(app: &AppHandle, id: &str, size: u32) -> HostResult<DynamicImage> {
    let plugin = super::installed(app, id)?;
    let root = &plugin.package.root;
    let relative = &plugin.package.manifest.icon;
    manifest::validate_icon(root, relative)?;
    let path = manifest::resolve(root, relative)?;
    let bytes = read(&path)?;
    if path.extension().is_some_and(|ext| ext == "svg") {
        let tree =
            resvg::usvg::Tree::from_data(&bytes, &resvg::usvg::Options::default()).map_err(io)?;
        let source = tree.size();
        let scale = size as f32 / source.width().max(source.height());
        let width = (source.width() * scale).ceil() as u32;
        let height = (source.height() * scale).ceil() as u32;
        let mut pixels = resvg::tiny_skia::Pixmap::new(width, height).ok_or_else(invalid)?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
        // tiny-skia 使用预乘 alpha；PNG 编码再解码得到供共享图像服务使用的直通 RGBA。
        return images::decode(&pixels.encode_png().map_err(io)?, "image/png");
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(io)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(io)
}
fn path_source(app: &AppHandle, session: &Session, token: &str) -> HostResult<PathBuf> {
    app.state::<AppState>()
        .plugins
        .files
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .selected(&session.plugin_id, &session.id, token)
}
fn resolve(
    app: &AppHandle,
    session: &Session,
    source: &Source,
    size: u32,
    dark: bool,
) -> HostResult<DynamicImage> {
    let bytes = match source {
        Source::Plugin { plugin_id } => return plugin_image(app, plugin_id, size),
        Source::Application { app_id } => {
            let entry = crate::apps::find_entry(&app.state::<AppState>(), app_id)
                .ok_or_else(|| HostError::new("NOT_FOUND", "应用条目已失效"))?;
            let target = entry.icon_target.as_deref().unwrap_or(&entry.target);
            if !cfg!(target_os = "linux") && entry.source != "store" && !Path::new(target).exists()
            {
                return Err(HostError::new("TARGET_UNAVAILABLE", "应用图标来源已失效"));
            }
            let key = if entry.source == "store" {
                format!("app-store-v2:{}:{dark}", entry.id)
            } else {
                format!("app-v2:{}:{target}", entry.id)
            };
            file_icon(&key, Path::new(target), size, dark)?
        }
        Source::Path { path_token } => {
            let path = path_source(app, session, path_token)?;
            let mime = match path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("png") => Some("image/png"),
                Some("jpg" | "jpeg") => Some("image/jpeg"),
                Some("webp") => Some("image/webp"),
                _ => None,
            };
            if let Some(mime) = mime {
                return images::decode(&read(&path)?, mime);
            }
            file_icon(&format!("file:{}", path.display()), &path, size, dark)?
        }
        Source::FileType { name } => {
            #[cfg(windows)]
            {
                windows::file_type(name, size)?
            }
            #[cfg(target_os = "macos")]
            {
                macos::file_type(name, size)?
            }
            #[cfg(target_os = "linux")]
            {
                crate::platform::file_type_icon(name, size)?
            }
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            {
                let _ = name;
                return Err(HostError::new(
                    "UNSUPPORTED_PLATFORM",
                    "此平台尚未提供文件类型图标",
                ));
            }
        }
        Source::Process { process: reference } => {
            let permissions = super::installed(app, &session.plugin_id)?.permissions;
            if !permissions
                .iter()
                .any(|permission| permission == "process:list")
            {
                return Err(HostError::new(
                    "PERMISSION_DENIED",
                    "进程图标还需要 process:list 授权",
                ));
            }
            let path = process::icon_path(reference)?;
            let bytes = file_icon(&format!("file:{}", path.display()), &path, size, dark)?;
            if process::icon_path(reference)? != path {
                return Err(HostError::new("TARGET_CHANGED", "进程图标来源已改变"));
            }
            bytes
        }
        Source::DefaultBrowser => {
            #[cfg(windows)]
            {
                let path = windows::default_browser()?;
                file_icon(&format!("file:{}", path.display()), &path, size, dark)?
            }
            #[cfg(target_os = "macos")]
            {
                let path = macos::default_browser()?;
                file_icon(&format!("file:{}", path.display()), &path, size, dark)?
            }
            #[cfg(target_os = "linux")]
            {
                crate::platform::browser_icon(size)?
            }
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            {
                return Err(HostError::new(
                    "UNSUPPORTED_PLATFORM",
                    "此平台尚未提供默认浏览器图标",
                ));
            }
        }
        Source::System { object } => {
            #[cfg(windows)]
            {
                windows::system(*object, size)?
            }
            #[cfg(target_os = "macos")]
            {
                macos::system(*object, size)?
            }
            #[cfg(target_os = "linux")]
            {
                let name = match object {
                    SystemObject::Text => "text",
                    SystemObject::Clipboard => "clipboard",
                    SystemObject::File => "file",
                    SystemObject::Folder => "folder",
                };
                crate::platform::system_icon(name, size)?
            }
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            {
                let _ = object;
                return Err(HostError::new(
                    "UNSUPPORTED_PLATFORM",
                    "此平台尚未提供系统对象图标",
                ));
            }
        }
    };
    images::decode(&bytes, "image/png")
}
pub async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let input: Request =
        serde_json::from_value(request.params["request"].clone()).map_err(|_| invalid())?;
    if !(1..=128).contains(&input.size)
        || matches!(&input.source, Source::FileType { name } if !valid_file_type_name(name))
    {
        return Err(invalid());
    }
    let scale = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "图标请求窗口已关闭"))?
        .scale_factor()
        .map_err(io)?;
    let pixels = (input.size as f64 * scale).ceil();
    if !pixels.is_finite() || !(1.0..=1024.0).contains(&pixels) {
        return Err(invalid());
    }
    let app = app.clone();
    let session = session.clone();
    let request = request.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _job = images::job()?;
        bridge::ensure_active(&app, &session.id, &request)?;
        let dark = super::theme::current(&app, None).snapshot["appearance"] == "dark";
        let image = resolve(&app, &session, &input.source, pixels as u32, dark)?.resize(
            pixels as u32,
            pixels as u32,
            image::imageops::FilterType::Lanczos3,
        );
        if let Source::Path { path_token } = &input.source {
            path_source(&app, &session, path_token)?;
        }
        let bytes = images::encode(&image, image::ImageFormat::Png)?;
        let (hash, path) = crate::apps::derived_icon(&bytes).map_err(io)?;
        bridge::ensure_active(&app, &session.id, &request)?;
        let existing = {
            let state = app.state::<AppState>();
            let sessions = state.plugins.sessions.lock().unwrap_or_else(|e| e.into_inner());
            if sessions.entries.get(&session.id).is_none_or(|current| current.idle.disposing) {
                return Err(HostError::new("INVALID_CONTEXT", "图标所属会话已关闭"));
            }
            let mut grants = state.plugins.assets.lock().unwrap_or_else(|e| e.into_inner());
            let ids = grants.held_ids(&session.plugin_id, &session.id);
            let usage = state.usage.lock().unwrap_or_else(|e| e.into_inner());
            let store = usage.as_ref().ok_or_else(|| io("database"))?;
            let mut existing = None;
            for id in ids {
                let (info, digest) = store.asset(&id)?;
                if digest == hash && info.mime_type == "image/png"
                    && info.width == Some(image.width()) && info.height == Some(image.height())
                {
                    grants.retain(&session.plugin_id, &session.id, &info.id)?;
                    existing = Some(info);
                    break;
                }
            }
            existing
        };
        let info = if let Some(info) = existing {
            info
        } else {
            assets::publish(&app, &session, &request, &path, "image/png", Some((image.width(), image.height())))?
        };
        Ok(json!({"assetId":info.id,"width":image.width(),"height":image.height(),"source":if matches!(input.source, Source::Plugin { .. }) { "plugin" } else { "native" }}))
    }).await.map_err(io)?
}

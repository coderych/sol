use crate::error::{HostError, HostResult};
use gio::prelude::*;
use gtk::prelude::*;
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

enum Source {
    Theme(Vec<String>),
    File(PathBuf),
}
fn missing() -> HostError {
    HostError::new("NOT_FOUND", "当前桌面未提供该实体的原生图标")
}
fn source(icon: gio::Icon) -> HostResult<Source> {
    if let Some(icon) = icon.downcast_ref::<gio::ThemedIcon>() {
        Ok(Source::Theme(
            icon.names().iter().map(ToString::to_string).collect(),
        ))
    } else if let Some(icon) = icon.downcast_ref::<gio::FileIcon>() {
        icon.file().path().map(Source::File).ok_or_else(missing)
    } else {
        Err(missing())
    }
}
fn render(source: Source, size: u32) -> HostResult<Vec<u8>> {
    if !gtk::is_initialized_main_thread() {
        return Err(HostError::new("IO_ERROR", "桌面图标服务尚未就绪"));
    }
    let pixels = match source {
        Source::Theme(names) => {
            let theme = gtk::IconTheme::default().ok_or_else(missing)?;
            let mut image = None;
            for name in names {
                image = theme
                    .load_icon(&name, size as i32, gtk::IconLookupFlags::FORCE_SIZE)
                    .ok()
                    .flatten();
                if image.is_some() {
                    break;
                }
            }
            image.ok_or_else(missing)?
        }
        Source::File(path) => {
            gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, size as i32, size as i32, true)
                .map_err(|_| missing())?
        }
    };
    // Pixbuf 自己编码 PNG，避免把带 stride 或三通道像素误当作连续 RGBA。
    let bytes = pixels.save_to_bufferv("png", &[]).map_err(|_| missing())?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err(HostError::new("QUOTA_EXCEEDED", "原生图标超过 16 MiB"));
    }
    Ok(bytes)
}
fn png(source: Source, size: u32) -> HostResult<Vec<u8>> {
    let size = size.clamp(1, 1024);
    if gtk::is_initialized_main_thread() {
        return render(source, size);
    }
    let (sender, receiver) = mpsc::sync_channel(1);
    // GTK 图标与像素对象只在宿主 GTK 线程上使用，后台线程只传递普通名称/路径。
    gtk::glib::idle_add_once(move || {
        let _ = sender.send(render(source, size));
    });
    receiver
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| HostError::new("TIMEOUT", "桌面图标服务未及时响应"))?
}

pub(crate) fn file_icon_png(path: &Path, size: u32, _dark: bool) -> HostResult<Vec<u8>> {
    let icon = if !path.is_absolute() && path.components().count() == 1 {
        // Linux 应用清单的 Icon 可以是主题名称，而不必是磁盘文件。
        let name = path.to_str().ok_or_else(missing)?;
        Source::Theme(vec![name.into()])
    } else if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "svg" | "xpm" | "jpg" | "jpeg" | "ico" | "webp"
            )
        })
    {
        Source::File(path.into())
    } else if path
        .extension()
        .is_some_and(|extension| extension == "desktop")
    {
        let app = gio::DesktopAppInfo::from_filename(path).ok_or_else(missing)?;
        source(app.icon().ok_or_else(missing)?)?
    } else {
        let info = gio::File::for_path(path)
            .query_info(
                "standard::icon",
                gio::FileQueryInfoFlags::NONE,
                None::<&gio::Cancellable>,
            )
            .map_err(|_| missing())?;
        source(info.icon().ok_or_else(missing)?)?
    };
    png(icon, size)
}
pub(crate) fn browser_icon(size: u32) -> HostResult<Vec<u8>> {
    // 只查询系统关联，既不解析 Exec，也不启动浏览器。
    let app = gio::AppInfo::default_for_uri_scheme("https").ok_or_else(missing)?;
    png(source(app.icon().ok_or_else(missing)?)?, size)
}
pub(crate) fn system_icon(object: &str, size: u32) -> HostResult<Vec<u8>> {
    let icon = match object {
        "text" => gio::content_type_get_icon("text/plain"),
        "file" => gio::content_type_get_icon("application/octet-stream"),
        "folder" => gio::content_type_get_icon("inode/directory"),
        "clipboard" => gio::ThemedIcon::new("edit-paste").upcast(),
        _ => return Err(HostError::new("INVALID_ARGUMENT", "系统图标对象无效")),
    };
    png(source(icon)?, size)
}
pub(crate) fn file_type_icon(name: &str, size: u32) -> HostResult<Vec<u8>> {
    let (content_type, _) = gio::content_type_guess(Some(name), &[]);
    let icon = gio::content_type_get_icon(&content_type);
    png(source(icon)?, size)
}

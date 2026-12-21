use image::ImageEncoder;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

#[cfg(not(target_os = "linux"))]
use clipboard_rs::Clipboard;
use clipboard_rs::ContentFormat;
use clipboard_rs::common::RustImage;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::error::{HostError, HostResult};
use crate::state::AppState;

pub mod api;
pub(crate) mod context;
pub mod history;
pub mod native;
#[cfg(target_os = "linux")]
pub(crate) mod sequence;
#[cfg(target_os = "linux")]
pub(crate) mod wayland;
#[cfg(all(test, not(target_os = "linux")))]
#[path = "clipboard/wayland/formats.rs"]
mod wayland_formats;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardSnapshot {
    #[serde(skip)]
    pub sequence: u64,
    pub revision: u64,
    pub captured_at: u64,
    pub baseline: bool,
    pub text: Option<String>,
    pub html: Option<String>,
    pub rtf: Option<String>,
    pub image_path: Option<String>,
    pub image_token: Option<String>,
    pub image_thumb_path: Option<String>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub files: Vec<String>,
    pub file_tokens: Vec<String>,
    pub file_kinds: Vec<String>,
    #[serde(skip)]
    pub original_files: Vec<String>,
    #[serde(skip)]
    pub native_image: bool,
    #[serde(skip)]
    pub file_image: bool,
}

/// 宿主回贴时生成的租约目录：用于区分用户复制与宿主临时文件。
pub(crate) fn lease_root() -> PathBuf {
    crate::paths::root().join(".clipboard-paste")
}
/// 判断路径是否属于宿主回贴时生成的租约目录。
pub(crate) fn is_paste_lease(path: &Path) -> bool {
    let root = lease_root();
    // copy- 是插件主动复制的文件，只有历史回贴的 lease- 需要去重。
    let replay = |relative: &Path| {
        relative
            .iter()
            .next()
            .is_some_and(|name| name.to_string_lossy().starts_with("lease-"))
    };
    if let Ok(relative) = path.strip_prefix(&root) {
        return replay(relative);
    }
    path.canonicalize()
        .ok()
        .zip(root.canonicalize().ok())
        .is_some_and(|(path, root)| path.strip_prefix(root).is_ok_and(replay))
}

/// 校验备份/同步里出现的文件名，防止路径穿越与保留设备名。
pub(crate) fn safe_name(name: &str) -> HostResult<()> {
    if name.is_empty()
        || name.len() > 1024
        || name.ends_with(['.', ' '])
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        || matches!(name, "." | "..")
    {
        return Err(HostError::new("INVALID_ARGUMENT", "剪贴板参数无效"));
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
    {
        return Err(HostError::new("INVALID_ARGUMENT", "剪贴板参数无效"));
    }
    Ok(())
}

fn now_millis() -> u64 {
    crate::util::now_millis()
}

fn clipboard_dir() -> Option<PathBuf> {
    let dir = crate::paths::clipboard_dir();
    crate::paths::ensure(&dir).ok()?;
    Some(dir)
}

fn cleanup_dir(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn save_png(path: &Path, image: &image::RgbaImage) -> image::ImageResult<()> {
    let file = std::fs::File::create(path)?;
    image::codecs::png::PngEncoder::new_with_quality(
        BufWriter::new(file),
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Sub,
    )
    .write_image(
        image.as_raw(),
        image.width(),
        image.height(),
        image::ExtendedColorType::Rgba8,
    )
}

fn write_image(
    revision: u64,
    image: clipboard_rs::RustImageData,
    source: Option<&Path>,
    png: Option<&[u8]>,
) -> (Option<String>, Option<String>, Option<u32>, Option<u32>) {
    let (width, height) = image.get_size();
    let missing = (None, None, Some(width), Some(height));
    if width == 0 || height == 0 {
        return missing;
    }
    let Some(dir) = clipboard_dir() else {
        return missing;
    };
    let stem = format!("clipboard-{revision}-{}", now_millis());
    let extension = source
        .and_then(Path::extension)
        .and_then(|s| s.to_str())
        .unwrap_or("png");
    let original = dir.join(format!("{stem}.{extension}"));
    let thumb = dir.join(format!("{stem}-thumb.png"));
    // 文件已有压缩数据，直接复制；截图只编码一次，缩略图从原像素生成。
    let saved = match source {
        Some(source) => std::fs::copy(source, &original).is_ok(),
        None if let Some(png) = png => std::fs::write(&original, png).is_ok(),
        None => image
            .to_rgba8()
            .is_ok_and(|pixels| save_png(&original, &pixels).is_ok()),
    };
    if !saved {
        log::warn!("剪贴板图片未能保存：编码或像素格式不受支持");
        return missing;
    }
    let thumb_path = image
        .thumbnail(256, 256)
        .ok()
        .and_then(|image| image.to_rgba8().ok())
        .and_then(|image| save_png(&thumb, &image).ok())
        .map(|_| thumb.to_string_lossy().into_owned());
    (
        Some(original.to_string_lossy().into_owned()),
        thumb_path,
        Some(width),
        Some(height),
    )
}

fn copied_image(files: &[String]) -> Option<clipboard_rs::RustImageData> {
    use std::io::Read;
    if files.is_empty() {
        return None;
    }
    for file in files.iter().skip(1) {
        let mut header = [0u8; 32];
        let path = Path::new(file);
        if !path.is_file() {
            return None;
        }
        let read = std::fs::File::open(path).ok()?.read(&mut header).ok()?;
        image::guess_format(&header[..read]).ok()?;
    }
    let path = Path::new(&files[0]);
    if !path.is_file() {
        return None;
    }
    let size = std::fs::metadata(path).ok()?.len();
    if size == 0 || size > 128 * 1024 * 1024 {
        return None;
    }
    // 只对内容确实是图片的文件做解码，避免为普通文件复制读取整个文件。
    let mut header = [0u8; 32];
    let read = std::fs::File::open(path).ok()?.read(&mut header).ok()?;
    image::guess_format(&header[..read]).ok()?;
    // 微信等应用会写出扩展名与内容不一致的临时图片（如 .jfif 实际是 PNG），按内容识别。
    let bytes = std::fs::read(path).ok()?;
    clipboard_rs::RustImageData::from_bytes(&bytes).ok()
}

fn read_format<T>(
    context: &context::Context,
    format: ContentFormat,
    read: impl FnOnce() -> clipboard_rs::common::Result<T>,
) -> HostResult<Option<T>> {
    context
        .has(format)
        .then(read)
        .transpose()
        .map_err(history::io)
}

/// 将不带文件头的 DIB（CF_DIB/CF_DIBV5）解码为 PNG；兼容少量应用附带的 BMP 文件头。
#[cfg(any(windows, test))]
fn dib_to_png(owned: &[u8]) -> Option<Vec<u8>> {
    use std::io::Cursor;
    let image = if owned.starts_with(b"BM") {
        image::load_from_memory(owned).ok()?
    } else {
        let decoder =
            image::codecs::bmp::BmpDecoder::new_without_file_header(Cursor::new(owned)).ok()?;
        image::DynamicImage::from_decoder(decoder).ok()?
    };
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// 直接从 CF_DIBV5/CF_DIB 解码 PNG。clipboard-rs 的 has(Image) 只检查 CF_DIB，
/// 部分应用（如微信）只声明 DIBV5，因而需要在宿主侧兜底读取。
#[cfg(windows)]
fn windows_dib_png() -> Option<Vec<u8>> {
    use windows_sys::Win32::{
        Foundation::HANDLE,
        System::{
            DataExchange::{GetClipboardData, IsClipboardFormatAvailable, OpenClipboard},
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        },
    };

    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    let format = if unsafe { IsClipboardFormatAvailable(CF_DIBV5) } != 0 {
        CF_DIBV5
    } else if unsafe { IsClipboardFormatAvailable(CF_DIB) } != 0 {
        CF_DIB
    } else {
        return None;
    };
    let mut opened = false;
    for _ in 0..8 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            opened = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if !opened {
        return None;
    }
    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            unsafe {
                windows_sys::Win32::System::DataExchange::CloseClipboard();
            }
        }
    }
    let _open = Open;
    let handle = unsafe { GetClipboardData(format) };
    if handle.is_null() {
        return None;
    }
    const MAX_DIB_BYTES: usize = 64 * 1024 * 1024;
    let handle = handle as HANDLE;
    let size = unsafe { GlobalSize(handle) };
    if size == 0 || size > MAX_DIB_BYTES {
        return None;
    }
    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), size) };
    let owned = bytes.to_vec();
    unsafe {
        GlobalUnlock(handle);
    }
    dib_to_png(&owned)
}

#[cfg(not(windows))]
fn windows_dib_png() -> Option<Vec<u8>> {
    None
}

fn read_snapshot(
    app: &AppHandle,
    sequence: u64,
    revision: u64,
    baseline: bool,
) -> HostResult<ClipboardSnapshot> {
    let context = context::get().map_err(history::io)?;

    // 先查询格式，避免读取不存在的格式触发 Windows 剪贴板重试等待。
    let text = read_format(&context, ContentFormat::Text, || context.get_text())?
        .map(|value| value.trim_end_matches('\0').to_owned())
        .filter(|value| !value.is_empty());
    let html = read_format(&context, ContentFormat::Html, || context.get_html())?
        .map(|value| value.trim_end_matches('\0').to_owned())
        .filter(|value| !value.is_empty());
    let rtf = read_format(&context, ContentFormat::Rtf, || context.get_rich_text())?
        .map(|value| value.trim_end_matches('\0').to_owned())
        .filter(|value| !value.is_empty());
    let mut files: Vec<String> =
        read_format(&context, ContentFormat::Files, || context.get_files())?
            .unwrap_or_default()
            .into_iter()
            .filter(|path| !path.trim().is_empty())
            .collect();
    let mut png = read_format(&context, ContentFormat::Other("PNG".into()), || {
        context.get_buffer("PNG")
    })?;
    if png.is_none() {
        png = windows_dib_png();
    }
    let mut native = png
        .as_deref()
        .and_then(|bytes| clipboard_rs::RustImageData::from_bytes(bytes).ok());
    if native.is_none() {
        native = read_format(&context, ContentFormat::Image, || context.get_image())?
            .filter(|image| !image.is_empty());
    }
    if native.is_none()
        && let Ok(formats) = context.available_formats()
    {
        let image_formats: Vec<_> = formats
            .into_iter()
            .filter(|format| {
                format.contains("DIB")
                    || format.contains("Bitmap")
                    || format.contains("PNG")
                    || format.contains("image/")
            })
            .collect();
        if !image_formats.is_empty() {
            log::warn!("剪贴板图片格式未能解析：{image_formats:?}");
        }
    }
    let native_image = native.is_some();
    let file_image = copied_image(&files);
    let file_is_image = file_image.is_some();
    let image = if files.len() > 1 && file_is_image {
        file_image
    } else {
        native.or(file_image)
    };
    let (image_path, image_thumb_path, image_width, image_height) = image
        .map(|image| {
            write_image(
                revision,
                image,
                if native_image && !(files.len() > 1 && file_is_image) {
                    None
                } else {
                    files.first().map(Path::new)
                },
                if files.len() > 1 && file_is_image {
                    None
                } else {
                    png.as_deref()
                },
            )
        })
        .unwrap_or((None, None, None, None));
    let original_files = files.clone();
    if image_path.is_some() {
        files.clear();
    }

    let file_tokens = {
        let state = app.state::<AppState>();
        files
            .iter()
            .map(|path| state.grants.grant(std::path::Path::new(path)))
            .collect()
    };

    Ok(ClipboardSnapshot {
        sequence,
        revision,
        captured_at: now_millis(),
        baseline,
        text,
        html,
        rtf,
        image_token: image_path
            .as_ref()
            .map(|path| app.state::<AppState>().grants.grant(Path::new(path))),
        image_path,
        image_thumb_path,
        image_width,
        image_height,
        file_kinds: files
            .iter()
            .map(|path| {
                if Path::new(path).is_dir() {
                    "folder"
                } else {
                    "file"
                }
                .to_string()
            })
            .collect(),
        files,
        file_tokens,
        original_files,
        native_image,
        file_image: file_is_image,
    })
}

pub fn capture_initial() -> ClipboardSnapshot {
    if let Some(dir) = clipboard_dir() {
        cleanup_dir(&dir);
    }
    ClipboardSnapshot {
        #[cfg(not(target_os = "linux"))]
        sequence: current_sequence(),
        captured_at: now_millis(),
        baseline: true,
        ..Default::default()
    }
}

fn capture_current(app: &AppHandle, baseline: bool) -> ClipboardSnapshot {
    let state = app.state::<AppState>();
    // 轮询与手动粘贴共用一次采集；不在界面线程持锁或处理图片。
    let _capture = state
        .clipboard_capture
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    for attempt in 0..10 {
        let sequence = current_sequence();
        #[cfg(target_os = "linux")]
        if sequence == 0 {
            break;
        }
        let previous = state
            .clipboard
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if previous.sequence == sequence
            && previous.captured_at > 0
            && !previous.baseline
            && previous.files.is_empty()
        {
            return ClipboardSnapshot {
                baseline,
                ..previous
            };
        }
        let started = std::time::Instant::now();
        // 已声明格式读取失败时不发布空项或部分项，也不推进监听序号；释放占用后重试。
        let next = match read_snapshot(app, sequence, previous.revision + 1, baseline) {
            Ok(next) => next,
            Err(_) => {
                // 微信等应用写入后可能短暂占用剪贴板；释放前后各重试再判定不可用。
                if attempt < 9 {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    continue;
                }
                return ClipboardSnapshot {
                    sequence,
                    baseline,
                    captured_at: 0,
                    ..Default::default()
                };
            }
        };
        if current_sequence() != sequence {
            for path in [&next.image_path, &next.image_thumb_path]
                .into_iter()
                .flatten()
            {
                let _ = std::fs::remove_file(path);
            }
            for token in &next.file_tokens {
                state.grants.revoke(token);
            }
            if let Some(token) = &next.image_token {
                state.grants.revoke(token);
            }
            continue;
        }
        *state
            .clipboard
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = next.clone();
        log::info!(
            "剪贴板采集 {} ms，sequence={sequence}",
            started.elapsed().as_millis()
        );
        return next;
    }
    ClipboardSnapshot {
        baseline,
        captured_at: 0,
        ..Default::default()
    }
}

fn empty(snapshot: &ClipboardSnapshot) -> bool {
    snapshot.text.is_none()
        && snapshot.html.is_none()
        && snapshot.rtf.is_none()
        && snapshot.image_path.is_none()
        && snapshot.files.is_empty()
}

/// 监听线程独立于设置页，应用存活期间持续记录最近一次有效剪贴板内容。
pub fn start_monitor(app: AppHandle, baseline_sequence: u64) {
    let (sender, receiver) = std::sync::mpsc::sync_channel(16);
    let worker_app = app.clone();
    thread::spawn(move || {
        for job in receiver {
            history::finish(&worker_app, job, false);
        }
    });
    thread::spawn(move || {
        let mut last_sequence = baseline_sequence;
        let mut maintained = std::time::Instant::now();
        let mut tracked = std::time::Instant::now();
        let mut delay = if cfg!(target_os = "linux") {
            Duration::ZERO
        } else {
            Duration::from_millis(150)
        };
        loop {
            thread::sleep(delay);
            delay = Duration::from_millis(150);
            if tracked.elapsed() >= Duration::from_millis(400) {
                crate::clipboard::native::track_foreground(&app);
                tracked = std::time::Instant::now();
            }
            if maintained.elapsed() >= Duration::from_secs(60) {
                if let Err(error) = history::maintain(&app) {
                    log::warn!("剪贴板历史清理失败：{error}");
                }
                maintained = std::time::Instant::now();
            }
            let current = crate::platform::clipboard_sequence();
            #[cfg(target_os = "linux")]
            if last_sequence == 0 {
                // 初次协议往返在后台立即开始；不可用时仍定期维护历史，不录入旧内容。
                if current != 0 {
                    last_sequence = current;
                    let state = app.state::<AppState>();
                    let mut snapshot = state
                        .clipboard
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    if snapshot.baseline && snapshot.sequence == 0 {
                        snapshot.sequence = last_sequence;
                    }
                }
                continue;
            }
            if current == last_sequence {
                continue;
            }
            let next = capture_current(&app, false);
            if next.captured_at == 0 {
                continue;
            }
            last_sequence = next.sequence;
            if should_record_history(&app) {
                match history::record(&app, &next) {
                    Ok(Some(job)) => {
                        if let Err(
                            std::sync::mpsc::TrySendError::Full(job)
                            | std::sync::mpsc::TrySendError::Disconnected(job),
                        ) = sender.try_send(job)
                        {
                            history::finish(&app, job, true);
                        }
                    }
                    Ok(None) => {}
                    Err(error) => log::warn!("剪贴板历史采集失败：{error}"),
                }
                if let Err(error) = history::trim(&app) {
                    log::warn!("剪贴板历史条数裁剪失败：{error}");
                }
            }
            if maintained.elapsed() >= Duration::from_secs(15) {
                if let Err(error) = history::maintain(&app) {
                    log::warn!("剪贴板历史清理失败：{error}");
                }
                maintained = std::time::Instant::now();
            }
            if empty(&next) {
                let _ = app.emit("clipboard:cleared", next.revision);
            } else {
                let _ = app.emit("clipboard:changed", next);
            }
        }
    });
}

fn should_record_history(app: &AppHandle) -> bool {
    let config = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .clipboard_history
        .clone();
    if !config.enabled {
        return false;
    }
    if is_sensitive_clipboard_content() {
        return false;
    }
    if config.excluded_apps.is_empty() {
        return true;
    }
    let Some(active) = crate::plugins::context_info::current_active_window() else {
        return true;
    };
    let app_name = active.app_name.to_ascii_lowercase();
    let app_path = active.app_path.to_ascii_lowercase();
    !config.excluded_apps.iter().any(|pattern| {
        let needle = pattern.trim().to_ascii_lowercase();
        !needle.is_empty() && (app_name.contains(&needle) || app_path.contains(&needle))
    })
}

#[cfg(windows)]
fn is_sensitive_clipboard_content() -> bool {
    use windows_sys::Win32::System::DataExchange::{
        IsClipboardFormatAvailable, RegisterClipboardFormatW,
    };
    fn format_id(name: &str) -> u32 {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
    }
    static EXCLUDE_FMT: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let exclude =
        *EXCLUDE_FMT.get_or_init(|| format_id("ExcludeClipboardContentFromMonitorProcessing"));
    exclude != 0 && unsafe { IsClipboardFormatAvailable(exclude) != 0 }
}

#[cfg(not(windows))]
fn is_sensitive_clipboard_content() -> bool {
    false
}

pub fn current_sequence() -> u64 {
    crate::platform::clipboard_sequence()
}

pub fn latest(app: &AppHandle) -> ClipboardSnapshot {
    app.state::<AppState>()
        .clipboard
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

#[tauri::command]
pub fn clipboard_latest(state: State<'_, AppState>) -> ClipboardSnapshot {
    let snapshot = state
        .clipboard
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    snapshot.clone()
}

#[tauri::command]
pub async fn clipboard_write_text(app: AppHandle, text: String) -> HostResult<()> {
    if text.is_empty() {
        return Ok(());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let _capture = state
            .clipboard_capture
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let context = context::get()
            .map_err(|error| HostError::with_detail("clipboard_failed", "剪贴板不可用", error))?;
        context
            .set_text(text)
            .map_err(|error| HostError::with_detail("clipboard_failed", "无法写入剪贴板", error))?;
        state
            .clipboard_history
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .suppressed_sequence = Some(current_sequence());
        Ok(())
    })
    .await
    .map_err(|error| HostError::with_detail("clipboard_failed", "无法写入剪贴板", error))?
}

/// 手动粘贴在后台读取，复用当前剪贴板版本已完成的采集。
#[tauri::command]
pub async fn clipboard_read(app: AppHandle) -> HostResult<ClipboardSnapshot> {
    tauri::async_runtime::spawn_blocking(move || {
        let snapshot = capture_current(&app, false);
        if snapshot.captured_at == 0 {
            Err(HostError::new(
                "clipboard_failed",
                "剪贴板暂时不可用，请稍后重试",
            ))
        } else {
            Ok(snapshot)
        }
    })
    .await
    .map_err(|error| HostError::with_detail("clipboard_failed", "无法读取剪贴板", error))?
}

/// 释放页面不再持有的临时图片；只允许删除剪贴板资产目录内的文件。
#[tauri::command]
pub fn release_cached_asset(state: State<'_, AppState>, path: String) -> HostResult<()> {
    let current = state
        .clipboard
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if current.image_path.as_ref() == Some(&path)
        || current.image_thumb_path.as_ref() == Some(&path)
    {
        return Ok(());
    }
    drop(current);
    if state
        .clipboard_history
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pending_images
        .contains(&path)
    {
        return Ok(());
    }
    let Some(dir) = clipboard_dir() else {
        return Ok(());
    };
    let base = dir.canonicalize().unwrap_or(dir);
    let target = std::path::Path::new(&path);
    let Ok(canonical) = target.canonicalize() else {
        return Ok(());
    };
    if !canonical.starts_with(&base) {
        return Err(HostError::new(
            "asset_scope",
            "拒绝释放剪贴板资产目录之外的文件",
        ));
    }
    let _ = std::fs::remove_file(canonical);
    state.grants.revoke_path(target);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_files_enter_history_but_replayed_files_do_not() {
        let root = lease_root();
        assert!(!is_paste_lease(&root.join("copy-example/0/Sol-001.png")));
        assert!(is_paste_lease(&root.join("lease-example/0/Sol-001.png")));
    }

    #[test]
    fn dib_without_file_header_decodes_to_png() {
        let width = 2u32;
        let height = 2u32;
        let row = 8usize;
        let mut dib = vec![0u8; 40 + row * height as usize];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&(width as i32).to_le_bytes());
        dib[8..12].copy_from_slice(&(height as i32).to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        dib[20..24].copy_from_slice(&((row * height as usize) as u32).to_le_bytes());
        // 24bpp BGR，自下而上：底行蓝/绿，顶行红/白。
        dib[40..46].copy_from_slice(&[255, 0, 0, 0, 255, 0]);
        dib[48..54].copy_from_slice(&[0, 0, 255, 255, 255, 255]);
        let png = dib_to_png(&dib).expect("DIB 应能解码");
        let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (width, height));
        assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(decoded.get_pixel(1, 0).0, [255, 255, 255, 255]);
    }

    #[test]
    fn copied_image_uses_file_content_instead_of_extension() {
        let path =
            std::env::temp_dir().join(format!("sol-image-{}.jfif", crate::plugins::id("test")));
        image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]))
            .save_with_format(&path, image::ImageFormat::Png)
            .unwrap();
        let copied = copied_image(&[path.to_string_lossy().into_owned()]);
        let _ = std::fs::remove_file(&path);
        assert!(copied.is_some());
    }

    #[test]
    fn image_capture_preserves_compressed_input_and_generates_a_pixel_accurate_thumbnail() {
        let image = image::RgbaImage::from_pixel(32, 16, image::Rgba([40, 120, 200, 100]));
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let bytes = png.into_inner();
        let raw = clipboard_rs::RustImageData::from_bytes(&bytes).unwrap();
        let (original, thumb, width, height) = write_image(987654321, raw, None, Some(&bytes));
        assert_eq!((width, height), (Some(32), Some(16)));
        assert_eq!(std::fs::read(original.as_ref().unwrap()).unwrap(), bytes);
        assert_eq!(
            image::open(thumb.as_ref().unwrap())
                .unwrap()
                .to_rgba8()
                .get_pixel(0, 0)
                .0,
            [40, 120, 200, 100]
        );
        std::fs::remove_file(original.unwrap()).unwrap();
        std::fs::remove_file(thumb.unwrap()).unwrap();
    }

    #[test]
    #[ignore = "手动性能验收，不作为 CI 的时间阈值"]
    fn benchmark_4k_image_capture() {
        let image = image::RgbaImage::from_fn(3840, 2160, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8, 255])
        });
        let raw =
            clipboard_rs::RustImageData::from_dynamic_image(image::DynamicImage::ImageRgba8(image));
        let start = std::time::Instant::now();
        let png = raw.to_png().unwrap();
        let decoded = image::load_from_memory(png.get_bytes()).unwrap();
        let _ = decoded.thumbnail(256, 256);
        eprintln!("旧 PNG 编码/解码/缩略图: {:?}", start.elapsed());
        let start = std::time::Instant::now();
        let (original, thumb, _, _) = write_image(987654322, raw, None, Some(png.get_bytes()));
        eprintln!("复用 PNG/直接缩略图: {:?}", start.elapsed());
        std::fs::remove_file(original.unwrap()).unwrap();
        std::fs::remove_file(thumb.unwrap()).unwrap();
    }

    #[test]
    fn copied_images_use_first_image_but_mixed_files_remain_paths() {
        let dir = std::env::temp_dir().join(format!("sol-clipboard-image-{}", now_millis()));
        std::fs::create_dir_all(&dir).unwrap();
        let photo = dir.join("照片.png");
        image::RgbaImage::from_pixel(12, 8, image::Rgba([40, 120, 200, 255]))
            .save(&photo)
            .unwrap();
        let photo = photo.to_string_lossy().into_owned();
        assert_eq!(
            copied_image(std::slice::from_ref(&photo))
                .unwrap()
                .get_size(),
            (12, 8)
        );
        let document = dir.join("document.txt");
        std::fs::write(&document, "not an image").unwrap();
        assert!(copied_image(&[document.to_string_lossy().into_owned()]).is_none());
        assert_eq!(
            copied_image(&[photo.clone(), photo.clone()])
                .unwrap()
                .get_size(),
            (12, 8)
        );
        assert!(copied_image(&[photo, document.to_string_lossy().into_owned()]).is_none());
        assert!(copied_image(&[dir.to_string_lossy().into_owned()]).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

use image::ImageEncoder;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clipboard_rs::common::RustImage;
use clipboard_rs::{Clipboard, ClipboardContext, ContentFormat};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::error::{HostError, HostResult};
use crate::state::AppState;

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
    pub image_thumb_path: Option<String>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub files: Vec<String>,
    pub file_tokens: Vec<String>,
    pub file_kinds: Vec<String>,
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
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
        None if png.is_some() => std::fs::write(&original, png.unwrap()).is_ok(),
        None => image
            .to_rgba8()
            .is_ok_and(|pixels| save_png(&original, &pixels).is_ok()),
    };
    if !saved {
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
    if files.len() != 1 {
        return None;
    }
    clipboard_rs::RustImageData::from_path(&files[0]).ok()
}

fn read_snapshot(
    app: &AppHandle,
    sequence: u64,
    revision: u64,
    baseline: bool,
) -> ClipboardSnapshot {
    let context = match ClipboardContext::new() {
        Ok(context) => context,
        Err(error) => {
            log::warn!("剪贴板不可用：{error}");
            return ClipboardSnapshot {
                sequence,
                revision,
                captured_at: 0,
                baseline,
                ..Default::default()
            };
        }
    };

    // 先查询格式，避免读取不存在的格式触发 Windows 剪贴板重试等待。
    let text = context
        .has(ContentFormat::Text)
        .then(|| context.get_text().ok())
        .flatten()
        .filter(|value| !value.is_empty());
    let html = context
        .has(ContentFormat::Html)
        .then(|| context.get_html().ok())
        .flatten()
        .filter(|value| !value.is_empty());
    let rtf = context
        .has(ContentFormat::Rtf)
        .then(|| context.get_rich_text().ok())
        .flatten()
        .filter(|value| !value.is_empty());
    let mut files: Vec<String> = if context.has(ContentFormat::Files) {
        context.get_files().unwrap_or_default()
    } else {
        Vec::new()
    }
    .into_iter()
    .filter(|path| !path.trim().is_empty())
    .collect();
    let png = if files.is_empty() && context.has(ContentFormat::Other("PNG".into())) {
        context.get_buffer("PNG").ok()
    } else {
        None
    };
    let image = if files.is_empty() {
        png.as_deref()
            .and_then(|bytes| clipboard_rs::RustImageData::from_bytes(bytes).ok())
            .or_else(|| {
                context
                    .has(ContentFormat::Image)
                    .then(|| context.get_image().ok())
                    .flatten()
                    .filter(|image| !image.is_empty())
            })
    } else {
        copied_image(&files)
    };
    let (image_path, image_thumb_path, image_width, image_height) = image
        .map(|image| {
            write_image(
                revision,
                image,
                files.first().map(Path::new),
                png.as_deref(),
            )
        })
        .unwrap_or((None, None, None, None));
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

    ClipboardSnapshot {
        sequence,
        revision,
        captured_at: now_millis(),
        baseline,
        text,
        html,
        rtf,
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
    }
}

pub fn capture_initial() -> ClipboardSnapshot {
    if let Some(dir) = clipboard_dir() {
        cleanup_dir(&dir);
    }
    ClipboardSnapshot {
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
    loop {
        let sequence = current_sequence();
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
        let next = read_snapshot(app, sequence, previous.revision + 1, baseline);
        if next.captured_at == 0 {
            return next;
        }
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
    thread::spawn(move || {
        let mut last_sequence = baseline_sequence;
        loop {
            thread::sleep(Duration::from_millis(400));
            let current = crate::platform::clipboard_sequence();
            if current == last_sequence {
                continue;
            }
            let next = capture_current(&app, false);
            if next.captured_at == 0 {
                continue;
            }
            last_sequence = next.sequence;
            if empty(&next) {
                let _ = app.emit("clipboard:cleared", next.revision);
            } else {
                let _ = app.emit("clipboard:changed", next);
            }
        }
    });
}

pub fn current_sequence() -> u64 {
    crate::platform::clipboard_sequence()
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
pub fn clipboard_write_text(text: String) -> HostResult<()> {
    if text.is_empty() {
        return Ok(());
    }
    let context = ClipboardContext::new()
        .map_err(|error| HostError::with_detail("clipboard_failed", "剪贴板不可用", error))?;
    context
        .set_text(text)
        .map_err(|error| HostError::with_detail("clipboard_failed", "无法写入剪贴板", error))
}

/// 手动粘贴在后台读取，复用当前剪贴板版本已完成的采集。
#[tauri::command]
pub async fn clipboard_read(app: AppHandle) -> HostResult<ClipboardSnapshot> {
    tauri::async_runtime::spawn_blocking(move || capture_current(&app, false))
        .await
        .map_err(|error| HostError::with_detail("clipboard_failed", "无法读取剪贴板", error))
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn copied_single_image_uses_pixels_but_documents_and_multiple_files_remain_paths() {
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
        assert!(copied_image(&[photo.clone(), photo]).is_none());
        assert!(copied_image(&[dir.to_string_lossy().into_owned()]).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

use crate::error::{HostError, HostResult};
use image::{AnimationDecoder, RgbaImage, codecs::gif::GifDecoder};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, fs::File, io::BufReader, path::Path};

#[cfg(windows)]
#[path = "record/windows.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "record/macos.rs"]
mod native;
#[cfg(target_os = "linux")]
#[path = "record/linux.rs"]
mod native;

#[cfg(windows)]
mod exclusion;

pub(crate) fn protect_window<R: tauri::Runtime>(window: &tauri::Window<R>) -> HostResult<()> {
    #[cfg(windows)]
    {
        exclusion::protect_window(window)
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        Ok(())
    }
}

#[cfg(windows)]
#[path = "record/audio.rs"]
pub mod audio;
#[cfg(target_os = "macos")]
#[path = "record/audio/macos.rs"]
pub mod audio;
#[cfg(target_os = "linux")]
#[path = "record/audio/linux.rs"]
pub mod audio;

#[path = "record/mix.rs"]
pub mod mix;

pub(crate) mod control;
pub(crate) mod worker;

#[path = "record/timeline.rs"]
mod timeline;

#[path = "record/runtime.rs"]
mod runtime;
#[path = "record/store.rs"]
mod store;
pub(crate) use control::close_session;
pub(crate) use runtime::{
    Tasks, ensure_quiescent, execute, exported, recover_startup, remove_data,
};
pub(crate) use store::validate;
pub(crate) fn has_recording_session(
    app: &tauri::AppHandle,
    session: &super::sessions::Session,
) -> bool {
    runtime::recording_for_session(app, session).is_some()
}

pub(crate) fn controller_labels(tasks: &Tasks) -> Vec<String> {
    tasks
        .entries
        .values()
        .filter_map(|task| {
            task.controller
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone()
        })
        .collect()
}
pub(crate) fn remove_plugin(app: &tauri::AppHandle, owner: &str) {
    use tauri::Manager;
    let tasks: Vec<_> = app
        .state::<crate::state::AppState>()
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|task| task.owner == owner)
        .cloned()
        .collect();
    for task in tasks {
        control::close(app, &task);
    }
}
pub(crate) fn tray_entries(app: &tauri::AppHandle) -> Vec<(String, String, bool)> {
    use tauri::Manager;
    let tasks: Vec<_> = app
        .state::<crate::state::AppState>()
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .cloned()
        .collect();
    tasks
        .into_iter()
        .filter_map(|task| {
            let snapshot = runtime::snapshot(&task);
            let plugin = crate::plugins::installed(app, &task.owner).ok()?;
            if !plugin.enabled
                || !matches!(
                    snapshot.state.as_str(),
                    "starting" | "recording" | "paused" | "finalizing" | "completed"
                )
            {
                return None;
            }
            if snapshot.state == "completed" && runtime::is_saved(&task) {
                return None;
            }
            Some((
                snapshot.task_id,
                super::manifest::localize(
                    &plugin.package.manifest.name,
                    &super::active_locale(app),
                    &plugin.package.manifest.languages,
                ),
                matches!(snapshot.state.as_str(), "recording" | "paused"),
            ))
        })
        .collect()
}
pub(crate) async fn tray_action(app: &tauri::AppHandle, id: &str, stop: bool) -> HostResult<()> {
    use tauri::Manager;
    let state = app.state::<crate::state::AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    let task = app
        .state::<crate::state::AppState>()
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .get(id)
        .cloned()
        .ok_or_else(|| HostError::new("NOT_FOUND", "录制任务不存在"))?;
    runtime::active(app, &task)?;
    if stop {
        runtime::native_stop(app, &task).await?;
    }
    control::create(app, &task).await
}

#[derive(Clone, Copy, Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Mp4,
    Gif,
}

pub enum Encoder {
    Gif {
        encoder: gif::Encoder<File>,
        size: (u32, u32),
        frames: u64,
        byte_limit: u64,
    },
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    Mp4(native::Mp4),
}
fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "录制结果编码或解码失败")
}
fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "录制帧率、尺寸或音频参数无效")
}

pub(super) fn probe(format: Format) -> HostResult<()> {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    if format == Format::Mp4 {
        return native::probe();
    }
    let path = std::env::temp_dir()
        .join(super::id("sol-codec-probe"))
        .with_extension("gif");
    let result = (|| {
        let mut encoder = Encoder::new(&path, format, (32, 24), 10, false)?;
        let colors = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
        for (index, color) in colors.iter().enumerate() {
            encoder.video(
                Cow::Owned(RgbaImage::from_pixel(32, 24, image::Rgba(*color))),
                index as u64 * 1_000_000,
                1_000_000,
            )?;
        }
        encoder.finish(&path, &|| Ok(()))?;
        let frames = GifDecoder::new(BufReader::new(File::open(&path).map_err(io)?))
            .map_err(io)?
            .into_frames()
            .collect_frames()
            .map_err(io)?;
        if frames.len() != 3
            || frames.iter().zip(colors).any(|(frame, color)| {
                frame.buffer().get_pixel(16, 12).0 != color
                    || frame.delay().numer_denom_ms() != (100, 1)
            })
        {
            return Err(io("GIF probe pixels or timestamps"));
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(path);
    result
}

impl Encoder {
    pub fn new(
        path: &Path,
        format: Format,
        size: (u32, u32),
        fps: u32,
        audio: bool,
    ) -> HostResult<Self> {
        if !(1..=60).contains(&fps)
            || size.0 < 2
            || size.1 < 2
            || u64::from(size.0) * u64::from(size.1) > 32 * 1024 * 1024
        {
            return Err(invalid());
        }
        match format {
            Format::Gif => {
                if fps > 50 {
                    return Err(HostError::new(
                        "UNSUPPORTED_FEATURE",
                        "GIF 厘秒时间轴支持最高 50 fps，请降低帧率",
                    ));
                }
                if audio {
                    return Err(HostError::new("UNSUPPORTED_FEATURE", "GIF 不支持音轨"));
                }
                let width = u16::try_from(size.0).map_err(|_| invalid())?;
                let height = u16::try_from(size.1).map_err(|_| invalid())?;
                let mut encoder =
                    gif::Encoder::new(File::create(path).map_err(io)?, width, height, &[])
                        .map_err(io)?;
                encoder.set_repeat(gif::Repeat::Infinite).map_err(io)?;
                Ok(Self::Gif {
                    encoder,
                    size,
                    frames: 0,
                    byte_limit: 128 * 1024 * 1024,
                })
            }
            Format::Mp4 => {
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                {
                    Ok(Self::Mp4(native::Mp4::new(path, size, fps, audio)?))
                }
                #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
                {
                    Err(HostError::new(
                        "UNSUPPORTED_PLATFORM",
                        "此平台尚未接入 MP4 编码器",
                    ))
                }
            }
        }
    }
    // 时间戳与时长统一使用 100 ns；由 worker 排除暂停时间后传入。
    pub fn video(
        &mut self,
        mut image: Cow<'_, RgbaImage>,
        timestamp: u64,
        duration: u64,
    ) -> HostResult<bool> {
        if duration == 0 || timestamp.checked_add(duration).is_none() {
            return Err(invalid());
        }
        match self {
            Self::Gif {
                encoder,
                size,
                frames,
                byte_limit,
            } => {
                if image.dimensions() != *size {
                    return Err(invalid());
                }
                let ticks = (timestamp + duration) / 100_000 - timestamp / 100_000;
                let delay = u16::try_from(ticks.max(1)).map_err(|_| invalid())?;
                let mut frame = gif::Frame::from_rgba_speed(
                    size.0 as u16,
                    size.1 as u16,
                    image.to_mut().as_mut(),
                    10,
                );
                frame.delay = delay;
                frame.dispose = gif::DisposalMethod::Background;
                frame.make_lzw_pre_encoded();
                let bytes = frame.buffer.len() as u64;
                // 控制块、帧头、本地调色板、数据分块和末尾 trailer 均计入预算。
                let required = bytes + bytes.div_ceil(255) + 768 + 32;
                if encoder
                    .get_ref()
                    .metadata()
                    .map_err(io)?
                    .len()
                    .saturating_add(required)
                    > *byte_limit
                {
                    return Ok(false);
                }
                encoder.write_lzw_pre_encoded_frame(&frame).map_err(io)?;
                *frames += 1;
                Ok(true)
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::Mp4(encoder) => encoder.video(&image, timestamp, duration),
        }
    }
    pub fn audio(&mut self, samples: &[f32], timestamp: u64) -> HostResult<()> {
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let _ = (samples, timestamp);
        match self {
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::Mp4(encoder) => encoder.audio(samples, timestamp),
            _ => Err(HostError::new(
                "UNSUPPORTED_FEATURE",
                "此录制格式不支持音频",
            )),
        }
    }
    // Some(end) 表示容量封装保留了较短前缀，worker 必须校准最终时长。
    pub fn finish(
        self,
        path: &Path,
        active: &dyn Fn() -> HostResult<()>,
    ) -> HostResult<Option<u64>> {
        active()?;
        match self {
            Self::Gif {
                encoder,
                size,
                frames,
                ..
            } => {
                if frames == 0 {
                    return Err(HostError::new("NOT_FOUND", "录制没有可保存帧"));
                }
                let file = encoder.into_inner().map_err(io)?;
                file.sync_all().map_err(io)?;
                drop(file);
                let frame = GifDecoder::new(BufReader::new(File::open(path).map_err(io)?))
                    .map_err(io)?
                    .into_frames()
                    .next()
                    .ok_or_else(|| io("empty GIF"))?
                    .map_err(io)?;
                if frame.buffer().dimensions() != size {
                    return Err(io("GIF dimensions"));
                }
                Ok(None)
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::Mp4(encoder) => encoder.finish(path, active),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gif_capacity_stop_keeps_the_previous_frame_and_writes_a_valid_trailer() {
        let path = std::env::temp_dir()
            .join(super::super::id("sol-gif-capacity"))
            .with_extension("gif");
        let result = std::panic::catch_unwind(|| {
            let mut encoder = Encoder::new(&path, Format::Gif, (32, 24), 10, false).unwrap();
            assert!(
                encoder
                    .video(
                        Cow::Owned(RgbaImage::from_pixel(32, 24, image::Rgba([255, 0, 0, 255]))),
                        0,
                        1_000_000
                    )
                    .unwrap()
            );
            let previous = std::fs::metadata(&path).unwrap().len();
            match &mut encoder {
                Encoder::Gif { byte_limit, .. } => *byte_limit = previous + 1,
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                Encoder::Mp4(_) => unreachable!(),
            }
            assert!(
                !encoder
                    .video(
                        Cow::Owned(RgbaImage::from_pixel(32, 24, image::Rgba([0, 255, 0, 255]))),
                        1_000_000,
                        1_000_000
                    )
                    .unwrap()
            );
            assert_eq!(std::fs::metadata(&path).unwrap().len(), previous);
            encoder.finish(&path, &|| Ok(())).unwrap();
            assert_eq!(std::fs::metadata(&path).unwrap().len(), previous + 1);
            let frames = GifDecoder::new(BufReader::new(File::open(&path).unwrap()))
                .unwrap()
                .into_frames()
                .collect_frames()
                .unwrap();
            assert_eq!(frames.len(), 1);
            assert_eq!(frames[0].buffer().get_pixel(10, 10).0, [255, 0, 0, 255]);
            assert_eq!(frames[0].delay().numer_denom_ms(), (100, 1));
        });
        let _ = std::fs::remove_file(path);
        if let Err(error) = result {
            std::panic::resume_unwind(error);
        }
    }
    #[test]
    fn gif_encodes_real_frames_with_continuous_timestamps_and_no_audio() {
        let path = std::env::temp_dir()
            .join(super::super::id("sol-codec"))
            .with_extension("gif");
        let result = std::panic::catch_unwind(|| {
            assert!(Encoder::new(&path, Format::Gif, (32, 24), 0, false).is_err());
            assert_eq!(
                Encoder::new(&path, Format::Gif, (32, 24), 30, true)
                    .err()
                    .unwrap()
                    .code,
                "UNSUPPORTED_FEATURE"
            );
            let mut encoder = Encoder::new(&path, Format::Gif, (32, 24), 30, false).unwrap();
            for (index, color) in [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]]
                .into_iter()
                .enumerate()
            {
                let start = index as u64 * 10_000_000 / 30;
                let end = (index as u64 + 1) * 10_000_000 / 30;
                encoder
                    .video(
                        Cow::Owned(RgbaImage::from_pixel(32, 24, image::Rgba(color))),
                        start,
                        end - start,
                    )
                    .unwrap();
            }
            encoder.finish(&path, &|| Ok(())).unwrap();
            let frames = GifDecoder::new(BufReader::new(File::open(&path).unwrap()))
                .unwrap()
                .into_frames()
                .collect_frames()
                .unwrap();
            assert_eq!(frames.len(), 3);
            assert_eq!(frames.iter().map(|frame|frame.delay().numer_denom_ms().0/frame.delay().numer_denom_ms().1).sum::<u32>(),100);
            for (frame, color) in
                frames
                    .iter()
                    .zip([[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]])
            {
                assert_eq!(frame.buffer().dimensions(), (32, 24));
                assert_eq!(frame.buffer().get_pixel(10, 10).0, color);
            }
        });
        let _ = std::fs::remove_file(path);
        if let Err(error) = result {
            std::panic::resume_unwind(error);
        }
    }
}

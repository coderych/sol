use super::{Format, invalid};
use crate::error::{HostError, HostResult};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{path::Path, sync::mpsc::Receiver};

#[cfg(any(target_os = "macos", target_os = "linux", test))]
#[path = "worker/audio_thread.rs"]
mod audio_thread;
#[cfg(windows)]
#[path = "worker/windows.rs"]
mod native;
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "worker/unix.rs"]
mod native;
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "worker/unix_sources.rs"]
mod unix_sources;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Track {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default = "volume")]
    pub volume: f32,
}
fn volume() -> f32 {
    1.0
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Tracks {
    pub system_audio: Track,
    pub microphone: Track,
}
impl Tracks {
    pub fn validate(&self, format: Format) -> HostResult<()> {
        for track in [&self.system_audio, &self.microphone] {
            if !track.volume.is_finite()
                || !(0.0..=1.0).contains(&track.volume)
                || track
                    .device_id
                    .as_ref()
                    .is_some_and(|id| id.is_empty() || id.len() > 1024 || id.contains('\0'))
            {
                return Err(invalid());
            }
        }
        if format == Format::Gif && (self.system_audio.enabled || self.microphone.enabled) {
            return Err(HostError::new("UNSUPPORTED_FEATURE", "GIF 不支持音轨"));
        }
        Ok(())
    }
    pub fn enabled(&self) -> [bool; 2] {
        [self.system_audio.enabled, self.microphone.enabled]
    }
    pub fn volumes(&self) -> [f32; 2] {
        [self.system_audio.volume, self.microphone.volume]
    }
}
pub(super) enum Action {
    Pause,
    Resume,
    Audio(Tracks),
    Annotations(Value),
    Stop,
}
pub(super) struct Command {
    pub action: Action,
    pub reply: tokio::sync::oneshot::Sender<HostResult<Status>>,
    pub authorize: Option<Box<dyn Fn() -> HostResult<()> + Send>>,
}
#[derive(Clone)]
pub(super) struct Status {
    pub paused: bool,
    pub elapsed_ms: u64,
    pub byte_size: u64,
    pub tracks: Tracks,
    pub limit_reached: bool,
}
pub(super) struct Options {
    pub format: Format,
    pub fps: u32,
    pub include_cursor: bool,
    pub tracks: Tracks,
}

pub(super) fn annotations(value: Value, size: (u32, u32)) -> HostResult<RgbaImage> {
    if !value.is_array() {
        return Err(invalid());
    }
    let edit =
        serde_json::from_value(serde_json::json!({"annotations": value})).map_err(|_| invalid())?;
    Ok(super::super::images::edit(
        image::DynamicImage::ImageRgba8(RgbaImage::new(size.0, size.1)),
        edit,
    )?
    .to_rgba8())
}

// 原生捕获流和编码器在同一个阻塞线程内创建并销毁。
pub(super) fn run(
    selected: super::super::screen::Selected,
    path: &Path,
    options: Options,
    commands: Receiver<Command>,
    active: impl Fn() -> HostResult<()>,
    ready: impl FnOnce() -> HostResult<()>,
    progress: impl Fn(Status) -> HostResult<()>,
) -> HostResult<Status> {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        native::run(selected, path, options, commands, active, ready, progress)
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = (selected, path, options, commands, active, ready, progress);
        Err(HostError::new(
            "UNSUPPORTED_PLATFORM",
            "此平台尚未接入录制任务",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn audio_and_annotations_validate_before_replacing_live_configuration() {
        let mut tracks: Tracks = serde_json::from_value(
            serde_json::json!({"systemAudio":{"enabled":false},"microphone":{"enabled":false}}),
        )
        .unwrap();
        assert_eq!(tracks.volumes(), [1.0, 1.0]);
        tracks.validate(Format::Gif).unwrap();
        tracks.microphone.enabled = true;
        assert_eq!(
            tracks.validate(Format::Gif).unwrap_err().code,
            "UNSUPPORTED_FEATURE"
        );
        tracks.validate(Format::Mp4).unwrap();
        tracks.microphone.volume = f32::NAN;
        assert_eq!(
            tracks.validate(Format::Mp4).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        let layer = annotations(serde_json::json!([{"kind":"rectangle","rect":{"x":5,"y":5,"width":10,"height":10},"color":"#ff0000","width":2}]), (32,32)).unwrap();
        assert!(layer.pixels().any(|pixel| pixel[0] > 0 && pixel[3] > 0));
        assert_eq!(layer.get_pixel(0, 0).0, [0; 4]);
        assert!(annotations(serde_json::json!([{"kind":"text","position":{"x":-1,"y":0},"text":"x","color":"#fff","fontSize":12}]), (32,32)).is_err());
    }
}

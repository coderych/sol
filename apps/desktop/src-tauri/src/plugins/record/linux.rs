use super::invalid;
use crate::error::{HostError, HostResult};
use gstreamer::{self as gst, prelude::*};
use gstreamer_app::AppSrc;
use image::RgbaImage;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[path = "linux/engine.rs"]
pub(super) mod engine;
use engine::{Pipe, initialize, io};

fn ns(ticks: u64) -> HostResult<gst::ClockTime> {
    Ok(gst::ClockTime::from_nseconds(
        ticks.checked_mul(100).ok_or_else(invalid)?,
    ))
}
fn source(pipe: &Pipe, name: &str, caps: &gst::Caps, bytes: u64) -> HostResult<AppSrc> {
    let source = pipe
        .element(name)?
        .downcast::<AppSrc>()
        .map_err(|_| io("source"))?;
    source.set_caps(Some(caps));
    source.set_max_bytes(bytes);
    source.set_max_time(gst::ClockTime::SECOND);
    Ok(source)
}
fn push(
    pipe: &Pipe,
    source: &AppSrc,
    bytes: Vec<u8>,
    timestamp: gst::ClockTime,
    duration: gst::ClockTime,
) -> HostResult<()> {
    pipe.check()?;
    if source
        .current_level_bytes()
        .saturating_add(bytes.len() as u64)
        > source.max_bytes()
        || source
            .current_level_time()
            .is_some_and(|time| time.saturating_add(duration) > gst::ClockTime::SECOND)
    {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            "Linux 编码缓冲超过容量或一秒",
        ));
    }
    let mut buffer = gst::Buffer::from_mut_slice(bytes);
    let data = buffer.get_mut().ok_or_else(invalid)?;
    data.set_pts(timestamp);
    data.set_duration(duration);
    source.push_buffer(buffer).map_err(io)?;
    pipe.check()
}
pub struct Mp4 {
    pipe: Pipe,
    video: AppSrc,
    audio: Option<AppSrc>,
    path: PathBuf,
    size: (u32, u32),
    fps: u32,
    frames: u64,
    audio_frames: u64,
    end: u64,
    byte_limit: u64,
}
impl Mp4 {
    pub fn new(path: &Path, size: (u32, u32), fps: u32, audio: bool) -> HostResult<Self> {
        if !path.is_absolute() || !(1..=60).contains(&fps) || size.0 < 2 || size.1 < 2 {
            return Err(invalid());
        }
        if !size.0.is_multiple_of(2) || !size.1.is_multiple_of(2) {
            return Err(HostError::new(
                "UNSUPPORTED_FEATURE",
                "MP4 编码需要偶数像素宽高，请调整选区",
            ));
        }
        initialize(&[
            "appsrc",
            "queue",
            "videoconvert",
            "x264enc",
            "h264parse",
            "mp4mux",
            "filesink",
        ])?;
        if audio {
            initialize(&["audioconvert", "avenc_aac", "aacparse"])?;
        }
        let mut description = "appsrc name=video format=time is-live=true block=false ! queue max-size-buffers=2 max-size-bytes=0 max-size-time=1000000000 ! videoconvert ! video/x-raw,format=I420 ! x264enc bitrate=12000 key-int-max=60 bframes=0 tune=zerolatency speed-preset=veryfast ! h264parse ! mux.video_0 mp4mux name=mux ! filesink name=file sync=false".to_string();
        if audio {
            description.push_str(" appsrc name=audio format=time is-live=true block=false ! queue max-size-buffers=0 max-size-bytes=384000 max-size-time=1000000000 ! audioconvert ! avenc_aac bitrate=128000 ! aacparse ! mux.audio_0");
        }
        let pipe = Pipe::new(&description)?;
        pipe.element("file")?
            .set_property("location", path.to_str().ok_or_else(invalid)?);
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "RGBA")
            .field("width", size.0 as i32)
            .field("height", size.1 as i32)
            .field("framerate", gst::Fraction::new(fps as i32, 1))
            .build();
        let bytes = u64::from(size.0) * u64::from(size.1) * 4;
        let video = source(
            &pipe,
            "video",
            &caps,
            (bytes * u64::from(fps)).min(128 * 1024 * 1024).max(bytes),
        )?;
        let audio = if audio {
            let caps = gst::Caps::builder("audio/x-raw")
                .field("format", "F32LE")
                .field("layout", "interleaved")
                .field("rate", 48000i32)
                .field("channels", 2i32)
                .build();
            Some(source(&pipe, "audio", &caps, 384000)?)
        } else {
            None
        };
        pipe.start()?;
        Ok(Self {
            pipe,
            video,
            audio,
            path: path.into(),
            size,
            fps,
            frames: 0,
            audio_frames: 0,
            end: 0,
            byte_limit: crate::plugins::assets::ASSET_LIMIT,
        })
    }
    pub fn video(&mut self, image: &RgbaImage, timestamp: u64, duration: u64) -> HostResult<bool> {
        let next = timestamp.checked_add(duration).ok_or_else(invalid)?;
        if image.dimensions() != self.size
            || timestamp != self.end
            || duration == 0
            || u128::from(next) != (u128::from(self.frames) + 1) * 10_000_000 / u128::from(self.fps)
        {
            return Err(invalid());
        }
        if self.frames > 0 && std::fs::metadata(&self.path).map_err(io)?.len() >= self.byte_limit {
            return Ok(false);
        }
        let mut bytes = image.as_raw().clone();
        for pixel in bytes.as_chunks_mut::<4>().0 {
            for channel in 0..3 {
                pixel[channel] = (u32::from(pixel[channel]) * u32::from(pixel[3]) / 255) as u8;
            }
            pixel[3] = 255;
        }
        push(
            &self.pipe,
            &self.video,
            bytes,
            ns(timestamp)?,
            ns(duration)?,
        )?;
        self.end = next;
        self.frames += 1;
        Ok(true)
    }
    pub fn audio(&mut self, samples: &[f32], timestamp: u64) -> HostResult<()> {
        let source = self
            .audio
            .as_ref()
            .ok_or_else(|| HostError::new("UNSUPPORTED_FEATURE", "此录制任务未启用音轨"))?;
        if samples.is_empty()
            || !samples.len().is_multiple_of(2)
            || samples.len() > 96000
            || samples.iter().any(|sample| !sample.is_finite())
            || u128::from(timestamp) != u128::from(self.audio_frames) * 10_000_000 / 48000
        {
            return Err(invalid());
        }
        let count = (samples.len() / 2) as u64;
        let next = self.audio_frames.checked_add(count).ok_or_else(invalid)?;
        let bytes = samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let start = gst::ClockTime::from_nseconds(self.audio_frames * 1_000_000_000 / 48000);
        let end = gst::ClockTime::from_nseconds(next * 1_000_000_000 / 48000);
        push(&self.pipe, source, bytes, start, end - start)?;
        self.audio_frames = next;
        Ok(())
    }
    pub fn finish(
        self,
        path: &Path,
        active: &dyn Fn() -> HostResult<()>,
    ) -> HostResult<Option<u64>> {
        if path != self.path {
            return Err(invalid());
        }
        if self.frames == 0 {
            return Err(HostError::new("NOT_FOUND", "录制没有可保存帧"));
        }
        if self.audio.is_some()
            && u128::from(self.audio_frames) != u128::from(self.end) * 48000 / 10_000_000
        {
            return Err(io("audio/video end"));
        }
        self.video.end_of_stream().map_err(io)?;
        if let Some(audio) = &self.audio {
            audio.end_of_stream().map_err(io)?;
        }
        self.pipe.complete(active)?;
        self.pipe.0.set_state(gst::State::Null).map_err(io)?;
        let mut bytes = std::fs::metadata(path).map_err(io)?.len();
        if bytes > self.byte_limit {
            let candidate = Temporary(
                path.with_file_name(crate::plugins::id(".record"))
                    .with_extension("mp4"),
            );
            let mut frames = self.frames;
            loop {
                active()?;
                if frames <= 1 {
                    return Err(HostError::new(
                        "QUOTA_EXCEEDED",
                        "单个 MP4 视频帧及容器超过资产限额",
                    ));
                }
                frames = ((u128::from(frames) * u128::from(self.byte_limit) / u128::from(bytes))
                    as u64)
                    .clamp(1, frames - 1);
                let end = frames * 10_000_000 / u64::from(self.fps);
                let has_audio = prefix(
                    path,
                    &candidate.0,
                    self.fps,
                    frames,
                    self.audio.is_some(),
                    active,
                )?;
                bytes = std::fs::metadata(&candidate.0).map_err(io)?.len();
                if bytes <= self.byte_limit {
                    verify(&candidate.0, self.size, has_audio, active)?;
                    active()?;
                    std::fs::rename(&candidate.0, path).map_err(io)?;
                    return Ok(Some(end));
                }
            }
        }
        verify(path, self.size, self.audio.is_some(), active)?;
        Ok(None)
    }
}
struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn prefix(
    path: &Path,
    target: &Path,
    fps: u32,
    count: u64,
    audio: bool,
    active: &dyn Fn() -> HostResult<()>,
) -> HostResult<bool> {
    initialize(&[
        "filesrc",
        "qtdemux",
        "identity",
        "queue",
        "h264parse",
        "mp4mux",
        "filesink",
    ])?;
    let mut description = "filesrc name=file ! qtdemux name=demux demux.video_0 ! queue ! identity name=video ! h264parse ! mux.video_0 mp4mux name=mux ! filesink name=target sync=false".to_string();
    if audio {
        description
            .push_str(" demux.audio_0 ! queue ! identity name=audio ! aacparse ! mux.audio_0");
    }
    let pipe = Pipe::new(&description)?;
    pipe.element("file")?
        .set_property("location", path.to_str().ok_or_else(invalid)?);
    pipe.element("target")?
        .set_property("location", target.to_str().ok_or_else(invalid)?);
    let end = ns(count * 10_000_000 / u64::from(fps))?;
    let errors = Arc::new(Mutex::new(None));
    let frames = Arc::new(Mutex::new(0u64));
    let audio_packets = Arc::new(Mutex::new(0u64));
    for (name, video) in [("video", true), ("audio", false)] {
        if !video && !audio {
            continue;
        }
        let errors = errors.clone();
        let frames = frames.clone();
        let audio_packets = audio_packets.clone();
        pipe.element(name)?
            .static_pad("src")
            .ok_or_else(|| io("filter pad"))?
            .add_probe(gst::PadProbeType::BUFFER, move |_, info| {
                let result = (|| {
                    let buffer = info.buffer().ok_or_else(|| io("compressed buffer"))?;
                    let timestamp = buffer.pts().ok_or_else(|| io("compressed PTS"))?;
                    let duration = buffer.duration().ok_or_else(|| io("compressed duration"))?;
                    if video {
                        let mut frames = frames.lock().unwrap_or_else(|error| error.into_inner());
                        if *frames >= count {
                            return Ok(gst::PadProbeReturn::Drop);
                        }
                        let expected = *frames * 10_000_000 / u64::from(fps) * 100;
                        let until = (*frames + 1) * 10_000_000 / u64::from(fps) * 100;
                        if timestamp.nseconds().abs_diff(expected) > 100
                            || timestamp
                                .saturating_add(duration)
                                .nseconds()
                                .abs_diff(until)
                                > 100
                            || duration == gst::ClockTime::ZERO
                            || (*frames == 0
                                && buffer.flags().contains(gst::BufferFlags::DELTA_UNIT))
                        {
                            return Err(io("independent video time"));
                        }
                        *frames += 1;
                        return Ok(gst::PadProbeReturn::Ok);
                    }
                    if timestamp.saturating_add(duration) > end {
                        return Ok(gst::PadProbeReturn::Drop);
                    }
                    if duration == gst::ClockTime::ZERO {
                        return Err(io("AAC access unit duration"));
                    }
                    *audio_packets
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()) += 1;
                    Ok(gst::PadProbeReturn::Ok)
                })();
                match result {
                    Ok(result) => result,
                    Err(error) => {
                        *errors.lock().unwrap_or_else(|error| error.into_inner()) = Some(error);
                        gst::PadProbeReturn::Drop
                    }
                }
            })
            .ok_or_else(|| io("filter probe"))?;
    }
    pipe.start()?;
    let complete = pipe.complete(active);
    if let Some(error) = errors
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()
    {
        return Err(error);
    }
    if *frames.lock().unwrap_or_else(|error| error.into_inner()) != count {
        return Err(io("short video prefix"));
    }
    if audio
        && *audio_packets
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            == 0
    {
        if let Err(error) = complete
            && error.code != "IO_ERROR"
        {
            return Err(error);
        }
        drop(pipe);
        return prefix(path, target, fps, count, false, active);
    }
    complete?;
    Ok(audio)
}

pub(super) fn trim_mp4(
    source: &Path,
    target: &Path,
    segments: &[(u64, u64)],
    active: &dyn Fn() -> HostResult<()>,
) -> HostResult<()> {
    active()?;
    if segments.is_empty() {
        return Err(invalid());
    }
    let mut ranges = Vec::with_capacity(segments.len());
    let mut prev_end = 0u64;
    for &(start_ms, end_ms) in segments {
        if end_ms <= start_ms || start_ms < prev_end {
            return Err(invalid());
        }
        ranges.push((
            start_ms.saturating_mul(10_000),
            end_ms.saturating_mul(10_000),
        ));
        prev_end = end_ms;
    }
    let max_end_100ns = ranges.last().unwrap().1;
    let in_segments = |ts: u64| ranges.iter().any(|&(s, e)| ts >= s && ts <= e);

    let video_reader = Reader::new(source, false)?;
    let audio_reader = Reader::new(source, true).ok();

    let mut encoder: Option<Mp4> = None;
    let mut out_size = (0u32, 0u32);
    let mut out_fps = 30u32;
    let mut written_video = 0u64;

    while let Some(sample) = video_reader.next(active)? {
        let pts_ns = sample
            .buffer()
            .and_then(|buffer| buffer.pts())
            .ok_or_else(|| io("missing video PTS"))?
            .nseconds();
        let ts = pts_ns / 100;
        if ts > max_end_100ns {
            break;
        }
        if !in_segments(ts) {
            continue;
        }
        let image = pixels(&sample)?;
        let enc = match encoder.as_mut() {
            Some(enc) => enc,
            None => {
                out_fps = sample
                    .caps()
                    .and_then(|caps| caps.structure(0))
                    .and_then(|s| s.get::<gst::Fraction>("framerate").ok())
                    .and_then(|frac| {
                        let den = frac.denom();
                        let num = frac.numer();
                        (den > 0 && num > 0).then(|| ((num / den) as u32).clamp(1, 60))
                    })
                    .or_else(|| {
                        sample
                            .buffer()
                            .and_then(|b| b.duration())
                            .filter(|d| d.nseconds() > 0)
                            .map(|d| ((1_000_000_000 / d.nseconds()) as u32).clamp(1, 60))
                    })
                    .unwrap_or(30);
                out_size = (image.width().max(2) & !1, image.height().max(2) & !1);
                encoder.insert(Mp4::new(target, out_size, out_fps, audio_reader.is_some())?)
            }
        };
        let frame = if image.dimensions() == out_size {
            image
        } else {
            let mut fitted = RgbaImage::new(out_size.0, out_size.1);
            let copy_w = out_size.0.min(image.width());
            let copy_h = out_size.1.min(image.height());
            for y in 0..copy_h {
                for x in 0..copy_w {
                    fitted.put_pixel(x, y, *image.get_pixel(x, y));
                }
            }
            fitted
        };
        let start = written_video * 10_000_000 / u64::from(out_fps);
        let end = (written_video + 1) * 10_000_000 / u64::from(out_fps);
        if !enc.video(&frame, start, (end - start).max(1))? {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "裁剪后的视频超过 128 MiB 资产上限",
            ));
        }
        written_video += 1;
    }

    let Some(mut encoder) = encoder else {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "裁剪区间内没有可用的视频帧",
        ));
    };

    if let Some(audio_reader) = audio_reader {
        let target_frames =
            u64::try_from(u128::from(encoder.end) * 48000 / 10_000_000).map_err(io)?;
        let target_samples = target_frames as usize * 2;
        let mut kept: Vec<f32> = Vec::with_capacity(target_samples.min(48000 * 2 * 10));
        while let Some(sample) = audio_reader.next(active)? {
            let start_ticks = sample
                .buffer()
                .and_then(|b| b.pts())
                .map(|pts| pts.nseconds() / 100)
                .unwrap_or(0);
            if start_ticks > max_end_100ns {
                break;
            }
            let chunk = pcm(&sample)?;
            for (index, pair) in chunk.as_chunks::<2>().0.iter().enumerate() {
                let sample_ticks = start_ticks + (index as u64) * 10_000_000 / 48000;
                if in_segments(sample_ticks) {
                    if kept.len() >= target_samples {
                        break;
                    }
                    kept.extend_from_slice(pair);
                }
            }
            if kept.len() >= target_samples {
                break;
            }
        }
        kept.resize(target_samples, 0.0);
        let mut written_frames = 0u64;
        for chunk in kept.chunks(96000) {
            active()?;
            let ts = written_frames * 10_000_000 / 48000;
            encoder.audio(chunk, ts)?;
            written_frames += (chunk.len() / 2) as u64;
        }
    }

    encoder.finish(target, active)?;
    if std::fs::metadata(target).map_err(io)?.len() > crate::plugins::assets::ASSET_LIMIT {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            "裁剪后的视频超过 128 MiB 资产上限",
        ));
    }
    Ok(())
}
fn verify(
    path: &Path,
    size: (u32, u32),
    audio: bool,
    active: &dyn Fn() -> HostResult<()>,
) -> HostResult<()> {
    let frame = decode(path, false, active)?.ok_or_else(|| io("empty MP4"))?;
    let caps = frame
        .caps()
        .and_then(|caps| caps.structure(0))
        .ok_or_else(|| io("video caps"))?;
    if caps.get::<i32>("width").map_err(io)? != size.0 as i32
        || caps.get::<i32>("height").map_err(io)? != size.1 as i32
        || frame.buffer().and_then(|buffer| buffer.pts()) != Some(gst::ClockTime::ZERO)
        || pixels(&frame)?.dimensions() != size
    {
        return Err(io("video dimensions or PTS"));
    }
    if audio {
        let sample = decode(path, true, active)?.ok_or_else(|| io("empty audio"))?;
        pcm(&sample)?;
    }
    Ok(())
}
fn decode(
    path: &Path,
    audio: bool,
    active: &dyn Fn() -> HostResult<()>,
) -> HostResult<Option<gst::Sample>> {
    Reader::new(path, audio)?.next(active)
}
struct Reader {
    pipe: Pipe,
    sink: gstreamer_app::AppSink,
}
impl Reader {
    fn new(path: &Path, audio: bool) -> HostResult<Self> {
        initialize(&[
            "filesrc",
            "qtdemux",
            "appsink",
            if audio { "avdec_aac" } else { "avdec_h264" },
            if audio {
                "audioconvert"
            } else {
                "videoconvert"
            },
        ])?;
        let pipe = Pipe::new(if audio {
            "filesrc name=file ! qtdemux name=demux demux.audio_0 ! avdec_aac ! audioconvert ! audio/x-raw,format=F32LE,layout=interleaved,rate=48000,channels=2 ! appsink name=output sync=false"
        } else {
            "filesrc name=file ! qtdemux name=demux demux.video_0 ! avdec_h264 ! videoconvert ! video/x-raw,format=RGBA ! appsink name=output sync=false"
        })?;
        pipe.element("file")?
            .set_property("location", path.to_str().ok_or_else(invalid)?);
        let sink = engine::sink(&pipe, "output")?;
        pipe.start()?;
        Ok(Self { pipe, sink })
    }
    fn next(&self, active: &dyn Fn() -> HostResult<()>) -> HostResult<Option<gst::Sample>> {
        self.pipe.sample(&self.sink, active)
    }
}
fn pixels(sample: &gst::Sample) -> HostResult<RgbaImage> {
    crate::plugins::screen::pixels::gstreamer(sample)
}
pub(super) fn pcm(sample: &gst::Sample) -> HostResult<Vec<f32>> {
    let caps = sample
        .caps()
        .and_then(|caps| caps.structure(0))
        .ok_or_else(|| io("audio caps"))?;
    if caps.name() != "audio/x-raw"
        || caps.get::<&str>("format").map_err(io)? != "F32LE"
        || caps.get::<&str>("layout").map_err(io)? != "interleaved"
        || caps.get::<i32>("rate").map_err(io)? != 48000
        || caps.get::<i32>("channels").map_err(io)? != 2
    {
        return Err(io("PCM format"));
    }
    let data = sample
        .buffer()
        .ok_or_else(|| io("audio buffer"))?
        .map_readable()
        .map_err(io)?;
    if data.is_empty() || !data.len().is_multiple_of(8) || data.len() > 384000 {
        return Err(io("PCM buffer limit"));
    }
    let samples: Vec<_> = data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect();
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(io("PCM values"));
    }
    Ok(samples)
}
pub(super) fn probe() -> HostResult<()> {
    let path = Temporary(
        std::env::temp_dir()
            .join(crate::plugins::id("sol-codec-probe"))
            .with_extension("mp4"),
    );
    let mut encoder = Mp4::new(&path.0, (64, 48), 10, true)?;
    let colors = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    for (index, color) in colors.iter().enumerate() {
        encoder.video(
            &RgbaImage::from_pixel(64, 48, image::Rgba(*color)),
            index as u64 * 1_000_000,
            1_000_000,
        )?;
        encoder.audio(&tone(index * 4800, 4800), index as u64 * 1_000_000)?;
    }
    encoder.finish(&path.0, &|| Ok(()))?;
    let reader = Reader::new(&path.0, false)?;
    for (index, color) in colors.iter().enumerate() {
        let sample = reader.next(&|| Ok(()))?.ok_or_else(|| io("probe video"))?;
        let frame = pixels(&sample)?;
        if frame.dimensions() != (64, 48)
            || sample.buffer().and_then(|buffer| buffer.pts())
                != Some(gst::ClockTime::from_mseconds(index as u64 * 100))
            || frame
                .pixels()
                .any(|pixel| (0..3).any(|channel| pixel[channel].abs_diff(color[channel]) > 20))
        {
            return Err(io("H264 probe pixels or PTS"));
        }
    }
    if reader.next(&|| Ok(()))?.is_some() {
        return Err(io("extra probe frame"));
    }
    let samples = decoded_audio(&path.0, &|| Ok(()))?;
    if samples.len() != 14400 * 2 {
        return Err(io("AAC probe sample count"));
    }
    let mut energy = [0.; 2];
    let mut correlation = 0.;
    for pair in samples.as_chunks::<2>().0 {
        for channel in 0..2 {
            energy[channel] += f64::from(pair[channel]).powi(2);
        }
        correlation += f64::from(pair[0]) * f64::from(pair[1]);
    }
    let rms = energy.map(|value| (value / 14400.).sqrt());
    if !(0.2..=0.35).contains(&rms[0])
        || !(0.1..=0.18).contains(&rms[1])
        || correlation / (energy[0] * energy[1]).sqrt() > -0.9
    {
        return Err(io("AAC probe stereo or energy"));
    }
    Ok(())
}
fn tone(start: usize, count: usize) -> Vec<f32> {
    (start..start + count)
        .flat_map(|index| {
            let tone = (index as f64 * std::f64::consts::TAU * 440. / 48000.).sin() as f32 * 0.4;
            [tone, -tone * 0.5]
        })
        .collect()
}
fn decoded_audio(path: &Path, active: &dyn Fn() -> HostResult<()>) -> HostResult<Vec<f32>> {
    let reader = Reader::new(path, true)?;
    let mut output = Vec::new();
    while let Some(sample) = reader.next(active)? {
        let expected = (output.len() / 2) as u64 * 1_000_000_000 / 48000;
        if sample
            .buffer()
            .and_then(|buffer| buffer.pts())
            .is_none_or(|pts| pts.nseconds().abs_diff(expected) > 100)
        {
            return Err(io("PCM probe PTS"));
        }
        let values = pcm(&sample)?;
        if output.len() + values.len() > 96000 {
            return Err(io("PCM probe capacity"));
        }
        output.extend(values);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temporary() -> Temporary {
        Temporary(
            std::env::temp_dir()
                .join(crate::plugins::id("sol-gst-test"))
                .with_extension("mp4"),
        )
    }
    #[test]
    fn actual_h264_aac_probe_decodes_stereo_samples_and_complete_video_sequence() {
        probe().unwrap();
    }
    #[test]
    fn submitted_frames_own_pixels_and_keep_alpha_edges_size_and_rational_time() {
        let path = temporary();
        let mut encoder = Mp4::new(&path.0, (66, 50), 30, false).unwrap();
        let colors = [[255, 0, 0, 128], [0, 255, 0, 255], [0, 0, 255, 255]];
        for (index, color) in colors.iter().enumerate() {
            let mut frame = RgbaImage::from_pixel(66, 50, image::Rgba(*color));
            let start = index as u64 * 10_000_000 / 30;
            let end = (index as u64 + 1) * 10_000_000 / 30;
            encoder.video(&frame, start, end - start).unwrap();
            frame.fill(0);
        }
        encoder.finish(&path.0, &|| Ok(())).unwrap();
        let reader = Reader::new(&path.0, false).unwrap();
        for (index, color) in colors.iter().enumerate() {
            let sample = reader.next(&|| Ok(())).unwrap().unwrap();
            assert!(
                sample
                    .buffer()
                    .unwrap()
                    .pts()
                    .unwrap()
                    .nseconds()
                    .abs_diff(index as u64 * 10_000_000 / 30 * 100)
                    <= 100
            );
            let frame = pixels(&sample).unwrap();
            assert_eq!(frame.dimensions(), (66, 50));
            for (x, y) in [(0, 0), (65, 0), (0, 49), (65, 49), (33, 25)] {
                for channel in 0..3 {
                    assert!(
                        frame.get_pixel(x, y)[channel].abs_diff(
                            (u32::from(color[channel]) * u32::from(color[3]) / 255) as u8
                        ) <= 20
                    );
                }
            }
        }
        assert!(reader.next(&|| Ok(())).unwrap().is_none());
    }
    #[test]
    fn invalid_pcm_keeps_clock_and_compressed_prefix_keeps_source_and_complete_aac() {
        let path = temporary();
        let target = temporary();
        let mut encoder = Mp4::new(&path.0, (64, 48), 10, true).unwrap();
        for index in 0..4u64 {
            encoder
                .video(
                    &RgbaImage::from_pixel(64, 48, image::Rgba([255, 0, 0, 255])),
                    index * 1_000_000,
                    1_000_000,
                )
                .unwrap();
            let before = encoder.audio_frames;
            assert!(encoder.audio(&[0.], index * 1_000_000).is_err());
            assert!(encoder.audio(&[f32::NAN, 0.], index * 1_000_000).is_err());
            assert!(encoder.audio(&[0., 0.], index * 1_000_000 + 1).is_err());
            assert_eq!(encoder.audio_frames, before);
            encoder
                .audio(&tone(index as usize * 4800, 4800), index * 1_000_000)
                .unwrap();
        }
        encoder.byte_limit = 1;
        assert_eq!(
            encoder.finish(&path.0, &|| Ok(())).unwrap_err().code,
            "QUOTA_EXCEEDED"
        );
        let original = std::fs::read(&path.0).unwrap();
        assert!(prefix(&path.0, &target.0, 10, 2, true, &|| Ok(())).unwrap());
        verify(&target.0, (64, 48), true, &|| Ok(())).unwrap();
        let reader = Reader::new(&target.0, false).unwrap();
        assert!(reader.next(&|| Ok(())).unwrap().is_some());
        assert!(reader.next(&|| Ok(())).unwrap().is_some());
        assert!(reader.next(&|| Ok(())).unwrap().is_none());
        let decoded = decoded_audio(&target.0, &|| Ok(())).unwrap();
        assert!(!decoded.is_empty() && decoded.len() <= 9600 * 2);
        assert_eq!(std::fs::read(&path.0).unwrap(), original);
        let cancelled = temporary();
        assert_eq!(
            prefix(&path.0, &cancelled.0, 10, 2, true, &|| Err(HostError::new(
                "CANCELLED",
                "test"
            )))
            .unwrap_err()
            .code,
            "CANCELLED"
        );
        assert_eq!(std::fs::read(&path.0).unwrap(), original);
    }
}

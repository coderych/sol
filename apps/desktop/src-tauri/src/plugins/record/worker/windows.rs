use super::super::{
    Encoder, Format,
    audio::{Capture, Kind},
    io,
    mix::Mixer,
    timeline::Timeline,
};
use super::{Action, Command, Options, Status, Tracks};
use crate::{
    error::{HostError, HostResult},
    plugins::screen::{Selected, Stream},
};
use image::{Pixel, RgbaImage};
use std::{
    borrow::Cow,
    path::Path,
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

fn now() -> HostResult<u64> {
    let mut count = 0;
    let mut frequency = 0;
    unsafe { QueryPerformanceCounter(&mut count) }.map_err(io)?;
    unsafe { QueryPerformanceFrequency(&mut frequency) }.map_err(io)?;
    if count < 0 || frequency <= 0 {
        return Err(io("QPC"));
    }
    u64::try_from(i128::from(count) * 10_000_000 / i128::from(frequency)).map_err(io)
}
struct Sources {
    streams: [Option<Capture>; 2],
    seen: [bool; 2],
}
impl Sources {
    fn new(tracks: &Tracks) -> HostResult<Self> {
        let mut result = Self {
            streams: [None, None],
            seen: [false; 2],
        };
        result.replace(tracks, None)?;
        Ok(result)
    }
    // 先打开所有候选设备。任意一路失败时，旧流、独立开关和音量均不变。
    fn replace(&mut self, next: &Tracks, previous: Option<&Tracks>) -> HostResult<[bool; 2]> {
        let mut candidates = [None, None];
        let mut replace = [false; 2];
        for (index, (kind, track)) in [
            (Kind::System, &next.system_audio),
            (Kind::Microphone, &next.microphone),
        ]
        .into_iter()
        .enumerate()
        {
            let old = previous.map(|value| {
                if index == 0 {
                    &value.system_audio
                } else {
                    &value.microphone
                }
            });
            replace[index] = old
                .is_none_or(|old| old.enabled != track.enabled || old.device_id != track.device_id);
            if replace[index] && track.enabled {
                candidates[index] = Some(Capture::new(kind, track.device_id.as_deref())?);
            }
        }
        for index in 0..2 {
            if replace[index] {
                self.streams[index] = candidates[index].take();
                self.seen[index] = false;
            }
        }
        Ok(replace)
    }
    fn read(&mut self, mixer: &mut Mixer) -> HostResult<()> {
        for index in 0..2 {
            if let Some(stream) = &self.streams[index] {
                for packet in stream.read()? {
                    if packet.discontinuity && self.seen[index] {
                        return Err(HostError::new(
                            "PROVIDER_ERROR",
                            "音源采集发生间断，请重新开始录制",
                        ));
                    }
                    self.seen[index] = true;
                    mixer.push(
                        if index == 0 {
                            Kind::System
                        } else {
                            Kind::Microphone
                        },
                        packet,
                    )?;
                }
            }
        }
        Ok(())
    }
}
fn first(
    stream: &mut Stream<'_>,
    origin: u64,
    active: &impl Fn() -> HostResult<()>,
) -> HostResult<(RgbaImage, u64)> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some((image, timestamp)) = stream.next(deadline, active)?
            && timestamp >= origin
        {
            return Ok((image, timestamp));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn audio(
    encoder: &mut Encoder,
    mixer: &mut Mixer,
    clock: &mut Timeline,
    tracks: &Tracks,
    drain: bool,
) -> HostResult<()> {
    let (start, end) = clock.audio_range(drain);
    if end > start {
        let samples = mixer.render(end, tracks.enabled(), tracks.volumes())?;
        encoder.audio(&samples, start * 10_000_000 / 48000)?;
        clock.audio_written(end);
    }
    Ok(())
}
fn status(path: &Path, clock: &Timeline, tracks: &Tracks, paused: bool) -> HostResult<Status> {
    let byte_size = std::fs::metadata(path).map_err(io)?.len();
    Ok(Status {
        paused,
        elapsed_ms: clock.end() / 10_000,
        byte_size,
        tracks: tracks.clone(),
        limit_reached: false,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    selected: Selected,
    path: &Path,
    options: Options,
    commands: Receiver<Command>,
    active: impl Fn() -> HostResult<()>,
    ready: impl FnOnce() -> HostResult<()>,
    progress: impl Fn(Status) -> HostResult<()>,
) -> HostResult<Status> {
    options.tracks.validate(options.format)?;
    let exclusion = super::super::exclusion::Lease::new()?;
    let size = (selected.rect.width, selected.rect.height);
    let mut encoder = Encoder::new(
        path,
        options.format,
        size,
        options.fps,
        options.format == Format::Mp4,
    )?;
    let mut stream = Some(selected.stream(options.include_cursor)?);
    first(stream.as_mut().unwrap(), now()?, &active)?;
    // 开始前探测音源；提交等待期间不积压音频与视频帧。
    drop(Sources::new(&options.tracks)?);
    drop(stream.take());
    ready()?;
    let mut exclusion_generation = exclusion.sync()?;
    let mut tracks = options.tracks;
    stream = Some(selected.stream(options.include_cursor)?);
    let (mut image, mut last_timestamp) = first(stream.as_mut().unwrap(), now()?, &active)?;
    let mut sources = Some(Sources::new(&tracks)?);
    let origin = now()?;
    let mut clock = Timeline::new(options.fps, origin)?;
    let mut mixer = Mixer::new(origin);
    let mut layer: Option<RgbaImage> = None;
    let mut last_annotation = None;
    let mut paused = false;
    let mut published = Instant::now();
    loop {
        active()?;
        let generation = exclusion.sync()?;
        if generation != exclusion_generation && !paused {
            (image, last_timestamp) = first(stream.as_mut().unwrap(), now()?, &active)?;
            exclusion_generation = generation;
        }
        if !paused {
            sources.as_mut().unwrap().read(&mut mixer)?;
            if let Some((frame, timestamp)) = stream
                .as_mut()
                .unwrap()
                .next(Instant::now() + Duration::from_secs(2), &active)?
            {
                if timestamp < last_timestamp || timestamp > now()?.saturating_add(100_000) {
                    return Err(HostError::new("PROVIDER_ERROR", "视频帧时间戳无效"));
                }
                last_timestamp = timestamp;
                image = frame;
            }
            let mut limit_reached = false;
            while let Some((start, duration)) = clock.next(now()?)? {
                active()?;
                let generation = exclusion.sync()?;
                if generation != exclusion_generation {
                    (image, last_timestamp) = first(stream.as_mut().unwrap(), now()?, &active)?;
                    exclusion_generation = generation;
                }
                let mut frame = Cow::Borrowed(&image);
                if let Some(layer) = &layer {
                    for (base, annotation) in frame.to_mut().pixels_mut().zip(layer.pixels()) {
                        base.blend(annotation);
                    }
                }
                if !encoder.video(frame, start, duration)? {
                    limit_reached = true;
                    break;
                }
                clock.video_written();
            }
            if limit_reached {
                drop(sources.take());
                drop(stream.take());
                if options.format == Format::Mp4 {
                    audio(&mut encoder, &mut mixer, &mut clock, &tracks, true)?;
                }
                let mut stopped = status(path, &clock, &tracks, paused)?;
                stopped.limit_reached = true;
                progress(stopped)?;
                let end = encoder.finish(path, &active)?;
                let mut completed = status(path, &clock, &tracks, paused)?;
                completed.limit_reached = true;
                if let Some(end) = end {
                    completed.elapsed_ms = end / 10_000;
                }
                return Ok(completed);
            }
            if options.format == Format::Mp4 {
                audio(&mut encoder, &mut mixer, &mut clock, &tracks, false)?;
            }
        }
        match commands.try_recv() {
            Ok(command) => {
                // 取消的请求未提交时不执行；设备/标注失败只回复此命令，录制继续。
                if command.reply.is_closed() && !matches!(command.action, Action::Stop) {
                    continue;
                }
                if let Some(authorize) = command.authorize
                    && let Err(error) = authorize()
                {
                    let _ = command.reply.send(Err(error));
                    continue;
                }
                if matches!(command.action, Action::Stop) {
                    if let Some(sources) = &mut sources {
                        sources.read(&mut mixer)?;
                    }
                    drop(sources.take());
                    drop(stream.take());
                    if options.format == Format::Mp4 {
                        audio(&mut encoder, &mut mixer, &mut clock, &tracks, true)?;
                    }
                    let end = encoder.finish(path, &active)?;
                    let mut completed = status(path, &clock, &tracks, paused)?;
                    if let Some(end) = end {
                        completed.elapsed_ms = end / 10_000;
                        completed.limit_reached = true;
                    }
                    let _ = command.reply.send(Ok(completed.clone()));
                    return Ok(completed);
                }
                if !paused && matches!(command.action, Action::Pause | Action::Audio(_)) {
                    sources.as_mut().unwrap().read(&mut mixer)?;
                    if options.format == Format::Mp4 {
                        audio(&mut encoder, &mut mixer, &mut clock, &tracks, true)?;
                    }
                }
                let result = (|| {
                    match command.action {
                        Action::Pause if !paused => {
                            drop(sources.take());
                            drop(stream.take());
                            paused = true;
                        }
                        Action::Resume if paused => {
                            let origin = now()?;
                            let mut candidate = selected.stream(options.include_cursor)?;
                            let (candidate_image, candidate_timestamp) =
                                first(&mut candidate, origin, &active)?;
                            let candidate_sources = Sources::new(&tracks)?;
                            let origin = now()?;
                            mixer.reset(origin);
                            clock.resume(origin);
                            last_timestamp = candidate_timestamp;
                            sources = Some(candidate_sources);
                            stream = Some(candidate);
                            image = candidate_image;
                            paused = false;
                        }
                        Action::Audio(next) => {
                            next.validate(options.format)?;
                            if let Some(sources) = &mut sources {
                                let replaced = sources.replace(&next, Some(&tracks))?;
                                for (index, kind) in
                                    [Kind::System, Kind::Microphone].into_iter().enumerate()
                                {
                                    if replaced[index] {
                                        mixer.clear(kind);
                                    }
                                }
                            } else {
                                drop(Sources::new(&next)?);
                            }
                            tracks = next;
                        }
                        Action::Annotations(value) => {
                            if last_annotation.is_some_and(|time: Instant| {
                                time.elapsed() < Duration::from_millis(33)
                            }) {
                                return Err(HostError::new(
                                    "QUOTA_EXCEEDED",
                                    "标注更新超过每秒 30 次",
                                ));
                            }
                            let candidate = super::annotations(value, size)?;
                            layer = Some(candidate);
                            last_annotation = Some(Instant::now());
                        }
                        Action::Pause | Action::Resume => {}
                        Action::Stop => unreachable!(),
                    }
                    let changed = status(path, &clock, &tracks, paused)?;
                    progress(changed.clone())?;
                    Ok(changed)
                })();
                let _ = command.reply.send(result);
            }
            Err(TryRecvError::Disconnected) => {
                return Err(HostError::new("CANCELLED", "录制任务已释放"));
            }
            Err(TryRecvError::Empty) => {}
        }
        if published.elapsed() >= Duration::from_millis(100) {
            progress(status(path, &clock, &tracks, paused)?)?;
            published = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_qpc_uses_the_same_units_as_wasapi_and_wgc() {
        let before = now().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let elapsed = now().unwrap() - before;
        assert!((150_000..10_000_000).contains(&elapsed));
    }
    #[test]
    fn failed_device_change_preserves_both_existing_streams() {
        let tracks: Tracks = serde_json::from_value(
            serde_json::json!({"systemAudio":{"enabled":true},"microphone":{"enabled":true}}),
        )
        .unwrap();
        let mut sources = Sources::new(&tracks).unwrap();
        let mut next = tracks.clone();
        next.system_audio.enabled = false;
        next.microphone.device_id = Some("sol-missing-endpoint".into());
        assert!(sources.replace(&next, Some(&tracks)).is_err());
        assert!(sources.streams.iter().all(Option::is_some));
        sources.read(&mut Mixer::new(now().unwrap())).unwrap();
    }
}

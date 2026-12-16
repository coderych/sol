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
                        log::warn!("音源采集存在短暂间断，已按 QPC 时间戳对齐继续录制");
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
    let (mut start, end) = clock.audio_range(drain);
    while start < end {
        let chunk_end = end.min(start + 48000);
        let samples = mixer.render(chunk_end, tracks.enabled(), tracks.volumes())?;
        encoder.audio(&samples, start * 10_000_000 / 48000)?;
        clock.audio_written(chunk_end);
        start = chunk_end;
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
    mut selected: Selected,
    path: &Path,
    options: Options,
    commands: Receiver<Command>,
    active: impl Fn() -> HostResult<()>,
    ready: impl FnOnce() -> HostResult<()>,
    progress: impl Fn(Status) -> HostResult<()>,
) -> HostResult<Status> {
    options.tracks.validate(options.format)?;
    let lease = super::super::exclusion::Lease::new()?;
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
    let mut tracks = options.tracks;
    let initial_origin = now()?;
    let mut clock = Timeline::new(options.fps, initial_origin)?;
    let mut mixer = Mixer::new(initial_origin);
    let mut layer: Option<RgbaImage> = None;
    let mut last_annotation = None;
    let mut paused = false;
    let mut published = Instant::now();
    let mut last_exclusion_sync = Instant::now();
    let mut first_segment = true;
    'session: loop {
        lease.sync()?;
        let mut stream = selected.stream(options.include_cursor)?;
        let (mut image, mut last_timestamp) = first(&mut stream, now()?, &active)?;
        let mut sources = Sources::new(&tracks)?;
        let segment_origin = now()?;
        if first_segment {
            clock = Timeline::new(options.fps, segment_origin)?;
            mixer = Mixer::new(segment_origin);
            first_segment = false;
        } else {
            mixer.reset(segment_origin);
            clock.resume(segment_origin);
        }
        loop {
            active()?;
            sources.read(&mut mixer)?;
            if let Some(wait) = clock.until_next(now()?)?
                && wait > Duration::from_millis(2)
            {
                std::thread::sleep(
                    (wait - Duration::from_millis(1)).min(Duration::from_millis(12)),
                );
            } else {
                let frame_wait =
                    Duration::from_millis((1000 / u64::from(options.fps)).clamp(8, 33));
                if let Some((frame, timestamp)) =
                    stream.next(Instant::now() + frame_wait, &active)?
                {
                    if timestamp < last_timestamp || timestamp > now()?.saturating_add(100_000) {
                        return Err(HostError::new("PROVIDER_ERROR", "视频帧时间戳无效"));
                    }
                    last_timestamp = timestamp;
                    image = frame;
                }
            }
            let mut limit_reached = false;
            let mut encoded_this_iter = 0u32;
            loop {
                if encoded_this_iter >= 2 {
                    break;
                }
                let tick = match clock.next(now()?) {
                    Ok(Some(tick)) => tick,
                    Ok(None) => break,
                    Err(err) if err.code == "QUOTA_EXCEEDED" => {
                        log::warn!("录屏编码滞后，自动对齐时间线继续录制");
                        if options.format == Format::Mp4 {
                            let _ = audio(&mut encoder, &mut mixer, &mut clock, &tracks, true);
                        }
                        let t = now()?;
                        clock.resume(t);
                        mixer.reset(t);
                        break;
                    }
                    Err(err) => return Err(err),
                };
                let (start, duration) = tick;
                active()?;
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
                encoded_this_iter += 1;
            }
            if limit_reached {
                drop(sources);
                drop(stream);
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
            match commands.try_recv() {
                Ok(command) => {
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
                        sources.read(&mut mixer)?;
                        drop(sources);
                        drop(stream);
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
                    if matches!(command.action, Action::Pause | Action::Audio(_)) {
                        sources.read(&mut mixer)?;
                        if options.format == Format::Mp4 {
                            audio(&mut encoder, &mut mixer, &mut clock, &tracks, true)?;
                        }
                    }
                    let mut should_pause = false;
                    let result = (|| {
                        match command.action {
                            Action::Pause => {
                                should_pause = true;
                                paused = true;
                            }
                            Action::Audio(next) => {
                                next.validate(options.format)?;
                                let replaced = sources.replace(&next, Some(&tracks))?;
                                for (index, kind) in
                                    [Kind::System, Kind::Microphone].into_iter().enumerate()
                                {
                                    if replaced[index] {
                                        mixer.clear(kind);
                                    }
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
                            Action::Selection(_) => {
                                return Err(HostError::new(
                                    "CONFLICT",
                                    "请先暂停录制后再调整选区位置",
                                ));
                            }
                            Action::Resume => {}
                            Action::Stop => unreachable!(),
                        }
                        let changed = status(path, &clock, &tracks, paused)?;
                        progress(changed.clone())?;
                        Ok(changed)
                    })();
                    let _ = command.reply.send(result);
                    if should_pause {
                        drop(sources);
                        drop(stream);
                        break;
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    return Err(HostError::new("CANCELLED", "录制任务已释放"));
                }
                Err(TryRecvError::Empty) => {}
            }
            if last_exclusion_sync.elapsed() >= Duration::from_millis(500) {
                lease.sync()?;
                last_exclusion_sync = Instant::now();
            }
            if published.elapsed() >= Duration::from_millis(100) {
                progress(status(path, &clock, &tracks, paused)?)?;
                published = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(2));
        }

        // Paused loop: `stream` is dropped so `selected` can be moved safely.
        while paused {
            active()?;
            match commands.try_recv() {
                Ok(command) => {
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
                        let end = encoder.finish(path, &active)?;
                        let mut completed = status(path, &clock, &tracks, paused)?;
                        if let Some(end) = end {
                            completed.elapsed_ms = end / 10_000;
                            completed.limit_reached = true;
                        }
                        let _ = command.reply.send(Ok(completed.clone()));
                        return Ok(completed);
                    }
                    let mut should_resume = false;
                    let result = (|| {
                        match command.action {
                            Action::Resume => {
                                paused = false;
                                should_resume = true;
                            }
                            Action::Audio(next) => {
                                next.validate(options.format)?;
                                drop(Sources::new(&next)?);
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
                            Action::Selection(next) => {
                                if next.rect.width != size.0 || next.rect.height != size.1 {
                                    return Err(HostError::new(
                                        "INVALID_ARGUMENT",
                                        "暂停后仅支持移动选区位置，不可改变大小",
                                    ));
                                }
                                selected = next;
                            }
                            Action::Pause => {}
                            Action::Stop => unreachable!(),
                        }
                        let changed = status(path, &clock, &tracks, paused)?;
                        progress(changed.clone())?;
                        Ok(changed)
                    })();
                    let _ = command.reply.send(result);
                    if should_resume {
                        continue 'session;
                    }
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
            std::thread::sleep(Duration::from_millis(12));
        }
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

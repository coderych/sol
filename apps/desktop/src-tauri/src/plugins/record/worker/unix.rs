use super::super::{
    Encoder, Format, io,
    mix::{Mixer, Track as Kind},
    timeline::Timeline,
};
use super::{Action, Command, Options, Status, Tracks, unix_sources::Sources};
use crate::{
    error::{HostError, HostResult},
    plugins::screen::{Selected, Stream, now},
};
use image::{Pixel, RgbaImage};
use std::{
    borrow::Cow,
    collections::VecDeque,
    path::Path,
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};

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
fn first(
    stream: &mut Stream<'_>,
    origin: u64,
    active: &impl Fn() -> HostResult<()>,
) -> HostResult<(RgbaImage, u64)> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(frame) = stream.next(deadline, active)?
            && frame.1 >= origin
        {
            return Ok(frame);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn stop(
    stream: &mut Option<Stream<'_>>,
    sources: &mut Option<Sources>,
    active: &impl Fn() -> HostResult<()>,
) -> HostResult<()> {
    let audio = sources.take().map(Sources::stop).transpose();
    let video = stream.take().map(|stream| stream.stop(active)).transpose();
    audio?;
    video?;
    Ok(())
}
fn status(path: &Path, clock: &Timeline, tracks: &Tracks, paused: bool) -> HostResult<Status> {
    Ok(Status {
        paused,
        elapsed_ms: clock.end() / 10_000,
        byte_size: std::fs::metadata(path).map_err(io)?.len(),
        tracks: tracks.clone(),
        limit_reached: false,
    })
}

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
    Sources::authorize(&options.tracks)?;
    let size = (selected.rect.width, selected.rect.height);
    let mut encoder = Encoder::new(
        path,
        options.format,
        size,
        options.fps,
        options.format == Format::Mp4,
    )?;
    let mut sources: Option<Sources> = None;
    let init_origin = now()?;
    let mut clock = Timeline::new(options.fps, init_origin)?;
    let mut mixer = Mixer::new(init_origin);
    let mut image = RgbaImage::new(1, 1);
    let mut last_timestamp = 0u64;
    let mut current_tracks = options.tracks;
    let mut paused = false;
    let mut layer: Option<RgbaImage> = None;
    let mut last_annotation: Option<Instant> = None;
    let mut published = Instant::now();
    let mut verified = Instant::now();
    let mut pending: Option<Command> = None;
    let mut queued = VecDeque::new();
    let mut resume_command: Option<Command> = None;
    let mut ready = Some(ready);
    let mut initialized = false;
    'session: loop {
        let mut active_stream = if !initialized {
            initialized = true;
            let origin = now()?;
            let mut candidate = selected.record_stream(options.include_cursor, options.fps)?;
            let (first_image, first_timestamp) = first(&mut candidate, origin, &active)?;
            Sources::new(&current_tracks, &active)?.stop()?;
            // SCK 只保留最新帧，X11 按需读取；提交等待期间不积压帧，也不重启静止画面的流。
            ready.take().unwrap()()?;
            selected.verify()?;
            active()?;
            sources = Some(Sources::new(&current_tracks, &active)?);
            let origin = now()?;
            clock = Timeline::new(options.fps, origin)?;
            mixer = Mixer::new(origin);
            image = first_image;
            last_timestamp = first_timestamp;
            Some(candidate)
        } else if let Some(command) = resume_command.take() {
            let resumed: HostResult<_> = (|| {
                let origin = now()?;
                let mut candidate = selected.record_stream(options.include_cursor, options.fps)?;
                let (candidate_image, candidate_timestamp) =
                    first(&mut candidate, origin, &active)?;
                let candidate_sources = Sources::new(&current_tracks, &active)?;
                let origin = now()?;
                clock.resume(origin);
                mixer.reset(origin);
                sources = Some(candidate_sources);
                image = candidate_image;
                last_timestamp = candidate_timestamp;
                paused = false;
                Ok(candidate)
            })();
            match resumed {
                Ok(candidate) => {
                    let changed = status(path, &clock, &current_tracks, paused)?;
                    progress(changed.clone())?;
                    let _ = command.reply.send(Ok(changed));
                    Some(candidate)
                }
                Err(error) => {
                    let _ = command.reply.send(Err(error));
                    None
                }
            }
        } else {
            None
        };

        while !paused {
            active()?;
            if verified.elapsed() >= Duration::from_secs(1) {
                selected.verify()?;
                active()?;
                verified = Instant::now();
            }
            sources.as_mut().unwrap().read(&mut mixer)?;
            let has_due_tick = match clock.next(now()?) {
                Ok(Some(_)) => true,
                Ok(None) => false,
                Err(err) if err.code == "QUOTA_EXCEEDED" => {
                    log::warn!("录屏编码滞后，自动对齐时间线继续录制");
                    if options.format == Format::Mp4 {
                        let _ = audio(&mut encoder, &mut mixer, &mut clock, &current_tracks, true);
                    }
                    let t = now()?;
                    clock.resume(t);
                    mixer.reset(t);
                    false
                }
                Err(err) => return Err(err),
            };
            if has_due_tick {
                if let Some((frame, timestamp)) = active_stream
                    .as_mut()
                    .unwrap()
                    .next(Instant::now() + Duration::from_secs(2), &active)?
                {
                    if timestamp < last_timestamp || timestamp > now()?.saturating_add(100_000) {
                        return Err(HostError::new("PROVIDER_ERROR", "视频帧时间戳无效"));
                    }
                    image = frame;
                    last_timestamp = timestamp;
                }
                let mut frame = Cow::Borrowed(&image);
                if let Some(layer) = &layer {
                    for (base, annotation) in frame.to_mut().pixels_mut().zip(layer.pixels()) {
                        base.blend(annotation);
                    }
                }
                let mut encoded_this_iter = 0u32;
                loop {
                    if encoded_this_iter >= 2 {
                        break;
                    }
                    let (start, duration) = match clock.next(now()?) {
                        Ok(Some(tick)) => tick,
                        Ok(None) => break,
                        Err(err) if err.code == "QUOTA_EXCEEDED" => {
                            log::warn!("录屏编码滞后，自动对齐时间线继续录制");
                            if options.format == Format::Mp4 {
                                let _ = audio(
                                    &mut encoder,
                                    &mut mixer,
                                    &mut clock,
                                    &current_tracks,
                                    true,
                                );
                            }
                            let t = now()?;
                            clock.resume(t);
                            mixer.reset(t);
                            break;
                        }
                        Err(err) => return Err(err),
                    };
                    active()?;
                    if !encoder.video(Cow::Borrowed(frame.as_ref()), start, duration)? {
                        stop(&mut active_stream, &mut sources, &active)?;
                        if options.format == Format::Mp4 {
                            audio(&mut encoder, &mut mixer, &mut clock, &current_tracks, true)?;
                        }
                        let mut completed = status(path, &clock, &current_tracks, paused)?;
                        completed.limit_reached = true;
                        progress(completed)?;
                        let end = encoder.finish(path, &active)?;
                        let mut completed = status(path, &clock, &current_tracks, paused)?;
                        completed.limit_reached = true;
                        if let Some(end) = end {
                            completed.elapsed_ms = end / 10_000;
                        }
                        return Ok(completed);
                    }
                    clock.video_written();
                    encoded_this_iter += 1;
                    if options.format == Format::Mp4 {
                        audio(&mut encoder, &mut mixer, &mut clock, &current_tracks, false)?;
                    }
                }
            }
            if let Some(command) = &pending {
                let prepared = sources.as_ref().unwrap().ready();
                if command.reply.is_closed() || !matches!(prepared, Ok(false)) {
                    let command = pending.take().unwrap();
                    if command.reply.is_closed() {
                        sources.as_mut().unwrap().abort();
                    } else {
                        let mut fatal = false;
                        let result: HostResult<Status> = (|| {
                            prepared?;
                            active()?;
                            if let Some(authorize) = &command.authorize {
                                authorize()?;
                            }
                            let Action::Audio(next) = command.action else {
                                unreachable!()
                            };
                            let sources = sources.as_mut().unwrap();
                            fatal = true;
                            sources.read(&mut mixer)?;
                            audio(&mut encoder, &mut mixer, &mut clock, &current_tracks, true)?;
                            fatal = false;
                            let replaced = sources.commit()?;
                            for (index, kind) in
                                [Kind::System, Kind::Microphone].into_iter().enumerate()
                            {
                                if replaced[index] {
                                    mixer.clear(kind);
                                }
                            }
                            current_tracks = next;
                            fatal = true;
                            let changed = status(path, &clock, &current_tracks, paused)?;
                            progress(changed.clone())?;
                            Ok(changed)
                        })();
                        if result.is_err() {
                            sources.as_mut().unwrap().abort();
                        }
                        if fatal && let Err(error) = &result {
                            let error = error.clone();
                            let _ = command.reply.send(result);
                            return Err(error);
                        }
                        let _ = command.reply.send(result);
                    }
                }
            }
            // Keep other controls ordered while preparation runs. Stop bypasses that queue;
            // cancellation is checked on every loop and Sources joins all owners on exit.
            let next_command = match commands.try_recv() {
                Ok(command) if matches!(command.action, Action::Stop) => Ok(command),
                Ok(command) => {
                    queued.push_back(command);
                    if pending.is_none() {
                        Ok(queued.pop_front().unwrap())
                    } else {
                        Err(TryRecvError::Empty)
                    }
                }
                Err(TryRecvError::Empty) if pending.is_none() && !queued.is_empty() => {
                    Ok(queued.pop_front().unwrap())
                }
                other => other,
            };
            match next_command {
                Ok(command) => {
                    if command.reply.is_closed() && !matches!(command.action, Action::Stop) {
                        continue;
                    }
                    if let Some(authorize) = &command.authorize
                        && let Err(error) = authorize()
                    {
                        let _ = command.reply.send(Err(error));
                        continue;
                    }
                    if matches!(command.action, Action::Stop) {
                        sources.as_mut().map(Sources::abort);
                        if let Some(sources) = &mut sources {
                            sources.read(&mut mixer)?;
                        }
                        stop(&mut active_stream, &mut sources, &active)?;
                        if options.format == Format::Mp4 {
                            audio(&mut encoder, &mut mixer, &mut clock, &current_tracks, true)?;
                        }
                        let end = encoder.finish(path, &active)?;
                        let mut completed = status(path, &clock, &current_tracks, paused)?;
                        if let Some(end) = end {
                            completed.elapsed_ms = end / 10_000;
                            completed.limit_reached = true;
                        }
                        let _ = command.reply.send(Ok(completed.clone()));
                        return Ok(completed);
                    }
                    if let Action::Audio(next) = &command.action {
                        if let Err(error) = next.validate(options.format) {
                            let _ = command.reply.send(Err(error));
                            continue;
                        }
                        let sources = sources.as_mut().unwrap();
                        if sources.busy() {
                            queued.push_front(command);
                        } else {
                            sources.prepare(next, Some(&current_tracks));
                            pending = Some(command);
                        }
                        if published.elapsed() >= Duration::from_millis(100) {
                            progress(status(path, &clock, &current_tracks, paused)?)?;
                            published = Instant::now();
                        }
                        std::thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    if matches!(command.action, Action::Pause) {
                        sources.as_mut().unwrap().read(&mut mixer)?;
                        if options.format == Format::Mp4 {
                            audio(&mut encoder, &mut mixer, &mut clock, &current_tracks, true)?;
                        }
                    }
                    let result = (|| {
                        match command.action {
                            Action::Pause => {
                                stop(&mut active_stream, &mut sources, &active)?;
                                paused = true;
                            }
                            Action::Annotations(value) => {
                                if last_annotation
                                    .is_some_and(|time| time.elapsed() < Duration::from_millis(33))
                                {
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
                            Action::Audio(_) | Action::Stop => unreachable!(),
                        }
                        let changed = status(path, &clock, &current_tracks, paused)?;
                        progress(changed.clone())?;
                        Ok(changed)
                    })();
                    // 停流失败已经释放原流，不能保持“录制中”并继续使用空句柄。
                    if (active_stream.is_none() && !paused
                        || sources.as_ref().is_some_and(|sources| !sources.healthy))
                        && let Err(error) = &result
                    {
                        let error = error.clone();
                        let _ = command.reply.send(result);
                        return Err(error);
                    }
                    let _ = command.reply.send(result);
                }
                Err(TryRecvError::Disconnected) => {
                    return Err(HostError::new("CANCELLED", "录制任务已释放"));
                }
                Err(TryRecvError::Empty) => {}
            }
            if published.elapsed() >= Duration::from_millis(100) {
                progress(status(path, &clock, &current_tracks, paused)?)?;
                published = Instant::now();
            }
            if !paused {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        // `active_stream` 在此处离开作用域，释放对 `selected` 的借用，暂停期间允许替换 `selected`。
        drop(active_stream);

        if paused {
            loop {
                active()?;
                if verified.elapsed() >= Duration::from_secs(1) {
                    selected.verify()?;
                    active()?;
                    verified = Instant::now();
                }
                let next_command = match commands.try_recv() {
                    Ok(command) if matches!(command.action, Action::Stop) => Ok(command),
                    Ok(command) => {
                        queued.push_back(command);
                        Ok(queued.pop_front().unwrap())
                    }
                    Err(TryRecvError::Empty) if !queued.is_empty() => {
                        Ok(queued.pop_front().unwrap())
                    }
                    other => other,
                };
                match next_command {
                    Ok(command) => {
                        if command.reply.is_closed() && !matches!(command.action, Action::Stop) {
                            continue;
                        }
                        if let Some(authorize) = &command.authorize
                            && let Err(error) = authorize()
                        {
                            let _ = command.reply.send(Err(error));
                            continue;
                        }
                        match command.action {
                            Action::Stop => {
                                let end = encoder.finish(path, &active)?;
                                let mut completed = status(path, &clock, &current_tracks, paused)?;
                                if let Some(end) = end {
                                    completed.elapsed_ms = end / 10_000;
                                    completed.limit_reached = true;
                                }
                                let _ = command.reply.send(Ok(completed.clone()));
                                return Ok(completed);
                            }
                            Action::Resume => {
                                resume_command = Some(command);
                                continue 'session;
                            }
                            Action::Audio(next) => {
                                let result: HostResult<Status> = (|| {
                                    next.validate(options.format)?;
                                    Sources::authorize(&next)?;
                                    Sources::new(&next, &active)?.stop()?;
                                    current_tracks = next;
                                    let changed = status(path, &clock, &current_tracks, paused)?;
                                    progress(changed.clone())?;
                                    Ok(changed)
                                })(
                                );
                                let _ = command.reply.send(result);
                            }
                            Action::Annotations(value) => {
                                let result: HostResult<Status> = (|| {
                                    if last_annotation.is_some_and(|time| {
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
                                    let changed = status(path, &clock, &current_tracks, paused)?;
                                    progress(changed.clone())?;
                                    Ok(changed)
                                })(
                                );
                                let _ = command.reply.send(result);
                            }
                            Action::Selection(next) => {
                                let result: HostResult<Status> = (|| {
                                    if next.rect.width != size.0 || next.rect.height != size.1 {
                                        return Err(HostError::new(
                                            "INVALID_ARGUMENT",
                                            "暂停后仅支持移动选区位置，不可改变大小",
                                        ));
                                    }
                                    selected = next;
                                    let changed = status(path, &clock, &current_tracks, paused)?;
                                    progress(changed.clone())?;
                                    Ok(changed)
                                })(
                                );
                                let _ = command.reply.send(result);
                            }
                            Action::Pause => {
                                let result: HostResult<Status> = (|| {
                                    let changed = status(path, &clock, &current_tracks, paused)?;
                                    progress(changed.clone())?;
                                    Ok(changed)
                                })(
                                );
                                let _ = command.reply.send(result);
                            }
                        }
                    }
                    Err(TryRecvError::Disconnected) => {
                        return Err(HostError::new("CANCELLED", "录制任务已释放"));
                    }
                    Err(TryRecvError::Empty) => {}
                }
                if published.elapsed() >= Duration::from_millis(100) {
                    progress(status(path, &clock, &current_tracks, paused)?)?;
                    published = Instant::now();
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

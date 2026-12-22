use super::{invalid, io};
use crate::error::{HostError, HostResult};
use block2::RcBlock;
use image::RgbaImage;
use objc2::{AllocAnyThread, rc::Retained, runtime::AnyObject};
use objc2_av_foundation::*;
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFRange, CFRetained, CFString, CFType,
};
use objc2_core_media::{CMSampleBuffer, CMTime, CMTimeFlags, kCMSampleAttachmentKey_NotSync};
use objc2_core_video::*;
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString, NSURL};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    ptr::NonNull,
    sync::mpsc,
    time::{Duration, Instant},
};

#[path = "macos/audio.rs"]
pub(super) mod audio;

fn key(value: Option<&'static NSString>) -> HostResult<&'static NSString> {
    value.ok_or_else(|| HostError::new("UNSUPPORTED_FEATURE", "系统未提供所需媒体编码接口"))
}
fn url(path: &Path) -> HostResult<Retained<NSURL>> {
    if !path.is_absolute() {
        return Err(invalid());
    }
    let path = path.to_str().ok_or_else(invalid)?;
    Ok(NSURL::fileURLWithPath(&NSString::from_str(path)))
}
fn time(value: u64) -> HostResult<CMTime> {
    Ok(unsafe { CMTime::new(i64::try_from(value).map_err(|_| invalid())?, 10_000_000) })
}
fn ticks(value: CMTime) -> HostResult<u64> {
    u64::try_from(signed_ticks(value)?).map_err(io)
}
fn signed_ticks(value: CMTime) -> HostResult<i128> {
    if value.timescale <= 0
        || value.epoch != 0
        || !value.flags.contains(CMTimeFlags::Valid)
        || value.flags.intersects(CMTimeFlags::ImpliedValueFlagsMask)
    {
        return Err(io("invalid media timestamp"));
    }
    Ok(i128::from(value.value) * 10_000_000 / i128::from(value.timescale))
}
fn wait<T>(
    receiver: mpsc::Receiver<T>,
    deadline: Instant,
    active: &dyn Fn() -> HostResult<()>,
) -> HostResult<T> {
    loop {
        active()?;
        if Instant::now() >= deadline {
            return Err(HostError::new("TIMEOUT", "原生媒体处理超时"));
        }
        match receiver.recv_timeout(Duration::from_millis(10)) {
            Ok(value) => return Ok(value),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(io("media callback disconnected"));
            }
        }
    }
}
struct Writer(Retained<AVAssetWriter>);
impl Drop for Writer {
    fn drop(&mut self) {
        if unsafe { self.0.status() } == AVAssetWriterStatus::Writing {
            unsafe {
                self.0.cancelWriting();
            }
        }
    }
}
impl Writer {
    fn new(path: &Path) -> HostResult<Self> {
        let url = url(path)?;
        unsafe {
            AVAssetWriter::initWithURL_fileType_error(
                AVAssetWriter::alloc(),
                &url,
                key(AVFileTypeMPEG4)?,
            )
        }
        .map(Self)
        .map_err(io)
    }
    fn start(&self, inputs: &[&AVAssetWriterInput]) -> HostResult<()> {
        unsafe {
            for input in inputs {
                if !self.0.canAddInput(input) {
                    return Err(io("unsupported writer input"));
                }
                self.0.addInput(input);
            }
            if !self.0.startWriting() {
                return Err(io("start writer"));
            }
            self.0.startSessionAtSourceTime(time(0)?);
        }
        Ok(())
    }
    fn ready(
        &self,
        input: &AVAssetWriterInput,
        active: &dyn Fn() -> HostResult<()>,
    ) -> HostResult<()> {
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            active()?;
            if unsafe { self.0.status() } != AVAssetWriterStatus::Writing {
                return Err(io("writer failed"));
            }
            if unsafe { input.isReadyForMoreMediaData() } {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(HostError::new("QUOTA_EXCEEDED", "视频编码积压超过一秒"));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn finish(
        &self,
        inputs: &[&AVAssetWriterInput],
        end: u64,
        active: &dyn Fn() -> HostResult<()>,
    ) -> HostResult<()> {
        active()?;
        unsafe {
            self.0.endSessionAtSourceTime(time(end)?);
            for input in inputs {
                input.markAsFinished();
            }
        }
        let (sender, receiver) = mpsc::channel();
        let complete = RcBlock::new(move || {
            let _ = sender.send(());
        });
        unsafe {
            self.0.finishWritingWithCompletionHandler(&complete);
        }
        wait(receiver, Instant::now() + Duration::from_secs(30), active)?;
        if unsafe { self.0.status() } != AVAssetWriterStatus::Completed {
            return Err(io("seal MP4"));
        }
        Ok(())
    }
}
fn attributes(size: Option<(u32, u32)>) -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys: Vec<_> = unsafe {
        [
            kCVPixelBufferPixelFormatTypeKey,
            kCVPixelBufferWidthKey,
            kCVPixelBufferHeightKey,
        ]
    }
    .into_iter()
    .map(|key| NSString::from_str(&key.to_string()))
    .collect();
    let values = [
        NSNumber::new_u32(u32::from_be_bytes(*b"BGRA")),
        NSNumber::new_u32(size.map_or(0, |size| size.0)),
        NSNumber::new_u32(size.map_or(0, |size| size.1)),
    ];
    let count = if size.is_some() { 3 } else { 1 };
    let keys: Vec<_> = keys[..count].iter().map(|key| &**key).collect();
    let values: Vec<&AnyObject> = values[..count]
        .iter()
        .map(|value| -> &AnyObject { value })
        .collect();
    NSDictionary::from_slices(&keys, &values)
}
struct Lock<'a>(&'a CVPixelBuffer, CVPixelBufferLockFlags);
impl Drop for Lock<'_> {
    fn drop(&mut self) {
        unsafe {
            CVPixelBufferUnlockBaseAddress(self.0, self.1);
        }
    }
}
fn lock(image: &CVPixelBuffer, flags: CVPixelBufferLockFlags) -> HostResult<Lock<'_>> {
    if unsafe { CVPixelBufferLockBaseAddress(image, flags) } != 0 {
        return Err(io("pixel buffer lock"));
    }
    Ok(Lock(image, flags))
}
pub struct Mp4 {
    writer: Writer,
    input: Retained<AVAssetWriterInput>,
    adaptor: Retained<AVAssetWriterInputPixelBufferAdaptor>,
    audio: Option<audio::Audio>,
    size: (u32, u32),
    path: PathBuf,
    frame_ends: Vec<u64>,
    end: u64,
    byte_limit: u64,
}
impl Mp4 {
    pub fn new(path: &Path, size: (u32, u32), fps: u32, audio: bool) -> HostResult<Self> {
        if !(1..=60).contains(&fps) || size.0 < 2 || size.1 < 2 {
            return Err(invalid());
        }
        if !size.0.is_multiple_of(2) || !size.1.is_multiple_of(2) {
            return Err(HostError::new(
                "UNSUPPORTED_FEATURE",
                "MP4 编码需要偶数像素宽高，请调整选区",
            ));
        }
        let writer = Writer::new(path)?;
        let bitrate = NSNumber::new_u32(12_000_000);
        let interval = NSNumber::new_u32(60);
        let reorder = NSNumber::new_bool(false);
        let rate = NSNumber::new_u32(fps);
        let compression = NSDictionary::<NSString, AnyObject>::from_slices(
            &[
                key(unsafe { AVVideoAverageBitRateKey })?,
                key(unsafe { AVVideoMaxKeyFrameIntervalKey })?,
                key(unsafe { AVVideoAllowFrameReorderingKey })?,
                key(unsafe { AVVideoExpectedSourceFrameRateKey })?,
            ],
            &[&*bitrate, &*interval, &*reorder, &*rate],
        );
        let width = NSNumber::new_u32(size.0);
        let height = NSNumber::new_u32(size.1);
        let settings = NSDictionary::<NSString, AnyObject>::from_slices(
            &[
                key(unsafe { AVVideoCodecKey })?,
                key(unsafe { AVVideoWidthKey })?,
                key(unsafe { AVVideoHeightKey })?,
                key(unsafe { AVVideoCompressionPropertiesKey })?,
            ],
            &[
                key(unsafe { AVVideoCodecTypeH264 })?,
                &*width,
                &*height,
                &*compression,
            ],
        );
        let video = key(unsafe { AVMediaTypeVideo })?;
        if !unsafe {
            writer
                .0
                .canApplyOutputSettings_forMediaType(Some(&settings), video)
        } {
            return Err(HostError::new(
                "UNSUPPORTED_FEATURE",
                "系统不能编码所选 H.264 尺寸或帧率",
            ));
        }
        let input = unsafe {
            AVAssetWriterInput::initWithMediaType_outputSettings(
                AVAssetWriterInput::alloc(),
                video,
                Some(&settings),
            )
        };
        unsafe {
            input.setExpectsMediaDataInRealTime(true);
            input.setMediaTimeScale(10_000_000);
        }
        let adaptor = unsafe {
            AVAssetWriterInputPixelBufferAdaptor::initWithAssetWriterInput_sourcePixelBufferAttributes(AVAssetWriterInputPixelBufferAdaptor::alloc(), &input, Some(&attributes(Some(size))))
        };
        let audio = audio.then(|| audio::Audio::new(&writer)).transpose()?;
        let mut inputs: Vec<&AVAssetWriterInput> = vec![&input];
        if let Some(audio) = &audio {
            inputs.push(&audio.input);
        }
        writer.start(&inputs)?;
        Ok(Self {
            writer,
            input,
            adaptor,
            audio,
            size,
            path: path.to_path_buf(),
            frame_ends: Vec::new(),
            end: 0,
            byte_limit: crate::plugins::assets::ASSET_LIMIT,
        })
    }
    pub fn video(&mut self, image: &RgbaImage, timestamp: u64, duration: u64) -> HostResult<bool> {
        if image.dimensions() != self.size || timestamp != self.end || duration == 0 {
            return Err(invalid());
        }
        let end = timestamp.checked_add(duration).ok_or_else(invalid)?;
        if self.end > 0 && std::fs::metadata(&self.path).map_err(io)?.len() >= self.byte_limit {
            return Ok(false);
        }
        self.writer.ready(&self.input, &|| Ok(()))?;
        let pool =
            unsafe { self.adaptor.pixelBufferPool() }.ok_or_else(|| io("pixel buffer pool"))?;
        let mut pointer = std::ptr::null_mut();
        if unsafe {
            CVPixelBufferPool::create_pixel_buffer(None, &pool, NonNull::from(&mut pointer))
        } != 0
        {
            return Err(io("pixel buffer allocation"));
        }
        let pixel = unsafe {
            CFRetained::from_raw(NonNull::new(pointer).ok_or_else(|| io("null pixel buffer"))?)
        };
        if CVPixelBufferGetWidth(&pixel) != self.size.0 as usize
            || CVPixelBufferGetHeight(&pixel) != self.size.1 as usize
            || CVPixelBufferGetPixelFormatType(&pixel) != u32::from_be_bytes(*b"BGRA")
            || CVPixelBufferIsPlanar(&pixel)
        {
            return Err(io("encoding pixel dimensions or format"));
        }
        {
            let _lock = lock(&pixel, CVPixelBufferLockFlags::empty())?;
            let stride = CVPixelBufferGetBytesPerRow(&pixel);
            let length = stride
                .checked_mul(self.size.1 as usize)
                .filter(|length| *length <= 256 * 1024 * 1024)
                .ok_or_else(invalid)?;
            if stride < self.size.0 as usize * 4 {
                return Err(io("pixel stride"));
            }
            let base = NonNull::new(CVPixelBufferGetBaseAddress(&pixel))
                .ok_or_else(|| io("pixel base"))?;
            let bytes =
                unsafe { std::slice::from_raw_parts_mut(base.as_ptr().cast::<u8>(), length) };
            let width = self.size.0 as usize * 4;
            let rows = image.as_raw().chunks_exact(width);
            for (row, target) in rows.zip(bytes.chunks_exact_mut(stride)) {
                let (target, padding) = target.split_at_mut(width);
                padding.fill(0);
                let offset = crate::plugins::screen::pixels::swap_opaque(row, target) * 4;
                let tail = row[offset..].as_chunks::<4>().0;
                for (source, target) in tail.iter().zip(target[offset..].as_chunks_mut::<4>().0) {
                    for channel in 0..3 {
                        target[channel] =
                            (u32::from(source[2 - channel]) * u32::from(source[3]) / 255) as u8;
                    }
                    target[3] = 255;
                }
            }
        }
        if !unsafe {
            self.adaptor
                .appendPixelBuffer_withPresentationTime(&pixel, time(timestamp)?)
        } {
            return Err(io("append video frame"));
        }
        self.frame_ends.push(end);
        self.end = end;
        Ok(true)
    }
    pub fn audio(&mut self, samples: &[f32], timestamp: u64) -> HostResult<()> {
        self.audio
            .as_mut()
            .ok_or_else(|| HostError::new("UNSUPPORTED_FEATURE", "此录制任务未启用音轨"))?
            .append(&self.writer, samples, timestamp)
    }
    pub fn finish(
        self,
        path: &Path,
        active: &dyn Fn() -> HostResult<()>,
    ) -> HostResult<Option<u64>> {
        if path != self.path {
            return Err(invalid());
        }
        if self.frame_ends.is_empty() {
            return Err(HostError::new("NOT_FOUND", "录制没有可保存帧"));
        }
        let mut inputs: Vec<&AVAssetWriterInput> = vec![&self.input];
        if let Some(audio) = &self.audio {
            if u128::from(audio.frames) != u128::from(self.end) * 48000 / 10_000_000 {
                return Err(io("audio/video end mismatch"));
            }
            inputs.push(&audio.input);
        }
        self.writer.finish(&inputs, self.end, active)?;
        let mut bytes = std::fs::metadata(path).map_err(io)?.len();
        if bytes > self.byte_limit {
            let candidate = Temporary(
                path.with_file_name(crate::plugins::id(".record"))
                    .with_extension("mp4"),
            );
            let mut frames = self.frame_ends.len() as u64;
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
                let _ = std::fs::remove_file(&candidate.0);
                let result = prefix(
                    path,
                    &candidate.0,
                    self.frame_ends[frames as usize - 1],
                    frames,
                    self.audio.is_some(),
                    active,
                )?;
                bytes = std::fs::metadata(&candidate.0).map_err(io)?.len();
                if bytes <= self.byte_limit {
                    verify(&candidate.0, self.size, result.audio, active)?;
                    active()?;
                    std::fs::rename(&candidate.0, path).map_err(io)?;
                    return Ok(Some(result.end));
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

// AVAssetTrack is immutable. The callback transfers its sole Rust owner to the reader worker;
// subsequent native reads and reader cancellation are serialized on that worker.
struct Track(Retained<AVAssetTrack>);
unsafe impl Send for Track {}
struct Reader {
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
    packet: Option<(Retained<CMSampleBuffer>, isize)>,
}
#[derive(Clone, Copy)]
enum Media {
    Video,
    Audio,
}
impl Drop for Reader {
    fn drop(&mut self) {
        unsafe {
            self.reader.cancelReading();
        }
    }
}
impl Reader {
    fn new(
        path: &Path,
        media: Media,
        decoded: bool,
        active: &dyn Fn() -> HostResult<()>,
    ) -> HostResult<Self> {
        let url = url(path)?;
        let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
        let (sender, receiver) = mpsc::channel();
        let loaded = RcBlock::new(
            move |tracks: *mut NSArray<AVAssetTrack>, error: *mut NSError| {
                let result = if error.is_null() {
                    unsafe { tracks.as_ref() }
                        .and_then(|tracks| tracks.firstObject())
                        .map(Track)
                        .ok_or_else(|| io("media track missing"))
                } else {
                    Err(io("load media track"))
                };
                let _ = sender.send(result);
            },
        );
        unsafe {
            asset.loadTracksWithMediaType_completionHandler(
                key(match media {
                    Media::Video => AVMediaTypeVideo,
                    Media::Audio => AVMediaTypeAudio,
                })?,
                &loaded,
            );
        }
        let track = match wait(receiver, Instant::now() + Duration::from_secs(3), active) {
            Ok(track) => track?,
            Err(error) => {
                unsafe {
                    asset.cancelLoading();
                }
                return Err(error);
            }
        };
        let reader = unsafe { AVAssetReader::initWithAsset_error(AVAssetReader::alloc(), &asset) }
            .map_err(io)?;
        let settings = if decoded {
            Some(match media {
                Media::Video => attributes(None),
                Media::Audio => audio::settings(true)?,
            })
        } else {
            None
        };
        let output = unsafe {
            AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(
                &track.0,
                settings.as_deref(),
            )
        };
        unsafe {
            if !reader.canAddOutput(&output) {
                return Err(io("reader output"));
            }
            reader.addOutput(&output);
            if !reader.startReading() {
                return Err(io("start reader"));
            }
        }
        Ok(Self {
            reader,
            output,
            packet: None,
        })
    }
    fn next(
        &self,
        active: &dyn Fn() -> HostResult<()>,
    ) -> HostResult<Option<Retained<CMSampleBuffer>>> {
        let sample = loop {
            active()?;
            let sample = unsafe { self.output.copyNextSampleBuffer() };
            // 压缩轨道可能先返回没有媒体数据的时间标记。
            if sample
                .as_ref()
                .is_none_or(|s| unsafe { s.num_samples() } != 0)
            {
                break sample;
            }
        };
        if sample.is_none() && unsafe { self.reader.status() } != AVAssetReaderStatus::Completed {
            return Err(io("decode failed"));
        }
        active()?;
        Ok(sample)
    }
    fn next_packet(
        &mut self,
        active: &dyn Fn() -> HostResult<()>,
    ) -> HostResult<Option<CFRetained<CMSampleBuffer>>> {
        active()?;
        if self.packet.is_none() {
            let Some(sample) = self.next(active)? else {
                return Ok(None);
            };
            let count = unsafe { sample.num_samples() };
            let bytes = unsafe { sample.data_buffer() }
                .ok_or_else(|| io("compressed audio data missing"))?;
            if !(1..=4096).contains(&count) || unsafe { bytes.data_length() } > 1024 * 1024 {
                return Err(io("compressed audio buffer limit"));
            }
            self.packet = Some((sample, 0));
        }
        let (sample, index) = self.packet.as_mut().unwrap();
        let count = unsafe { sample.num_samples() };
        let mut output = std::ptr::null_mut();
        if unsafe {
            CMSampleBuffer::copy_sample_buffer_for_range(
                None,
                sample,
                CFRange {
                    location: *index,
                    length: 1,
                },
                NonNull::from(&mut output),
            )
        } != 0
        {
            return Err(io("split AAC access unit"));
        }
        let output = unsafe {
            CFRetained::from_raw(NonNull::new(output).ok_or_else(|| io("null AAC access unit"))?)
        };
        *index += 1;
        if *index == count {
            self.packet = None;
        }
        Ok(Some(output))
    }
}
fn decode(sample: &CMSampleBuffer) -> HostResult<RgbaImage> {
    let pixel = unsafe { sample.image_buffer() }.ok_or_else(|| io("decoded pixels missing"))?;
    let pixel = unsafe { CFRetained::cast_unchecked::<CVPixelBuffer>(pixel) };
    if CVPixelBufferIsPlanar(&pixel)
        || CVPixelBufferGetPixelFormatType(&pixel) != u32::from_be_bytes(*b"BGRA")
    {
        return Err(io("decoded pixel format"));
    }
    let size = (
        u32::try_from(CVPixelBufferGetWidth(&pixel)).map_err(io)?,
        u32::try_from(CVPixelBufferGetHeight(&pixel)).map_err(io)?,
    );
    let stride = CVPixelBufferGetBytesPerRow(&pixel);
    let length = stride
        .checked_mul(size.1 as usize)
        .filter(|length| *length <= 256 * 1024 * 1024)
        .ok_or_else(invalid)?;
    let _lock = lock(&pixel, CVPixelBufferLockFlags::ReadOnly)?;
    let base = NonNull::new(CVPixelBufferGetBaseAddress(&pixel))
        .ok_or_else(|| io("decoded pixel base"))?;
    let bytes = unsafe { std::slice::from_raw_parts(base.as_ptr().cast::<u8>(), length) };
    crate::plugins::screen::pixels::decode(
        bytes,
        size,
        crate::plugins::screen::pixels::Format {
            bytes_per_pixel: 4,
            stride,
            little_endian: true,
            masks: [0xff0000, 0xff00, 0xff, 0],
        },
    )
}
fn verify(
    path: &Path,
    size: (u32, u32),
    has_audio: bool,
    active: &dyn Fn() -> HostResult<()>,
) -> HostResult<()> {
    let reader = Reader::new(path, Media::Video, true, active)?;
    let sample = reader.next(active)?.ok_or_else(|| io("empty MP4"))?;
    if ticks(unsafe { sample.presentation_time_stamp() })? != 0
        || decode(&sample)?.dimensions() != size
    {
        return Err(io("MP4 dimensions or timestamp"));
    }
    if has_audio {
        let encoded = Reader::new(path, Media::Audio, false, active)?;
        let sample = encoded.next(active)?.ok_or_else(|| io("AAC track empty"))?;
        let format = audio::description(&sample)?;
        if format.mFormatID != objc2_core_audio_types::kAudioFormatMPEG4AAC
            || format.mSampleRate != 48000.
            || format.mChannelsPerFrame != 2
        {
            return Err(io("AAC track format"));
        }
        let decoded = Reader::new(path, Media::Audio, true, active)?;
        let sample = decoded
            .next(active)?
            .ok_or_else(|| io("decoded audio empty"))?;
        audio::decode(&sample)?;
    }
    Ok(())
}
fn audio_range(sample: &CMSampleBuffer) -> HostResult<(i128, i128)> {
    let format = audio::description(sample)?;
    if format.mFormatID != objc2_core_audio_types::kAudioFormatMPEG4AAC
        || format.mSampleRate != 48000.
        || format.mChannelsPerFrame != 2
    {
        return Err(io("compressed AAC format"));
    }
    let start = unsafe { sample.presentation_time_stamp() };
    let duration = unsafe { sample.duration() };
    let from = signed_ticks(start)?;
    let duration_ticks = signed_ticks(duration)?;
    let end = signed_ticks(unsafe { start.add(duration) })?;
    if from < -10_000_000 || !(0..=10_000_000).contains(&duration_ticks) || end < from {
        return Err(io("AAC packet timeline"));
    }
    Ok((from, end))
}
struct AudioCopy {
    reader: Reader,
    input: Retained<AVAssetWriterInput>,
    pending: VecDeque<CFRetained<CMSampleBuffer>>,
    last_start: Option<i128>,
    ended: bool,
}
impl AudioCopy {
    fn new(path: &Path, end: u64, active: &dyn Fn() -> HostResult<()>) -> HostResult<Option<Self>> {
        let mut reader = Reader::new(path, Media::Audio, false, active)?;
        let mut pending = VecDeque::new();
        // Keep priming access units only when a complete audible access unit also fits.
        // A very short prefix may contain video alone rather than an empty AAC track.
        loop {
            let sample = reader
                .next_packet(active)?
                .ok_or_else(|| io("AAC prefix has no media"))?;
            let (_, until) = audio_range(&sample)?;
            if until > i128::from(end) {
                return Ok(None);
            }
            pending.push_back(sample);
            if pending.len() > 16 {
                return Err(io("AAC priming buffer limit"));
            }
            if until > 0 {
                break;
            }
        }
        let hint = unsafe { pending.front().unwrap().format_description() }
            .ok_or_else(|| io("AAC prefix format missing"))?;
        let input = unsafe {
            AVAssetWriterInput::initWithMediaType_outputSettings_sourceFormatHint(
                AVAssetWriterInput::alloc(),
                key(AVMediaTypeAudio)?,
                None,
                Some(&hint),
            )
        };
        Ok(Some(Self {
            reader,
            input,
            pending,
            last_start: None,
            ended: false,
        }))
    }
    fn write_until(
        &mut self,
        writer: &Writer,
        end: u64,
        active: &dyn Fn() -> HostResult<()>,
    ) -> HostResult<()> {
        loop {
            if self.pending.is_empty() {
                if self.ended {
                    return Ok(());
                }
                match self.reader.next_packet(active)? {
                    Some(sample) => self.pending.push_back(sample),
                    None => {
                        self.ended = true;
                        return Ok(());
                    }
                }
            }
            let (start, until) = audio_range(self.pending.front().unwrap())?;
            if until > i128::from(end) {
                return Ok(());
            }
            if self.last_start.is_some_and(|last| start < last) {
                return Err(io("AAC packet timestamp reversed"));
            }
            let sample = self.pending.pop_front().unwrap();
            writer.ready(&self.input, active)?;
            if !unsafe { self.input.appendSampleBuffer(&sample) } {
                return Err(io("copy AAC access unit"));
            }
            self.last_start = Some(start);
        }
    }
}
#[derive(Debug)]
struct Prefix {
    end: u64,
    audio: bool,
}
fn prefix(
    path: &Path,
    destination: &Path,
    expected_end: u64,
    count: u64,
    audio: bool,
    active: &dyn Fn() -> HostResult<()>,
) -> HostResult<Prefix> {
    let reader = Reader::new(path, Media::Video, false, active)?;
    let mut sample = reader
        .next(active)?
        .ok_or_else(|| io("empty compressed MP4"))?;
    let hint = unsafe { sample.format_description() }.ok_or_else(|| io("missing codec format"))?;
    if unsafe { hint.media_sub_type() } != u32::from_be_bytes(*b"avc1") {
        return Err(io("unexpected compressed video codec"));
    }
    let writer = Writer::new(destination)?;
    let input = unsafe {
        AVAssetWriterInput::initWithMediaType_outputSettings_sourceFormatHint(
            AVAssetWriterInput::alloc(),
            key(AVMediaTypeVideo)?,
            None,
            Some(&hint),
        )
    };
    let mut audio = if audio {
        AudioCopy::new(path, expected_end, active)?
    } else {
        None
    };
    let mut inputs: Vec<&AVAssetWriterInput> = vec![&input];
    if let Some(audio) = &audio {
        inputs.push(&audio.input);
    }
    writer.start(&inputs)?;
    let mut end = 0;
    for index in 0..count {
        let timestamp = ticks(unsafe { sample.presentation_time_stamp() })?;
        let duration = ticks(unsafe { sample.duration() })?;
        if timestamp != end || duration == 0 {
            return Err(io("compressed video timeline"));
        }
        // Encoding disables frame reordering (bframes=0): frame 0 must be a sync keyframe,
        // and subsequent P-frames only depend on earlier frames within the retained prefix.
        if index == 0
            && let Some(attachments) = unsafe { sample.sample_attachments_array(false) }
        {
            let array = unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(attachments) };
            let dictionary = array
                .get(0)
                .ok_or_else(|| io("missing sample flags"))?
                .downcast::<CFDictionary>()
                .map_err(|_| io("invalid sample flags"))?;
            let dictionary =
                unsafe { CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(dictionary) };
            if let Some(flag) = dictionary.get(unsafe { kCMSampleAttachmentKey_NotSync })
                && flag
                    .downcast::<CFBoolean>()
                    .map_err(|_| io("invalid dependency flag"))?
                    .as_bool()
            {
                return Err(io("first frame must be a sync keyframe"));
            }
        }
        writer.ready(&input, active)?;
        if !unsafe { input.appendSampleBuffer(&sample) } {
            return Err(io("copy compressed frame"));
        }
        end = ticks(unsafe { sample.presentation_time_stamp().add(sample.duration()) })?;
        if let Some(audio) = &mut audio {
            audio.write_until(&writer, end, active)?;
        }
        if index + 1 < count {
            sample = reader
                .next(active)?
                .ok_or_else(|| io("short compressed MP4"))?;
        }
    }
    if end != expected_end {
        return Err(io("video prefix end mismatch"));
    }
    let mut inputs: Vec<&AVAssetWriterInput> = vec![&input];
    if let Some(audio) = &audio {
        inputs.push(&audio.input);
    }
    writer.finish(&inputs, end, active)?;
    Ok(Prefix {
        end,
        audio: audio.is_some(),
    })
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

    let video_reader = Reader::new(source, Media::Video, true, active)?;
    // 解码帧没有时长，从同一无 B 帧视频轨道按时间戳匹配原始样本。
    let timing_reader = Reader::new(source, Media::Video, false, active)?;
    let audio_reader = Reader::new(source, Media::Audio, true, active).ok();

    let mut encoder: Option<Mp4> = None;
    let mut out_size = (0u32, 0u32);

    while let Some(sample) = video_reader.next(active)? {
        let ts = ticks(unsafe { sample.presentation_time_stamp() })?;
        if ts > max_end_100ns {
            break;
        }
        let timing = timing_reader
            .next(active)?
            .ok_or_else(|| io("missing video timing"))?;
        if ticks(unsafe { timing.presentation_time_stamp() })? != ts {
            return Err(io("video timing mismatch"));
        }
        let until = ticks(unsafe {
            timing
                .presentation_time_stamp()
                .add(timing.output_duration())
        })?;
        let duration: u64 = ranges
            .iter()
            .map(|&(start, end)| until.min(end).saturating_sub(ts.max(start)))
            .sum();
        if duration == 0 {
            continue;
        }
        let image = decode(&sample)?;
        let enc = match encoder.as_mut() {
            Some(enc) => enc,
            None => {
                let dur = until - ts;
                let out_fps = 10_000_000u64
                    .checked_div(dur)
                    .map_or(30, |fps| fps.clamp(1, 60) as u32);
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
        if !enc.video(&frame, enc.end, duration)? {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "裁剪后的视频超过 128 MiB 资产上限",
            ));
        }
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
            let start_ticks = signed_ticks(unsafe { sample.presentation_time_stamp() })?;
            if start_ticks > i128::from(max_end_100ns) {
                break;
            }
            let chunk = audio::decode(&sample)?;
            for (index, pair) in chunk.as_chunks::<2>().0.iter().enumerate() {
                let sample_ticks = start_ticks + (index as i128) * 10_000_000 / 48000;
                if sample_ticks >= 0 && in_segments(sample_ticks as u64) {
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
        encoder.audio(&tone(index as u64 * 4800, 4800), index as u64 * 1_000_000)?;
    }
    encoder.finish(&path.0, &|| Ok(()))?;
    let reader = Reader::new(&path.0, Media::Video, true, &|| Ok(()))?;
    for (index, color) in colors.iter().enumerate() {
        let sample = reader
            .next(&|| Ok(()))?
            .ok_or_else(|| io("probe frame missing"))?;
        let image = decode(&sample)?;
        // H.264 的有损色彩转换会使纯色通道偏移，仍需区分三帧的主色和顺序。
        if image.dimensions() != (64, 48)
            || ticks(unsafe { sample.presentation_time_stamp() })? != index as u64 * 1_000_000
            || (0..3).any(|channel| image.get_pixel(32, 24)[channel].abs_diff(color[channel]) > 32)
        {
            return Err(io("H.264 probe pixels or timestamp"));
        }
    }
    if reader.next(&|| Ok(()))?.is_some() {
        return Err(io("unexpected H.264 probe frame"));
    }
    let audio = decoded_audio(&path.0, &|| Ok(()))?;
    if audio.len() != 14400 * 2 {
        return Err(io("AAC probe sample count"));
    }
    let mut energy = [0.; 2];
    let mut correlation = 0.;
    for pair in audio.as_chunks::<2>().0 {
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

fn tone(start: u64, frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|index| {
            let sample = ((start + index as u64) as f64 * std::f64::consts::TAU * 440. / 48000.)
                .sin() as f32
                * 0.4;
            [sample, -sample * 0.5]
        })
        .collect()
}
fn decoded_audio(path: &Path, active: &dyn Fn() -> HostResult<()>) -> HostResult<Vec<f32>> {
    let reader = Reader::new(path, Media::Audio, true, active)?;
    let mut values = Vec::new();
    while let Some(sample) = reader.next(active)? {
        let expected = (values.len() / 2) as u64 * 10_000_000 / 48000;
        if ticks(unsafe { sample.presentation_time_stamp() })?.abs_diff(expected) > 1 {
            return Err(io("decoded PCM timeline"));
        }
        let next = audio::decode(&sample)?;
        if values.len() + next.len() > 96000 {
            return Err(io("audio probe limit"));
        }
        values.extend(next);
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temporary() -> Temporary {
        Temporary(
            std::env::temp_dir()
                .join(crate::plugins::id("sol-mp4-test"))
                .with_extension("mp4"),
        )
    }
    #[test]
    fn real_h264_preserves_nonmacroblock_size_frame_ownership_alpha_and_rational_time() {
        let path = temporary();
        let mut encoder = Mp4::new(&path.0, (66, 50), 30, false).unwrap();
        let colors = [[255, 0, 0, 128], [0, 255, 0, 255], [0, 0, 255, 255]];
        for (index, color) in colors.into_iter().enumerate() {
            let mut image = RgbaImage::from_pixel(66, 50, image::Rgba(color));
            let start = index as u64 * 10_000_000 / 30;
            let end = (index as u64 + 1) * 10_000_000 / 30;
            encoder.video(&image, start, end - start).unwrap();
            image.fill(0);
        }
        encoder.finish(&path.0, &|| Ok(())).unwrap();
        let reader = Reader::new(&path.0, Media::Video, true, &|| Ok(())).unwrap();
        for (index, color) in colors.into_iter().enumerate() {
            let sample = reader.next(&|| Ok(())).unwrap().unwrap();
            assert_eq!(
                ticks(unsafe { sample.presentation_time_stamp() }).unwrap(),
                index as u64 * 10_000_000 / 30
            );
            let image = decode(&sample).unwrap();
            assert_eq!(image.dimensions(), (66, 50));
            // Sample inside the frame and allow for codec color conversion.
            for (x, y) in [(8, 8), (57, 8), (8, 41), (57, 41), (33, 25)] {
                for channel in 0..3 {
                    let expected = (u32::from(color[channel]) * u32::from(color[3]) / 255) as u8;
                    let actual = image.get_pixel(x, y)[channel];
                    assert!(
                        actual.abs_diff(expected) <= 40,
                        "frame {index}, pixel ({x}, {y}), channel {channel}: {actual}, expected {expected}"
                    );
                }
            }
        }
        assert!(reader.next(&|| Ok(())).unwrap().is_none());
    }
    #[test]
    fn compressed_prefix_keeps_independent_frames_and_failed_capacity_preserves_sealed_source() {
        let path = temporary();
        let candidate = temporary();
        let mut encoder = Mp4::new(&path.0, (64, 48), 10, false).unwrap();
        for index in 0..4 {
            encoder
                .video(
                    &RgbaImage::from_pixel(64, 48, image::Rgba([index * 60, 0, 0, 255])),
                    u64::from(index) * 1_000_000,
                    1_000_000,
                )
                .unwrap();
        }
        encoder.byte_limit = 1;
        assert_eq!(
            encoder.finish(&path.0, &|| Ok(())).unwrap_err().code,
            "QUOTA_EXCEEDED"
        );
        let original = std::fs::read(&path.0).unwrap();
        assert_eq!(
            prefix(&path.0, &candidate.0, 2_000_000, 2, false, &|| Ok(()))
                .unwrap()
                .end,
            2_000_000
        );
        verify(&candidate.0, (64, 48), false, &|| Ok(())).unwrap();
        let reader = Reader::new(&candidate.0, Media::Video, true, &|| Ok(())).unwrap();
        assert!(reader.next(&|| Ok(())).unwrap().is_some());
        assert!(reader.next(&|| Ok(())).unwrap().is_some());
        assert!(reader.next(&|| Ok(())).unwrap().is_none());
        assert_eq!(std::fs::read(&path.0).unwrap(), original);
        let cancelled = temporary();
        assert_eq!(
            prefix(&path.0, &cancelled.0, 2_000_000, 2, false, &|| Err(
                HostError::new("CANCELLED", "test")
            ))
            .unwrap_err()
            .code,
            "CANCELLED"
        );
        assert_eq!(std::fs::read(&path.0).unwrap(), original);
    }
    #[test]
    fn late_frames_keep_elapsed_time_in_mp4() {
        let path = temporary();
        let mut encoder = Mp4::new(&path.0, (64, 48), 30, false).unwrap();
        let image = RgbaImage::from_pixel(64, 48, image::Rgba([0, 0, 0, 255]));
        let mut clock = crate::plugins::record::timeline::Timeline::new(30, 0).unwrap();
        for now in [5_000_000, 17_000_000, 20_000_000] {
            let (pts, duration) = clock.next(now).unwrap().unwrap();
            encoder.video(&image, pts, duration).unwrap();
            clock.video_written();
            assert_eq!(clock.end(), now);
        }
        encoder.finish(&path.0, &|| Ok(())).unwrap();
        let reader = Reader::new(&path.0, Media::Video, true, &|| Ok(())).unwrap();
        for expected in [0, 5_000_000, 17_000_000] {
            let sample = reader.next(&|| Ok(())).unwrap().unwrap();
            assert_eq!(
                ticks(unsafe { sample.presentation_time_stamp() }).unwrap(),
                expected
            );
        }
        let trimmed = temporary();
        trim_mp4(&path.0, &trimmed.0, &[(250, 1850)], &|| Ok(())).unwrap();
        let reader = Reader::new(&trimmed.0, Media::Video, false, &|| Ok(())).unwrap();
        let mut end = 0;
        while let Some(sample) = reader.next(&|| Ok(())).unwrap() {
            end = ticks(unsafe {
                sample
                    .presentation_time_stamp()
                    .add(sample.output_duration())
            })
            .unwrap();
        }
        assert_eq!(end, 16_000_000);
    }

    #[test]
    #[ignore = "手动测量 4K 录屏是否可以实时编码"]
    fn realtime_mp4() {
        let path = temporary();
        let mut encoder = Mp4::new(&path.0, (3840, 2160), 30, false).unwrap();
        let frame = RgbaImage::from_raw(3840, 2160, [12, 34, 56, 255].repeat(3840 * 2160)).unwrap();
        let start = Instant::now();
        for i in 0..6 {
            let pts = i * 10_000_000 / 30;
            encoder
                .video(&frame, pts, (i + 1) * 10_000_000 / 30 - pts)
                .unwrap();
        }
        let elapsed = start.elapsed();
        eprintln!("6 frames: {elapsed:?}");
        assert!(elapsed < Duration::from_millis(200));
    }

    #[test]
    fn start_mp4_with_audio_does_not_raise_an_objc_exception() {
        let path = temporary();
        let encoder = objc2::exception::catch(std::panic::AssertUnwindSafe(|| {
            Mp4::new(&path.0, (64, 48), 30, true)
        }))
        .expect("AVFoundation raised an exception");
        encoder.unwrap();
    }
    #[test]
    fn aac_probe_decodes_real_stereo_and_invalid_append_keeps_sample_clock() {
        probe().unwrap();
        let path = temporary();
        let mut encoder = Mp4::new(&path.0, (64, 48), 30, true).unwrap();
        let frame = RgbaImage::from_pixel(64, 48, image::Rgba([255, 0, 0, 255]));
        for index in 0..6u64 {
            let start = index * 10_000_000 / 30;
            let end = (index + 1) * 10_000_000 / 30;
            encoder.video(&frame, start, end - start).unwrap();
            let current = encoder.audio.as_ref().unwrap().frames;
            let next = end * 48000 / 10_000_000;
            assert!(encoder.audio(&[0.], current * 10_000_000 / 48000).is_err());
            assert!(
                encoder
                    .audio(&[f32::NAN, 0.], current * 10_000_000 / 48000)
                    .is_err()
            );
            assert!(
                encoder
                    .audio(&[0., 0.], current * 10_000_000 / 48000 + 1)
                    .is_err()
            );
            assert_eq!(encoder.audio.as_ref().unwrap().frames, current);
            encoder
                .audio(
                    &tone(current, (next - current) as usize),
                    current * 10_000_000 / 48000,
                )
                .unwrap();
        }
        encoder.finish(&path.0, &|| Ok(())).unwrap();
        assert_eq!(decoded_audio(&path.0, &|| Ok(())).unwrap().len(), 9600 * 2);
    }
    #[test]
    fn compressed_prefix_retains_complete_aac_units_within_video_end() {
        let path = temporary();
        let candidate = temporary();
        let mut encoder = Mp4::new(&path.0, (64, 48), 10, true).unwrap();
        for index in 0..4u64 {
            encoder
                .video(
                    &RgbaImage::from_pixel(64, 48, image::Rgba([255, 0, 0, 255])),
                    index * 1_000_000,
                    1_000_000,
                )
                .unwrap();
            encoder
                .audio(&tone(index * 4800, 4800), index * 1_000_000)
                .unwrap();
        }
        encoder.finish(&path.0, &|| Ok(())).unwrap();
        let source = std::fs::read(&path.0).unwrap();
        let result = prefix(&path.0, &candidate.0, 2_000_000, 2, true, &|| Ok(())).unwrap();
        assert!(result.audio);
        assert_eq!(result.end, 2_000_000);
        verify(&candidate.0, (64, 48), true, &|| Ok(())).unwrap();
        let mut reader = Reader::new(&candidate.0, Media::Audio, false, &|| Ok(())).unwrap();
        let mut audible = false;
        while let Some(sample) = reader.next_packet(&|| Ok(())).unwrap() {
            let (_, end) = audio_range(&sample).unwrap();
            assert!(end <= 2_000_000);
            audible |= end > 0;
        }
        assert!(audible);
        let decoded = decoded_audio(&candidate.0, &|| Ok(())).unwrap();
        assert!(!decoded.is_empty());
        assert!(decoded.len() <= 9600 * 2);
        assert_eq!(std::fs::read(&path.0).unwrap(), source);
    }
}

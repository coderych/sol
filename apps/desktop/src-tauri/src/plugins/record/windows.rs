use super::{invalid, io};
use crate::error::{HostError, HostResult};
use image::RgbaImage;
use std::{
    path::{Path, PathBuf},
    ptr,
};
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
    },
    core::{GUID, PCWSTR},
};

struct Media(bool);
impl Media {
    fn new() -> HostResult<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let own_com = if hr.is_ok() {
            true
        } else if hr == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
            false
        } else {
            return Err(io(windows::core::Error::from(hr)));
        };
        if let Err(error) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) } {
            if own_com {
                unsafe { CoUninitialize() };
            }
            return Err(io(error));
        }
        Ok(Self(own_com))
    }
}
impl Drop for Media {
    fn drop(&mut self) {
        let _ = unsafe { MFShutdown() };
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}
fn mf(operation: &str, error: windows::core::Error) -> HostError {
    HostError::with_detail(
        "IO_ERROR",
        "Windows 编码或解码失败",
        format!("{operation} HRESULT=0x{:08X}", error.code().0 as u32),
    )
}
fn video_type(size: (u32, u32), fps: u32, subtype: &GUID) -> HostResult<IMFMediaType> {
    let media = unsafe { MFCreateMediaType() }.map_err(io)?;
    unsafe {
        media
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(io)?;
        media.SetGUID(&MF_MT_SUBTYPE, subtype).map_err(io)?;
        media
            .SetUINT64(
                &MF_MT_FRAME_SIZE,
                (u64::from(size.0) << 32) | u64::from(size.1),
            )
            .map_err(io)?;
        media
            .SetUINT64(&MF_MT_FRAME_RATE, (u64::from(fps) << 32) | 1)
            .map_err(io)?;
        media
            .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)
            .map_err(io)?;
        media
            .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(io)?;
    }
    Ok(media)
}
fn rgb_type() -> HostResult<IMFMediaType> {
    let media = unsafe { MFCreateMediaType() }.map_err(io)?;
    unsafe {
        media
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(io)?;
        media
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(io)?;
    }
    Ok(media)
}
fn audio_type(subtype: &GUID) -> HostResult<IMFMediaType> {
    let media = unsafe { MFCreateMediaType() }.map_err(io)?;
    unsafe {
        media
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(io)?;
        media.SetGUID(&MF_MT_SUBTYPE, subtype).map_err(io)?;
        media.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).map_err(io)?;
        media
            .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000)
            .map_err(io)?;
        media
            .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
            .map_err(io)?;
        media
            .SetUINT32(
                &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                if subtype == &MFAudioFormat_AAC {
                    16000
                } else {
                    192000
                },
            )
            .map_err(io)?;
        if subtype == &MFAudioFormat_PCM {
            media
                .SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)
                .map_err(io)?;
        }
    }
    Ok(media)
}
fn sample(
    length: usize,
    timestamp: u64,
    duration: u64,
    fill: impl FnOnce(&mut [u8]),
) -> HostResult<IMFSample> {
    let buffer = unsafe { MFCreateMemoryBuffer(u32::try_from(length).map_err(|_| invalid())?) }
        .map_err(io)?;
    let mut target = ptr::null_mut();
    unsafe { buffer.Lock(&mut target, None, None) }.map_err(io)?;
    if target.is_null() {
        let _ = unsafe { buffer.Unlock() };
        return Err(io("sample buffer"));
    }
    fill(unsafe { std::slice::from_raw_parts_mut(target, length) });
    unsafe {
        buffer.Unlock().map_err(io)?;
        buffer.SetCurrentLength(length as u32).map_err(io)?;
        let sample = MFCreateSample().map_err(io)?;
        sample.AddBuffer(&buffer).map_err(io)?;
        sample
            .SetSampleTime(i64::try_from(timestamp).map_err(|_| invalid())?)
            .map_err(io)?;
        sample
            .SetSampleDuration(i64::try_from(duration).map_err(|_| invalid())?)
            .map_err(io)?;
        Ok(sample)
    }
}
pub struct Mp4 {
    writer: Option<IMFSinkWriter>,
    video: u32,
    audio: Option<u32>,
    size: (u32, u32),
    frames: u64,
    fps: u32,
    path: PathBuf,
    byte_limit: u64,
    _media: Media,
}
impl Mp4 {
    pub fn new(path: &Path, size: (u32, u32), fps: u32, audio: bool) -> HostResult<Self> {
        if !size.0.is_multiple_of(2) || !size.1.is_multiple_of(2) {
            return Err(HostError::new(
                "UNSUPPORTED_FEATURE",
                "MP4 编码需要偶数像素宽高，请调整选区",
            ));
        }
        let media = Media::new()?;
        let name = wide(path);
        // Sink Writer 根据宿主临时文件的 .mp4 后缀选择 MP4 容器。
        let writer = unsafe { MFCreateSinkWriterFromURL(PCWSTR(name.as_ptr()), None, None) }
            .map_err(|_| HostError::new("UNSUPPORTED_FEATURE", "Windows MP4 编码器不可用"))?;
        let output = video_type(size, fps, &MFVideoFormat_H264)?;
        let rate = (u64::from(size.0) * u64::from(size.1) * u64::from(fps) / 2)
            .clamp(256000, 32000000) as u32;
        unsafe { output.SetUINT32(&MF_MT_AVG_BITRATE, rate) }.map_err(io)?;
        let video = unsafe { writer.AddStream(&output) }.map_err(io)?;
        let input = video_type(size, fps, &MFVideoFormat_RGB32)?;
        unsafe { input.SetUINT32(&MF_MT_DEFAULT_STRIDE, size.0 * 4) }.map_err(io)?;
        unsafe {
            writer.SetInputMediaType(video, &input, None).map_err(|_| {
                HostError::new(
                    "UNSUPPORTED_FEATURE",
                    "Windows 不支持所选尺寸或帧率的 H.264 编码",
                )
            })?;
        }
        let audio = if audio {
            let stream =
                unsafe { writer.AddStream(&audio_type(&MFAudioFormat_AAC)?) }.map_err(io)?;
            unsafe { writer.SetInputMediaType(stream, &audio_type(&MFAudioFormat_PCM)?, None) }
                .map_err(|_| {
                    HostError::new("UNSUPPORTED_FEATURE", "Windows AAC 音频编码器不可用")
                })?;
            Some(stream)
        } else {
            None
        };
        unsafe { writer.BeginWriting() }.map_err(io)?;
        Ok(Self {
            writer: Some(writer),
            video,
            audio,
            size,
            frames: 0,
            fps,
            path: path.into(),
            byte_limit: crate::plugins::assets::ASSET_LIMIT,
            _media: media,
        })
    }
    pub fn video(&mut self, image: &RgbaImage, timestamp: u64, duration: u64) -> HostResult<bool> {
        if image.dimensions() != self.size {
            return Err(invalid());
        }
        if self.frames > 0 && self.file_size()? >= self.byte_limit {
            return Ok(false);
        }
        let frame = sample(image.as_raw().len(), timestamp, duration, |target| {
            let raw = image.as_raw();
            let (src_pre, src_u32, src_suf) = unsafe { raw.align_to::<u32>() };
            let (dst_pre, dst_u32, dst_suf) = unsafe { target.align_to_mut::<u32>() };
            if src_pre.is_empty() && src_suf.is_empty() && dst_pre.is_empty() && dst_suf.is_empty()
            {
                for (d, &s) in dst_u32.iter_mut().zip(src_u32.iter()) {
                    if (s & 0xFF00_0000) == 0xFF00_0000 {
                        *d = (s & 0xFF00_FF00)
                            | ((s & 0x00FF_0000) >> 16)
                            | ((s & 0x0000_00FF) << 16);
                    } else {
                        let a = (s >> 24) & 0xFF;
                        let r = (s & 0xFF) * a / 255;
                        let g = ((s >> 8) & 0xFF) * a / 255;
                        let b = ((s >> 16) & 0xFF) * a / 255;
                        *d = 0xFF00_0000 | (r << 16) | (g << 8) | b;
                    }
                }
            } else {
                for (pixel, destination) in raw
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(target.as_chunks_mut::<4>().0)
                {
                    let a = pixel[3];
                    if a == 255 {
                        destination[0] = pixel[2];
                        destination[1] = pixel[1];
                        destination[2] = pixel[0];
                        destination[3] = 255;
                    } else {
                        let alpha = u32::from(a);
                        destination[0] = (u32::from(pixel[2]) * alpha / 255) as u8;
                        destination[1] = (u32::from(pixel[1]) * alpha / 255) as u8;
                        destination[2] = (u32::from(pixel[0]) * alpha / 255) as u8;
                        destination[3] = 255;
                    }
                }
            }
        })?;
        unsafe {
            self.writer
                .as_ref()
                .unwrap()
                .WriteSample(self.video, &frame)
        }
        .map_err(|error| mf("WriteSample", error))?;
        self.frames += 1;
        Ok(true)
    }
    fn file_size(&self) -> HostResult<u64> {
        Ok(std::fs::metadata(&self.path).map_err(io)?.len())
    }
    pub fn audio(&mut self, samples: &[f32], timestamp: u64) -> HostResult<()> {
        let stream = self
            .audio
            .ok_or_else(|| HostError::new("UNSUPPORTED_FEATURE", "此 MP4 任务未启用音轨"))?;
        if samples.is_empty()
            || !samples.len().is_multiple_of(2)
            || samples.len() > 96000
            || samples.iter().any(|value| !value.is_finite())
        {
            return Err(invalid());
        }
        let bytes: Vec<u8> = samples
            .iter()
            .flat_map(|value| ((value.clamp(-1., 1.) * 32767.).round() as i16).to_le_bytes())
            .collect();
        let duration = samples.len() as u64 / 2 * 10_000_000 / 48000;
        unsafe {
            self.writer.as_ref().unwrap().WriteSample(
                stream,
                &sample(bytes.len(), timestamp, duration, |target| {
                    target.copy_from_slice(&bytes)
                })?,
            )
        }
        .map_err(io)
    }
    pub fn finish(
        mut self,
        path: &Path,
        active: &dyn Fn() -> HostResult<()>,
    ) -> HostResult<Option<u64>> {
        if self.frames == 0 {
            return Err(HostError::new("NOT_FOUND", "录制没有可保存帧"));
        }
        unsafe { self.writer.as_ref().unwrap().Finalize() }
            .map_err(|error| mf("Finalize", error))?;
        self.writer.take();
        active()?;
        let byte_size = std::fs::metadata(path).map_err(io)?.len();
        if byte_size > self.byte_limit {
            // 码率和落盘大小不能界定编码器缓冲及 MP4 尾部；以已封装文件复制可解码前缀，
            // 验证候选实际大小后才原子替换，不将截断文件或未封装文件当成结果。
            let mut frames = self.frames;
            let mut bytes = byte_size;
            let candidate = Temporary(
                path.with_file_name(crate::plugins::id(".record"))
                    .with_extension("mp4"),
            );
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
                let end = prefix(
                    path,
                    &candidate.0,
                    self.size,
                    self.fps,
                    frames,
                    self.audio.is_some(),
                    active,
                )?;
                bytes = std::fs::metadata(&candidate.0).map_err(io)?.len();
                if bytes <= self.byte_limit {
                    active()?;
                    replace(&candidate.0, path)?;
                    return Ok(Some(end));
                }
                frames = (end * u64::from(self.fps)).div_ceil(10_000_000);
            }
        }
        let decoded = decode(path, 1)?;
        if decoded.first().is_none_or(|frame| {
            frame.size != self.size
                || frame.timestamp < 0
                || frame.bytes.len() < self.size.0 as usize * self.size.1 as usize * 4
        }) {
            return Err(HostError::with_detail(
                "IO_ERROR",
                "MP4 解码尺寸或时间戳无效",
                format!(
                    "expected={:?}, decoded={:?}",
                    self.size,
                    decoded
                        .first()
                        .map(|frame| (frame.size, frame.timestamp, frame.bytes.len()))
                ),
            ));
        }
        Ok(None)
    }
}

struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
pub(super) fn probe() -> HostResult<()> {
    let _media = Media::new()?;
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
    }
    let samples: Vec<f32> = (0..14_400)
        .flat_map(|index| {
            let value = (index as f32 / 48000. * 440. * std::f32::consts::TAU).sin() * 0.25;
            [value, value]
        })
        .collect();
    encoder.audio(&samples, 0)?;
    encoder.finish(&path.0, &|| Ok(()))?;
    let frames = decode(&path.0, 4)?;
    if frames.len() != 3
        || frames.iter().zip(colors).any(|(frame, color)| {
            frame.size != (64, 48)
                || (0..3).any(|channel| {
                    frame.bytes[(24 * 64 + 32) * 4 + channel].abs_diff(color[2 - channel]) > 20
                })
        })
    {
        return Err(io("H.264 probe pixels"));
    }
    let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let reader = stream_reader(&path.0, stream, Some(&audio_type(&MFAudioFormat_PCM)?))?;
    let encoded = unsafe { reader.GetNativeMediaType(stream, 0) }.map_err(io)?;
    if unsafe { encoded.GetGUID(&MF_MT_SUBTYPE) }.map_err(io)? != MFAudioFormat_AAC {
        return Err(io("AAC probe subtype"));
    }
    let mut count = 0usize;
    let mut energy = 0f64;
    loop {
        let mut flags = 0;
        let mut sample = None;
        unsafe { reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample)) }
            .map_err(io)?;
        if let Some(sample) = sample {
            let buffer = unsafe { sample.ConvertToContiguousBuffer() }.map_err(io)?;
            let mut data = ptr::null_mut();
            let mut length = 0;
            unsafe { buffer.Lock(&mut data, None, Some(&mut length)) }.map_err(io)?;
            if !data.is_null() {
                for bytes in unsafe { std::slice::from_raw_parts(data, length as usize) }
                    .as_chunks::<2>()
                    .0
                {
                    energy += f64::from(i16::from_le_bytes(*bytes)).powi(2);
                    count += 1;
                }
            }
            unsafe { buffer.Unlock() }.map_err(io)?;
        }
        if count > 48_000 {
            return Err(io("AAC probe duration"));
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
    }
    if count < 28_800 || (energy / count as f64).sqrt() < 3000. {
        return Err(io("AAC probe samples"));
    }
    Ok(())
}

fn replace(from: &Path, to: &Path) -> HostResult<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let from = wide(from);
    let to = wide(to);
    if unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(io(std::io::Error::last_os_error()));
    }
    Ok(())
}
fn stream_reader(
    path: &Path,
    stream: u32,
    media: Option<&IMFMediaType>,
) -> HostResult<IMFSourceReader> {
    let name = wide(path);
    let mut attributes = None;
    unsafe { MFCreateAttributes(&mut attributes, 1) }.map_err(io)?;
    let attributes = attributes.ok_or_else(|| io("reader attributes"))?;
    unsafe { attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1) }.map_err(io)?;
    let reader = unsafe { MFCreateSourceReaderFromURL(PCWSTR(name.as_ptr()), &attributes) }
        .map_err(|error| mf("Open MP4", error))?;
    unsafe {
        reader
            .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
            .map_err(io)?;
        reader.SetStreamSelection(stream, true).map_err(io)?;
        if let Some(media) = media {
            reader
                .SetCurrentMediaType(stream, None, media)
                .map_err(io)?;
        }
    }
    Ok(reader)
}
fn timestamp(sample: &IMFSample) -> HostResult<u64> {
    u64::try_from(unsafe { sample.GetSampleTime() }.map_err(io)?).map_err(io)
}
fn decode_timestamp(sample: &IMFSample) -> HostResult<i64> {
    Ok(
        unsafe { sample.GetUINT64(&MFSampleExtension_DecodeTimestamp) }
            .map(|time| time as i64)
            .unwrap_or(unsafe { sample.GetSampleTime() }.map_err(io)?),
    )
}
fn prefix_boundary(
    path: &Path,
    stream: u32,
    requested_end: u64,
    active: &dyn Fn() -> HostResult<()>,
) -> HostResult<(u64, Option<i64>)> {
    let reader = stream_reader(path, stream, None)?;
    let first = next_sample(&reader, stream, active)?.ok_or_else(|| io("MP4 prefix frame"))?;
    let duration = u64::try_from(unsafe { first.GetSampleDuration() }.map_err(io)?).map_err(io)?;
    let mut boundary = (timestamp(&first)? + duration, None);
    let mut sample = Some(first);
    while let Some(frame) = sample {
        let time = timestamp(&frame)?;
        if time > 0
            && time <= requested_end
            && unsafe { frame.GetUINT32(&MFSampleExtension_CleanPoint) }.unwrap_or(0) != 0
        {
            // 在下一独立解码点前结束，保留完整 GOP 及原始解码时间戳。
            boundary = (time, Some(decode_timestamp(&frame)?));
        }
        if time >= requested_end {
            break;
        }
        sample = next_sample(&reader, stream, active)?;
    }
    Ok(boundary)
}
fn next_sample(
    reader: &IMFSourceReader,
    stream: u32,
    active: &dyn Fn() -> HostResult<()>,
) -> HostResult<Option<IMFSample>> {
    loop {
        active()?;
        let mut flags = 0;
        let mut sample = None;
        unsafe { reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample)) }
            .map_err(io)?;
        if sample.is_some() {
            return Ok(sample);
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return Ok(None);
        }
    }
}
#[allow(clippy::too_many_arguments)]
fn prefix(
    path: &Path,
    target: &Path,
    size: (u32, u32),
    fps: u32,
    frames: u64,
    audio: bool,
    active: &dyn Fn() -> HostResult<()>,
) -> HostResult<u64> {
    let _media = Media::new()?;
    let video_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let audio_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let (end, boundary) = prefix_boundary(
        path,
        video_stream,
        frames * 10_000_000 / u64::from(fps),
        active,
    )?;
    // 直接复制压缩样本和媒体类型，避免二次有损编码及整段音频缓存。
    let video = stream_reader(path, video_stream, None)?;
    let video_media = unsafe { video.GetCurrentMediaType(video_stream) }.map_err(io)?;
    if unsafe { video_media.GetGUID(&MF_MT_SUBTYPE) }.map_err(io)? != MFVideoFormat_H264 {
        return Err(io("MP4 prefix video format"));
    }
    let audio = if audio {
        Some(stream_reader(path, audio_stream, None)?)
    } else {
        None
    };
    let name = wide(target);
    let mut attributes = None;
    unsafe { MFCreateAttributes(&mut attributes, 1) }.map_err(io)?;
    let attributes = attributes.ok_or_else(|| io("MP4 prefix attributes"))?;
    unsafe { attributes.SetUINT32(&MF_READWRITE_DISABLE_CONVERTERS, 1) }.map_err(io)?;
    let writer = unsafe { MFCreateSinkWriterFromURL(PCWSTR(name.as_ptr()), None, &attributes) }
        .map_err(io)?;
    let video_target = unsafe { writer.AddStream(&video_media) }.map_err(io)?;
    unsafe { writer.SetInputMediaType(video_target, &video_media, None) }
        .map_err(|error| mf("Copy H.264", error))?;
    let audio_target = if let Some(reader) = &audio {
        let media = unsafe { reader.GetCurrentMediaType(audio_stream) }.map_err(io)?;
        if unsafe { media.GetGUID(&MF_MT_SUBTYPE) }.map_err(io)? != MFAudioFormat_AAC {
            return Err(io("MP4 prefix audio format"));
        }
        let stream = unsafe { writer.AddStream(&media) }.map_err(io)?;
        unsafe { writer.SetInputMediaType(stream, &media, None) }
            .map_err(|error| mf("Copy AAC", error))?;
        Some(stream)
    } else {
        None
    };
    unsafe { writer.BeginWriting() }.map_err(io)?;
    let mut frame = next_sample(&video, video_stream, active)?;
    let mut sound = if let Some(reader) = &audio {
        next_sample(reader, audio_stream, active)?
    } else {
        None
    };
    let mut written = 0;
    let mut written_audio = 0;
    loop {
        active()?;
        if let (Some(sample), Some(until)) = (&frame, boundary)
            && decode_timestamp(sample)? >= until
        {
            frame = None;
        }
        if let Some(sample) = &sound {
            let duration =
                u64::try_from(unsafe { sample.GetSampleDuration() }.map_err(io)?).map_err(io)?;
            if timestamp(sample)?.saturating_add(duration) > end {
                sound = None;
            }
        }
        let audio_first = match (&frame, &sound) {
            (Some(video), Some(audio)) => (timestamp(audio)? as i64) <= decode_timestamp(video)?,
            (None, Some(_)) => true,
            _ => false,
        };
        if audio_first {
            unsafe { writer.WriteSample(audio_target.unwrap(), &sound.take().unwrap()) }
                .map_err(io)?;
            written_audio += 1;
            sound = next_sample(audio.as_ref().unwrap(), audio_stream, active)?;
        } else if let Some(sample) = frame.take() {
            unsafe { writer.WriteSample(video_target, &sample) }
                .map_err(|error| mf("Write compressed prefix", error))?;
            written += 1;
            if boundary.is_some() {
                frame = next_sample(&video, video_stream, active)?;
            }
        } else {
            break;
        }
    }
    if written == 0 {
        return Err(io("empty MP4 prefix"));
    }
    // 压缩样本无需经过编码器，单帧提交可能先于接收器异步启动完成。
    // 等待实际处理完已提交样本再封装，避免 Finalize 将有效单帧误判为空文件。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        active()?;
        let mut pending = false;
        for (stream, count) in std::iter::once((video_target, written))
            .chain(audio_target.map(|stream| (stream, written_audio)))
        {
            let mut stats = MF_SINK_WRITER_STATISTICS {
                cb: std::mem::size_of::<MF_SINK_WRITER_STATISTICS>() as u32,
                ..Default::default()
            };
            unsafe { writer.GetStatistics(stream, &mut stats) }.map_err(io)?;
            pending |= stats.qwNumSamplesProcessed < count;
        }
        if !pending {
            break;
        }
        if std::time::Instant::now() >= deadline {
            return Err(io("MP4 compressed sample processing timed out"));
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    active()?;
    unsafe { writer.Finalize() }.map_err(|error| mf("Finalize compressed prefix", error))?;
    drop(writer);
    active()?;
    let decoded = decode(target, 1)?;
    if decoded
        .first()
        .is_none_or(|frame| frame.size != size || frame.timestamp < 0)
    {
        return Err(io("MP4 prefix verification"));
    }
    Ok(end)
}
impl Drop for Mp4 {
    fn drop(&mut self) {
        self.writer.take();
    }
}

struct Decoded {
    size: (u32, u32),
    timestamp: i64,
    bytes: Vec<u8>,
}
fn visible_pixels(
    media: &IMFMediaType,
    size: (u32, u32),
    bytes: Vec<u8>,
) -> HostResult<((u32, u32), Vec<u8>)> {
    let mut rect = (0, 0, size.0, size.1);
    // H.264 的编码缓冲区按宏块补齐；资产尺寸和像素以可见区域为准。
    for key in [MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_GEOMETRIC_APERTURE] {
        let mut data = [0u8; std::mem::size_of::<MFVideoArea>()];
        let mut length = 0;
        match unsafe { media.GetBlob(&key, &mut data, Some(&mut length)) } {
            Ok(()) => {
                if length as usize != data.len() {
                    return Err(io("display aperture length"));
                }
                let area = unsafe { ptr::read_unaligned(data.as_ptr().cast::<MFVideoArea>()) };
                if area.OffsetX.fract != 0
                    || area.OffsetY.fract != 0
                    || area.OffsetX.value < 0
                    || area.OffsetY.value < 0
                    || area.Area.cx <= 0
                    || area.Area.cy <= 0
                {
                    return Err(io("display aperture coordinates"));
                }
                rect = (
                    area.OffsetX.value as u32,
                    area.OffsetY.value as u32,
                    area.Area.cx as u32,
                    area.Area.cy as u32,
                );
                break;
            }
            Err(error) if error.code() == MF_E_ATTRIBUTENOTFOUND => {}
            Err(error) => return Err(mf("Read display aperture", error)),
        }
    }
    let (x, y, width, height) = rect;
    let stride = unsafe { media.GetUINT32(&MF_MT_DEFAULT_STRIDE) }.unwrap_or(size.0 * 4) as i32;
    let pitch = stride.unsigned_abs() as usize;
    if x + width > size.0
        || y + height > size.1
        || pitch < size.0 as usize * 4
        || bytes.len() < pitch * size.1 as usize
    {
        return Err(io("display aperture bounds"));
    }
    if rect == (0, 0, size.0, size.1) && stride > 0 && pitch == size.0 as usize * 4 {
        return Ok((size, bytes));
    }
    let mut visible = Vec::with_capacity(width as usize * height as usize * 4);
    for row in y..y + height {
        let row = if stride < 0 { size.1 - row - 1 } else { row };
        let start = row as usize * pitch + x as usize * 4;
        visible.extend_from_slice(&bytes[start..start + width as usize * 4]);
    }
    Ok(((width, height), visible))
}
fn read_pixels(
    reader: &IMFSourceReader,
    stream: u32,
    sample: &IMFSample,
) -> HostResult<((u32, u32), Vec<u8>)> {
    let media = unsafe { reader.GetCurrentMediaType(stream) }
        .map_err(|error| mf("Decoded media type", error))?;
    let size = unsafe { media.GetUINT64(&MF_MT_FRAME_SIZE) }
        .map_err(|error| mf("Decoded frame size", error))?;
    let buffer = unsafe { sample.ConvertToContiguousBuffer() }
        .map_err(|error| mf("Decoded buffer", error))?;
    let mut data = ptr::null_mut();
    let mut length = 0;
    unsafe { buffer.Lock(&mut data, None, Some(&mut length)) }
        .map_err(|error| mf("Lock decoded buffer", error))?;
    let bytes = if data.is_null() {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(data, length as usize) }.to_vec()
    };
    unsafe { buffer.Unlock() }.map_err(|error| mf("Unlock decoded buffer", error))?;
    if bytes.is_empty() {
        return Err(io("empty decoded frame"));
    }
    visible_pixels(&media, ((size >> 32) as u32, size as u32), bytes)
}
fn decode(path: &Path, limit: usize) -> HostResult<Vec<Decoded>> {
    let name = wide(path);
    let mut attributes = None;
    unsafe { MFCreateAttributes(&mut attributes, 1) }.map_err(io)?;
    let attributes = attributes.ok_or_else(|| io("decode attributes"))?;
    unsafe { attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1) }.map_err(io)?;
    let reader = unsafe { MFCreateSourceReaderFromURL(PCWSTR(name.as_ptr()), &attributes) }
        .map_err(|error| mf("Open MP4", error))?;
    let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let format = rgb_type()?;
    unsafe {
        reader
            .SetCurrentMediaType(stream, None, &format)
            .map_err(|error| mf("Set RGB32", error))?;
    }
    let mut output = Vec::new();
    while output.len() < limit {
        let mut flags = 0;
        let mut timestamp = 0;
        let mut sample = None;
        unsafe {
            reader.ReadSample(
                stream,
                0,
                None,
                Some(&mut flags),
                Some(&mut timestamp),
                Some(&mut sample),
            )
        }
        .map_err(|error| mf("Read video", error))?;
        if let Some(sample) = sample {
            let (size, bytes) = read_pixels(&reader, stream, &sample)?;
            output.push(Decoded {
                size,
                timestamp,
                bytes,
            });
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
    }
    Ok(output)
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
    let mut mapped_segments = Vec::with_capacity(segments.len());
    let mut acc_offset = 0u64;
    let mut prev_end = 0u64;
    for &(start_ms, end_ms) in segments {
        if end_ms <= start_ms || start_ms < prev_end {
            return Err(invalid());
        }
        let start_100ns = start_ms.saturating_mul(10_000);
        let end_100ns = end_ms.saturating_mul(10_000);
        mapped_segments.push((start_100ns, end_100ns, acc_offset));
        acc_offset = acc_offset.saturating_add(end_100ns - start_100ns);
        prev_end = end_ms;
    }
    let max_end_100ns = mapped_segments.last().unwrap().1;
    let _media = Media::new()?;
    let video_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let audio_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

    let video_reader = stream_reader(source, video_stream, Some(&rgb_type()?))?;
    let video_media = unsafe { video_reader.GetCurrentMediaType(video_stream) }.map_err(io)?;
    let fps = unsafe { video_media.GetUINT64(&MF_MT_FRAME_RATE) }
        .ok()
        .map(|packed| {
            let num = (packed >> 32) as u32;
            let den = (packed as u32).max(1);
            (num / den).max(1)
        })
        .unwrap_or(30);

    let audio_reader =
        stream_reader(source, audio_stream, Some(&audio_type(&MFAudioFormat_PCM)?)).ok();

    let map_ts = |ts: u64| -> Option<u64> {
        for &(start, end, offset) in &mapped_segments {
            if ts >= start && ts <= end {
                return Some(offset + (ts - start));
            }
        }
        None
    };

    type VideoFrame = ((u32, u32), Vec<u8>, u64, u64);
    let next_video = || -> HostResult<Option<VideoFrame>> {
        while let Some(raw_sample) = next_sample(&video_reader, video_stream, active)? {
            let ts = timestamp(&raw_sample)?;
            if ts > max_end_100ns {
                return Ok(None);
            }
            if let Some(out_ts) = map_ts(ts) {
                let dur = u64::try_from(unsafe { raw_sample.GetSampleDuration() }.unwrap_or(0))
                    .unwrap_or(0);
                let dur = if dur > 0 {
                    dur
                } else {
                    10_000_000 / u64::from(fps)
                };
                let (size, pixels) = read_pixels(&video_reader, video_stream, &raw_sample)?;
                return Ok(Some((size, pixels, out_ts, dur)));
            }
        }
        Ok(None)
    };
    let next_audio = || -> HostResult<Option<(IMFSample, u64)>> {
        let Some(reader) = &audio_reader else {
            return Ok(None);
        };
        while let Some(sample) = next_sample(reader, audio_stream, active)? {
            let ts = timestamp(&sample)?;
            if ts > max_end_100ns {
                return Ok(None);
            }
            if let Some(out_ts) = map_ts(ts) {
                return Ok(Some((sample, out_ts)));
            }
        }
        Ok(None)
    };

    let mut frame = next_video()?;
    let Some(((vis_w, vis_h), _, _, _)) = frame else {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "裁剪区间内没有可用的视频帧",
        ));
    };
    let width = vis_w.max(2) & !1;
    let height = vis_h.max(2) & !1;

    let name = wide(target);
    let writer = unsafe { MFCreateSinkWriterFromURL(PCWSTR(name.as_ptr()), None, None) }
        .map_err(|_| HostError::new("UNSUPPORTED_FEATURE", "Windows MP4 编码器不可用"))?;
    let output_video = video_type((width, height), fps, &MFVideoFormat_H264)?;
    let rate =
        (u64::from(width) * u64::from(height) * u64::from(fps) / 2).clamp(256000, 32000000) as u32;
    unsafe { output_video.SetUINT32(&MF_MT_AVG_BITRATE, rate) }.map_err(io)?;
    let video_target = unsafe { writer.AddStream(&output_video) }.map_err(io)?;
    let input_video = video_type((width, height), fps, &MFVideoFormat_RGB32)?;
    unsafe { input_video.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4) }.map_err(io)?;
    unsafe { writer.SetInputMediaType(video_target, &input_video, None) }
        .map_err(|error| mf("SetInputMediaType video", error))?;

    let audio_target = if audio_reader.is_some() {
        let stream = unsafe { writer.AddStream(&audio_type(&MFAudioFormat_AAC)?) }.map_err(io)?;
        unsafe { writer.SetInputMediaType(stream, &audio_type(&MFAudioFormat_PCM)?, None) }
            .map_err(|error| mf("SetInputMediaType audio", error))?;
        Some(stream)
    } else {
        None
    };

    unsafe { writer.BeginWriting() }.map_err(io)?;

    let mut sound = next_audio()?;
    let mut written_video = 0u64;

    loop {
        active()?;
        let write_audio = match (&frame, &sound) {
            (Some((_, _, vt, _)), Some((_, at))) => at <= vt,
            (None, Some(_)) => true,
            _ => false,
        };
        if write_audio {
            if let Some((sample, out_ts)) = sound.take() {
                unsafe { sample.SetSampleTime(out_ts as i64) }.map_err(io)?;
                unsafe { writer.WriteSample(audio_target.unwrap(), &sample) }.map_err(io)?;
                sound = next_audio()?;
            }
        } else if let Some(((fw, fh), pixels, out_ts, dur)) = frame.take() {
            if written_video > 0
                && written_video.is_multiple_of(15)
                && std::fs::metadata(target).map(|m| m.len()).unwrap_or(0)
                    >= crate::plugins::assets::ASSET_LIMIT
            {
                return Err(HostError::new(
                    "QUOTA_EXCEEDED",
                    "裁剪后的视频超过 128 MiB 资产上限",
                ));
            }
            let row_bytes = width as usize * 4;
            let src_row_bytes = fw as usize * 4;
            let mf_sample = sample(row_bytes * height as usize, out_ts, dur, |dst| {
                let copy_rows = (height as usize).min(fh as usize);
                let copy_cols = row_bytes.min(src_row_bytes);
                for r in 0..copy_rows {
                    let s_off = r * src_row_bytes;
                    let d_off = r * row_bytes;
                    dst[d_off..d_off + copy_cols]
                        .copy_from_slice(&pixels[s_off..s_off + copy_cols]);
                }
            })?;
            unsafe { writer.WriteSample(video_target, &mf_sample) }
                .map_err(|error| mf("WriteSample video", error))?;
            written_video += 1;
            frame = next_video()?;
        } else {
            break;
        }
    }

    if written_video == 0 {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "裁剪区间内没有可用的视频帧",
        ));
    }

    active()?;
    unsafe { writer.Finalize() }.map_err(|error| mf("Finalize trimmed MP4", error))?;
    drop(writer);
    if std::fs::metadata(target).map_err(io)?.len() > crate::plugins::assets::ASSET_LIMIT {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            "裁剪后的视频超过 128 MiB 资产上限",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mp4_visible_aperture_keeps_non_macroblock_dimensions_and_edges() {
        for size in [(66, 50), (1920, 1080)] {
            let path = std::env::temp_dir()
                .join(crate::plugins::id("sol-codec-aperture"))
                .with_extension("mp4");
            let _temporary = Temporary(path.clone());
            let target = Temporary(
                path.with_file_name(crate::plugins::id("sol-codec-aperture-prefix"))
                    .with_extension("mp4"),
            );
            let frame = RgbaImage::from_fn(size.0, size.1, |x, y| {
                let edge = x == 0 || y == 0 || x == size.0 - 1 || y == size.1 - 1;
                image::Rgba(if edge {
                    [255, 255, 255, 255]
                } else {
                    [0, 0, 0, 255]
                })
            });
            let mut encoder = Mp4::new(&path, size, 30, false).unwrap();
            for index in 0..2 {
                let start = index * 10_000_000 / 30;
                assert!(
                    encoder
                        .video(&frame, start, (index + 1) * 10_000_000 / 30 - start)
                        .unwrap()
                );
            }
            assert_eq!(encoder.finish(&path, &|| Ok(())).unwrap(), None);
            let _media = Media::new().unwrap();
            let check = |path: &Path, count: usize, phase: &str| {
                let frames = decode(path, 3).unwrap();
                assert_eq!(frames.len(), count);
                for frame in frames {
                    assert_eq!(frame.size, size);
                    assert_eq!(frame.bytes.len(), size.0 as usize * size.1 as usize * 4);
                    let pixel =
                        |x: u32, y: u32| &frame.bytes[((y * size.0 + x) * 4) as usize..][..3];
                    for (x, y) in [
                        (size.0 / 2, 0),
                        (size.0 / 2, size.1 - 1),
                        (0, size.1 / 2),
                        (size.0 - 1, size.1 / 2),
                    ] {
                        assert!(
                            pixel(x, y).iter().all(|value| *value > 200),
                            "{phase} edge {size:?} ({x},{y}) {:?}",
                            pixel(x, y)
                        );
                    }
                    for (x, y) in [(size.0 / 2, size.1 - 3), (size.0 - 3, size.1 / 2)] {
                        assert!(
                            pixel(x, y).iter().all(|value| *value < 48),
                            "{phase} interior {size:?} ({x},{y}) {:?}",
                            pixel(x, y)
                        );
                    }
                }
            };
            check(&path, 2, "source");
            prefix(&path, &target.0, size, 30, 1, false, &|| Ok(())).unwrap();
            check(&target.0, 1, "prefix");
        }
    }
    fn resources() -> (u64, usize) {
        use windows_sys::Win32::{
            Foundation::FILETIME,
            System::{
                ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
                Threading::{GetCurrentProcess, GetProcessTimes},
            },
        };
        let process = unsafe { GetCurrentProcess() };
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        assert_ne!(
            unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) },
            0
        );
        let ticks =
            |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
        let mut memory = PROCESS_MEMORY_COUNTERS::default();
        assert_ne!(
            unsafe {
                GetProcessMemoryInfo(
                    process,
                    &mut memory,
                    std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                )
            },
            0
        );
        (ticks(kernel) + ticks(user), memory.PeakWorkingSetSize)
    }
    #[test]
    #[ignore = "发布配置的手动编码性能验收，不作为 CI 时间阈值"]
    fn benchmark_mp4_1080p_encoding() {
        let path = std::env::temp_dir()
            .join(crate::plugins::id("sol-codec-benchmark"))
            .with_extension("mp4");
        let _temporary = Temporary(path.clone());
        let (cpu_before, peak_before) = resources();
        let started = std::time::Instant::now();
        let mut encoder = Mp4::new(&path, (1920, 1080), 30, false).unwrap();
        let opening_ms = started.elapsed().as_secs_f64() * 1000.;
        let mut image = RgbaImage::from_fn(1920, 1080, |x, y| {
            let grid = (x / 24 + y / 24) % 2 == 0;
            image::Rgba(if grid {
                [245, 246, 250, 255]
            } else {
                [28, 34, 48, 255]
            })
        });
        let mut times = Vec::new();
        let encoding = std::time::Instant::now();
        eprintln!("record-benchmark input=RGBA clone=false size=1920x1080 fps=30");
        for index in 0..120u64 {
            let x = index as u32 * 13 % 1800;
            for y in 100..900 {
                for offset in 0..120 {
                    image.put_pixel(x + offset, y, image::Rgba([30, 140, 240, 255]));
                }
            }
            let timestamp = index * 10_000_000 / 30;
            let duration = (index + 1) * 10_000_000 / 30 - timestamp;
            let write = std::time::Instant::now();
            assert!(
                encoder
                    .video(&image, timestamp, duration)
                    .unwrap_or_else(|error| panic!("benchmark frame {index}: {error:?}"))
            );
            times.push(write.elapsed().as_secs_f64() * 1000.);
        }
        let encoding_ms = encoding.elapsed().as_secs_f64() * 1000.;
        let sealing = std::time::Instant::now();
        assert_eq!(
            encoder
                .finish(&path, &|| Ok(()))
                .unwrap_or_else(|error| panic!("benchmark finish: {error:?}")),
            None
        );
        let sealing_ms = sealing.elapsed().as_secs_f64() * 1000.;
        let (cpu_after, peak_after) = resources();
        times.sort_by(f64::total_cmp);
        eprintln!(
            "record-benchmark profile={} frames=120 size=1920x1080 fps=30 open_ms={opening_ms:.2} encode_ms={encoding_ms:.2} seal_ms={sealing_ms:.2} write_p50_ms={:.2} write_p95_ms={:.2} write_max_ms={:.2} cpu_ms={:.2} peak_before_mib={:.2} peak_after_mib={:.2} bytes={}",
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            times[60],
            times[114],
            times[119],
            (cpu_after - cpu_before) as f64 / 10_000.,
            peak_before as f64 / 1048576.,
            peak_after as f64 / 1048576.,
            std::fs::metadata(&path).unwrap().len()
        );
    }
    #[test]
    #[ignore = "发布配置的真实 128 MiB 容量和封装性能验收"]
    fn benchmark_mp4_asset_limit_preserves_decodable_1080p_prefix() {
        let path = std::env::temp_dir()
            .join(crate::plugins::id("sol-codec-capacity-benchmark"))
            .with_extension("mp4");
        let _temporary = Temporary(path.clone());
        let source = Temporary(
            path.with_file_name(crate::plugins::id("sol-codec-capacity-source"))
                .with_extension("mp4"),
        );
        let (cpu_before, _) = resources();
        let size = (1920, 1080);
        let fps = 30u64;
        let mut encoder = Mp4::new(&path, size, fps as u32, false).unwrap();
        assert_eq!(encoder.byte_limit, 128 * 1024 * 1024);
        let mut image = RgbaImage::new(size.0, size.1);
        let mut noise = 0x12345678u32;
        let encoding = std::time::Instant::now();
        let mut writes = Vec::new();
        let mut stopped = false;
        for index in 0..3000u64 {
            // 每帧独立噪声让实际 H.264 文件达到生产预算；纯色标记用于核对帧顺序和方向。
            for pixel in image.as_mut().as_chunks_mut::<4>().0 {
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                *pixel = [noise as u8, (noise >> 8) as u8, (noise >> 16) as u8, 255];
            }
            let color = if index.is_multiple_of(2) {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            for y in 24..96 {
                for x in 24..96 {
                    image.put_pixel(x, y, image::Rgba(color));
                    image.put_pixel(
                        size.0 - x - 1,
                        size.1 - y - 1,
                        image::Rgba([0, 255, 0, 255]),
                    );
                }
            }
            let start = index * 10_000_000 / fps;
            let write = std::time::Instant::now();
            if !encoder
                .video(&image, start, (index + 1) * 10_000_000 / fps - start)
                .unwrap_or_else(|error| panic!("capacity frame {index}: {error:?}"))
            {
                stopped = true;
                break;
            }
            writes.push(write.elapsed().as_secs_f64() * 1000.);
            if index.is_multiple_of(100) {
                eprintln!(
                    "capacity-benchmark accepted={} bytes={}",
                    encoder.frames,
                    encoder.file_size().unwrap()
                );
            }
        }
        assert!(stopped, "实际文件未在测试帧数内触发生产容量停止");
        let accepted = encoder.frames;
        let before_bytes = encoder.file_size().unwrap();
        assert!(before_bytes >= encoder.byte_limit);
        let encoding_ms = encoding.elapsed().as_secs_f64() * 1000.;
        let sealing = std::time::Instant::now();
        let copied = std::cell::Cell::new(false);
        let end = encoder
            .finish(&path, &|| {
                if !copied.replace(true) {
                    std::fs::copy(&path, &source.0).map_err(io)?;
                }
                Ok(())
            })
            .unwrap()
            .unwrap();
        let sealing_ms = sealing.elapsed().as_secs_f64() * 1000.;
        let bytes = std::fs::metadata(&path).unwrap().len();
        assert!(bytes <= 128 * 1024 * 1024);
        assert!(end > 0 && end < accepted * 10_000_000 / fps);
        eprintln!(
            "capacity-benchmark sealed accepted={accepted} before_bytes={before_bytes} source_bytes={} bytes={bytes} retained_end={end} encode_ms={encoding_ms:.2} seal_ms={sealing_ms:.2}",
            std::fs::metadata(&source.0).unwrap().len()
        );
        let _media = Media::new().unwrap();
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let reader = stream_reader(&path, stream, Some(&rgb_type().unwrap())).unwrap();
        let original = stream_reader(&source.0, stream, Some(&rgb_type().unwrap())).unwrap();
        let decoding = std::time::Instant::now();
        let mut count = 0u64;
        let mut max_color_delta = 0u8;
        while let Some(sample) = next_sample(&reader, stream, &|| Ok(())).unwrap() {
            let timestamp = unsafe { sample.GetSampleTime() }.unwrap();
            assert!((timestamp - (count * 10_000_000 / fps) as i64).abs() <= 100);
            let (decoded_size, pixels) = read_pixels(&reader, stream, &sample).unwrap();
            let source_sample = next_sample(&original, stream, &|| Ok(())).unwrap().unwrap();
            let source_timestamp = unsafe { source_sample.GetSampleTime() }.unwrap();
            assert!((source_timestamp - timestamp).abs() <= 100);
            let (source_size, source_pixels) =
                read_pixels(&original, stream, &source_sample).unwrap();
            assert_eq!(source_size, size);
            assert_eq!(decoded_size, size);
            assert_eq!(pixels.len(), size.0 as usize * size.1 as usize * 4);
            assert!(
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(source_pixels.as_chunks::<4>().0)
                    .all(|(actual, source)| actual[..3] == source[..3]),
                "frame {count} RGB pixels differ from sealed source"
            );
            let top = &pixels[((60 * size.0 + 60) * 4) as usize..][..3];
            let bottom = &pixels[(((size.1 - 61) * size.0 + size.0 - 61) * 4) as usize..][..3];
            let source_top = &source_pixels[((60 * size.0 + 60) * 4) as usize..][..3];
            let source_bottom =
                &source_pixels[(((size.1 - 61) * size.0 + size.0 - 61) * 4) as usize..][..3];
            let expected = if count.is_multiple_of(2) {
                [0u8, 0, 255]
            } else {
                [255, 0, 0]
            };
            for (position, actual, reference, expected) in [
                ("top", top, source_top, expected),
                ("bottom", bottom, source_bottom, [0u8, 255, 0]),
            ] {
                let primary = expected.iter().position(|channel| *channel == 255).unwrap();
                assert!(
                    reference
                        .iter()
                        .enumerate()
                        .all(|(channel, value)| channel == primary
                            || reference[primary].saturating_sub(*value) > 64),
                    "source frame {count} {position}={reference:?}"
                );
                // 压缩样本复制后，解码 RGB 像素应与已封装源视频逐帧一致。
                let delta = actual
                    .iter()
                    .zip(reference)
                    .map(|(actual, reference)| actual.abs_diff(*reference))
                    .max()
                    .unwrap();
                assert!(
                    delta == 0,
                    "frame {count} {position}={actual:?}, source={reference:?}"
                );
                max_color_delta = max_color_delta.max(delta);
            }
            count += 1;
        }
        assert_eq!(end, count * 10_000_000 / fps);
        let decoding_ms = decoding.elapsed().as_secs_f64() * 1000.;
        let (cpu_after, peak) = resources();
        writes.sort_by(f64::total_cmp);
        eprintln!(
            "capacity-benchmark profile={} size=1920x1080 fps=30 accepted={accepted} retained={count} before_bytes={before_bytes} bytes={bytes} encode_ms={encoding_ms:.2} seal_ms={sealing_ms:.2} decode_ms={decoding_ms:.2} max_color_delta={max_color_delta} write_p50_ms={:.2} write_p95_ms={:.2} write_max_ms={:.2} cpu_ms={:.2} peak_mib={:.2}",
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            writes[writes.len() / 2],
            writes[writes.len() * 95 / 100],
            writes[writes.len() - 1],
            (cpu_after - cpu_before) as f64 / 10_000.,
            peak as f64 / 1048576.
        );
    }
    #[test]
    fn mp4_blends_alpha_over_black_and_keeps_submitted_frames_independent() {
        let path = std::env::temp_dir()
            .join(crate::plugins::id("sol-codec-alpha"))
            .with_extension("mp4");
        let _temporary = Temporary(path.clone());
        let mut image = RgbaImage::from_fn(64, 64, |x, y| {
            image::Rgba(match (x < 32, y < 32) {
                (true, true) => [255, 0, 0, 128],
                (false, true) => [0, 0, 255, 255],
                (true, false) => [0, 255, 0, 0],
                (false, false) => [255, 255, 0, 64],
            })
        });
        let mut encoder = Mp4::new(&path, (64, 64), 30, false).unwrap();
        assert!(encoder.video(&image, 0, 333333).unwrap());
        image.fill(255);
        assert!(encoder.video(&image, 333333, 333333).unwrap());
        encoder.finish(&path, &|| Ok(())).unwrap();
        let _media = Media::new().unwrap();
        let frames = decode(&path, 3).unwrap();
        assert_eq!(frames.len(), 2);
        for (x, y, expected) in [
            (16, 16, [0u8, 0, 128]),
            (48, 16, [255, 0, 0]),
            (16, 48, [0, 0, 0]),
            (48, 48, [0, 64, 64]),
        ] {
            let offset = (y * 64 + x) * 4;
            let actual = &frames[0].bytes[offset..offset + 3];
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(actual, expected)| actual.abs_diff(expected) < 12),
                "first frame ({x},{y})={actual:?}, expected={expected:?}"
            );
            assert!(
                frames[1].bytes[offset..offset + 3]
                    .iter()
                    .all(|value| *value > 240)
            );
        }
        assert_eq!(frames[0].timestamp, 0);
        assert_eq!(frames[1].timestamp, 333333);
    }
    fn capacity_source(path: &Path, audio: bool) -> Mp4 {
        let mut encoder = Mp4::new(path, (160, 96), 10, audio).unwrap();
        encoder.byte_limit = u64::MAX;
        for index in 0..90u64 {
            let frame = RgbaImage::from_fn(160, 96, |x, y| {
                let noise = ((u64::from(x) * 193 + u64::from(y) * 73 + index * 97) % 32) as u8;
                if y < 48 {
                    image::Rgba([255 - noise, noise, noise, 255])
                } else {
                    image::Rgba([noise, noise, 255 - noise, 255])
                }
            });
            assert!(encoder.video(&frame, index * 1_000_000, 1_000_000).unwrap());
            if audio {
                let samples: Vec<f32> = (0..4800)
                    .flat_map(|sample| {
                        let phase =
                            (index * 4800 + sample) as f32 * 440. * std::f32::consts::TAU / 48000.;
                        [phase.sin() * 0.2; 2]
                    })
                    .collect();
                encoder.audio(&samples, index * 1_000_000).unwrap();
            }
        }
        encoder
    }
    #[test]
    fn mp4_capacity_finalizes_a_decodable_prefix_with_aligned_audio() {
        let path = std::env::temp_dir()
            .join(crate::plugins::id("sol-codec-limit"))
            .with_extension("mp4");
        let _temporary = Temporary(path.clone());
        let mut encoder = capacity_source(&path, true);
        encoder.byte_limit = 16 * 1024;
        // 编码器文件达到预算时拒绝新帧，但保留已接收帧供封装与容量校准。
        assert!(
            !encoder
                .video(&RgbaImage::new(160, 96), 90_000_000, 1_000_000)
                .unwrap()
        );
        let end = encoder.finish(&path, &|| Ok(())).unwrap().unwrap();
        assert!((1_000_000..90_000_000).contains(&end));
        assert!(std::fs::metadata(&path).unwrap().len() <= 16 * 1024);
        let _media = Media::new().unwrap();
        let frames = decode(&path, 91).unwrap();
        assert_eq!(frames.len() as u64, end / 1_000_000);
        for (index, frame) in frames.iter().enumerate() {
            assert_eq!(frame.timestamp, index as i64 * 1_000_000);
            let top = &frame.bytes[(24 * 160 + 80) * 4..][..3];
            let bottom = &frame.bytes[(72 * 160 + 80) * 4..][..3];
            assert!(top[2] > 200 && top[0] < 64, "top={top:?}");
            assert!(bottom[0] > 200 && bottom[2] < 64, "bottom={bottom:?}");
        }
        let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let reader = stream_reader(
            &path,
            stream,
            Some(&audio_type(&MFAudioFormat_PCM).unwrap()),
        )
        .unwrap();
        let mut audio_end = 0;
        let mut energy = 0f64;
        while let Some(sample) = next_sample(&reader, stream, &|| Ok(())).unwrap() {
            let timestamp = unsafe { sample.GetSampleTime() }.unwrap();
            let duration = unsafe { sample.GetSampleDuration() }.unwrap();
            assert!(timestamp >= 0 && duration > 0);
            audio_end = timestamp + duration;
            let buffer = unsafe { sample.ConvertToContiguousBuffer() }.unwrap();
            let mut data = ptr::null_mut();
            let mut length = 0;
            unsafe { buffer.Lock(&mut data, None, Some(&mut length)) }.unwrap();
            for bytes in unsafe { std::slice::from_raw_parts(data, length as usize) }
                .as_chunks::<2>()
                .0
            {
                energy += f64::from(i16::from_le_bytes(*bytes)).powi(2);
            }
            unsafe { buffer.Unlock() }.unwrap();
        }
        assert!(energy > 1_000_000., "trimmed AAC retained the waveform");
        assert!(
            (audio_end - end as i64).abs() < 500_000,
            "audio={audio_end}, video={end}"
        );
    }
    #[test]
    fn mp4_unusable_capacity_and_cancel_do_not_replace_the_sealed_source() {
        let path = std::env::temp_dir()
            .join(crate::plugins::id("sol-codec-limit"))
            .with_extension("mp4");
        let _temporary = Temporary(path.clone());
        let mut encoder = capacity_source(&path, false);
        encoder.byte_limit = 1;
        assert_eq!(
            encoder.finish(&path, &|| Ok(())).unwrap_err().code,
            "QUOTA_EXCEEDED"
        );
        let _media = Media::new().unwrap();
        assert_eq!(decode(&path, 91).unwrap().len(), 90);
        let original = std::fs::read(&path).unwrap();
        let target = Temporary(
            path.with_file_name(crate::plugins::id(".record"))
                .with_extension("mp4"),
        );
        let first_end = prefix(&path, &target.0, (160, 96), 10, 45, false, &|| Ok(())).unwrap();
        assert!((1_000_000..=45_000_000).contains(&first_end));
        assert_eq!(
            decode(&target.0, 91).unwrap().len() as u64,
            first_end / 1_000_000
        );
        let reads = std::cell::Cell::new(0);
        assert_eq!(
            prefix(&path, &target.0, (160, 96), 10, 45, false, &|| {
                reads.set(reads.get() + 1);
                if reads.get() > 7 {
                    Err(HostError::new("CANCELLED", "cancelled"))
                } else {
                    Ok(())
                }
            })
            .unwrap_err()
            .code,
            "CANCELLED"
        );
        assert_eq!(std::fs::read(&path).unwrap(), original);
        // 后续尝试覆盖已封装或中途取消的候选，不遗留上一轮的帧。
        let end = prefix(&path, &target.0, (160, 96), 10, 10, false, &|| Ok(())).unwrap();
        assert!((1_000_000..=10_000_000).contains(&end));
        assert_eq!(decode(&target.0, 91).unwrap().len() as u64, end / 1_000_000);
    }
    #[test]
    fn native_h264_mp4_encodes_then_decodes_real_color_frames_and_audio() {
        let path = std::env::temp_dir()
            .join(crate::plugins::id("sol-codec"))
            .with_extension("mp4");
        let result = std::panic::catch_unwind(|| {
            let _media = Media::new().unwrap();
            let mut encoder = Mp4::new(&path, (64, 48), 5, true).unwrap();
            for (index, color) in [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]]
                .into_iter()
                .enumerate()
            {
                encoder
                    .video(
                        &RgbaImage::from_pixel(64, 48, image::Rgba(color)),
                        index as u64 * 2_000_000,
                        2_000_000,
                    )
                    .unwrap();
                let samples: Vec<f32> = (0..9600)
                    .flat_map(|sample| {
                        let time = (sample + index * 9600) as f32 / 48000.;
                        let value = (time * 440. * std::f32::consts::TAU).sin() * 0.2;
                        [value, value]
                    })
                    .collect();
                encoder.audio(&samples, index as u64 * 2_000_000).unwrap();
            }
            encoder.finish(&path, &|| Ok(())).unwrap();
            let frames = decode(&path, 4).unwrap();
            assert_eq!(frames.len(), 3);
            for (index, frame) in frames.iter().enumerate() {
                assert_eq!(frame.size, (64, 48));
                assert!((frame.timestamp - index as i64 * 2_000_000).abs() < 10000);
                let center = &frame.bytes[(24 * 64 + 32) * 4..(24 * 64 + 32) * 4 + 3];
                assert!(center[2 - index] > 240, "decoded center: {center:?}");
            }
            let name = wide(&path);
            let reader =
                unsafe { MFCreateSourceReaderFromURL(PCWSTR(name.as_ptr()), None) }.unwrap();
            let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
            let encoded = unsafe { reader.GetNativeMediaType(stream, 0) }.unwrap();
            assert_eq!(
                unsafe { encoded.GetGUID(&MF_MT_SUBTYPE) }.unwrap(),
                MFAudioFormat_AAC
            );
            unsafe {
                reader.SetCurrentMediaType(stream, None, &audio_type(&MFAudioFormat_PCM).unwrap())
            }
            .unwrap();
            let mut decoded_samples = Vec::new();
            loop {
                let mut flags = 0;
                let mut sample = None;
                unsafe {
                    reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))
                }
                .unwrap();
                if let Some(sample) = sample {
                    let buffer = unsafe { sample.ConvertToContiguousBuffer() }.unwrap();
                    let mut data = ptr::null_mut();
                    let mut length = 0;
                    unsafe { buffer.Lock(&mut data, None, Some(&mut length)) }.unwrap();
                    let bytes = unsafe { std::slice::from_raw_parts(data, length as usize) };
                    decoded_samples.extend(
                        bytes
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|bytes| i16::from_le_bytes(*bytes)),
                    );
                    unsafe { buffer.Unlock() }.unwrap();
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
            }
            assert!(
                decoded_samples.len() >= 48000,
                "AAC 解码必须返回真实 PCM 样本"
            );
            let energy = decoded_samples
                .iter()
                .map(|sample| f64::from(*sample).powi(2))
                .sum::<f64>()
                / decoded_samples.len() as f64;
            assert!(energy.sqrt() > 3000., "AAC 不能将输入波形编码为静音");
        });
        let _ = std::fs::remove_file(path);
        if let Err(error) = result {
            std::panic::resume_unwind(error);
        }
    }
}

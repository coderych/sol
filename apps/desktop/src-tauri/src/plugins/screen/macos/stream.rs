use super::kit::{SCStream, SCStreamDelegate, SCStreamOutput, SCStreamOutputType, frame_key};
use super::{Pending, Rect, Source, content, io, permission, timeout, unavailable};
use crate::error::{HostError, HostResult};
use crate::plugins::screen::pixels;
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use image::RgbaImage;
use objc2::{
    AllocAnyThread, DefinedClass, define_class, msg_send, rc::Retained, runtime::ProtocolObject,
};
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{CMClock, CMSampleBuffer, CMTime, CMTimeFlags};
use objc2_core_video::*;
use objc2_foundation::{NSError, NSObject, NSObjectProtocol};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

type Frame = (RgbaImage, u64);
#[derive(Default)]
struct Frames {
    latest: Mutex<Option<Frame>>,
    error: Mutex<Option<HostError>>,
    stopped: AtomicBool,
}
impl Frames {
    fn put(&self, frame: Frame) {
        let mut latest = self
            .latest
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !self.stopped.load(Ordering::Acquire) {
            *latest = Some(frame);
        }
    }
    fn fail(&self, error: HostError) {
        let mut current = self.error.lock().unwrap_or_else(|error| error.into_inner());
        if current.is_none() {
            *current = Some(error);
        }
    }
}
struct OutputState {
    frames: Arc<Frames>,
    rect: Rect,
    scale: f64,
}
define_class!(
    #[unsafe(super(NSObject))]
    #[ivars = OutputState]
    struct SolScreenStreamOutput;

    unsafe impl NSObjectProtocol for SolScreenStreamOutput {}

    unsafe impl SCStreamOutput for SolScreenStreamOutput {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn sample(&self, _: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            let state = self.ivars();
            if kind != SCStreamOutputType::Screen || state.frames.stopped.load(Ordering::Acquire) {
                return;
            }
            match frame(sample, state.rect, state.scale) {
                Ok(Some(frame)) => {
                    state.frames.put(frame);
                }
                Ok(None) => {}
                Err(error) => state.frames.fail(error),
            }
        }
    }
    unsafe impl SCStreamDelegate for SolScreenStreamOutput {
        #[unsafe(method(stream:didStopWithError:))]
        fn failed(&self, _: &SCStream, _: &NSError) {
            if !self.ivars().frames.stopped.load(Ordering::Acquire) {
                self.ivars()
                    .frames
                    .fail(permission().err().unwrap_or_else(io));
            }
        }
        #[unsafe(method(streamDidBecomeInactive:))]
        fn inactive(&self, _: &SCStream) {
            if !self.ivars().frames.stopped.load(Ordering::Acquire) {
                self.ivars().frames.fail(unavailable());
            }
        }
    }
);
impl SolScreenStreamOutput {
    fn new(state: OutputState) -> Retained<Self> {
        let this = Self::alloc().set_ivars(state);
        unsafe { msg_send![super(this), init] }
    }
}

fn timestamp(time: CMTime) -> HostResult<u64> {
    if time.value < 0
        || time.timescale <= 0
        || time.epoch != 0
        || !time.flags.contains(CMTimeFlags::Valid)
        || time.flags.intersects(CMTimeFlags::ImpliedValueFlagsMask)
    {
        return Err(HostError::new("PROVIDER_ERROR", "原生视频帧时间戳无效"));
    }
    u64::try_from(i128::from(time.value) * 10_000_000 / i128::from(time.timescale))
        .map_err(|_| io())
}
pub(in crate::plugins) fn now() -> HostResult<u64> {
    timestamp(unsafe { CMClock::host_time_clock().time() })
}
fn number(
    dictionary: &CFDictionary<CFString, CFType>,
    key: &str,
) -> HostResult<CFRetained<CFNumber>> {
    dictionary
        .get(&CFString::from_str(key))
        .ok_or_else(io)?
        .downcast()
        .map_err(|_| io())
}
fn frame(sample: &CMSampleBuffer, rect: Rect, scale: f64) -> HostResult<Option<Frame>> {
    if !unsafe { sample.data_is_ready() } {
        return Ok(None);
    }
    let attachments = unsafe { sample.sample_attachments_array(false) }.ok_or_else(io)?;
    let attachments = unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(attachments) };
    let dictionary = attachments
        .get(0)
        .ok_or_else(io)?
        .downcast::<CFDictionary>()
        .map_err(|_| io())?;
    let dictionary =
        unsafe { CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(dictionary) };
    let status = number(
        &dictionary,
        &frame_key(c"SCStreamFrameInfoStatus")?.to_string(),
    )?
    .as_i64()
    .ok_or_else(io)?;
    if status == 1 || status == 4 {
        return Ok(None);
    }
    if status != 0 {
        return Err(unavailable());
    }
    for (key, expected) in [
        (frame_key(c"SCStreamFrameInfoScaleFactor")?, scale),
        (frame_key(c"SCStreamFrameInfoContentScale")?, 1.0),
    ] {
        let actual = number(&dictionary, &key.to_string())?
            .as_f64()
            .ok_or_else(io)?;
        if !actual.is_finite() || (actual - expected).abs() > 0.001 {
            return Err(unavailable());
        }
    }
    let image = unsafe { sample.image_buffer() }.ok_or_else(io)?;
    // CMSampleBufferGetImageBuffer is a CVPixelBuffer for ScreenCaptureKit screen samples.
    let image = unsafe { CFRetained::cast_unchecked::<CVPixelBuffer>(image) };
    if CVPixelBufferGetWidth(&image) != rect.width as usize
        || CVPixelBufferGetHeight(&image) != rect.height as usize
        || CVPixelBufferGetPixelFormatType(&image) != u32::from_be_bytes(*b"BGRA")
        || CVPixelBufferIsPlanar(&image)
    {
        return Err(HostError::new(
            "PROVIDER_ERROR",
            "原生视频帧尺寸或格式发生变化",
        ));
    }
    let stride = CVPixelBufferGetBytesPerRow(&image);
    let length = stride
        .checked_mul(rect.height as usize)
        .filter(|length| *length <= 256 * 1024 * 1024)
        .ok_or_else(io)?;
    if unsafe { CVPixelBufferLockBaseAddress(&image, CVPixelBufferLockFlags::ReadOnly) } != 0 {
        return Err(io());
    }
    struct Lock<'a>(&'a CVPixelBuffer);
    impl Drop for Lock<'_> {
        fn drop(&mut self) {
            unsafe {
                CVPixelBufferUnlockBaseAddress(self.0, CVPixelBufferLockFlags::ReadOnly);
            }
        }
    }
    let _lock = Lock(&image);
    let base = std::ptr::NonNull::new(CVPixelBufferGetBaseAddress(&image)).ok_or_else(io)?;
    let bytes = unsafe { std::slice::from_raw_parts(base.as_ptr().cast::<u8>(), length) };
    let image = pixels::decode(
        bytes,
        (rect.width, rect.height),
        pixels::Format {
            bytes_per_pixel: 4,
            stride,
            little_endian: true,
            masks: [0xff0000, 0xff00, 0xff, 0xff000000],
        },
    )?;
    Ok(Some((
        image,
        timestamp(unsafe { sample.presentation_time_stamp() })?,
    )))
}

struct Native {
    stream: Retained<SCStream>,
    output: Retained<SolScreenStreamOutput>,
    queue: DispatchRetained<DispatchQueue>,
    frames: Arc<Frames>,
}
// Transfer the newly started stream once to its owner worker. All control calls are serialized there;
// the private serial dispatch queue only accesses immutable configuration and locked Rust frame state.
unsafe impl Send for Native {}
impl Native {
    fn stop(&self) -> mpsc::Receiver<HostResult<()>> {
        self.frames.stopped.store(true, Ordering::Release);
        self.frames
            .latest
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        let stream = self.stream.clone();
        let output = self.output.clone();
        let queue = self.queue.clone();
        let (sender, receiver) = mpsc::channel();
        // Keep callback objects alive until native stop finishes, including late-start cancellation.
        let stopped = RcBlock::new(move |error: *mut NSError| {
            let removed = unsafe {
                stream.removeStreamOutput_type_error(
                    ProtocolObject::from_ref(&*output),
                    SCStreamOutputType::Screen,
                )
            };
            let _ = &queue;
            let result = if error.is_null() && removed.is_ok() {
                Ok(())
            } else {
                Err(HostError::new("IO_ERROR", "原生录制流停止失败"))
            };
            let _ = sender.send(result);
        });
        unsafe {
            self.stream.stopCaptureWithCompletionHandler(Some(&stopped));
        }
        receiver
    }
}
impl Drop for Native {
    fn drop(&mut self) {
        if !self.frames.stopped.load(Ordering::Acquire) {
            let _ = self.stop();
        }
    }
}
pub(in crate::plugins) struct Stream<'a> {
    source: &'a Source,
    native: Option<Native>,
    last_timestamp: Option<u64>,
    last_verified: Option<Instant>,
}
impl Drop for Stream<'_> {
    fn drop(&mut self) {
        if let Some(native) = self.native.take() {
            let _ = native.stop();
        }
    }
}
impl<'a> Stream<'a> {
    pub(super) fn new(source: &'a Source, rect: Rect, cursor: bool, fps: u32) -> HostResult<Self> {
        Self::new_until(
            source,
            rect,
            cursor,
            fps,
            Instant::now() + Duration::from_secs(3),
            || Ok(()),
        )
    }
    pub(super) fn new_until(
        source: &'a Source,
        rect: Rect,
        cursor: bool,
        fps: u32,
        deadline: Instant,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<Self> {
        rect.contained(source.bounds)?;
        rect.pixels()?;
        if !(1..=60).contains(&fps) {
            return Err(HostError::new("INVALID_ARGUMENT", "录制帧率无效"));
        }
        permission()?;
        active()?;
        let pending = Pending::new(deadline);
        let callback_pending = pending.clone();
        let source_snapshot = source.clone();
        let (sender, receiver) = mpsc::channel();
        content(move |content| {
            let result = (|| {
                callback_pending.check()?;
                let filter = source_snapshot.filter(content?)?;
                let configuration = source_snapshot.configuration(rect, cursor);
                unsafe {
                    configuration.setQueueDepth(2);
                    configuration.setMinimumFrameInterval(CMTime::new(1, fps as i32));
                }
                let frames = Arc::new(Frames::default());
                let output = SolScreenStreamOutput::new(OutputState {
                    frames: frames.clone(),
                    rect,
                    scale: source_snapshot.scale_factor,
                });
                let queue = DispatchQueue::new("sol-screen-frames", None);
                let stream = unsafe {
                    SCStream::initWithFilter_configuration_delegate(
                        SCStream::alloc(),
                        &filter,
                        &configuration,
                        Some(ProtocolObject::from_ref(&*output)),
                    )
                };
                unsafe {
                    stream.addStreamOutput_type_sampleHandlerQueue_error(
                        ProtocolObject::from_ref(&*output),
                        SCStreamOutputType::Screen,
                        Some(&queue),
                    )
                }
                .map_err(|_| io())?;
                let native = Native {
                    stream,
                    output,
                    queue,
                    frames,
                };
                let start_stream = native.stream.clone();
                let native = Mutex::new(Some(native));
                let ready_sender = sender.clone();
                let ready_pending = callback_pending.clone();
                let started = RcBlock::new(move |error: *mut NSError| {
                    let Some(native) = native
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .take()
                    else {
                        return;
                    };
                    let result = ready_pending.check().and_then(|_| {
                        if error.is_null() {
                            Ok(())
                        } else {
                            Err(permission().err().unwrap_or_else(io))
                        }
                    });
                    match result {
                        Ok(()) => {
                            if let Err(mpsc::SendError(Ok(native))) = ready_sender.send(Ok(native))
                            {
                                let _ = native.stop();
                            }
                        }
                        Err(error) => {
                            let _ = native.stop();
                            let _ = ready_sender.send(Err(error));
                        }
                    }
                });
                unsafe {
                    start_stream.startCaptureWithCompletionHandler(Some(&started));
                }
                Ok(())
            })();
            match result {
                Ok(()) => {}
                Err(error) => {
                    let _ = sender.send(Err(error));
                }
            }
        });
        let native = pending.wait(receiver, active)?;
        Ok(Self {
            source,
            native: Some(native),
            last_timestamp: None,
            last_verified: None,
        })
    }
    pub fn next(
        &mut self,
        deadline: Instant,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<Option<Frame>> {
        let native = self.native.as_ref().ok_or_else(unavailable)?;
        active()?;
        if Instant::now() >= deadline {
            return Err(timeout());
        }
        if let Some(error) = native
            .frames
            .error
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            return Err(error);
        }
        let frame = native
            .frames
            .latest
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        let Some((image, timestamp)) = frame else {
            return Ok(None);
        };
        if self
            .last_timestamp
            .is_some_and(|previous| timestamp < previous)
            || timestamp > now()?.saturating_add(100_000)
        {
            return Err(HostError::new(
                "PROVIDER_ERROR",
                "原生视频帧时间戳倒退或超前",
            ));
        }
        if self
            .last_verified
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
        {
            self.source.verify_until(deadline, &active)?;
            self.last_verified = Some(Instant::now());
        }
        active()?;
        self.last_timestamp = Some(timestamp);
        Ok(Some((image, timestamp)))
    }
    pub fn stop(mut self, active: impl Fn() -> HostResult<()>) -> HostResult<()> {
        let native = self.native.take().ok_or_else(unavailable)?;
        let receiver = native.stop();
        Pending::new(Instant::now() + Duration::from_secs(3)).wait(receiver, active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_time_conversion_rejects_nonfinite_negative_and_different_epoch_values() {
        let valid = CMTime {
            value: 1,
            timescale: 60,
            flags: CMTimeFlags::Valid,
            epoch: 0,
        };
        assert_eq!(timestamp(valid).unwrap(), 166_666);
        for time in [
            CMTime { value: -1, ..valid },
            CMTime {
                timescale: 0,
                ..valid
            },
            CMTime { epoch: 1, ..valid },
            CMTime {
                flags: CMTimeFlags::Valid | CMTimeFlags::PositiveInfinity,
                ..valid
            },
            CMTime {
                flags: CMTimeFlags::empty(),
                ..valid
            },
        ] {
            assert!(timestamp(time).is_err());
        }
    }
    #[test]
    fn latest_frame_replaces_backlog_and_stopped_callback_cannot_repopulate_it() {
        let frames = Frames::default();
        frames.put((RgbaImage::new(2, 2), 1));
        frames.put((RgbaImage::new(2, 2), 2));
        assert_eq!(frames.latest.lock().unwrap().as_ref().unwrap().1, 2);
        frames.stopped.store(true, Ordering::Release);
        frames.latest.lock().unwrap().take();
        frames.put((RgbaImage::new(2, 2), 3));
        assert!(frames.latest.lock().unwrap().is_none());
    }
}

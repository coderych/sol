use super::native::audio::decode;
use crate::error::{HostError, HostResult};
use crate::plugins::screen::{
    at_least,
    kit::{self, *},
};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{
    AllocAnyThread, DefinedClass, define_class, msg_send, rc::Retained, runtime::ProtocolObject,
};
use objc2_av_foundation::*;
use objc2_core_graphics::CGPreflightScreenCaptureAccess;
use objc2_core_media::{CMClock, CMSampleBuffer, CMSyncConvertTime, CMTime, CMTimeFlags};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol, NSString};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

pub const SYSTEM_ID: &str = "macos-system-output";
pub use super::mix::{Packet, Track as Kind};
fn io() -> HostError {
    HostError::new("IO_ERROR", "macOS 音源采集失败")
}
fn unavailable() -> HostError {
    HostError::new("TARGET_UNAVAILABLE", "音源已断开或不可用")
}
fn media() -> HostResult<&'static NSString> {
    unsafe { AVMediaTypeAudio }.ok_or_else(io)
}
fn receive<T>(receiver: mpsc::Receiver<HostResult<T>>, deadline: Instant) -> HostResult<T> {
    receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| HostError::new("TIMEOUT", "原生音源准备或停止超时"))?
}
pub(in crate::plugins) fn microphone_permission(prompt: bool) -> HostResult<()> {
    let media = media()?;
    let mut status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(media) };
    if prompt && status == AVAuthorizationStatus::NotDetermined {
        let (sender, receiver) = mpsc::channel();
        let granted = RcBlock::new(move |allowed: objc2::runtime::Bool| {
            let _ = sender.send(Ok(allowed.as_bool()));
        });
        unsafe {
            AVCaptureDevice::requestAccessForMediaType_completionHandler(media, &granted);
        }
        if receive(receiver, Instant::now() + Duration::from_secs(30))? {
            status = AVAuthorizationStatus::Authorized;
        }
    }
    if status != AVAuthorizationStatus::Authorized {
        if status == AVAuthorizationStatus::NotDetermined {
            return Err(HostError::new(
                "OS_PERMISSION_DENIED",
                "请先暂停，或在开始录制时启用麦克风，以申请系统权限",
            ));
        }
        return Err(HostError::new(
            "OS_PERMISSION_DENIED",
            "请在系统隐私设置中允许 Sol 使用麦克风",
        ));
    }
    Ok(())
}
pub fn microphones() -> HostResult<Vec<(String, String)>> {
    #[allow(deprecated)]
    let types = unsafe {
        [
            AVCaptureDeviceTypeBuiltInMicrophone,
            AVCaptureDeviceTypeExternalUnknown,
        ]
    };
    let discovery = unsafe {
        AVCaptureDeviceDiscoverySession::discoverySessionWithDeviceTypes_mediaType_position(
            &NSArray::from_slice(&types),
            Some(media()?),
            AVCaptureDevicePosition::Unspecified,
        )
    };
    Ok(unsafe { discovery.devices() }
        .into_iter()
        .filter(|device| unsafe { device.isConnected() && !device.isSuspended() })
        .map(|device| unsafe {
            (
                device.uniqueID().to_string(),
                device.localizedName().to_string(),
            )
        })
        .collect())
}
fn timestamp(value: CMTime) -> HostResult<u64> {
    if value.value < 0
        || value.timescale <= 0
        || value.epoch != 0
        || !value.flags.contains(CMTimeFlags::Valid)
        || value.flags.intersects(CMTimeFlags::ImpliedValueFlagsMask)
    {
        return Err(HostError::new("PROVIDER_ERROR", "音源时间戳无效"));
    }
    u64::try_from(i128::from(value.value) * 10_000_000 / i128::from(value.timescale))
        .map_err(|_| io())
}
#[derive(Default)]
struct State {
    packets: VecDeque<Packet>,
    frames: usize,
    end: Option<u64>,
    error: Option<HostError>,
    stopped: bool,
}
impl State {
    fn sample(&mut self, sample: &CMSampleBuffer, time: CMTime) {
        if self.stopped || self.error.is_some() {
            return;
        }
        let result = (|| {
            let samples = decode(sample)?;
            let timestamp = timestamp(time)?;
            self.push(samples, timestamp, super::super::screen::now()?)
        })();
        if let Err(error) = result {
            self.error = Some(error);
        }
    }
    fn push(&mut self, samples: Vec<f32>, timestamp: u64, current: u64) -> HostResult<()> {
        if self.stopped || self.error.is_some() {
            return Ok(());
        }
        if timestamp > current.saturating_add(100_000) {
            return Err(HostError::new("PROVIDER_ERROR", "音源时间戳超前"));
        }
        let frames = samples.len() / 2;
        if self.frames + frames > 48000 {
            return Err(HostError::new("QUOTA_EXCEEDED", "音频采集积压超过一秒"));
        }
        let end = timestamp
            .checked_add(frames as u64 * 10_000_000 / 48000)
            .ok_or_else(io)?;
        let discontinuity = self.end.is_some_and(|end| timestamp.abs_diff(end) > 20_000);
        self.end = Some(end);
        self.frames += frames;
        self.packets.push_back(Packet {
            samples,
            timestamp,
            discontinuity,
        });
        Ok(())
    }
}
struct OutputState {
    state: Arc<Mutex<State>>,
    session: Option<Retained<AVCaptureSession>>,
}
define_class!(
    #[unsafe(super(NSObject))]
    #[ivars = OutputState]
    struct SolAudioOutput;
    unsafe impl NSObjectProtocol for SolAudioOutput {}
    unsafe impl SCStreamOutput for SolAudioOutput {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn system_sample(&self, _: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind == SCStreamOutputType::Audio {
                self.ivars()
                    .state
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .sample(sample, unsafe { sample.presentation_time_stamp() });
            }
        }
    }
    unsafe impl SCStreamDelegate for SolAudioOutput {
        #[unsafe(method(stream:didStopWithError:))]
        fn failed(&self, _: &SCStream, _: &NSError) {
            let mut state = self
                .ivars()
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if !state.stopped && state.error.is_none() {
                state.error = Some(unavailable());
            }
        }
    }
);
impl SolAudioOutput {
    fn new(state: OutputState) -> Retained<Self> {
        let this = Self::alloc().set_ivars(state);
        unsafe { msg_send![super(this), init] }
    }
}
define_class!(
    #[unsafe(super(NSObject))]
    #[ivars = OutputState]
    struct SolMicrophoneOutput;
    unsafe impl NSObjectProtocol for SolMicrophoneOutput {}
    unsafe impl AVCaptureAudioDataOutputSampleBufferDelegate for SolMicrophoneOutput {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn microphone_sample(
            &self,
            _: &AVCaptureOutput,
            sample: &CMSampleBuffer,
            _: &AVCaptureConnection,
        ) {
            let mut state = self
                .ivars()
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if state.stopped {
                return;
            }
            let clock = self.ivars().session.as_ref().and_then(|session| unsafe {
                if at_least(12, 3) {
                    session.synchronizationClock()
                } else {
                    #[allow(deprecated)]
                    session.masterClock()
                }
            });
            if let Some(clock) = clock {
                let time = unsafe {
                    CMSyncConvertTime(
                        sample.presentation_time_stamp(),
                        &clock,
                        &CMClock::host_time_clock(),
                    )
                };
                state.sample(sample, time);
            } else if state.error.is_none() {
                state.error = Some(HostError::new("PROVIDER_ERROR", "麦克风同步时钟不可用"));
            }
        }
    }
);
impl SolMicrophoneOutput {
    fn new(state: OutputState) -> Retained<Self> {
        let this = Self::alloc().set_ivars(state);
        unsafe { msg_send![super(this), init] }
    }
}

struct System {
    stream: Retained<SCStream>,
    output: Retained<SolAudioOutput>,
    queue: DispatchRetained<DispatchQueue>,
    state: Arc<Mutex<State>>,
}
// A newly started stream transfers once from its native callback to the worker. Native controls
// remain serialized on that worker; the private serial queue accesses only locked Rust state.
unsafe impl Send for System {}
impl System {
    fn stop(&self) -> mpsc::Receiver<HostResult<()>> {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .stopped = true;
        let stream = self.stream.clone();
        let output = self.output.clone();
        let queue = self.queue.clone();
        let (sender, receiver) = mpsc::channel();
        let complete = RcBlock::new(move |error: *mut NSError| {
            let removed = unsafe {
                stream.removeStreamOutput_type_error(
                    ProtocolObject::from_ref(&*output),
                    SCStreamOutputType::Audio,
                )
            };
            let _ = &queue;
            let _ = sender.send(if error.is_null() && removed.is_ok() {
                Ok(())
            } else {
                Err(io())
            });
        });
        unsafe {
            self.stream
                .stopCaptureWithCompletionHandler(Some(&complete));
        }
        receiver
    }
}
impl Drop for System {
    fn drop(&mut self) {
        let stopped = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .stopped;
        if !stopped {
            let _ = self.stop();
        }
    }
}
struct Microphone {
    session: Retained<AVCaptureSession>,
    output: Retained<AVCaptureAudioDataOutput>,
    device: Retained<AVCaptureDevice>,
    _delegate: Retained<SolMicrophoneOutput>,
    _queue: DispatchRetained<DispatchQueue>,
    state: Arc<Mutex<State>>,
}
impl Drop for Microphone {
    fn drop(&mut self) {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .stopped = true;
        unsafe {
            self.output.setSampleBufferDelegate_queue(None, None);
            self.session.stopRunning();
        }
    }
}
enum Backend {
    System(System),
    Microphone(Microphone),
}
pub struct Capture {
    backend: Backend,
    state: Arc<Mutex<State>>,
}
impl Capture {
    pub fn new(kind: Kind, id: Option<&str>) -> HostResult<Self> {
        if id.is_some_and(|id| id.is_empty() || id.len() > 1024 || id.contains('\0')) {
            return Err(HostError::new("INVALID_ARGUMENT", "音源设备 ID 无效"));
        }
        let state = Arc::new(Mutex::new(State::default()));
        let backend = match kind {
            Kind::System => {
                if !at_least(13, 0) {
                    return Err(HostError::new(
                        "UNSUPPORTED_FEATURE",
                        "系统音采集需要 macOS 13 或更新版本",
                    ));
                }
                kit::load()?;
                if id.is_some_and(|id| id != SYSTEM_ID) {
                    return Err(unavailable());
                }
                if !CGPreflightScreenCaptureAccess() {
                    return Err(HostError::new(
                        "OS_PERMISSION_DENIED",
                        "系统音采集需要屏幕录制权限",
                    ));
                }
                let deadline = Instant::now() + Duration::from_secs(3);
                let shared = state.clone();
                let (sender, receiver) = mpsc::channel();
                let content = RcBlock::new(
                    move |content: *mut SCShareableContent, error: *mut NSError| {
                        let result = (|| {
                            if Instant::now() >= deadline {
                                return Err(HostError::new("TIMEOUT", "系统音准备超时"));
                            }
                            if !error.is_null() {
                                return Err(io());
                            }
                            let content = unsafe { content.as_ref() }.ok_or_else(io)?;
                            let display = unsafe { content.displays() }
                                .firstObject()
                                .ok_or_else(unavailable)?;
                            let filter = unsafe {
                                SCContentFilter::initWithDisplay_excludingWindows(
                                    SCContentFilter::alloc(),
                                    &display,
                                    &NSArray::new(),
                                )
                            };
                            let config = unsafe { SCStreamConfiguration::new() };
                            unsafe {
                                config.setWidth(2);
                                config.setHeight(2);
                                config.setMinimumFrameInterval(CMTime::new(1, 1));
                                config.setCapturesAudio(true);
                                config.setSampleRate(48000);
                                config.setChannelCount(2);
                                config.setExcludesCurrentProcessAudio(true);
                            }
                            let output = SolAudioOutput::new(OutputState {
                                state: shared.clone(),
                                session: None,
                            });
                            let queue = DispatchQueue::new("sol-system-audio", None);
                            let stream = unsafe {
                                SCStream::initWithFilter_configuration_delegate(
                                    SCStream::alloc(),
                                    &filter,
                                    &config,
                                    Some(ProtocolObject::from_ref(&*output)),
                                )
                            };
                            unsafe {
                                stream.addStreamOutput_type_sampleHandlerQueue_error(
                                    ProtocolObject::from_ref(&*output),
                                    SCStreamOutputType::Audio,
                                    Some(&queue),
                                )
                            }
                            .map_err(|_| io())?;
                            let system = System {
                                stream,
                                output,
                                queue,
                                state: shared.clone(),
                            };
                            let stream = system.stream.clone();
                            let pending = Mutex::new(Some(system));
                            let sender = sender.clone();
                            let started = RcBlock::new(move |error: *mut NSError| {
                                let Some(system) = pending
                                    .lock()
                                    .unwrap_or_else(|error| error.into_inner())
                                    .take()
                                else {
                                    return;
                                };
                                if error.is_null() && Instant::now() < deadline {
                                    let _ = sender.send(Ok(system));
                                } else {
                                    let _ = sender.send(Err(io()));
                                }
                            });
                            unsafe {
                                stream.startCaptureWithCompletionHandler(Some(&started));
                            }
                            Ok(())
                        })();
                        if let Err(error) = result {
                            let _ = sender.send(Err(error));
                        }
                    },
                );
                unsafe {
                    SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(true, true, &content);
                }
                Backend::System(receive(receiver, deadline)?)
            }
            Kind::Microphone => {
                microphone_permission(false)?;
                let device = if let Some(id) = id {
                    unsafe { AVCaptureDevice::deviceWithUniqueID(&NSString::from_str(id)) }
                } else {
                    unsafe { AVCaptureDevice::defaultDeviceWithMediaType(media()?) }
                }
                .ok_or_else(unavailable)?;
                if !unsafe {
                    device.isConnected() && !device.isSuspended() && device.hasMediaType(media()?)
                } {
                    return Err(unavailable());
                }
                let input = unsafe {
                    AVCaptureDeviceInput::initWithDevice_error(
                        AVCaptureDeviceInput::alloc(),
                        &device,
                    )
                }
                .map_err(|_| unavailable())?;
                let session = unsafe { AVCaptureSession::new() };
                let output = unsafe { AVCaptureAudioDataOutput::new() };
                let delegate = SolMicrophoneOutput::new(OutputState {
                    state: state.clone(),
                    session: Some(session.clone()),
                });
                let queue = DispatchQueue::new("sol-microphone-audio", None);
                let microphone = Microphone {
                    session,
                    output,
                    device,
                    _delegate: delegate,
                    _queue: queue,
                    state: state.clone(),
                };
                let settings = super::native::audio::settings(true)?;
                unsafe {
                    if !microphone.session.canAddInput(&input) {
                        return Err(unavailable());
                    }
                    microphone.session.addInput(&input);
                    if !microphone.session.canAddOutput(&microphone.output) {
                        return Err(unavailable());
                    }
                    microphone.session.addOutput(&microphone.output);
                    microphone.output.setAudioSettings(Some(&settings));
                    microphone.output.setSampleBufferDelegate_queue(
                        Some(ProtocolObject::from_ref(&*microphone._delegate)),
                        Some(&microphone._queue),
                    );
                    microphone.session.startRunning();
                    if !microphone.session.isRunning() {
                        return Err(unavailable());
                    }
                }
                Backend::Microphone(microphone)
            }
        };
        let capture = Self { backend, state };
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            capture.verify()?;
            let state = capture
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(error) = &state.error {
                return Err(error.clone());
            }
            if !state.packets.is_empty() {
                drop(state);
                return Ok(capture);
            }
            drop(state);
            if Instant::now() >= deadline {
                return Err(HostError::new("TIMEOUT", "音源未返回有效同步样本"));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn verify(&self) -> HostResult<()> {
        match &self.backend {
            Backend::System(_) => {
                if !CGPreflightScreenCaptureAccess() {
                    return Err(HostError::new("OS_PERMISSION_DENIED", "系统音权限已撤回"));
                }
            }
            Backend::Microphone(mic) => {
                microphone_permission(false)?;
                if !unsafe {
                    mic.device.isConnected() && !mic.device.isSuspended() && mic.session.isRunning()
                } {
                    return Err(unavailable());
                }
            }
        }
        Ok(())
    }
    pub fn read(&self) -> HostResult<Vec<Packet>> {
        self.verify()?;
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(error) = &state.error {
            return Err(error.clone());
        }
        state.frames = 0;
        Ok(state.packets.drain(..).collect())
    }
    pub fn stop(self) -> HostResult<()> {
        if let Backend::System(system) = &self.backend {
            receive(system.stop(), Instant::now() + Duration::from_secs(3))?;
        }
        Ok(())
    }
}
pub fn probe(kind: Kind) -> HostResult<()> {
    if matches!(kind, Kind::Microphone) {
        microphone_permission(false)?;
    }
    Capture::new(kind, None)?.stop()
}
pub fn authorize_microphone() -> HostResult<()> {
    microphone_permission(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn microphone_delegate_registration_does_not_require_screen_capture_kit() {
        let output = SolMicrophoneOutput::new(OutputState {
            state: Arc::new(Mutex::new(State::default())),
            session: None,
        });
        assert!(output.ivars().state.lock().unwrap().error.is_none());
    }
    #[test]
    fn audio_clock_is_converted_to_host_ticks_without_accepting_invalid_timebases() {
        let valid = CMTime {
            value: 48001,
            timescale: 48000,
            flags: CMTimeFlags::Valid,
            epoch: 0,
        };
        assert_eq!(timestamp(valid).unwrap(), 10_000_208);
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
        ] {
            assert!(timestamp(time).is_err());
        }
    }
    #[test]
    fn callback_queue_bounds_memory_flags_gaps_and_ignores_late_samples_after_stop() {
        let mut state = State::default();
        state
            .push(vec![0.25; 4800 * 2], 10_000_000, 10_000_000)
            .unwrap();
        state
            .push(vec![0.5; 4800 * 2], 11_000_000, 11_000_000)
            .unwrap();
        assert!(!state.packets[0].discontinuity && !state.packets[1].discontinuity);
        state
            .push(vec![0.; 4800 * 2], 13_000_000, 13_000_000)
            .unwrap();
        assert!(state.packets[2].discontinuity);
        let before = (state.frames, state.end, state.packets.len());
        assert_eq!(
            state
                .push(vec![0.; 48000 * 2], 14_000_000, 14_000_000)
                .unwrap_err()
                .code,
            "QUOTA_EXCEEDED"
        );
        assert_eq!(
            state
                .push(vec![0.; 2], 15_000_000, 14_000_000)
                .unwrap_err()
                .code,
            "PROVIDER_ERROR"
        );
        assert_eq!((state.frames, state.end, state.packets.len()), before);
        state.stopped = true;
        state.push(vec![0.; 2], 14_000_000, 14_000_000).unwrap();
        assert_eq!((state.frames, state.end, state.packets.len()), before);
    }
}

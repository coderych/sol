use super::{Kind, Rect, unavailable};
use crate::error::{HostError, HostResult};
use block2::RcBlock;
use image::RgbaImage;
use kit::{SCContentFilter, SCDisplay, SCShareableContent, SCStreamConfiguration, SCWindow};
use objc2::{AllocAnyThread, rc::Retained};
use objc2_core_foundation::{CFRetained, CFUUID, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode, CGPreflightScreenCaptureAccess,
    kCGColorSpaceSRGB,
};
use objc2_foundation::{NSArray, NSError, NSOperatingSystemVersion, NSProcessInfo};
use std::{
    ptr::NonNull,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[path = "macos/kit.rs"]
pub(in crate::plugins) mod kit;
#[path = "macos/scroll.rs"]
mod scroll;
pub(super) use scroll::{ScrollTarget, Wheel, probe_input};
#[path = "macos/stream.rs"]
mod stream;
pub(in crate::plugins) use stream::{Stream, now};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C-unwind" {
    fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> *mut CFUUID;
}

#[derive(Clone, PartialEq, Eq)]
enum Identity {
    Display {
        id: u32,
        uuid: String,
    },
    Window {
        id: u32,
        process: i32,
        birth: (u64, u64),
    },
}
#[derive(Clone)]
pub(super) struct Source {
    pub kind: Kind,
    pub name: String,
    pub bounds: Rect,
    pub scale_factor: f64,
    identity: Identity,
    frame: CGRect,
}

fn io() -> HostError {
    HostError::new("IO_ERROR", "原生屏幕捕获失败")
}
fn timeout() -> HostError {
    HostError::new("TIMEOUT", "原生屏幕捕获超时")
}
pub(in crate::plugins) fn at_least(major: isize, minor: isize) -> bool {
    NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(NSOperatingSystemVersion {
        majorVersion: major,
        minorVersion: minor,
        patchVersion: 0,
    })
}
fn permission() -> HostResult<()> {
    if !at_least(12, 3) {
        return Err(HostError::new(
            "UNSUPPORTED_FEATURE",
            "屏幕捕获需要 macOS 12.3 或更新版本",
        ));
    }
    kit::load()?;
    if !CGPreflightScreenCaptureAccess() {
        return Err(HostError::new(
            "OS_PERMISSION_DENIED",
            "屏幕捕获需要系统屏幕录制权限",
        ));
    }
    Ok(())
}
pub(super) fn birth(process: i32) -> HostResult<(u64, u64)> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    if process <= 0
        || unsafe {
            libc::proc_pidinfo(
                process,
                libc::PROC_PIDTBSDINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        } != size
    {
        return Err(unavailable());
    }
    let info = unsafe { info.assume_init() };
    if info.pbi_pid != process as u32 || info.pbi_status == 5 {
        return Err(unavailable());
    }
    Ok((info.pbi_start_tvsec, info.pbi_start_tvusec))
}
fn display_uuid(id: u32) -> HostResult<String> {
    let pointer =
        NonNull::new(unsafe { CGDisplayCreateUUIDFromDisplayID(id) }).ok_or_else(unavailable)?;
    let uuid = unsafe { CFRetained::from_raw(pointer) };
    CFUUID::new_string(None, Some(&uuid))
        .map(|value| value.to_string())
        .ok_or_else(unavailable)
}
fn bounds(frame: CGRect, scale: f64) -> HostResult<Rect> {
    if !scale.is_finite() || !(1.0..=8.0).contains(&scale) {
        return Err(unavailable());
    }
    let values = [
        frame.origin.x,
        frame.origin.y,
        frame.size.width,
        frame.size.height,
    ]
    .map(|value| (value * scale).round());
    if values.iter().any(|value| !value.is_finite())
        || values[..2]
            .iter()
            .any(|value| !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(value))
        || values[2..]
            .iter()
            .any(|value| !(1.0..=f64::from(u32::MAX)).contains(value))
    {
        return Err(unavailable());
    }
    let rect = Rect {
        x: values[0] as i32,
        y: values[1] as i32,
        width: values[2] as u32,
        height: values[3] as u32,
    };
    rect.edges()?;
    Ok(rect)
}
fn display_filter(display: &SCDisplay) -> Retained<SCContentFilter> {
    unsafe {
        SCContentFilter::initWithDisplay_excludingWindows(
            SCContentFilter::alloc(),
            display,
            &NSArray::new(),
        )
    }
}
fn window_filter(window: &SCWindow) -> Retained<SCContentFilter> {
    unsafe { SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), window) }
}
fn display_scale(id: u32) -> HostResult<f64> {
    let mode = CGDisplayCopyDisplayMode(id).ok_or_else(unavailable)?;
    let scale =
        CGDisplayMode::pixel_width(Some(&mode)) as f64 / CGDisplayMode::width(Some(&mode)) as f64;
    let vertical =
        CGDisplayMode::pixel_height(Some(&mode)) as f64 / CGDisplayMode::height(Some(&mode)) as f64;
    if !scale.is_finite() || !(1.0..=8.0).contains(&scale) || (scale - vertical).abs() > 0.001 {
        return Err(unavailable());
    }
    Ok(scale)
}
fn window_scale(frame: CGRect, displays: &NSArray<SCDisplay>) -> HostResult<f64> {
    let display = displays
        .iter()
        .max_by(|left, right| {
            let overlap = |display: &SCDisplay| {
                let display = unsafe { display.frame() };
                let width = (frame.origin.x + frame.size.width)
                    .min(display.origin.x + display.size.width)
                    - frame.origin.x.max(display.origin.x);
                let height = (frame.origin.y + frame.size.height)
                    .min(display.origin.y + display.size.height)
                    - frame.origin.y.max(display.origin.y);
                width.max(0.0) * height.max(0.0)
            };
            overlap(left).total_cmp(&overlap(right))
        })
        .ok_or_else(unavailable)?;
    display_scale(unsafe { display.displayID() })
}
impl Source {
    fn display(display: &SCDisplay, filter: &SCContentFilter) -> HostResult<Self> {
        let id = unsafe { display.displayID() };
        let frame = unsafe { display.frame() };
        let scale = if at_least(14, 0) {
            f64::from(unsafe { filter.pointPixelScale() })
        } else {
            display_scale(id)?
        };
        Ok(Self {
            kind: Kind::Display,
            name: format!("显示器 {id}"),
            bounds: bounds(frame, scale)?,
            scale_factor: scale,
            identity: Identity::Display {
                id,
                uuid: display_uuid(id)?,
            },
            frame,
        })
    }
    fn window(
        window: &SCWindow,
        filter: &SCContentFilter,
        displays: &NSArray<SCDisplay>,
    ) -> HostResult<Self> {
        if !unsafe { window.isOnScreen() } || unsafe { window.windowLayer() } != 0 {
            return Err(unavailable());
        }
        let application = unsafe { window.owningApplication() }.ok_or_else(unavailable)?;
        let process = unsafe { application.processID() };
        if process == std::process::id() as i32 {
            return Err(unavailable());
        }
        let frame = unsafe { window.frame() };
        let scale = if at_least(14, 0) {
            // Do not rescale a different native content size.
            if unsafe { filter.contentRect() }.size != frame.size {
                return Err(unavailable());
            }
            f64::from(unsafe { filter.pointPixelScale() })
        } else {
            window_scale(frame, displays)?
        };
        Ok(Self {
            kind: Kind::Window,
            name: unsafe { window.title() }
                .map(|title| title.to_string())
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| unsafe { application.applicationName() }.to_string()),
            bounds: bounds(frame, scale)?,
            scale_factor: scale,
            identity: Identity::Window {
                id: unsafe { window.windowID() },
                process,
                birth: birth(process)?,
            },
            frame,
        })
    }
    pub fn same(&self, other: &Self) -> bool {
        self.identity == other.identity
            && self.bounds == other.bounds
            && self.frame == other.frame
            && self.scale_factor == other.scale_factor
    }
    fn filter(&self, content: &SCShareableContent) -> HostResult<Retained<SCContentFilter>> {
        match self.identity {
            Identity::Display { id, .. } => {
                for display in unsafe { content.displays() } {
                    if unsafe { display.displayID() } == id {
                        let excluded: Vec<_> = unsafe { content.applications() }
                            .into_iter()
                            .filter(|application| unsafe { application.processID() } == std::process::id() as i32)
                            .collect();
                        let filter = unsafe {
                            SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
                                SCContentFilter::alloc(),
                                &display,
                                &NSArray::from_retained_slice(&excluded),
                                &NSArray::new(),
                            )
                        };
                        if self.same(&Self::display(&display, &filter)?) {
                            return Ok(filter);
                        }
                        break;
                    }
                }
            }
            Identity::Window { id, .. } => {
                for window in unsafe { content.windows() } {
                    if unsafe { window.windowID() } == id {
                        let filter = window_filter(&window);
                        let displays = unsafe { content.displays() };
                        if self.same(&Self::window(&window, &filter, &displays)?) {
                            return Ok(filter);
                        }
                        break;
                    }
                }
            }
        }
        Err(unavailable())
    }
    fn verify_until(
        &self,
        deadline: Instant,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<()> {
        permission()?;
        // 显示器可直接核对身份和几何信息。创建流时仍由 ScreenCaptureKit 校验并排除自身窗口。
        if let Identity::Display { id, ref uuid } = self.identity {
            active()?;
            if Instant::now() >= deadline {
                return Err(timeout());
            }
            if display_uuid(id)? != *uuid
                || CGDisplayBounds(id) != self.frame
                || display_scale(id)? != self.scale_factor
            {
                return Err(unavailable());
            }
            return Ok(());
        }
        let source = self.clone();
        let pending = Pending::new(deadline);
        let callback_pending = pending.clone();
        let (sender, receiver) = mpsc::channel();
        content(move |content| {
            let result = callback_pending
                .check()
                .and_then(|_| content.and_then(|content| source.filter(content).map(|_| ())));
            let _ = sender.send(result);
        });
        pending.wait(receiver, active)
    }
    pub fn verify(&self) -> HostResult<()> {
        self.verify_until(Instant::now() + Duration::from_secs(3), || Ok(()))
    }
    pub fn record_stream(&self, rect: Rect, cursor: bool, fps: u32) -> HostResult<Stream<'_>> {
        Stream::new(self, rect, cursor, fps)
    }
    fn configuration(&self, rect: Rect, cursor: bool) -> Retained<SCStreamConfiguration> {
        let configuration = unsafe { SCStreamConfiguration::new() };
        let local = CGRect::new(
            CGPoint::new(
                (f64::from(rect.x) - f64::from(self.bounds.x)) / self.scale_factor,
                (f64::from(rect.y) - f64::from(self.bounds.y)) / self.scale_factor,
            ),
            CGSize::new(
                f64::from(rect.width) / self.scale_factor,
                f64::from(rect.height) / self.scale_factor,
            ),
        );
        unsafe {
            configuration.setWidth(rect.width as usize);
            configuration.setHeight(rect.height as usize);
            configuration.setSourceRect(local);
            configuration.setScalesToFit(false);
            configuration.setShowsCursor(cursor);
            configuration.setPixelFormat(u32::from_be_bytes(*b"BGRA"));
            if at_least(14, 0) {
                configuration.setIgnoreShadowsSingleWindow(true);
            }
            configuration.setColorSpaceName(kCGColorSpaceSRGB);
        }
        configuration
    }
    pub fn capture(
        &self,
        rect: Rect,
        cursor: bool,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<RgbaImage> {
        rect.contained(self.bounds)?;
        rect.pixels()?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut stream = Stream::new_until(self, rect, cursor, 30, deadline, &active)?;
        loop {
            if let Some((image, _)) = stream.next(deadline, &active)? {
                stream.stop(&active)?;
                return Ok(image);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[derive(Clone)]
struct Pending {
    cancelled: Arc<AtomicBool>,
    deadline: Instant,
}
impl Pending {
    fn new(deadline: Instant) -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            deadline,
        }
    }
    fn check(&self) -> HostResult<()> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(HostError::new("CANCELLED", "屏幕捕获已取消"));
        }
        if Instant::now() >= self.deadline {
            return Err(timeout());
        }
        Ok(())
    }
    fn wait<T>(
        &self,
        receiver: mpsc::Receiver<HostResult<T>>,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<T> {
        struct Cancel<'a>(&'a AtomicBool);
        impl Drop for Cancel<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let _cancel = Cancel(&self.cancelled);
        loop {
            active()?;
            self.check()?;
            let remaining = self
                .deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(20));
            match receiver.recv_timeout(remaining) {
                Ok(result) => {
                    active()?;
                    self.check()?;
                    return result;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(io()),
            }
        }
    }
}
fn content(callback: impl Fn(HostResult<&SCShareableContent>) + 'static) {
    let block = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            objc2::rc::autoreleasepool(|_| {
                let result = if !error.is_null() {
                    Err(permission().err().unwrap_or_else(io))
                } else {
                    unsafe { content.as_ref() }.ok_or_else(io)
                };
                callback(result);
            });
        },
    );
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(true, true, &block);
    }
}
pub(super) fn sources() -> HostResult<Vec<Source>> {
    permission()?;
    let pending = Pending::new(Instant::now() + Duration::from_secs(3));
    let callback_pending = pending.clone();
    let (sender, receiver) = mpsc::channel();
    content(move |content| {
        let result = (|| {
            callback_pending.check()?;
            let content = content?;
            let displays = unsafe { content.displays() };
            let windows = unsafe { content.windows() };
            if displays.len() > 64 || windows.len() > 4096 {
                return Err(HostError::new("QUOTA_EXCEEDED", "屏幕来源超过限制"));
            }
            let mut sources = Vec::new();
            for display in &displays {
                sources.push(Source::display(&display, &display_filter(&display))?);
            }
            for window in windows {
                callback_pending.check()?;
                if !unsafe { window.isOnScreen() } || unsafe { window.windowLayer() } != 0 {
                    continue;
                }
                if let Ok(source) = Source::window(&window, &window_filter(&window), &displays) {
                    sources.push(source);
                }
            }
            Ok(sources)
        })();
        let _ = sender.send(result);
    });
    pending.wait(receiver, || Ok(()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "需要屏幕录制权限，仅在内存中测量选区首帧"]
    fn overlay_first_frame() {
        let start = Instant::now();
        let source = sources()
            .unwrap()
            .into_iter()
            .find(|s| s.kind == Kind::Display)
            .unwrap();
        let listed = start.elapsed();
        source.verify().unwrap();
        source.verify().unwrap();
        let verified = start.elapsed();
        let image = source.capture(source.bounds, false, || Ok(())).unwrap();
        source.verify().unwrap();
        eprintln!(
            "{:?} sources={listed:?} verified={verified:?} total={:?}",
            image.dimensions(),
            start.elapsed()
        );
        assert_eq!(
            image.dimensions(),
            (source.bounds.width, source.bounds.height)
        );
    }

    #[test]
    fn expired_and_cancelled_callbacks_cannot_publish() {
        let pending = Pending::new(Instant::now() - Duration::from_millis(1));
        let (sender, receiver) = mpsc::channel();
        sender.send(Ok(42)).unwrap();
        assert!(pending.wait(receiver, || Ok(())).is_err());
        assert!(pending.cancelled.load(Ordering::Acquire));
        let pending = Pending::new(Instant::now() + Duration::from_secs(1));
        let (_sender, receiver) = mpsc::channel::<HostResult<()>>();
        assert!(
            pending
                .wait(receiver, || Err(HostError::new("CANCELLED", "test")))
                .is_err()
        );
        assert!(pending.check().is_err());
    }
    #[test]
    fn physical_bounds_preserve_negative_origin_and_reject_invalid_geometry() {
        let frame = CGRect::new(CGPoint::new(-960.0, 10.0), CGSize::new(960.0, 540.0));
        assert_eq!(
            bounds(frame, 2.0).unwrap(),
            Rect {
                x: -1920,
                y: 20,
                width: 1920,
                height: 1080
            }
        );
        assert!(bounds(frame, f64::NAN).is_err());
        assert!(bounds(CGRect::new(CGPoint::new(f64::MAX, 0.0), frame.size), 2.0).is_err());
    }
}

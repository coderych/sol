use super::{Identity, Rect, Source, birth, unavailable};
use crate::error::{HostError, HostResult};
use objc2_core_foundation::{
    CFArray, CFDictionary, CFMachPort, CFNumber, CFRetained, CFRunLoop, CFString, CFType, CGPoint,
    CGRect, CGSize, kCFRunLoopDefaultMode,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
    CGPreflightListenEventAccess, CGPreflightPostEventAccess,
    CGRectMakeWithDictionaryRepresentation, CGScrollEventUnit, CGWindowListCopyWindowInfo,
    CGWindowListOption, kCGWindowAlpha, kCGWindowBounds, kCGWindowLayer, kCGWindowNumber,
    kCGWindowOwnerPID,
};
use std::{
    ffi::c_void,
    ptr::NonNull,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

fn permission(manual: bool) -> HostResult<()> {
    let allowed = if manual {
        CGPreflightListenEventAccess()
    } else {
        CGPreflightPostEventAccess()
    };
    if !allowed {
        return Err(HostError::new(
            "OS_PERMISSION_DENIED",
            if manual {
                "手动长图需要系统输入监控权限"
            } else {
                "自动长图需要系统辅助功能权限"
            },
        ));
    }
    Ok(())
}
type Dictionary = CFDictionary<CFString, CFType>;
fn number(dictionary: &Dictionary, key: &CFString) -> HostResult<CFRetained<CFNumber>> {
    dictionary
        .get(key)
        .ok_or_else(unavailable)?
        .downcast()
        .map_err(|_| unavailable())
}
fn contains(rect: CGRect, point: CGPoint) -> bool {
    point.x >= rect.origin.x
        && point.y >= rect.origin.y
        && point.x < rect.origin.x + rect.size.width
        && point.y < rect.origin.y + rect.size.height
}
fn top_window(point: CGPoint) -> HostResult<(u32, i32)> {
    let windows = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        0,
    )
    .ok_or_else(unavailable)?;
    // The documented WindowInfo result contains retained Core Foundation dictionaries.
    let windows = unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(windows) };
    if windows.len() > 4096 {
        return Err(HostError::new("QUOTA_EXCEEDED", "桌面窗口超过限制"));
    }
    for value in windows.iter() {
        let dictionary = value
            .downcast::<CFDictionary>()
            .map_err(|_| unavailable())?;
        let dictionary = unsafe { CFRetained::cast_unchecked::<Dictionary>(dictionary) };
        let bounds = dictionary
            .get(unsafe { kCGWindowBounds })
            .ok_or_else(unavailable)?
            .downcast::<CFDictionary>()
            .map_err(|_| unavailable())?;
        let mut rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(0.0, 0.0));
        if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut rect) }
            || !contains(rect, point)
        {
            continue;
        }
        if number(&dictionary, unsafe { kCGWindowAlpha })?
            .as_f64()
            .is_none_or(|alpha| alpha <= 0.0)
        {
            continue;
        }
        // Do not scroll through an overlapping menu, dialog or Sol control window.
        let layer = number(&dictionary, unsafe { kCGWindowLayer })?
            .as_i32()
            .ok_or_else(unavailable)?;
        let process = number(&dictionary, unsafe { kCGWindowOwnerPID })?
            .as_i32()
            .ok_or_else(unavailable)?;
        if layer != 0 || process == std::process::id() as i32 {
            return Err(unavailable());
        }
        let window = number(&dictionary, unsafe { kCGWindowNumber })?
            .as_i64()
            .ok_or_else(unavailable)?;
        return Ok((u32::try_from(window).map_err(|_| unavailable())?, process));
    }
    Err(unavailable())
}

#[derive(Clone)]
pub(in crate::plugins) struct ScrollTarget {
    source: Source,
    rect: CGRect,
    window: u32,
    process: i32,
    birth: (u64, u64),
}
impl ScrollTarget {
    pub(in crate::plugins::screen) fn new(source: &Source, rect: Rect) -> HostResult<Self> {
        rect.contained(source.bounds)?;
        source.verify()?;
        let rect = CGRect::new(
            CGPoint::new(
                source.frame.origin.x
                    + (f64::from(rect.x) - f64::from(source.bounds.x)) / source.scale_factor,
                source.frame.origin.y
                    + (f64::from(rect.y) - f64::from(source.bounds.y)) / source.scale_factor,
            ),
            CGSize::new(
                f64::from(rect.width) / source.scale_factor,
                f64::from(rect.height) / source.scale_factor,
            ),
        );
        let point = CGPoint::new(
            rect.origin.x + rect.size.width / 2.0,
            rect.origin.y + rect.size.height / 2.0,
        );
        let (window, process) = top_window(point)?;
        let birth = birth(process)?;
        if let Identity::Window {
            id,
            process: expected,
            birth: expected_birth,
        } = source.identity
            && (window != id || process != expected || birth != expected_birth)
        {
            return Err(unavailable());
        }
        Ok(Self {
            source: source.clone(),
            rect,
            window,
            process,
            birth,
        })
    }
    fn point(&self) -> CGPoint {
        CGPoint::new(
            self.rect.origin.x + self.rect.size.width / 2.0,
            self.rect.origin.y + self.rect.size.height / 2.0,
        )
    }
    fn verify(&self) -> HostResult<()> {
        self.source.verify()?;
        if birth(self.process)? != self.birth
            || top_window(self.point())? != (self.window, self.process)
        {
            return Err(unavailable());
        }
        Ok(())
    }
    pub fn scroll(&self) -> HostResult<()> {
        permission(false)?;
        self.verify()?;
        let source = CGEventSource::new(CGEventSourceStateID::Private).ok_or_else(unavailable)?;
        let event = CGEvent::new_scroll_wheel_event2(
            Some(&source),
            CGScrollEventUnit::Pixel,
            1,
            -(self.rect.size.height / 3.0).clamp(1.0, 600.0) as i32,
            0,
            0,
        )
        .ok_or_else(unavailable)?;
        CGEvent::set_location(Some(&event), self.point());
        for field in [
            CGEventField::MouseEventWindowUnderMousePointer,
            CGEventField::MouseEventWindowUnderMousePointerThatCanHandleThisEvent,
        ] {
            CGEvent::set_integer_value_field(Some(&event), field, i64::from(self.window));
        }
        CGEvent::set_integer_value_field(
            Some(&event),
            CGEventField::EventTargetUnixProcessID,
            i64::from(self.process),
        );
        // Directed to the verified process and window; this does not move the user's cursor.
        if birth(self.process)? != self.birth
            || top_window(self.point())? != (self.window, self.process)
        {
            return Err(unavailable());
        }
        CGEvent::post_to_pid(self.process, Some(&event));
        Ok(())
    }
}

#[derive(Default)]
struct Signals {
    changed: AtomicBool,
    escaped: AtomicBool,
    disabled: AtomicBool,
    stopped: AtomicBool,
}
struct Watch {
    target: ScrollTarget,
    signals: Arc<Signals>,
}
unsafe extern "C-unwind" fn observe(
    _: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    context: *mut c_void,
) -> *mut CGEvent {
    let Some(watch) = (unsafe { context.cast::<Watch>().as_ref() }) else {
        return event.as_ptr();
    };
    let signals = &watch.signals;
    if kind == CGEventType::TapDisabledByTimeout || kind == CGEventType::TapDisabledByUserInput {
        signals.disabled.store(true, Ordering::Release);
        return event.as_ptr();
    }
    if signals.stopped.load(Ordering::Acquire) {
        return event.as_ptr();
    }
    let event_ref = Some(unsafe { event.as_ref() });
    let key = CGEvent::integer_value_field(event_ref, CGEventField::KeyboardEventKeycode);
    if kind == CGEventType::KeyDown && key == 53 {
        signals.escaped.store(true, Ordering::Release);
        return event.as_ptr();
    }
    let process = CGEvent::integer_value_field(event_ref, CGEventField::EventTargetUnixProcessID);
    let window = CGEvent::integer_value_field(
        event_ref,
        CGEventField::MouseEventWindowUnderMousePointerThatCanHandleThisEvent,
    );
    let point = CGEvent::location(event_ref);
    let within_region = contains(watch.target.rect, point);
    let target_window = window == i64::from(watch.target.window);
    let changed = if kind == CGEventType::KeyDown {
        process == i64::from(watch.target.process)
            && matches!(key, 49 | 115 | 116 | 119 | 121 | 123..=126)
            && !CGEvent::flags(event_ref).intersects(
                CGEventFlags::MaskCommand | CGEventFlags::MaskControl | CGEventFlags::MaskAlternate,
            )
    } else if kind == CGEventType::ScrollWheel {
        target_window
            && within_region
            && [
                CGEventField::ScrollWheelEventDeltaAxis1,
                CGEventField::ScrollWheelEventPointDeltaAxis1,
                CGEventField::ScrollWheelEventFixedPtDeltaAxis1,
            ]
            .into_iter()
            .any(|field| CGEvent::integer_value_field(event_ref, field) != 0)
    } else {
        kind == CGEventType::LeftMouseDragged
            && target_window
            && (watch.target.source.kind == super::Kind::Window || within_region)
    };
    if changed {
        signals.changed.store(true, Ordering::Release);
    }
    // Listen-only: never change or retain input payloads.
    event.as_ptr()
}
fn tap(context: *mut c_void) -> HostResult<CFRetained<CFMachPort>> {
    let mask = [
        CGEventType::ScrollWheel,
        CGEventType::KeyDown,
        CGEventType::LeftMouseDragged,
    ]
    .into_iter()
    .fold(0, |mask, kind| mask | (1u64 << kind.0));
    unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::AnnotatedSessionEventTap,
            CGEventTapPlacement::TailAppendEventTap,
            CGEventTapOptions::ListenOnly,
            mask,
            Some(observe),
            context,
        )
    }
    .ok_or_else(|| HostError::new("OS_PERMISSION_DENIED", "无法创建原生长图输入监听"))
}
pub(in crate::plugins::screen) fn probe_input(manual: bool) -> HostResult<()> {
    permission(manual)?;
    // Automatic mode also uses the listen-only monitor for Esc and user input.
    permission(true)?;
    tap(std::ptr::null_mut())?.invalidate();
    Ok(())
}
struct SendRunLoop(CFRetained<CFRunLoop>);
unsafe impl Send for SendRunLoop {}

pub(in crate::plugins) struct Wheel {
    target: ScrollTarget,
    signals: Arc<Signals>,
    run_loop: Arc<std::sync::Mutex<Option<SendRunLoop>>>,
    thread: Option<std::thread::JoinHandle<()>>,
    verified: std::sync::Mutex<Instant>,
}
impl Drop for Wheel {
    fn drop(&mut self) {
        self.signals.stopped.store(true, Ordering::Release);
        if let Some(rl) = self
            .run_loop
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            rl.0.stop();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}
impl Wheel {
    pub(in crate::plugins::screen) fn new(source: &Source, rect: Rect) -> HostResult<Self> {
        permission(true)?;
        let target = ScrollTarget::new(source, rect)?;
        let signals = Arc::new(Signals::default());
        let run_loop_slot: Arc<std::sync::Mutex<Option<SendRunLoop>>> =
            Arc::new(std::sync::Mutex::new(None));
        let worker_signals = signals.clone();
        let worker_target = target.clone();
        let worker_rl = run_loop_slot.clone();
        let (sender, receiver) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("sol-scroll-input".into())
            .spawn(move || {
                // The callback and CF run-loop objects stay on this thread; Drop invalidates before Watch is freed.
                let mut watch = Box::new(Watch {
                    target: worker_target,
                    signals: worker_signals,
                });
                let result = (|| {
                    let port = tap((&mut *watch as *mut Watch).cast())?;
                    struct Port(CFRetained<CFMachPort>);
                    impl Drop for Port {
                        fn drop(&mut self) {
                            self.0.invalidate();
                        }
                    }
                    let port = Port(port);
                    let source = CFMachPort::new_run_loop_source(None, Some(&port.0), 0)
                        .ok_or_else(unavailable)?;
                    let run_loop = CFRunLoop::current().ok_or_else(unavailable)?;
                    *worker_rl.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(SendRunLoop(run_loop.clone()));
                    run_loop.add_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
                    if sender.send(Ok(())).is_err() {
                        *worker_rl.lock().unwrap_or_else(|e| e.into_inner()) = None;
                        run_loop.remove_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
                        source.invalidate();
                        return Ok(());
                    }
                    while !watch.signals.stopped.load(Ordering::Acquire)
                        && !watch.signals.disabled.load(Ordering::Acquire)
                    {
                        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, 0.1, true);
                    }
                    *worker_rl.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    run_loop.remove_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
                    source.invalidate();
                    Ok(())
                })();
                if let Err(error) = result {
                    watch.signals.disabled.store(true, Ordering::Release);
                    let _ = sender.send(Err(error));
                }
            })
            .map_err(|_| HostError::new("IO_ERROR", "无法启动长图输入监听"))?;
        let wheel = Self {
            target,
            signals,
            run_loop: run_loop_slot,
            thread: Some(thread),
            verified: std::sync::Mutex::new(Instant::now()),
        };
        receiver
            .recv_timeout(Duration::from_secs(3))
            .map_err(|_| HostError::new("TIMEOUT", "长图输入监听启动超时"))??;
        Ok(wheel)
    }
    pub fn pending(&self) -> HostResult<bool> {
        if self.signals.escaped.load(Ordering::Acquire) {
            return Err(HostError::new("CANCELLED", "长图已取消"));
        }
        if self.signals.disabled.load(Ordering::Acquire) {
            return Err(HostError::new("PROVIDER_ERROR", "原生长图输入监听已停止"));
        }
        let mut verified = self.verified.lock().map_err(|_| unavailable())?;
        if verified.elapsed() >= Duration::from_secs(1) {
            permission(true)?;
            self.target.source.verify()?;
            if birth(self.target.process)? != self.target.birth {
                return Err(unavailable());
            }
            let windows = CGWindowListCopyWindowInfo(
                CGWindowListOption::OptionIncludingWindow,
                self.target.window,
            )
            .ok_or_else(unavailable)?;
            let windows = unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(windows) };
            let exists = windows.iter().any(|value| {
                let Ok(dictionary) = value.downcast::<CFDictionary>() else {
                    return false;
                };
                let dictionary = unsafe { CFRetained::cast_unchecked::<Dictionary>(dictionary) };
                number(&dictionary, unsafe { kCGWindowOwnerPID })
                    .is_ok_and(|number| number.as_i32() == Some(self.target.process))
                    && number(&dictionary, unsafe { kCGWindowNumber })
                        .is_ok_and(|number| number.as_i64() == Some(i64::from(self.target.window)))
            });
            if !exists {
                return Err(unavailable());
            }
            *verified = Instant::now();
        }
        Ok(self.signals.changed.swap(false, Ordering::AcqRel))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn watch() -> Watch {
        let frame = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(100.0, 100.0));
        Watch {
            target: ScrollTarget {
                source: Source {
                    kind: super::super::Kind::Window,
                    name: "fixture".into(),
                    bounds: Rect {
                        x: 0,
                        y: 0,
                        width: 100,
                        height: 100,
                    },
                    scale_factor: 1.0,
                    identity: Identity::Window {
                        id: 42,
                        process: 7,
                        birth: (1, 0),
                    },
                    frame,
                },
                rect: frame,
                window: 42,
                process: 7,
                birth: (1, 0),
            },
            signals: Arc::new(Signals::default()),
        }
    }
    fn notify(watch: &mut Watch, event: &CGEvent, kind: CGEventType) {
        assert_eq!(
            unsafe {
                observe(
                    std::ptr::null_mut(),
                    kind,
                    NonNull::from(event),
                    (watch as *mut Watch).cast(),
                )
            },
            NonNull::from(event).as_ptr()
        );
    }
    #[test]
    fn fractional_scroll_is_recorded_only_for_the_selected_window() {
        let mut watch = watch();
        let event = CGEvent::new(None).unwrap();
        CGEvent::set_location(Some(&event), CGPoint::new(50.0, 50.0));
        CGEvent::set_integer_value_field(
            Some(&event),
            CGEventField::ScrollWheelEventPointDeltaAxis1,
            1,
        );
        CGEvent::set_integer_value_field(
            Some(&event),
            CGEventField::MouseEventWindowUnderMousePointerThatCanHandleThisEvent,
            99,
        );
        notify(&mut watch, &event, CGEventType::ScrollWheel);
        assert!(!watch.signals.changed.load(Ordering::Acquire));
        CGEvent::set_integer_value_field(
            Some(&event),
            CGEventField::MouseEventWindowUnderMousePointerThatCanHandleThisEvent,
            42,
        );
        notify(&mut watch, &event, CGEventType::ScrollWheel);
        assert!(watch.signals.changed.swap(false, Ordering::AcqRel));
        CGEvent::set_location(Some(&event), CGPoint::new(101.0, 50.0));
        notify(&mut watch, &event, CGEventType::ScrollWheel);
        assert!(!watch.signals.changed.load(Ordering::Acquire));
    }
    #[test]
    fn typing_and_shortcuts_are_ignored_while_escape_and_tap_failure_are_observed() {
        let mut watch = watch();
        let event = CGEvent::new(None).unwrap();
        CGEvent::set_integer_value_field(Some(&event), CGEventField::EventTargetUnixProcessID, 7);
        CGEvent::set_integer_value_field(Some(&event), CGEventField::KeyboardEventKeycode, 0);
        notify(&mut watch, &event, CGEventType::KeyDown);
        assert!(!watch.signals.changed.load(Ordering::Acquire));
        CGEvent::set_integer_value_field(Some(&event), CGEventField::KeyboardEventKeycode, 125);
        CGEvent::set_flags(Some(&event), CGEventFlags::MaskCommand);
        notify(&mut watch, &event, CGEventType::KeyDown);
        assert!(!watch.signals.changed.load(Ordering::Acquire));
        CGEvent::set_flags(Some(&event), CGEventFlags::empty());
        notify(&mut watch, &event, CGEventType::KeyDown);
        assert!(watch.signals.changed.swap(false, Ordering::AcqRel));
        CGEvent::set_integer_value_field(Some(&event), CGEventField::KeyboardEventKeycode, 53);
        notify(&mut watch, &event, CGEventType::KeyDown);
        assert!(watch.signals.escaped.load(Ordering::Acquire));
        notify(&mut watch, &event, CGEventType::TapDisabledByTimeout);
        assert!(watch.signals.disabled.load(Ordering::Acquire));
    }
}

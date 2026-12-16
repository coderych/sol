use crate::error::{HostError, HostResult};
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
use objc2_application_services::{AXError, AXIsProcessTrusted, AXUIElement};
use objc2_core_foundation::{CFRetained, CFString, CFType};
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGPreflightPostEventAccess,
};
use std::{
    ptr::NonNull,
    sync::{Arc, Mutex},
    time::Duration,
};

struct Window(CFRetained<AXUIElement>);
// AX IPC can run on a worker. The retained immutable reference is only accessed
// under the target mutex; no AX observer or run-loop object crosses threads.
unsafe impl Send for Window {}
#[derive(Clone)]
pub struct Target {
    process: i32,
    birth: (u64, u64),
    window: Arc<Mutex<Window>>,
}
impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("process", &self.process)
            .finish_non_exhaustive()
    }
}
fn unavailable() -> HostError {
    HostError::new(
        "TARGET_UNAVAILABLE",
        "唤起前的目标窗口已关闭、改变或无法恢复",
    )
}
fn permission() -> HostResult<()> {
    if !unsafe { AXIsProcessTrusted() } || !CGPreflightPostEventAccess() {
        return Err(HostError::new(
            "OS_PERMISSION_DENIED",
            "自动回贴需要系统辅助功能权限",
        ));
    }
    Ok(())
}
pub(super) fn probe() -> HostResult<()> {
    permission()
}
fn birth(pid: i32) -> HostResult<(u64, u64)> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    let read = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if read != size {
        return Err(unavailable());
    }
    let info = unsafe { info.assume_init() };
    if info.pbi_pid != pid as u32
        || info.pbi_status == 5
        || info.pbi_uid != unsafe { libc::geteuid() }
    {
        return Err(unavailable());
    }
    Ok((info.pbi_start_tvsec, info.pbi_start_tvusec))
}
fn attribute(element: &AXUIElement, name: &str) -> HostResult<CFRetained<CFType>> {
    let mut value = std::ptr::null();
    let result = unsafe {
        element.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut value))
    };
    if result != AXError::Success {
        return Err(unavailable());
    }
    let pointer = NonNull::new(value.cast_mut()).ok_or_else(unavailable)?;
    Ok(unsafe { CFRetained::from_raw(pointer) })
}
fn application(pid: i32) -> HostResult<CFRetained<AXUIElement>> {
    let application = unsafe { AXUIElement::new_application(pid) };
    if unsafe { application.set_messaging_timeout(0.2) } != AXError::Success {
        return Err(unavailable());
    }
    Ok(application)
}
fn focused(application: &AXUIElement) -> HostResult<CFRetained<AXUIElement>> {
    attribute(application, "AXFocusedWindow")?
        .downcast()
        .map_err(|_| unavailable())
}
fn verify(target: &Target, window: &AXUIElement) -> HostResult<()> {
    if birth(target.process)? != target.birth {
        return Err(unavailable());
    }
    let mut pid = 0;
    if unsafe { window.pid(NonNull::from(&mut pid)) } != AXError::Success || pid != target.process {
        return Err(unavailable());
    }
    let role = attribute(window, "AXRole")?
        .downcast::<CFString>()
        .map_err(|_| unavailable())?;
    if role.to_string() != "AXWindow" {
        return Err(unavailable());
    }
    Ok(())
}
pub(super) fn remember() -> HostResult<Option<Target>> {
    let process = foreground_id().ok_or_else(unavailable)?;
    if process == std::process::id() as i32 {
        return Ok(None);
    }
    permission()?;
    let birth = birth(process)?;
    let application = application(process)?;
    let window = focused(&application)?;
    if unsafe { window.set_messaging_timeout(0.2) } != AXError::Success {
        return Err(unavailable());
    }
    let target = Target {
        process,
        birth,
        window: Arc::new(Mutex::new(Window(window))),
    };
    verify(
        &target,
        &target
            .window
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .0,
    )?;
    Ok(Some(target))
}
fn modifiers_down() -> bool {
    CGEventSource::flags_state(CGEventSourceStateID::CombinedSessionState).intersects(
        CGEventFlags::MaskShift
            | CGEventFlags::MaskControl
            | CGEventFlags::MaskAlternate
            | CGEventFlags::MaskCommand,
    )
}
/// 用户仍按着快捷键时等待松开，避免输入被组合成其他系统操作。
fn wait_modifiers(timeout: Duration) -> HostResult<()> {
    if super::wait_modifiers_released(timeout, Duration::from_millis(20), modifiers_down) {
        Ok(())
    } else {
        Err(HostError::new(
            "TARGET_UNAVAILABLE",
            "组合键仍按下，请松开修饰键后重试",
        ))
    }
}
/// 当前前台应用 PID；后台低频跟踪据此在目标变化时刷新回贴目标。
pub(super) fn foreground_id() -> Option<i32> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|front| front.processIdentifier())
}
/// `CGEvent::post_to_pid` 不返回逐事件结果，首次序列是否送达无法观测；
/// 因此不盲目重发按键，只在发送前的权限校验这一可观测失败点上等待 20ms 复核一次。
fn post(target: &Target, events: &[CFRetained<CGEvent>]) -> HostResult<()> {
    if let Err(error) = permission() {
        std::thread::sleep(Duration::from_millis(20));
        permission().map_err(|_| error)?;
    }
    for event in events {
        CGEvent::post_to_pid(target.process, Some(event));
    }
    Ok(())
}
pub(super) fn target_usable(target: &Target) -> bool {
    let window = target
        .window
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    verify(target, &window.0).is_ok()
        && NSRunningApplication::runningApplicationWithProcessIdentifier(target.process)
            .is_some_and(|app| !app.isTerminated())
}

pub(super) fn restore_focus(target: Target) {
    let window = target
        .window
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if verify(&target, &window.0).is_err() {
        return;
    }
    if foreground_id() == Some(target.process) {
        return;
    }
    let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(target.process)
    else {
        return;
    };
    if app.isTerminated() {
        return;
    }
    #[allow(deprecated)]
    let options = NSApplicationActivationOptions::ActivateIgnoringOtherApps;
    let _ = app.activateWithOptions(options);
    let _ = unsafe { window.0.perform_action(&CFString::from_str("AXRaise")) };
}

pub(super) fn paste(target: Option<Target>) -> HostResult<()> {
    permission()?;
    let target = target.ok_or_else(unavailable)?;
    let window = target
        .window
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    verify(&target, &window.0)?;
    wait_modifiers(Duration::from_millis(1000))?;
    // Prepare every event before changing focus. Post to this PID rather than
    // the global event tap, so a late focus change cannot paste into another app.
    let mut events = Vec::new();
    for (key, down, flags) in [
        (55, true, CGEventFlags::MaskCommand),
        (9, true, CGEventFlags::MaskCommand),
        (9, false, CGEventFlags::MaskCommand),
        (55, false, CGEventFlags::empty()),
    ] {
        let event = CGEvent::new_keyboard_event(None, key, down).ok_or_else(unavailable)?;
        CGEvent::set_flags(Some(&event), flags);
        events.push(event);
    }
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(target.process)
        .ok_or_else(unavailable)?;
    // macOS 14 起激活是协作式的；从启动器切回原应用时显式要求忽略其他应用，
    // 否则目标可能只收到 AXRaise 却始终没有成为前台。
    #[allow(deprecated)]
    let options = NSApplicationActivationOptions::ActivateIgnoringOtherApps;
    if app.isTerminated() || !app.activateWithOptions(options) {
        return Err(unavailable());
    }
    if unsafe { window.0.perform_action(&CFString::from_str("AXRaise")) } != AXError::Success {
        return Err(unavailable());
    }
    let application = application(target.process)?;
    if focused(&application)? != window.0
        && unsafe {
            application
                .set_attribute_value(&CFString::from_str("AXFocusedWindow"), window.0.as_ref())
        } != AXError::Success
    {
        return Err(unavailable());
    }
    for _ in 0..50 {
        if NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .is_some_and(|front| front.processIdentifier() == target.process)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    verify(&target, &window.0)?;
    if NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .is_none_or(|front| front.processIdentifier() != target.process)
        || focused(&application)? != window.0
    {
        return Err(unavailable());
    }
    wait_modifiers(Duration::from_millis(500))?;
    post(&target, &events)
}

use crate::error::{HostError, HostResult};
use std::{
    collections::HashMap,
    ptr,
    sync::{LazyLock, Mutex},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    Graphics::Dwm::DwmFlush,
    UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetPropW, GetWindowDisplayAffinity,
        GetWindowLongPtrW, GetWindowThreadProcessId, IsWindow, IsWindowVisible, RemovePropW,
        SetPropW, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    },
};

const PROPERTY: windows::core::PCWSTR = windows::core::w!("Sol.RecordingDisplayAffinity");
fn marker() -> *mut std::ffi::c_void {
    ptr::NonNull::<u8>::dangling().as_ptr().cast()
}
fn error() -> HostError {
    HostError::new("OS_PERMISSION_DENIED", "系统无法从录制中排除 Sol 窗口")
}
fn window_error(window: HWND, operation: &str) -> HostError {
    let cause = std::io::Error::last_os_error();
    let mut class = [0u16; 256];
    let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    let error = HostError::with_detail(
        "OS_PERMISSION_DENIED",
        "系统无法从录制中排除 Sol 窗口",
        format!(
            "{operation}: class={} style={:#x} ex_style={:#x} visible={} error={cause}",
            String::from_utf16_lossy(&class[..length.max(0) as usize]),
            unsafe { GetWindowLongPtrW(window, GWL_STYLE) },
            unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) },
            unsafe { IsWindowVisible(window) } != 0,
        ),
    );
    log::warn!(
        "录制窗口保护失败：{}",
        error.detail.as_deref().unwrap_or("")
    );
    error
}
#[derive(Default)]
struct State {
    leases: usize,
    generation: u64,
    windows: HashMap<usize, u32>,
}
static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));
fn own(window: HWND) -> bool {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, &mut process) };
    process == std::process::id()
}
unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> i32 {
    if own(window) && relevant(window) {
        unsafe { &mut *(data as *mut Vec<usize>) }.push(window as usize);
    }
    1
}
fn relevant(window: HWND) -> bool {
    if unsafe { IsWindow(window) } == 0 {
        return false;
    }
    let mut class = [0u16; 32];
    let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    let class = String::from_utf16_lossy(&class[..length.max(0) as usize]);
    // 透明分层 WebView2 窗口在 Windows 上启用 WDA_EXCLUDEFROMCAPTURE 会导致整窗变黑。
    let ex_style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) };
    const LAYERED_OR_NOREDIRECTION: isize = 0x0008_0000 | 0x0020_0000;
    if (ex_style & LAYERED_OR_NOREDIRECTION) != 0 {
        return false;
    }
    // Tao 的消息目标不显示内容；隐藏的原生代理/弹层还没有 DWM 内容。
    // 普通应用的隐藏预创建窗口仍需在显示前保护。
    class != "Tao Thread Event Target"
        && (unsafe { IsWindowVisible(window) } != 0
            || !matches!(
                class.as_str(),
                "tray_icon_app" | "global_hotkey_app" | "tooltips_class32" | "#32770"
            ))
}
impl State {
    fn protect(&mut self, window: HWND) -> HostResult<bool> {
        if unsafe { IsWindow(window) } == 0 || !relevant(window) {
            return Ok(false);
        }
        if !own(window) {
            return Err(error());
        }
        let mut previous = 0;
        if unsafe { GetWindowDisplayAffinity(window, &mut previous) } == 0 {
            if !relevant(window) {
                return Ok(false);
            }
            return Err(window_error(window, "GetWindowDisplayAffinity"));
        }
        if self.windows.contains_key(&(window as usize))
            && unsafe { GetPropW(window, PROPERTY.as_ptr()) } == marker()
            && previous == WDA_EXCLUDEFROMCAPTURE
        {
            return Ok(false);
        }
        // 原生窗口属性随 HWND 销毁，防止句柄复用后恢复到另一窗口。
        if unsafe { SetPropW(window, PROPERTY.as_ptr(), marker()) } == 0 {
            return Err(window_error(window, "SetPropW"));
        }
        if unsafe { SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE) } == 0 {
            if !relevant(window) || unsafe { IsWindowVisible(window) } == 0 {
                unsafe { RemovePropW(window, PROPERTY.as_ptr()) };
                return Ok(false);
            }
            let error = window_error(window, "SetWindowDisplayAffinity");
            unsafe { RemovePropW(window, PROPERTY.as_ptr()) };
            return Err(error);
        }
        self.windows.insert(window as usize, previous);
        if previous != WDA_EXCLUDEFROMCAPTURE && unsafe { IsWindowVisible(window) } != 0 {
            self.generation += 1;
        }
        Ok(true)
    }
    fn sync(&mut self) -> HostResult<u64> {
        let mut windows: Vec<usize> = Vec::new();
        if unsafe { EnumWindows(Some(collect), &mut windows as *mut _ as LPARAM) } == 0 {
            return Err(error());
        }
        self.windows.retain(|window, _| {
            (unsafe { GetPropW(*window as HWND, PROPERTY.as_ptr()) }) == marker()
        });
        let mut changed = false;
        for window in windows {
            changed |= self.protect(window as HWND)?;
        }
        if changed && unsafe { DwmFlush() } < 0 {
            return Err(error());
        }
        Ok(self.generation)
    }
}
// 进程内重叠任务共用租约；最后一个采集线程退出才恢复原始保护设置。
pub(super) struct Lease;
impl Lease {
    pub fn new() -> HostResult<Self> {
        STATE
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .leases += 1;
        let lease = Self;
        lease.sync()?;
        Ok(lease)
    }
    pub fn sync(&self) -> HostResult<u64> {
        STATE
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .sync()
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
        state.leases -= 1;
        if state.leases != 0 {
            return;
        }
        for (window, previous) in state.windows.drain() {
            let window = window as HWND;
            if own(window) && unsafe { GetPropW(window, PROPERTY.as_ptr()) } == marker() {
                let mut current = 0;
                if unsafe { GetWindowDisplayAffinity(window, &mut current) } != 0
                    && current == WDA_EXCLUDEFROMCAPTURE
                    && unsafe { SetWindowDisplayAffinity(window, previous) } == 0
                {
                    log::warn!("录制结束后无法恢复 Sol 窗口捕获保护");
                }
                unsafe { RemovePropW(window, PROPERTY.as_ptr()) };
            }
        }
        unsafe { DwmFlush() };
    }
}
pub(super) fn protect_window<R: tauri::Runtime>(window: &tauri::Window<R>) -> HostResult<()> {
    let native = window.hwnd().map_err(|_| error())?.0.cast();
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    if state.leases != 0 && state.protect(native)? && unsafe { DwmFlush() } < 0 {
        return Err(error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SW_SHOWNOACTIVATE, ShowWindow, WDA_NONE, WS_POPUP,
    };
    struct Window(HWND);
    impl Window {
        fn new() -> Self {
            let window = unsafe {
                CreateWindowExW(
                    0,
                    windows::core::w!("STATIC").as_ptr(),
                    ptr::null(),
                    WS_POPUP,
                    0,
                    0,
                    100,
                    100,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null(),
                )
            };
            assert!(!window.is_null(), "{}", std::io::Error::last_os_error());
            Self(window)
        }
        fn affinity(&self) -> u32 {
            let mut result = 0;
            assert_ne!(unsafe { GetWindowDisplayAffinity(self.0, &mut result) }, 0);
            result
        }
    }
    impl Drop for Window {
        fn drop(&mut self) {
            unsafe { DestroyWindow(self.0) };
        }
    }
    #[test]
    fn overlapping_leases_protect_new_windows_and_restore_only_owned_original_affinity() {
        let first = Window::new();
        let protected = Window::new();
        assert_ne!(
            unsafe { SetWindowDisplayAffinity(protected.0, WDA_EXCLUDEFROMCAPTURE) },
            0
        );
        let a = Lease::new().unwrap();
        let generation = a.sync().unwrap();
        assert_eq!(first.affinity(), WDA_EXCLUDEFROMCAPTURE);
        let b = Lease::new().unwrap();
        let later = Window::new();
        assert_eq!(b.sync().unwrap(), generation);
        assert_eq!(later.affinity(), WDA_EXCLUDEFROMCAPTURE);
        unsafe { ShowWindow(later.0, SW_SHOWNOACTIVATE) };
        assert_ne!(unsafe { SetWindowDisplayAffinity(later.0, WDA_NONE) }, 0);
        assert!(b.sync().unwrap() > generation);
        assert_eq!(later.affinity(), WDA_EXCLUDEFROMCAPTURE);
        drop(a);
        assert_eq!(first.affinity(), WDA_EXCLUDEFROMCAPTURE);
        drop(later);
        b.sync().unwrap();
        drop(b);
        assert_eq!(first.affinity(), WDA_NONE);
        assert_eq!(protected.affinity(), WDA_EXCLUDEFROMCAPTURE);
        assert!(unsafe { GetPropW(first.0, PROPERTY.as_ptr()) }.is_null());
    }
}

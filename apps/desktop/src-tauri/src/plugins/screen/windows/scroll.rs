use super::{Descriptor, Dpi, Identity, Source, desktop, unavailable, window};
use crate::{
    error::{HostError, HostResult},
    plugins::screen::Rect,
};
use std::{
    collections::HashMap,
    ptr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

fn point(rect: Rect) -> HostResult<POINT> {
    Ok(POINT {
        x: i32::try_from(i64::from(rect.x) + i64::from(rect.width) / 2)
            .map_err(|_| unavailable())?,
        y: i32::try_from(i64::from(rect.y) + i64::from(rect.height) / 2)
            .map_err(|_| unavailable())?,
    })
}
pub(crate) struct Target {
    original: Descriptor,
    region: Rect,
}
impl Target {
    pub(in crate::plugins::screen) fn new(source: &Source, region: Rect) -> HostResult<Self> {
        source.verify()?;
        let _dpi = Dpi::new()?;
        let handle = match source.identity {
            Identity::Window { handle, .. } => handle,
            Identity::Display { .. } => {
                (unsafe { GetAncestor(WindowFromPoint(point(region)?), GA_ROOT) }) as usize
            }
        };
        let original = window(handle)?;
        region.contained(original.bounds)?;
        Ok(Self { original, region })
    }
    pub fn scroll(&self) -> HostResult<()> {
        let _dpi = Dpi::new()?;
        desktop()?;
        let Identity::Window { handle, .. } = self.original.identity else {
            return Err(unavailable());
        };
        let current = window(handle)?;
        if current.identity != self.original.identity
            || current.bounds != self.original.bounds
            || current.scale_factor != self.original.scale_factor
        {
            return Err(unavailable());
        }
        let point = point(self.region)?;
        if !(i16::MIN as i32..=i16::MAX as i32).contains(&point.x)
            || !(i16::MIN as i32..=i16::MAX as i32).contains(&point.y)
        {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "目标坐标超过 Windows 滚动消息范围",
            ));
        }
        let target = unsafe { WindowFromPoint(point) };
        if unsafe { GetAncestor(target, GA_ROOT) } as usize != handle {
            return Err(unavailable());
        }
        let coordinates = (point.x as u16 as u32) | ((point.y as u16 as u32) << 16);
        let mut result = 0;
        if unsafe {
            SendMessageTimeoutW(
                target,
                WM_MOUSEWHEEL,
                ((-120i16 as u16 as u32) << 16) as usize,
                coordinates as isize,
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                500,
                &mut result,
            )
        } == 0
        {
            return Err(HostError::new(
                "OS_PERMISSION_DENIED",
                "目标未接受滚动消息，请改用手动模式",
            ));
        }
        let current = window(handle)?;
        if current.identity != self.original.identity || current.bounds != self.original.bounds {
            return Err(unavailable());
        }
        Ok(())
    }
}

struct Watch {
    region: Rect,
    target: Option<usize>,
    pending: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
    dragging: bool,
}
fn watches() -> &'static Mutex<HashMap<u32, Watch>> {
    static WATCHES: OnceLock<Mutex<HashMap<u32, Watch>>> = OnceLock::new();
    WATCHES.get_or_init(Default::default)
}
unsafe extern "system" fn wheel(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 {
        let event = unsafe { &*(data as *const MSLLHOOKSTRUCT) };
        let mut watches = watches().lock().unwrap_or_else(|error| error.into_inner());
        if let Some(watch) = watches.get_mut(&unsafe { GetCurrentThreadId() }) {
            let rect = watch.region;
            let inside = event.pt.x >= rect.x
                && event.pt.y >= rect.y
                && i64::from(event.pt.x) < i64::from(rect.x) + i64::from(rect.width)
                && i64::from(event.pt.y) < i64::from(rect.y) + i64::from(rect.height);
            let relevant = watch.target.map_or(inside,|target| unsafe { GetAncestor(WindowFromPoint(event.pt), GA_ROOT) } as usize == target);
            let message = message as u32;
            if message == WM_LBUTTONDOWN {
                watch.dragging = relevant;
            }
            if relevant
                && (message == WM_MOUSEWHEEL
                    || (watch.dragging && matches!(message, WM_MOUSEMOVE | WM_LBUTTONUP)))
            {
                watch.pending.fetch_add(1, Ordering::Release);
            }
            if message == WM_LBUTTONUP {
                watch.dragging = false;
            }
        }
    }
    unsafe { CallNextHookEx(ptr::null_mut(), code, message, data) }
}
unsafe extern "system" fn keyboard(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 && matches!(message as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        let event = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
        if matches!(
            event.vkCode as u16,
            VK_ESCAPE | VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END | VK_SPACE
        ) {
            let watches = watches().lock().unwrap_or_else(|error| error.into_inner());
            if let Some(watch) = watches.get(&unsafe { GetCurrentThreadId() }) {
                let foreground = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT) };
                let relevant = if let Some(target) = watch.target {
                    foreground as usize == target
                } else {
                    let mut bounds = windows_sys::Win32::Foundation::RECT::default();
                    let mut process = 0;
                    unsafe { GetWindowThreadProcessId(foreground, &mut process) };
                    process != std::process::id()
                        && unsafe { GetWindowRect(foreground, &mut bounds) } != 0
                        && i64::from(bounds.left)
                            < i64::from(watch.region.x) + i64::from(watch.region.width)
                        && i64::from(bounds.top)
                            < i64::from(watch.region.y) + i64::from(watch.region.height)
                        && bounds.right > watch.region.x
                        && bounds.bottom > watch.region.y
                };
                if relevant {
                    if event.vkCode as u16 == VK_ESCAPE {
                        watch.cancelled.store(true, Ordering::Release);
                    } else {
                        watch.pending.fetch_add(1, Ordering::Release);
                    }
                }
            }
        }
    }
    unsafe { CallNextHookEx(ptr::null_mut(), code, message, data) }
}
pub(crate) struct Wheel {
    thread: u32,
    worker: Option<std::thread::JoinHandle<()>>,
    pending: Arc<AtomicU64>,
    consumed: AtomicU64,
    cancelled: Arc<AtomicBool>,
}
impl Wheel {
    pub(in crate::plugins::screen) fn new(source: &Source, region: Rect) -> HostResult<Self> {
        source.verify()?;
        let target = match source.identity {
            Identity::Window { handle, .. } => Some(handle),
            _ => None,
        };
        let pending = Arc::new(AtomicU64::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancellation = cancelled.clone();
        let events = pending.clone();
        let (ready, receive) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _dpi = match Dpi::new() {
                Ok(dpi) => dpi,
                Err(error) => {
                    let _ = ready.send(Err(error));
                    return;
                }
            };
            let id = unsafe { GetCurrentThreadId() };
            let mut message = MSG::default();
            unsafe { PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_NOREMOVE) };
            watches()
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .insert(
                    id,
                    Watch {
                        region,
                        target,
                        pending: events,
                        cancelled: cancellation,
                        dragging: false,
                    },
                );
            let hook = unsafe {
                SetWindowsHookExW(WH_MOUSE_LL, Some(wheel), GetModuleHandleW(ptr::null()), 0)
            };
            let keys = unsafe {
                SetWindowsHookExW(
                    WH_KEYBOARD_LL,
                    Some(keyboard),
                    GetModuleHandleW(ptr::null()),
                    0,
                )
            };
            if hook.is_null() || keys.is_null() {
                if !hook.is_null() {
                    unsafe { UnhookWindowsHookEx(hook) };
                }
                if !keys.is_null() {
                    unsafe { UnhookWindowsHookEx(keys) };
                }
                watches()
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .remove(&id);
                let _ = ready.send(Err(HostError::new(
                    "OS_PERMISSION_DENIED",
                    "无法监听目标区域的滚动事件",
                )));
                return;
            }
            if ready.send(Ok(id)).is_ok() {
                while unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) } > 0 {
                    unsafe {
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
            }
            unsafe { UnhookWindowsHookEx(hook) };
            unsafe { UnhookWindowsHookEx(keys) };
            watches()
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(&id);
        });
        match receive.recv() {
            Ok(Ok(thread)) => Ok(Self {
                thread,
                worker: Some(worker),
                pending,
                consumed: AtomicU64::new(0),
                cancelled,
            }),
            result => {
                let _ = worker.join();
                Err(result
                    .ok()
                    .and_then(Result::err)
                    .unwrap_or_else(|| HostError::new("IO_ERROR", "滚动监听线程未启动")))
            }
        }
    }
    pub fn pending(&self) -> HostResult<bool> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(HostError::new("CANCELLED", "长图已由 Esc 取消"));
        }
        if self
            .worker
            .as_ref()
            .is_none_or(|worker| worker.is_finished())
        {
            return Err(HostError::new("IO_ERROR", "滚动监听已中断"));
        }
        let current = self.pending.load(Ordering::Acquire);
        Ok(self.consumed.swap(current, Ordering::AcqRel) != current)
    }
}
impl Drop for Wheel {
    fn drop(&mut self) {
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

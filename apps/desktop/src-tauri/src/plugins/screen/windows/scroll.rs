use super::{Dpi, Identity, Source, desktop, unavailable};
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
    region: Rect,
}
impl Target {
    pub(in crate::plugins::screen) fn new(source: &Source, region: Rect) -> HostResult<Self> {
        source.verify()?;
        let _dpi = Dpi::new()?;
        desktop()?;
        let _ = point(region)?;
        Ok(Self { region })
    }
    pub fn scroll(&self) -> HostResult<()> {
        let _dpi = Dpi::new()?;
        desktop()?;
        let pt = point(self.region)?;
        // Ensure cursor is inside the scroll region, then inject a real hardware-level
        // mouse wheel event via SendInput (works on Chromium/Electron/VS Code/native apps).
        let mut cur = POINT::default();
        let in_region = unsafe { GetCursorPos(&mut cur) } != 0
            && cur.x >= self.region.x
            && cur.y >= self.region.y
            && i64::from(cur.x) < i64::from(self.region.x) + i64::from(self.region.width)
            && i64::from(cur.y) < i64::from(self.region.y) + i64::from(self.region.height);
        if !in_region {
            unsafe { SetCursorPos(pt.x, pt.y) };
        }
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: (-360i32) as u32,
                    dwFlags: MOUSEEVENTF_WHEEL,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let sent = unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
        if sent == 0 {
            return Err(HostError::new(
                "OS_PERMISSION_DENIED",
                "系统拒绝发送滚动事件，请改用手动滚动模式",
            ));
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

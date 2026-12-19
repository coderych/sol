//! Windows 非抢焦 overlay 覆盖层的快捷键拦截转发。
//! 截图/录屏选区与标注期间覆盖层带有 `WS_EX_NOACTIVATE` 以保持下方浏览器/应用的焦点不丢失；
//! 当覆盖层可见且未鼠标穿透时，临时注册 Esc 并挂接低级键盘钩子，将 Esc / Enter / Space /
//! 方向键 / Delete / Ctrl+Z / Ctrl+Y / Ctrl+S 直接转发给覆盖层 WebView 并吞掉按键，避免透传到底层窗口。
//! 覆盖层隐藏、关闭、进入穿透录制或切回普通预览窗口后立即卸载钩子并退出钩子线程。

use tauri::AppHandle;

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::plugins::sessions;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, OnceLock};
    use tauri::Manager;
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::Threading::GetCurrentThreadId,
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_CONTROL,
                VK_DELETE, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT, VK_SHIFT,
                VK_SPACE, VK_UP,
            },
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, HHOOK,
                KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PostThreadMessageW, SetWindowsHookExW,
                TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_HOTKEY, WM_KEYDOWN,
                WM_QUIT, WM_SYSKEYDOWN,
            },
        },
    };

    static OPENING: AtomicUsize = AtomicUsize::new(0);

    pub struct OpeningSelection;

    impl OpeningSelection {
        pub fn new(app: &AppHandle) -> Self {
            // 首次创建 WebView 可能晚于 Alt 松开，不能等窗口显示后才处理系统菜单。
            OPENING.fetch_add(1, Ordering::Relaxed);
            let _ = app.run_on_main_thread(guard_system_menu);
            Self
        }
    }

    impl Drop for OpeningSelection {
        fn drop(&mut self) {
            OPENING.fetch_sub(1, Ordering::Relaxed);
        }
    }

    // Alt+字母由全局快捷键接收，若先松 Alt，前台 Sol 窗口仍会收到裸 Alt 的系统菜单命令。
    // 菜单循环会捕获鼠标并阻塞 WebView2，选区期间只拦截这一种命令。
    unsafe extern "system" fn menu_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        id: usize,
        _: usize,
    ) -> LRESULT {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SC_KEYMENU, WM_NCDESTROY, WM_SYSCOMMAND,
        };
        if msg == WM_SYSCOMMAND
            && wparam as u32 & 0xfff0 == SC_KEYMENU
            && lparam == 0
            && (OPENING.load(Ordering::Relaxed) != 0 || current_target().is_some())
        {
            return 0;
        }
        if msg == WM_NCDESTROY {
            unsafe { RemoveWindowSubclass(hwnd, Some(menu_proc), id) };
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    fn guard_system_menu() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EndMenu, GUI_SYSTEMMENUMODE, GUITHREADINFO, GetGUIThreadInfo,
        };
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            if GetGUIThreadInfo(GetCurrentThreadId(), &mut info) == 0
                || info.hwndActive.is_null()
                || info.hwndActive != GetForegroundWindow()
            {
                return;
            }
            SetWindowSubclass(info.hwndActive, Some(menu_proc), 1, 0);
            // 冷启动时可能在覆盖层显示前就已松开 Alt。
            if info.flags & GUI_SYSTEMMENUMODE != 0 {
                EndMenu();
            }
        }
    }

    #[derive(Clone)]
    struct Target {
        window_hwnd: usize,
        webview_label: String,
    }

    struct Worker {
        thread_id: u32,
        handle: std::thread::JoinHandle<()>,
    }

    fn target_slot() -> &'static Mutex<Option<Target>> {
        static TARGET: OnceLock<Mutex<Option<Target>>> = OnceLock::new();
        TARGET.get_or_init(|| Mutex::new(None))
    }

    fn worker_slot() -> &'static Mutex<Option<Worker>> {
        static WORKER: OnceLock<Mutex<Option<Worker>>> = OnceLock::new();
        WORKER.get_or_init(|| Mutex::new(None))
    }

    fn app_slot() -> &'static Mutex<Option<AppHandle>> {
        static APP: OnceLock<Mutex<Option<AppHandle>>> = OnceLock::new();
        APP.get_or_init(|| Mutex::new(None))
    }

    #[derive(Clone, Copy)]
    struct ForwardedKey {
        key: &'static str,
        code: &'static str,
        ctrl: bool,
        shift: bool,
        escape: bool,
    }

    const ESCAPE: ForwardedKey = ForwardedKey {
        key: "Escape",
        code: "Escape",
        ctrl: false,
        shift: false,
        escape: true,
    };

    #[test]
    fn escape_during_shortcut_release_stays_in_selection() {
        for (ctrl, alt) in [(false, false), (true, false), (false, true)] {
            assert!(map_key(u32::from(VK_ESCAPE), ctrl, false, alt).is_some_and(|key| key.escape));
        }
    }

    fn map_key(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<ForwardedKey> {
        // 快捷键的修饰键可能尚未松开，此时 Alt+Esc 会让前台 Sol 窗口失焦。
        if vk == u32::from(VK_ESCAPE) {
            return Some(ESCAPE);
        }
        if alt {
            return None;
        }
        if ctrl {
            return match vk {
                0x5A => Some(ForwardedKey {
                    key: "z",
                    code: "KeyZ",
                    ctrl: true,
                    shift,
                    escape: false,
                }),
                0x59 if !shift => Some(ForwardedKey {
                    key: "y",
                    code: "KeyY",
                    ctrl: true,
                    shift: false,
                    escape: false,
                }),
                0x53 if !shift => Some(ForwardedKey {
                    key: "s",
                    code: "KeyS",
                    ctrl: true,
                    shift: false,
                    escape: false,
                }),
                _ => None,
            };
        }
        match vk as u16 {
            VK_RETURN if !shift => Some(ForwardedKey {
                key: "Enter",
                code: "Enter",
                ctrl: false,
                shift: false,
                escape: false,
            }),
            VK_SPACE if !shift => Some(ForwardedKey {
                key: " ",
                code: "Space",
                ctrl: false,
                shift: false,
                escape: false,
            }),
            VK_DELETE if !shift => Some(ForwardedKey {
                key: "Delete",
                code: "Delete",
                ctrl: false,
                shift: false,
                escape: false,
            }),
            VK_UP => Some(ForwardedKey {
                key: "ArrowUp",
                code: "ArrowUp",
                ctrl: false,
                shift,
                escape: false,
            }),
            VK_DOWN => Some(ForwardedKey {
                key: "ArrowDown",
                code: "ArrowDown",
                ctrl: false,
                shift,
                escape: false,
            }),
            VK_LEFT => Some(ForwardedKey {
                key: "ArrowLeft",
                code: "ArrowLeft",
                ctrl: false,
                shift,
                escape: false,
            }),
            VK_RIGHT => Some(ForwardedKey {
                key: "ArrowRight",
                code: "ArrowRight",
                ctrl: false,
                shift,
                escape: false,
            }),
            _ => None,
        }
    }

    fn dispatch(webview_label: String, key: ForwardedKey) {
        let Some(app) = app_slot().lock().unwrap_or_else(|e| e.into_inner()).clone() else {
            return;
        };
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if key.escape {
                if let Some(session) = sessions::active_selection_overlay(&handle)
                    && session.webview.as_deref() == Some(&webview_label)
                {
                    sessions::escape_selection(&handle, &session);
                }
                return;
            }
            if let Some(view) = handle.get_webview(&webview_label) {
                let _ = view.eval(format!(
                    "window.dispatchEvent(new KeyboardEvent('keydown', {{ key: {:?}, code: {:?}, ctrlKey: {}, shiftKey: {}, bubbles: true, cancelable: true }}));",
                    key.key, key.code, key.ctrl, key.shift
                ));
            }
        });
    }

    fn current_target() -> Option<Target> {
        target_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
            let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
            if let Some(target) = current_target()
                && (info.vkCode == u32::from(VK_ESCAPE)
                    || ((info.flags & LLKHF_INJECTED) == 0
                        && unsafe { GetForegroundWindow() } as usize != target.window_hwnd))
            {
                let ctrl = unsafe { GetAsyncKeyState(i32::from(VK_CONTROL)) } < 0;
                let shift = unsafe { GetAsyncKeyState(i32::from(VK_SHIFT)) } < 0;
                let alt = unsafe { GetAsyncKeyState(i32::from(VK_MENU)) } < 0;
                if let Some(mapped) = map_key(info.vkCode, ctrl, shift, alt) {
                    dispatch(target.webview_label, mapped);
                    return 1;
                }
            }
        }
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
    }

    fn active_target(app: &AppHandle) -> Option<Target> {
        let session = sessions::active_selection_overlay(app)?;
        let window = app.get_window(&session.window)?;
        let hwnd = window.hwnd().ok()?.0 as usize;
        Some(Target {
            window_hwnd: hwnd,
            webview_label: session.webview?,
        })
    }

    pub fn sync(app: &AppHandle) {
        *app_slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(app.clone());
        let next = active_target(app);
        let mut worker = worker_slot().lock().unwrap_or_else(|e| e.into_inner());
        *target_slot().lock().unwrap_or_else(|e| e.into_inner()) = next.clone();
        if next.is_some() {
            if worker.is_none() {
                let (tx, rx) = std::sync::mpsc::sync_channel::<Option<u32>>(1);
                let Ok(handle) = std::thread::Builder::new()
                    .name("sol-overlay-keys".into())
                    .spawn(move || {
                        let tid = unsafe { GetCurrentThreadId() };
                        let hook: HHOOK = unsafe {
                            SetWindowsHookExW(
                                WH_KEYBOARD_LL,
                                Some(hook_proc),
                                std::ptr::null_mut(),
                                0,
                            )
                        };
                        // 未经钩子拦截的 Esc 由系统直接投递，避免前台 WebView 先消费。
                        let registered = unsafe {
                            RegisterHotKey(
                                std::ptr::null_mut(),
                                1,
                                MOD_NOREPEAT,
                                u32::from(VK_ESCAPE),
                            )
                        } != 0;
                        if !registered {
                            log::warn!("选区 Esc 注册失败：{}", std::io::Error::last_os_error());
                        }
                        if hook.is_null() && !registered {
                            let _ = tx.send(None);
                            return;
                        }
                        let _ = tx.send(Some(tid));
                        let mut msg: MSG = unsafe { std::mem::zeroed() };
                        while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                            if msg.message == WM_HOTKEY {
                                if let Some(target) = current_target() {
                                    dispatch(target.webview_label, ESCAPE);
                                }
                                continue;
                            }
                            unsafe {
                                TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                        }
                        if registered {
                            unsafe { UnregisterHotKey(std::ptr::null_mut(), 1) };
                        }
                        if !hook.is_null() {
                            unsafe { UnhookWindowsHookEx(hook) };
                        }
                    })
                else {
                    return;
                };
                match rx.recv() {
                    Ok(Some(tid)) => {
                        *worker = Some(Worker {
                            thread_id: tid,
                            handle,
                        });
                    }
                    _ => {
                        let _ = handle.join();
                    }
                }
            }
        } else if let Some(existing) = worker.take() {
            unsafe {
                PostThreadMessageW(existing.thread_id, WM_QUIT, 0, 0);
            }
            // 等待旧线程执行完 UnregisterHotKey / UnhookWindowsHookEx 再释放 worker 锁，
            // 避免立即重启选区时 RegisterHotKey 发生竞态失败。
            let _ = existing.handle.join();
        }
    }
}

#[cfg(windows)]
pub(super) use imp::OpeningSelection;

pub(super) fn sync(app: &AppHandle) {
    #[cfg(windows)]
    imp::sync(app);
    #[cfg(not(windows))]
    let _ = app;
}

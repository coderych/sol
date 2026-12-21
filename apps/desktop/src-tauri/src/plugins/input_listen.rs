//! 全局键鼠活动监听（仅用于桌面宠物等陪伴玩法的实时输入反馈）。
//! 隐私边界：只向已授权 `input:listen` 且主动开启监听的 UI 会话实时推送归一化键名/虚拟键码/修饰键或鼠标动作，
//! 不记录、不落盘任何用户输入文本；会话关闭或调用停止接口后立即注销并回收钩子线程。

use super::{bridge, sessions, sessions::Session};
use crate::error::{HostError, HostResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
#[cfg(windows)]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::AppHandle;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyActivityEvent {
    pub key: String,
    pub vk: u32,
    pub modifiers: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub combo: Option<String>,
    pub timestamp: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MouseActivityEvent {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button: Option<&'static str>,
    pub x: i32,
    pub y: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta_x: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta_y: Option<i32>,
    pub timestamp: u64,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartMouseListenerParams {
    #[serde(default)]
    include_move: bool,
}

#[derive(Default)]
struct ListenerState {
    key_subscribers: HashSet<String>,
    #[cfg(windows)]
    key_hook_thread_id: Option<u32>,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    key_stop: Option<Arc<AtomicBool>>,
    mouse_subscribers: HashMap<String, bool>,
    #[cfg(windows)]
    mouse_hook_thread_id: Option<u32>,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    mouse_stop: Option<Arc<AtomicBool>>,
}

fn state() -> &'static Mutex<ListenerState> {
    static STATE: OnceLock<Mutex<ListenerState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ListenerState::default()))
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
static APP_HANDLE: OnceLock<Mutex<Option<AppHandle>>> = OnceLock::new();

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
static KEY_EVENT_TX: OnceLock<Mutex<Option<std::sync::mpsc::SyncSender<KeyActivityEvent>>>> =
    OnceLock::new();

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
static MOUSE_EVENT_TX: OnceLock<Mutex<Option<std::sync::mpsc::SyncSender<MouseActivityEvent>>>> =
    OnceLock::new();

pub async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    if session.webview.is_none() {
        return Err(HostError::new(
            "INVALID_CONTEXT",
            "全局输入监听仅支持 UI 页面会话",
        ));
    }
    match request.method.as_str() {
        "input.startKeyListener" => {
            start_key_for_session(app, &session.id)?;
            Ok(Value::Null)
        }
        "input.stopKeyListener" => {
            stop_key(&session.id);
            Ok(Value::Null)
        }
        "input.startMouseListener" => {
            let params: StartMouseListenerParams = serde_json::from_value(request.params.clone())
                .map_err(|_| {
                HostError::new("INVALID_ARGUMENT", "startMouseListener 参数无效")
            })?;
            start_mouse_for_session(app, &session.id, params.include_move)?;
            Ok(Value::Null)
        }
        "input.stopMouseListener" => {
            stop_mouse(&session.id);
            Ok(Value::Null)
        }
        _ => Err(HostError::new("INVALID_ARGUMENT", "未知输入监听方法")),
    }
}

pub fn revoke(session_id: &str) {
    stop_key(session_id);
    stop_mouse(session_id);
}

fn stop_key(session_id: &str) {
    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
    if !guard.key_subscribers.remove(session_id) {
        return;
    }
    #[cfg(windows)]
    if guard.key_subscribers.is_empty()
        && let Some(thread_id) = guard.key_hook_thread_id.take()
    {
        if let Some(tx_lock) = KEY_EVENT_TX.get() {
            *tx_lock.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        post_quit(thread_id);
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    if guard.key_subscribers.is_empty()
        && let Some(stop) = guard.key_stop.take()
    {
        stop.store(true, Ordering::Release);
        if let Some(tx_lock) = KEY_EVENT_TX.get() {
            *tx_lock.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }
}

fn stop_mouse(session_id: &str) {
    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
    if guard.mouse_subscribers.remove(session_id).is_none() {
        return;
    }
    #[cfg(windows)]
    if guard.mouse_subscribers.is_empty()
        && let Some(thread_id) = guard.mouse_hook_thread_id.take()
    {
        if let Some(tx_lock) = MOUSE_EVENT_TX.get() {
            *tx_lock.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        post_quit(thread_id);
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    if guard.mouse_subscribers.is_empty()
        && let Some(stop) = guard.mouse_stop.take()
    {
        stop.store(true, Ordering::Release);
        if let Some(tx_lock) = MOUSE_EVENT_TX.get() {
            *tx_lock.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }
}

#[cfg(windows)]
fn post_quit(thread_id: u32) {
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
            thread_id,
            windows_sys::Win32::UI::WindowsAndMessaging::WM_QUIT,
            0,
            0,
        );
    }
}

#[cfg(windows)]
fn start_key_for_session(app: &AppHandle, session_id: &str) -> HostResult<()> {
    let app_slot = APP_HANDLE.get_or_init(|| Mutex::new(None));
    *app_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(app.clone());

    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
    guard.key_subscribers.insert(session_id.to_string());
    if guard.key_hook_thread_id.is_some() {
        return Ok(());
    }

    let (tx, rx) = std::sync::mpsc::sync_channel::<KeyActivityEvent>(64);
    let tx_slot = KEY_EVENT_TX.get_or_init(|| Mutex::new(None));
    *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);

    let (tid_tx, tid_rx) = std::sync::mpsc::sync_channel::<Result<u32, String>>(1);
    let aborted = Arc::new(AtomicBool::new(false));
    let worker_aborted = aborted.clone();

    std::thread::Builder::new()
        .name("sol-key-listener".into())
        .spawn(move || {
            windows_hook::run_keyboard_hook_loop(tid_tx, worker_aborted);
        })
        .map_err(|e| {
            guard.key_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            HostError::new("IO_ERROR", format!("无法启动键盘监听线程：{e}"))
        })?;

    let thread_id = match tid_rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(Ok(thread_id)) => thread_id,
        Ok(Err(message)) => {
            guard.key_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(HostError::new("OS_PERMISSION_DENIED", message));
        }
        Err(_) => {
            aborted.store(true, Ordering::Release);
            guard.key_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(HostError::new("TIMEOUT", "全局键盘钩子初始化超时"));
        }
    };

    if let Err(e) = std::thread::Builder::new()
        .name("sol-key-dispatcher".into())
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                dispatch_key_event(&event);
            }
        })
    {
        post_quit(thread_id);
        guard.key_subscribers.remove(session_id);
        *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return Err(HostError::new(
            "IO_ERROR",
            format!("无法启动键盘事件分发线程：{e}"),
        ));
    }

    guard.key_hook_thread_id = Some(thread_id);
    Ok(())
}

#[cfg(windows)]
fn start_mouse_for_session(
    app: &AppHandle,
    session_id: &str,
    include_move: bool,
) -> HostResult<()> {
    let app_slot = APP_HANDLE.get_or_init(|| Mutex::new(None));
    *app_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(app.clone());

    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .mouse_subscribers
        .insert(session_id.to_string(), include_move);
    if guard.mouse_hook_thread_id.is_some() {
        return Ok(());
    }

    let (tx, rx) = std::sync::mpsc::sync_channel::<MouseActivityEvent>(128);
    let tx_slot = MOUSE_EVENT_TX.get_or_init(|| Mutex::new(None));
    *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);

    let (tid_tx, tid_rx) = std::sync::mpsc::sync_channel::<Result<u32, String>>(1);
    let aborted = Arc::new(AtomicBool::new(false));
    let worker_aborted = aborted.clone();

    std::thread::Builder::new()
        .name("sol-mouse-listener".into())
        .spawn(move || {
            windows_hook::run_mouse_hook_loop(tid_tx, worker_aborted);
        })
        .map_err(|e| {
            guard.mouse_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            HostError::new("IO_ERROR", format!("无法启动鼠标监听线程：{e}"))
        })?;

    let thread_id = match tid_rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(Ok(thread_id)) => thread_id,
        Ok(Err(message)) => {
            guard.mouse_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(HostError::new("OS_PERMISSION_DENIED", message));
        }
        Err(_) => {
            aborted.store(true, Ordering::Release);
            guard.mouse_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(HostError::new("TIMEOUT", "全局鼠标钩子初始化超时"));
        }
    };

    if let Err(e) = std::thread::Builder::new()
        .name("sol-mouse-dispatcher".into())
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                dispatch_mouse_event(&event);
            }
        })
    {
        post_quit(thread_id);
        guard.mouse_subscribers.remove(session_id);
        *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return Err(HostError::new(
            "IO_ERROR",
            format!("无法启动鼠标事件分发线程：{e}"),
        ));
    }

    guard.mouse_hook_thread_id = Some(thread_id);
    Ok(())
}

#[cfg(target_os = "macos")]
fn start_key_for_session(app: &AppHandle, session_id: &str) -> HostResult<()> {
    let app_slot = APP_HANDLE.get_or_init(|| Mutex::new(None));
    *app_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(app.clone());

    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
    guard.key_subscribers.insert(session_id.to_string());
    if guard.key_stop.is_some() {
        return Ok(());
    }

    let (tx, rx) = std::sync::mpsc::sync_channel::<KeyActivityEvent>(64);
    let tx_slot = KEY_EVENT_TX.get_or_init(|| Mutex::new(None));
    *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);

    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<HostResult<()>>(1);

    std::thread::Builder::new()
        .name("sol-macos-key-listener".into())
        .spawn(move || {
            macos_hook::run_keyboard_tap(worker_stop, ready_tx);
        })
        .map_err(|e| HostError::new("IO_ERROR", format!("无法启动 macOS 键盘监听线程：{e}")))?;

    match ready_rx.recv_timeout(std::time::Duration::from_secs(3)) {
        Ok(Ok(())) => {
            guard.key_stop = Some(stop);
        }
        Ok(Err(err)) => {
            guard.key_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(err);
        }
        Err(_) => {
            stop.store(true, Ordering::Release);
            guard.key_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(HostError::new("TIMEOUT", "macOS 键盘监听初始化超时"));
        }
    }

    if let Err(e) = std::thread::Builder::new()
        .name("sol-key-dispatcher".into())
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                dispatch_key_event(&event);
            }
        })
    {
        if let Some(stop) = guard.key_stop.take() {
            stop.store(true, Ordering::Release);
        }
        guard.key_subscribers.remove(session_id);
        *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return Err(HostError::new(
            "IO_ERROR",
            format!("无法启动键盘事件分发线程：{e}"),
        ));
    }

    Ok(())
}

#[cfg(target_os = "macos")]
fn start_mouse_for_session(
    app: &AppHandle,
    session_id: &str,
    include_move: bool,
) -> HostResult<()> {
    let app_slot = APP_HANDLE.get_or_init(|| Mutex::new(None));
    *app_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(app.clone());

    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .mouse_subscribers
        .insert(session_id.to_string(), include_move);
    if guard.mouse_stop.is_some() {
        return Ok(());
    }

    let (tx, rx) = std::sync::mpsc::sync_channel::<MouseActivityEvent>(128);
    let tx_slot = MOUSE_EVENT_TX.get_or_init(|| Mutex::new(None));
    *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);

    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<HostResult<()>>(1);

    std::thread::Builder::new()
        .name("sol-macos-mouse-listener".into())
        .spawn(move || {
            macos_hook::run_mouse_tap(worker_stop, ready_tx);
        })
        .map_err(|e| {
            guard.mouse_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            HostError::new("IO_ERROR", format!("无法启动 macOS 鼠标监听线程：{e}"))
        })?;

    match ready_rx.recv_timeout(std::time::Duration::from_secs(3)) {
        Ok(Ok(())) => {
            guard.mouse_stop = Some(stop);
        }
        Ok(Err(err)) => {
            guard.mouse_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(err);
        }
        Err(_) => {
            stop.store(true, Ordering::Release);
            guard.mouse_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(HostError::new("TIMEOUT", "macOS 鼠标监听初始化超时"));
        }
    }

    if let Err(e) = std::thread::Builder::new()
        .name("sol-mouse-dispatcher".into())
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                dispatch_mouse_event(&event);
            }
        })
    {
        if let Some(stop) = guard.mouse_stop.take() {
            stop.store(true, Ordering::Release);
        }
        guard.mouse_subscribers.remove(session_id);
        *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return Err(HostError::new(
            "IO_ERROR",
            format!("无法启动鼠标事件分发线程：{e}"),
        ));
    }

    Ok(())
}

#[cfg(target_os = "linux")]
fn start_key_for_session(app: &AppHandle, session_id: &str) -> HostResult<()> {
    let app_slot = APP_HANDLE.get_or_init(|| Mutex::new(None));
    *app_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(app.clone());

    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
    guard.key_subscribers.insert(session_id.to_string());
    if guard.key_stop.is_some() {
        return Ok(());
    }

    let (tx, rx) = std::sync::mpsc::sync_channel::<KeyActivityEvent>(64);
    let tx_slot = KEY_EVENT_TX.get_or_init(|| Mutex::new(None));
    *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);

    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<HostResult<()>>(1);

    std::thread::Builder::new()
        .name("sol-linux-key-listener".into())
        .spawn(move || {
            linux_hook::run_key_loop(worker_stop, ready_tx);
        })
        .map_err(|e| {
            guard.key_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            HostError::new("IO_ERROR", format!("无法启动 Linux 键盘监听线程：{e}"))
        })?;

    match ready_rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(Ok(())) => guard.key_stop = Some(stop),
        Ok(Err(err)) => {
            guard.key_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(err);
        }
        Err(_) => {
            stop.store(true, Ordering::Release);
            guard.key_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(HostError::new("TIMEOUT", "Linux 键盘监听初始化超时"));
        }
    }

    if let Err(e) = std::thread::Builder::new()
        .name("sol-key-dispatcher".into())
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                dispatch_key_event(&event);
            }
        })
    {
        if let Some(stop) = guard.key_stop.take() {
            stop.store(true, Ordering::Release);
        }
        guard.key_subscribers.remove(session_id);
        *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return Err(HostError::new(
            "IO_ERROR",
            format!("无法启动键盘事件分发线程：{e}"),
        ));
    }

    Ok(())
}

#[cfg(target_os = "linux")]
fn start_mouse_for_session(
    app: &AppHandle,
    session_id: &str,
    include_move: bool,
) -> HostResult<()> {
    let app_slot = APP_HANDLE.get_or_init(|| Mutex::new(None));
    *app_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(app.clone());

    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .mouse_subscribers
        .insert(session_id.to_string(), include_move);
    if guard.mouse_stop.is_some() {
        return Ok(());
    }

    let (tx, rx) = std::sync::mpsc::sync_channel::<MouseActivityEvent>(128);
    let tx_slot = MOUSE_EVENT_TX.get_or_init(|| Mutex::new(None));
    *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);

    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<HostResult<()>>(1);

    std::thread::Builder::new()
        .name("sol-linux-mouse-listener".into())
        .spawn(move || {
            linux_hook::run_mouse_loop(worker_stop, ready_tx);
        })
        .map_err(|e| {
            guard.mouse_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            HostError::new("IO_ERROR", format!("无法启动 Linux 鼠标监听线程：{e}"))
        })?;

    match ready_rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(Ok(())) => guard.mouse_stop = Some(stop),
        Ok(Err(err)) => {
            guard.mouse_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(err);
        }
        Err(_) => {
            stop.store(true, Ordering::Release);
            guard.mouse_subscribers.remove(session_id);
            *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(HostError::new("TIMEOUT", "Linux 鼠标监听初始化超时"));
        }
    }

    if let Err(e) = std::thread::Builder::new()
        .name("sol-mouse-dispatcher".into())
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                dispatch_mouse_event(&event);
            }
        })
    {
        if let Some(stop) = guard.mouse_stop.take() {
            stop.store(true, Ordering::Release);
        }
        guard.mouse_subscribers.remove(session_id);
        *tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return Err(HostError::new(
            "IO_ERROR",
            format!("无法启动鼠标事件分发线程：{e}"),
        ));
    }

    Ok(())
}

fn dispatch_key_event(event: &KeyActivityEvent) {
    let Some(app) = APP_HANDLE
        .get()
        .and_then(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()).clone())
    else {
        return;
    };
    let subscriber_ids: Vec<String> = {
        let guard = state().lock().unwrap_or_else(|e| e.into_inner());
        guard.key_subscribers.iter().cloned().collect()
    };
    if subscriber_ids.is_empty() {
        return;
    }
    let Ok(payload) = serde_json::to_value(event) else {
        return;
    };
    for session_id in subscriber_ids {
        if let Ok(session) = sessions::get(&app, &session_id) {
            sessions::event(&app, &session, "input-key-activity", &payload);
        } else {
            stop_key(&session_id);
        }
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn dispatch_mouse_event(event: &MouseActivityEvent) {
    let Some(app) = APP_HANDLE
        .get()
        .and_then(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()).clone())
    else {
        return;
    };
    let subscribers: Vec<(String, bool)> = {
        let guard = state().lock().unwrap_or_else(|e| e.into_inner());
        guard
            .mouse_subscribers
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect()
    };
    if subscribers.is_empty() {
        return;
    }
    let Ok(payload) = serde_json::to_value(event) else {
        return;
    };
    for (session_id, include_move) in subscribers {
        if event.kind == "move" && !include_move {
            continue;
        }
        if let Ok(session) = sessions::get(&app, &session_id) {
            sessions::event(&app, &session, "input-mouse-activity", &payload);
        } else {
            stop_mouse(&session_id);
        }
    }
}

pub fn normalize_vk(vk: u32) -> String {
    match vk {
        0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x30..=0x39 => ((vk as u8) as char).to_string(),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x70..=0x7B => format!("F{}", vk - 0x6F),
        0x08 => "Backspace".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x10 | 0xA0 | 0xA1 => "Shift".into(),
        0x11 | 0xA2 | 0xA3 => "Control".into(),
        0x12 | 0xA4 | 0xA5 => "Alt".into(),
        0x14 => "CapsLock".into(),
        0x1B => "Escape".into(),
        0x20 => "Space".into(),
        0x25 => "ArrowLeft".into(),
        0x26 => "ArrowUp".into(),
        0x27 => "ArrowRight".into(),
        0x28 => "ArrowDown".into(),
        0x2E => "Delete".into(),
        0x5B | 0x5C => "Meta".into(),
        0xBA => ";".into(),
        0xBB => "=".into(),
        0xBC => ",".into(),
        0xBD => "-".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xC0 => "`".into(),
        0xDB => "[".into(),
        0xDC => "\\".into(),
        0xDD => "]".into(),
        0xDE => "'".into(),
        _ => "Other".into(),
    }
}

pub fn build_combo(key: &str, modifiers: &[&'static str]) -> Option<String> {
    if modifiers.is_empty() || matches!(key, "Control" | "Shift" | "Alt" | "Meta" | "Other") {
        return None;
    }
    let has_primary = modifiers
        .iter()
        .any(|m| matches!(*m, "ctrl" | "alt" | "meta"));
    if !has_primary {
        return None;
    }
    let mut parts: Vec<&str> = Vec::with_capacity(modifiers.len() + 1);
    for m in modifiers {
        parts.push(match *m {
            "ctrl" => "Ctrl",
            "alt" => "Alt",
            "shift" => "Shift",
            "meta" => "Meta",
            _ => continue,
        });
    }
    parts.push(key);
    Some(parts.join("+"))
}

pub fn wheel_delta(mouse_data: u32) -> i32 {
    ((mouse_data >> 16) as i16) as i32
}

pub fn xbutton_name(mouse_data: u32) -> Option<&'static str> {
    match (mouse_data >> 16) as u16 {
        1 => Some("back"),
        2 => Some("forward"),
        _ => None,
    }
}

pub fn normalize_macos_keycode(keycode: u16) -> String {
    match keycode {
        0 => "A".into(),
        11 => "B".into(),
        8 => "C".into(),
        2 => "D".into(),
        14 => "E".into(),
        3 => "F".into(),
        5 => "G".into(),
        4 => "H".into(),
        34 => "I".into(),
        38 => "J".into(),
        40 => "K".into(),
        37 => "L".into(),
        46 => "M".into(),
        45 => "N".into(),
        31 => "O".into(),
        35 => "P".into(),
        12 => "Q".into(),
        15 => "R".into(),
        1 => "S".into(),
        17 => "T".into(),
        32 => "U".into(),
        9 => "V".into(),
        13 => "W".into(),
        7 => "X".into(),
        16 => "Y".into(),
        6 => "Z".into(),
        29 => "0".into(),
        18 => "1".into(),
        19 => "2".into(),
        20 => "3".into(),
        21 => "4".into(),
        23 => "5".into(),
        22 => "6".into(),
        26 => "7".into(),
        28 => "8".into(),
        25 => "9".into(),
        82 => "Num0".into(),
        83 => "Num1".into(),
        84 => "Num2".into(),
        85 => "Num3".into(),
        86 => "Num4".into(),
        87 => "Num5".into(),
        88 => "Num6".into(),
        89 => "Num7".into(),
        91 => "Num8".into(),
        92 => "Num9".into(),
        122 => "F1".into(),
        120 => "F2".into(),
        99 => "F3".into(),
        118 => "F4".into(),
        96 => "F5".into(),
        97 => "F6".into(),
        98 => "F7".into(),
        100 => "F8".into(),
        101 => "F9".into(),
        109 => "F10".into(),
        103 => "F11".into(),
        111 => "F12".into(),
        51 => "Backspace".into(),
        48 => "Tab".into(),
        36 | 76 => "Enter".into(),
        56 | 60 => "Shift".into(),
        59 | 62 => "Control".into(),
        58 | 61 => "Alt".into(),
        57 => "CapsLock".into(),
        53 => "Escape".into(),
        49 => "Space".into(),
        123 => "ArrowLeft".into(),
        126 => "ArrowUp".into(),
        124 => "ArrowRight".into(),
        125 => "ArrowDown".into(),
        117 => "Delete".into(),
        54 | 55 => "Meta".into(),
        41 => ";".into(),
        24 => "=".into(),
        43 => ",".into(),
        27 => "-".into(),
        47 => ".".into(),
        44 => "/".into(),
        50 => "`".into(),
        33 => "[".into(),
        42 => "\\".into(),
        30 => "]".into(),
        39 => "'".into(),
        _ => "Other".into(),
    }
}

pub fn macos_other_button_name(button_number: i64) -> Option<&'static str> {
    match button_number {
        2 => Some("middle"),
        3 => Some("back"),
        4 => Some("forward"),
        _ => None,
    }
}

pub fn macos_scroll_deltas(
    delta_axis1: i64,
    point_axis1: i64,
    delta_axis2: i64,
    point_axis2: i64,
) -> (Option<i32>, Option<i32>) {
    let dy = if point_axis1 != 0 {
        Some(point_axis1 as i32)
    } else if delta_axis1 != 0 {
        Some(delta_axis1 as i32)
    } else {
        None
    };
    let dx = if point_axis2 != 0 {
        Some(point_axis2 as i32)
    } else if delta_axis2 != 0 {
        Some(delta_axis2 as i32)
    } else {
        None
    };
    (dx, dy)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(windows)]
mod windows_hook {
    use super::{
        KEY_EVENT_TX, KeyActivityEvent, MOUSE_EVENT_TX, MouseActivityEvent, build_combo,
        normalize_vk, now_ms, wheel_delta, xbutton_name,
    };
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::SyncSender;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RAWKEYBOARD, RID_INPUT,
        RIDEV_INPUTSINK, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetMessageW, HOOKPROC, HWND_MESSAGE, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW,
        RI_KEY_BREAK, RegisterClassW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
        WH_MOUSE_LL, WM_INPUT, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
        WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_XBUTTONDOWN,
        WM_XBUTTONUP, WNDCLASSW,
    };

    const MOVE_THROTTLE_MS: u64 = 50;
    static LAST_MOVE_MS: AtomicU64 = AtomicU64::new(0);

    fn is_pressed(vk: u16) -> bool {
        unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
    }

    fn emit_key_event(vk: u32) {
        let key = normalize_vk(vk);
        let mut modifiers: Vec<&'static str> = Vec::with_capacity(4);
        if is_pressed(VK_CONTROL) {
            modifiers.push("ctrl");
        }
        if is_pressed(VK_ALT_KEY) {
            modifiers.push("alt");
        }
        if is_pressed(VK_SHIFT) {
            modifiers.push("shift");
        }
        if is_pressed(VK_LWIN) || is_pressed(VK_RWIN) {
            modifiers.push("meta");
        }
        let combo = build_combo(&key, &modifiers);
        let event = KeyActivityEvent {
            key,
            vk,
            modifiers,
            combo,
            timestamp: now_ms(),
        };
        if let Some(tx_lock) = KEY_EVENT_TX.get()
            && let Ok(guard) = tx_lock.try_lock()
            && let Some(tx) = guard.as_ref()
        {
            let _ = tx.try_send(event);
        }
    }

    pub(super) fn parse_raw_keyboard_vk(buf: &[u8]) -> Option<u32> {
        let header_len = std::mem::size_of::<RAWINPUTHEADER>();
        let kb_len = std::mem::size_of::<RAWKEYBOARD>();
        if buf.len() < header_len + kb_len {
            return None;
        }
        let header = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const RAWINPUTHEADER) };
        if header.dwType != RIM_TYPEKEYBOARD {
            return None;
        }
        let kb =
            unsafe { std::ptr::read_unaligned(buf.as_ptr().add(header_len) as *const RAWKEYBOARD) };
        let is_break = (kb.Flags & RI_KEY_BREAK as u16) != 0;
        if is_break || kb.VKey == 0xFF {
            return None;
        }
        Some(u32::from(kb.VKey))
    }

    unsafe extern "system" fn keyboard_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_INPUT {
            let hraw = lparam as HRAWINPUT;
            let mut size: u32 = 0;
            let header_size = std::mem::size_of::<RAWINPUTHEADER>() as u32;
            let query =
                unsafe { GetRawInputData(hraw, RID_INPUT, null_mut(), &mut size, header_size) };
            if query == 0 && size > 0 {
                let mut buf = vec![0u8; size as usize];
                let read = unsafe {
                    GetRawInputData(
                        hraw,
                        RID_INPUT,
                        buf.as_mut_ptr() as *mut _,
                        &mut size,
                        header_size,
                    )
                };
                if read == size
                    && let Some(vk) = parse_raw_keyboard_vk(&buf[..read as usize])
                {
                    emit_key_event(vk);
                }
            }
            return 0;
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 {
            let mouse = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
            let msg = wparam as u32;
            let parsed = match msg {
                WM_LBUTTONDOWN => Some(("down", Some("left"), None, None)),
                WM_LBUTTONUP => Some(("up", Some("left"), None, None)),
                WM_RBUTTONDOWN => Some(("down", Some("right"), None, None)),
                WM_RBUTTONUP => Some(("up", Some("right"), None, None)),
                WM_MBUTTONDOWN => Some(("down", Some("middle"), None, None)),
                WM_MBUTTONUP => Some(("up", Some("middle"), None, None)),
                WM_XBUTTONDOWN => {
                    xbutton_name(mouse.mouseData).map(|btn| ("down", Some(btn), None, None))
                }
                WM_XBUTTONUP => {
                    xbutton_name(mouse.mouseData).map(|btn| ("up", Some(btn), None, None))
                }
                WM_MOUSEWHEEL => Some(("wheel", None, None, Some(wheel_delta(mouse.mouseData)))),
                WM_MOUSEHWHEEL => Some(("wheel", None, Some(wheel_delta(mouse.mouseData)), None)),
                WM_MOUSEMOVE => {
                    let ts = now_ms();
                    let prev = LAST_MOVE_MS.load(Ordering::Relaxed);
                    if ts.saturating_sub(prev) >= MOVE_THROTTLE_MS
                        && LAST_MOVE_MS
                            .compare_exchange(prev, ts, Ordering::Relaxed, Ordering::Relaxed)
                            .is_ok()
                    {
                        Some(("move", None, None, None))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some((kind, button, delta_x, delta_y)) = parsed {
                let event = MouseActivityEvent {
                    kind,
                    button,
                    x: mouse.pt.x,
                    y: mouse.pt.y,
                    delta_x,
                    delta_y,
                    timestamp: now_ms(),
                };
                if let Some(tx_lock) = MOUSE_EVENT_TX.get()
                    && let Ok(guard) = tx_lock.try_lock()
                    && let Some(tx) = guard.as_ref()
                {
                    let _ = tx.try_send(event);
                }
            }
        }
        unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
    }

    const VK_ALT_KEY: u16 = VK_MENU;

    fn run_hook_loop(
        hook_kind: i32,
        proc_fn: HOOKPROC,
        error_message: &'static str,
        tid_tx: SyncSender<Result<u32, String>>,
        aborted: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) {
        use std::sync::atomic::Ordering;
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        // 先建立线程消息队列，避免主线程在 GetMessageW 就绪前发送 WM_QUIT 丢失。
        unsafe {
            PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
        }
        let thread_id = unsafe { GetCurrentThreadId() };
        let hmod = unsafe { GetModuleHandleW(null()) };
        let hook = unsafe { SetWindowsHookExW(hook_kind, proc_fn, hmod, 0) };
        if hook.is_null() {
            let _ = tid_tx.send(Err(error_message.into()));
            return;
        }
        if aborted.load(Ordering::Acquire) {
            unsafe {
                UnhookWindowsHookEx(hook);
            }
            return;
        }
        let _ = tid_tx.send(Ok(thread_id));

        while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        unsafe {
            UnhookWindowsHookEx(hook);
        }
    }

    pub fn run_keyboard_hook_loop(
        tid_tx: SyncSender<Result<u32, String>>,
        aborted: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) {
        use std::sync::atomic::Ordering;
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        unsafe {
            PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
        }
        let thread_id = unsafe { GetCurrentThreadId() };
        let hmod = unsafe { GetModuleHandleW(null()) };
        let class_name: Vec<u16> = "SolRawKeyboardListener\0".encode_utf16().collect();
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(keyboard_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hmod,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        unsafe { RegisterClassW(&wc) };

        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                hmod,
                null(),
            )
        };
        if hwnd.is_null() {
            let _ = tid_tx.send(Err("无法创建键盘原始输入接收窗口".into()));
            return;
        }

        let device = RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x06,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        };
        let registered = unsafe {
            RegisterRawInputDevices(&device, 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32)
        };
        if registered == 0 {
            unsafe { DestroyWindow(hwnd) };
            let _ = tid_tx.send(Err("无法注册 Windows 键盘 Raw Input 监听".into()));
            return;
        }
        if aborted.load(Ordering::Acquire) {
            unsafe { DestroyWindow(hwnd) };
            return;
        }
        let _ = tid_tx.send(Ok(thread_id));

        while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        unsafe {
            DestroyWindow(hwnd);
        }
    }

    pub fn run_mouse_hook_loop(
        tid_tx: SyncSender<Result<u32, String>>,
        aborted: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) {
        run_hook_loop(
            WH_MOUSE_LL,
            Some(mouse_proc),
            "无法注册 Windows 全局鼠标钩子",
            tid_tx,
            aborted,
        );
    }
}

#[cfg(target_os = "macos")]
mod macos_hook {
    use super::{
        KEY_EVENT_TX, KeyActivityEvent, MOUSE_EVENT_TX, MouseActivityEvent, build_combo,
        macos_other_button_name, macos_scroll_deltas, normalize_macos_keycode, now_ms,
    };
    use crate::error::{HostError, HostResult};
    use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopDefaultMode};
    use objc2_core_graphics::{
        CGEvent, CGEventField, CGEventFlags, CGEventTapCallBack, CGEventTapLocation,
        CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
        CGPreflightListenEventAccess,
    };
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::mpsc::SyncSender;

    const MOVE_THROTTLE_MS: u64 = 50;
    static LAST_MOVE_MS: AtomicU64 = AtomicU64::new(0);

    unsafe extern "C-unwind" fn keyboard_callback(
        _: CGEventTapProxy,
        kind: CGEventType,
        event: NonNull<CGEvent>,
        context: *mut c_void,
    ) -> *mut CGEvent {
        if kind == CGEventType::TapDisabledByTimeout || kind == CGEventType::TapDisabledByUserInput
        {
            if let Some(stop) = unsafe { context.cast::<AtomicBool>().as_ref() } {
                stop.store(true, Ordering::Release);
            }
            return event.as_ptr();
        }
        if kind == CGEventType::KeyDown {
            let event_ref = Some(unsafe { event.as_ref() });
            let keycode =
                CGEvent::integer_value_field(event_ref, CGEventField::KeyboardEventKeycode);
            if let Ok(code) = u16::try_from(keycode) {
                let key = normalize_macos_keycode(code);
                let flags = CGEvent::flags(event_ref);
                let mut modifiers: Vec<&'static str> = Vec::with_capacity(4);
                if flags.contains(CGEventFlags::MaskControl) {
                    modifiers.push("ctrl");
                }
                if flags.contains(CGEventFlags::MaskAlternate) {
                    modifiers.push("alt");
                }
                if flags.contains(CGEventFlags::MaskShift) {
                    modifiers.push("shift");
                }
                if flags.contains(CGEventFlags::MaskCommand) {
                    modifiers.push("meta");
                }
                let combo = build_combo(&key, &modifiers);
                let payload = KeyActivityEvent {
                    key,
                    vk: u32::from(code),
                    modifiers,
                    combo,
                    timestamp: now_ms(),
                };
                if let Some(tx_lock) = KEY_EVENT_TX.get()
                    && let Ok(guard) = tx_lock.try_lock()
                    && let Some(tx) = guard.as_ref()
                {
                    let _ = tx.try_send(payload);
                }
            }
        }
        event.as_ptr()
    }

    unsafe extern "C-unwind" fn mouse_callback(
        _: CGEventTapProxy,
        kind: CGEventType,
        event: NonNull<CGEvent>,
        context: *mut c_void,
    ) -> *mut CGEvent {
        if kind == CGEventType::TapDisabledByTimeout || kind == CGEventType::TapDisabledByUserInput
        {
            if let Some(stop) = unsafe { context.cast::<AtomicBool>().as_ref() } {
                stop.store(true, Ordering::Release);
            }
            return event.as_ptr();
        }
        let event_ref = Some(unsafe { event.as_ref() });
        let parsed = match kind {
            CGEventType::LeftMouseDown => Some(("down", Some("left"), None, None)),
            CGEventType::LeftMouseUp => Some(("up", Some("left"), None, None)),
            CGEventType::RightMouseDown => Some(("down", Some("right"), None, None)),
            CGEventType::RightMouseUp => Some(("up", Some("right"), None, None)),
            CGEventType::OtherMouseDown => {
                let btn_num =
                    CGEvent::integer_value_field(event_ref, CGEventField::MouseEventButtonNumber);
                macos_other_button_name(btn_num).map(|btn| ("down", Some(btn), None, None))
            }
            CGEventType::OtherMouseUp => {
                let btn_num =
                    CGEvent::integer_value_field(event_ref, CGEventField::MouseEventButtonNumber);
                macos_other_button_name(btn_num).map(|btn| ("up", Some(btn), None, None))
            }
            CGEventType::ScrollWheel => {
                let d1 = CGEvent::integer_value_field(
                    event_ref,
                    CGEventField::ScrollWheelEventDeltaAxis1,
                );
                let p1 = CGEvent::integer_value_field(
                    event_ref,
                    CGEventField::ScrollWheelEventPointDeltaAxis1,
                );
                let d2 = CGEvent::integer_value_field(
                    event_ref,
                    CGEventField::ScrollWheelEventDeltaAxis2,
                );
                let p2 = CGEvent::integer_value_field(
                    event_ref,
                    CGEventField::ScrollWheelEventPointDeltaAxis2,
                );
                let (dx, dy) = macos_scroll_deltas(d1, p1, d2, p2);
                if dx.is_some() || dy.is_some() {
                    Some(("wheel", None, dx, dy))
                } else {
                    None
                }
            }
            CGEventType::MouseMoved
            | CGEventType::LeftMouseDragged
            | CGEventType::RightMouseDragged
            | CGEventType::OtherMouseDragged => {
                let ts = now_ms();
                let prev = LAST_MOVE_MS.load(Ordering::Relaxed);
                if ts.saturating_sub(prev) >= MOVE_THROTTLE_MS
                    && LAST_MOVE_MS
                        .compare_exchange(prev, ts, Ordering::Relaxed, Ordering::Relaxed)
                        .is_ok()
                {
                    Some(("move", None, None, None))
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some((event_kind, button, delta_x, delta_y)) = parsed {
            let loc = CGEvent::location(event_ref);
            let payload = MouseActivityEvent {
                kind: event_kind,
                button,
                x: loc.x.round() as i32,
                y: loc.y.round() as i32,
                delta_x,
                delta_y,
                timestamp: now_ms(),
            };
            if let Some(tx_lock) = MOUSE_EVENT_TX.get()
                && let Ok(guard) = tx_lock.try_lock()
                && let Some(tx) = guard.as_ref()
            {
                let _ = tx.try_send(payload);
            }
        }
        event.as_ptr()
    }

    fn run_tap_loop(
        types: &[CGEventType],
        callback: CGEventTapCallBack,
        stop: Arc<AtomicBool>,
        ready_tx: SyncSender<HostResult<()>>,
        denied_msg: &'static str,
    ) {
        if !CGPreflightListenEventAccess() {
            let _ = ready_tx.send(Err(HostError::new("OS_PERMISSION_DENIED", denied_msg)));
            return;
        }
        let mask = types.iter().fold(0u64, |acc, kind| acc | (1u64 << kind.0));
        let context = Arc::as_ptr(&stop) as *mut c_void;
        let port = unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::AnnotatedSessionEventTap,
                CGEventTapPlacement::TailAppendEventTap,
                CGEventTapOptions::ListenOnly,
                mask,
                callback,
                context,
            )
        };
        let Some(port) = port else {
            let _ = ready_tx.send(Err(HostError::new("OS_PERMISSION_DENIED", denied_msg)));
            return;
        };
        struct PortGuard(CFRetained<CFMachPort>);
        impl Drop for PortGuard {
            fn drop(&mut self) {
                self.0.invalidate();
            }
        }
        let port = PortGuard(port);
        let Some(source) = CFMachPort::new_run_loop_source(None, Some(&port.0), 0) else {
            let _ = ready_tx.send(Err(HostError::new(
                "IO_ERROR",
                "无法创建 macOS 事件监听 RunLoop 源",
            )));
            return;
        };
        let Some(run_loop) = CFRunLoop::current() else {
            let _ = ready_tx.send(Err(HostError::new(
                "IO_ERROR",
                "无法获取 macOS 当前线程 RunLoop",
            )));
            return;
        };
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
        let _ = ready_tx.send(Ok(()));

        while !stop.load(Ordering::Acquire) {
            CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, 0.1, true);
        }

        run_loop.remove_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
        source.invalidate();
    }

    pub fn run_keyboard_tap(stop: Arc<AtomicBool>, ready_tx: SyncSender<HostResult<()>>) {
        run_tap_loop(
            &[CGEventType::KeyDown],
            Some(keyboard_callback),
            stop.clone(),
            ready_tx,
            "全局键盘监听需要 macOS「输入监控」系统权限",
        );
        let mut guard = super::state().lock().unwrap_or_else(|e| e.into_inner());
        if guard
            .key_stop
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &stop))
        {
            guard.key_stop = None;
        }
    }

    pub fn run_mouse_tap(stop: Arc<AtomicBool>, ready_tx: SyncSender<HostResult<()>>) {
        run_tap_loop(
            &[
                CGEventType::LeftMouseDown,
                CGEventType::LeftMouseUp,
                CGEventType::RightMouseDown,
                CGEventType::RightMouseUp,
                CGEventType::OtherMouseDown,
                CGEventType::OtherMouseUp,
                CGEventType::ScrollWheel,
                CGEventType::MouseMoved,
                CGEventType::LeftMouseDragged,
                CGEventType::RightMouseDragged,
                CGEventType::OtherMouseDragged,
            ],
            Some(mouse_callback),
            stop.clone(),
            ready_tx,
            "全局鼠标监听需要 macOS「输入监控」系统权限",
        );
        let mut guard = super::state().lock().unwrap_or_else(|e| e.into_inner());
        if guard
            .mouse_stop
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &stop))
        {
            guard.mouse_stop = None;
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_hook {
    use super::{KEY_EVENT_TX, KeyActivityEvent, MOUSE_EVENT_TX, MouseActivityEvent, now_ms};
    use crate::error::{HostError, HostResult};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::SyncSender;
    use std::time::Duration;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::ConnectionExt;

    pub fn run_key_loop(stop: Arc<AtomicBool>, ready_tx: SyncSender<HostResult<()>>) {
        let Ok((conn, _)) = x11rb::connect(None) else {
            let _ = ready_tx.send(Err(HostError::new(
                "UNSUPPORTED_PLATFORM",
                "Linux 全局键盘监听需要 X11 显示会话",
            )));
            return;
        };
        let mut prev = [0u8; 32];
        if let Some(reply) = conn.query_keymap().ok().and_then(|c| c.reply().ok()) {
            prev = reply.keys;
        }
        let _ = ready_tx.send(Ok(()));
        while !stop.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(25));
            let Some(reply) = conn.query_keymap().ok().and_then(|c| c.reply().ok()) else {
                break;
            };
            let keys = reply.keys;
            for byte_idx in 0..32 {
                let newly_pressed = keys[byte_idx] & !prev[byte_idx];
                if newly_pressed == 0 {
                    continue;
                }
                for bit in 0..8 {
                    if (newly_pressed & (1 << bit)) != 0 {
                        let keycode = (byte_idx * 8 + bit) as u32;
                        let payload = KeyActivityEvent {
                            key: format!("Key{keycode}"),
                            vk: keycode,
                            modifiers: Vec::new(),
                            combo: None,
                            timestamp: now_ms(),
                        };
                        if let Some(tx_lock) = KEY_EVENT_TX.get()
                            && let Ok(guard) = tx_lock.try_lock()
                            && let Some(tx) = guard.as_ref()
                        {
                            let _ = tx.try_send(payload);
                        }
                    }
                }
            }
            prev = keys;
        }
        let mut guard = super::state().lock().unwrap_or_else(|e| e.into_inner());
        if guard
            .key_stop
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &stop))
        {
            guard.key_stop = None;
        }
    }

    pub fn run_mouse_loop(stop: Arc<AtomicBool>, ready_tx: SyncSender<HostResult<()>>) {
        let Ok((conn, screen_num)) = x11rb::connect(None) else {
            let _ = ready_tx.send(Err(HostError::new(
                "UNSUPPORTED_PLATFORM",
                "Linux 全局鼠标监听需要 X11 显示会话",
            )));
            return;
        };
        let Some(root) = conn.setup().roots.get(screen_num).map(|s| s.root) else {
            let _ = ready_tx.send(Err(HostError::new("IO_ERROR", "无法读取 X11 根窗口")));
            return;
        };
        let mut last_pos: Option<(i32, i32)> = None;
        let mut last_mask: u16 = 0;
        let _ = ready_tx.send(Ok(()));
        while !stop.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(25));
            let Some(reply) = conn.query_pointer(root).ok().and_then(|c| c.reply().ok()) else {
                break;
            };
            let x = i32::from(reply.root_x);
            let y = i32::from(reply.root_y);
            let mask = u16::from(reply.mask);
            let send = |payload: MouseActivityEvent| {
                if let Some(tx_lock) = MOUSE_EVENT_TX.get()
                    && let Ok(guard) = tx_lock.try_lock()
                    && let Some(tx) = guard.as_ref()
                {
                    let _ = tx.try_send(payload);
                }
            };
            for (bit, btn) in [
                (0x100u16, "left"),
                (0x200u16, "middle"),
                (0x400u16, "right"),
            ] {
                let was = (last_mask & bit) != 0;
                let now_down = (mask & bit) != 0;
                if now_down && !was {
                    send(MouseActivityEvent {
                        kind: "down",
                        button: Some(btn),
                        x,
                        y,
                        delta_x: None,
                        delta_y: None,
                        timestamp: now_ms(),
                    });
                } else if !now_down && was {
                    send(MouseActivityEvent {
                        kind: "up",
                        button: Some(btn),
                        x,
                        y,
                        delta_x: None,
                        delta_y: None,
                        timestamp: now_ms(),
                    });
                }
            }
            if last_pos.is_some_and(|(lx, ly)| lx != x || ly != y) {
                send(MouseActivityEvent {
                    kind: "move",
                    button: None,
                    x,
                    y,
                    delta_x: None,
                    delta_y: None,
                    timestamp: now_ms(),
                });
            }
            last_pos = Some((x, y));
            last_mask = mask;
        }
        let mut guard = super::state().lock().unwrap_or_else(|e| e.into_inner());
        if guard
            .mouse_stop
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &stop))
        {
            guard.mouse_stop = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MouseActivityEvent, build_combo, macos_other_button_name, macos_scroll_deltas,
        normalize_macos_keycode, normalize_vk, wheel_delta, xbutton_name,
    };

    #[test]
    fn normalizes_letters_digits_and_special_keys() {
        assert_eq!(normalize_vk(0x41), "A");
        assert_eq!(normalize_vk(0x5A), "Z");
        assert_eq!(normalize_vk(0x30), "0");
        assert_eq!(normalize_vk(0x20), "Space");
        assert_eq!(normalize_vk(0x0D), "Enter");
        assert_eq!(normalize_vk(0x08), "Backspace");
    }

    #[test]
    fn builds_shortcut_combos_only_with_primary_modifiers() {
        assert_eq!(build_combo("C", &["ctrl"]), Some("Ctrl+C".into()));
        assert_eq!(build_combo("V", &["ctrl"]), Some("Ctrl+V".into()));
        assert_eq!(
            build_combo("Z", &["ctrl", "shift"]),
            Some("Ctrl+Shift+Z".into())
        );
        assert_eq!(build_combo("A", &["shift"]), None);
        assert_eq!(build_combo("Control", &["ctrl"]), None);
        assert_eq!(build_combo("A", &[]), None);
    }

    #[test]
    fn extracts_signed_wheel_delta() {
        assert_eq!(wheel_delta(120u32 << 16), 120);
        assert_eq!(wheel_delta((-120i16 as u16 as u32) << 16), -120);
    }

    #[test]
    fn maps_mouse_xbuttons_to_back_and_forward() {
        assert_eq!(xbutton_name(1u32 << 16), Some("back"));
        assert_eq!(xbutton_name(2u32 << 16), Some("forward"));
        assert_eq!(xbutton_name(3u32 << 16), None);
    }

    #[test]
    fn normalizes_macos_keycodes_and_mouse_buttons() {
        assert_eq!(normalize_macos_keycode(0), "A");
        assert_eq!(normalize_macos_keycode(8), "C");
        assert_eq!(normalize_macos_keycode(49), "Space");
        assert_eq!(normalize_macos_keycode(36), "Enter");
        assert_eq!(normalize_macos_keycode(53), "Escape");
        assert_eq!(normalize_macos_keycode(55), "Meta");
        assert_eq!(normalize_macos_keycode(123), "ArrowLeft");
        assert_eq!(macos_other_button_name(2), Some("middle"));
        assert_eq!(macos_other_button_name(3), Some("back"));
        assert_eq!(macos_other_button_name(4), Some("forward"));
        assert_eq!(macos_other_button_name(9), None);
        assert_eq!(macos_scroll_deltas(1, 0, 0, -15), (Some(-15), Some(1)));
    }

    #[test]
    fn serializes_mouse_activity_event_camel_case() {
        let ev = MouseActivityEvent {
            kind: "wheel",
            button: None,
            x: 100,
            y: 200,
            delta_x: None,
            delta_y: Some(-120),
            timestamp: 999,
        };
        let json = serde_json::to_value(ev).unwrap();
        assert_eq!(json["kind"], "wheel");
        assert_eq!(json["deltaY"], -120);
        assert!(json.get("button").is_none());
        assert!(json.get("deltaX").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn parses_exact_40_byte_raw_keyboard_payload() {
        use windows_sys::Win32::UI::Input::{RAWINPUTHEADER, RAWKEYBOARD, RIM_TYPEKEYBOARD};
        use windows_sys::Win32::UI::WindowsAndMessaging::{RI_KEY_BREAK, RI_KEY_MAKE};

        let build_buf = |flags: u16, vkey: u16| -> Vec<u8> {
            let header_len = std::mem::size_of::<RAWINPUTHEADER>();
            let kb_len = std::mem::size_of::<RAWKEYBOARD>();
            let mut buf = vec![0u8; header_len + kb_len];
            let header = RAWINPUTHEADER {
                dwType: RIM_TYPEKEYBOARD,
                dwSize: (header_len + kb_len) as u32,
                hDevice: std::ptr::null_mut(),
                wParam: 0,
            };
            let kb = RAWKEYBOARD {
                MakeCode: 0x1E,
                Flags: flags,
                Reserved: 0,
                VKey: vkey,
                Message: 0x0100,
                ExtraInformation: 0,
            };
            unsafe {
                std::ptr::write_unaligned(buf.as_mut_ptr() as *mut RAWINPUTHEADER, header);
                std::ptr::write_unaligned(buf.as_mut_ptr().add(header_len) as *mut RAWKEYBOARD, kb);
            }
            buf
        };

        let down = build_buf(RI_KEY_MAKE as u16, 0x41);
        assert_eq!(down.len(), 40);
        assert_eq!(
            super::windows_hook::parse_raw_keyboard_vk(&down),
            Some(0x41)
        );

        let up = build_buf(RI_KEY_BREAK as u16, 0x41);
        assert_eq!(super::windows_hook::parse_raw_keyboard_vk(&up), None);

        let fake = build_buf(RI_KEY_MAKE as u16, 0xFF);
        assert_eq!(super::windows_hook::parse_raw_keyboard_vk(&fake), None);
    }
}

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl};
use tokio::sync::{Notify, oneshot};

use crate::{
    error::{HostError, HostResult},
    state::AppState,
    window::geometry::WorkArea,
};

use super::bridge::DialogGuard;

pub const WINDOW_LABEL: &str = "sol-confirm";
const MIN_WIDTH_LOGICAL: f64 = 320.0;
const MAX_WIDTH_LOGICAL: f64 = 520.0;
const MIN_HEIGHT_LOGICAL: f64 = 140.0;
const MAX_HEIGHT_LOGICAL: f64 = 560.0;
const MARGIN_LOGICAL: f64 = 16.0;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmPayload {
    pub id: u64,
    pub title: String,
    pub message: String,
    pub tone: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub confirm_label: String,
    pub cancel_label: String,
}

struct ActiveConfirm {
    id: u64,
    payload: ConfirmPayload,
    owner_window: Option<String>,
    unlock_owner: Option<Box<dyn FnOnce() + Send>>,
    sender: Option<oneshot::Sender<bool>>,
}

struct Inner {
    ready: bool,
    ready_notify: Arc<Notify>,
    active: Option<ActiveConfirm>,
    next_id: u64,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            ready: false,
            ready_notify: Arc::new(Notify::new()),
            active: None,
            next_id: 0,
        }
    }
}

#[derive(Default)]
pub struct ConfirmManager {
    serial: tokio::sync::Mutex<()>,
    inner: Mutex<Inner>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawConfirmOptions {
    #[serde(default)]
    title: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    tone: Option<String>,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    confirm_label: Option<String>,
    #[serde(default)]
    cancel_label: Option<String>,
}

fn parse_options(value: &Value, id: u64) -> HostResult<ConfirmPayload> {
    let raw: RawConfirmOptions = serde_json::from_value(value.clone())
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "确认框参数格式无效"))?;
    let title = raw.title.trim().to_owned();
    let message = raw.message.trim().to_owned();
    if title.is_empty() || title.chars().count() > 120 || title.contains('\0') {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "确认框标题须为 1–120 字符且不得含 NUL",
        ));
    }
    if message.is_empty() || message.chars().count() > 2000 || message.contains('\0') {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "确认框正文须为 1–2000 字符且不得含 NUL",
        ));
    }
    let tone = match raw.tone.as_deref().map(str::trim) {
        None | Some("") | Some("default") => "default",
        Some("destructive") => "destructive",
        Some(_) => {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "确认框类型须为 default 或 destructive",
            ));
        }
    }
    .to_owned();
    let code = raw.code.filter(|s| !s.trim().is_empty());
    if let Some(ref block) = code
        && (block.chars().count() > 4000 || block.contains('\0'))
    {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "确认框代码预览最多 4000 字符且不得含 NUL",
        ));
    }
    let confirm_label = raw
        .confirm_label
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "确定".to_owned());
    let cancel_label = raw
        .cancel_label
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "取消".to_owned());
    if confirm_label.chars().count() > 40
        || cancel_label.chars().count() > 40
        || confirm_label.contains('\0')
        || cancel_label.contains('\0')
    {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "确认框按钮文案最多 40 字符且不得含 NUL",
        ));
    }
    Ok(ConfirmPayload {
        id,
        title,
        message,
        tone,
        code,
        confirm_label,
        cancel_label,
    })
}

/// 以父窗口中心为锚点（无父窗口时以工作区中心为锚点）计算确认弹窗位置，并按工作区边界修正。
pub(crate) fn compute_dialog_rect(
    area: &WorkArea,
    owner: Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>,
    logical_width: f64,
    logical_height: f64,
) -> (PhysicalSize<u32>, PhysicalPosition<i32>) {
    let scale = if area.scale.is_finite() && area.scale > 0.0 {
        area.scale
    } else {
        1.0
    };
    let max_w = (area.width as f64 / scale - MARGIN_LOGICAL * 2.0)
        .clamp(MIN_WIDTH_LOGICAL, MAX_WIDTH_LOGICAL);
    let max_h = (area.height as f64 / scale - MARGIN_LOGICAL * 2.0)
        .clamp(MIN_HEIGHT_LOGICAL, MAX_HEIGHT_LOGICAL);
    let width = logical_width.clamp(MIN_WIDTH_LOGICAL.min(max_w), max_w);
    let height = logical_height.clamp(MIN_HEIGHT_LOGICAL.min(max_h), max_h);

    let size = PhysicalSize::new(
        (width * scale).ceil().max(1.0) as u32,
        (height * scale).ceil().max(1.0) as u32,
    );
    let raw = match owner {
        Some((pos, owner_size)) => PhysicalPosition::new(
            pos.x + (owner_size.width as i32 - size.width as i32) / 2,
            pos.y + (owner_size.height as i32 - size.height as i32) / 2,
        ),
        None => area.centered(size),
    };
    let margin = (MARGIN_LOGICAL * scale).round() as i32;
    let min_x = area.x + margin.min(area.width.saturating_sub(size.width) as i32 / 2);
    let max_x = (area.x + area.width.saturating_sub(size.width) as i32 - margin).max(area.x);
    let min_y = area.y + margin.min(area.height.saturating_sub(size.height) as i32 / 2);
    let max_y = (area.y + area.height.saturating_sub(size.height) as i32 - margin).max(area.y);
    let x = raw.x.clamp(min_x.min(max_x), max_x);
    let y = raw.y.clamp(min_y.min(max_y), max_y);
    (size, PhysicalPosition::new(x, y))
}

#[cfg(windows)]
fn lock_owner_window(app: &AppHandle, owner_label: &str) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, SetWindowLongPtrW};
    let Some(owner) = app.get_window(owner_label) else {
        return false;
    };
    if !owner.is_visible().unwrap_or(false) {
        return false;
    }
    let Some(dialog) = app.get_window(WINDOW_LABEL) else {
        return false;
    };
    let (Ok(owner_hwnd), Ok(dialog_hwnd)) = (owner.hwnd(), dialog.hwnd()) else {
        return false;
    };
    unsafe {
        SetWindowLongPtrW(dialog_hwnd.0, GWLP_HWNDPARENT, owner_hwnd.0 as isize);
        EnableWindow(owner_hwnd.0, 0);
    }
    true
}

#[cfg(not(windows))]
fn lock_owner_window(_app: &AppHandle, _owner_label: &str) -> bool {
    false
}

#[cfg(windows)]
fn unlock_owner_window(app: &AppHandle, owner_label: &str) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, SetWindowLongPtrW};
    if let Some(dialog) = app.get_window(WINDOW_LABEL)
        && let Ok(dialog_hwnd) = dialog.hwnd()
    {
        unsafe {
            SetWindowLongPtrW(dialog_hwnd.0, GWLP_HWNDPARENT, 0);
        }
    }
    if let Some(owner) = app.get_window(owner_label)
        && let Ok(owner_hwnd) = owner.hwnd()
    {
        unsafe {
            EnableWindow(owner_hwnd.0, 1);
        }
    }
}

#[cfg(not(windows))]
fn unlock_owner_window(_app: &AppHandle, _owner_label: &str) {}

fn ensure_window(app: &AppHandle) -> HostResult<()> {
    if app.get_webview_window(WINDOW_LABEL).is_some() {
        return Ok(());
    }
    let handle = app.clone();
    let (tx, rx) = std::sync::mpsc::sync_channel::<HostResult<()>>(1);
    app.run_on_main_thread(move || {
        let result = if handle.get_webview_window(WINDOW_LABEL).is_some() {
            Ok(())
        } else {
            let builder = tauri::WebviewWindowBuilder::new(
                &handle,
                WINDOW_LABEL,
                WebviewUrl::App("index.html#view=confirm".into()),
            )
            .title("Sol Confirm")
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(false)
            .skip_taskbar(true)
            .resizable(false)
            .focused(true)
            .visible(false)
            .inner_size(428.0, 220.0);
            #[cfg(target_os = "macos")]
            let built = crate::platform::with_panel_window(|| builder.build());
            #[cfg(not(target_os = "macos"))]
            let built = builder.build();
            match built {
                Ok(window) => {
                    let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
                    #[cfg(target_os = "macos")]
                    crate::platform::configure_confirm_panel(&window.as_ref().window());
                    crate::window::install_focus_guard(&handle, &window.as_ref().window());
                    Ok(())
                }
                Err(error) => {
                    log::warn!("创建确认弹窗窗口失败：{error}");
                    Err(HostError::new("IO_ERROR", "无法创建确认弹窗"))
                }
            }
        };
        let _ = tx.send(result);
    })
    .map_err(|_| HostError::new("IO_ERROR", "无法调度确认弹窗创建"))?;
    rx.recv()
        .map_err(|_| HostError::new("IO_ERROR", "确认弹窗创建中断"))?
}

pub fn active_owner<R: tauri::Runtime>(app: &AppHandle<R>) -> Option<String> {
    let state = app.state::<AppState>();
    let inner = state
        .plugins
        .confirm
        .inner
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    inner
        .active
        .as_ref()
        .and_then(|active| active.owner_window.clone())
}

pub fn is_focused_for_owner<R: tauri::Runtime>(app: &AppHandle<R>, owner_label: &str) -> bool {
    if active_owner(app).as_deref() != Some(owner_label) {
        return false;
    }
    app.get_window(WINDOW_LABEL)
        .is_some_and(|w| w.is_visible().unwrap_or(false) && crate::window::is_focused(&w))
}

pub fn sync_owner_layer<R: tauri::Runtime>(
    app: &AppHandle<R>,
    owner_label: &str,
    always_on_top: bool,
) {
    if active_owner(app).as_deref() != Some(owner_label) {
        return;
    }
    let handle = app.clone();
    let owner_label = owner_label.to_owned();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = handle.get_window(WINDOW_LABEL) {
            #[cfg(target_os = "macos")]
            {
                let owner = handle.get_window(&owner_label);
                crate::platform::sync_confirm_panel_level(&window, owner.as_ref(), always_on_top);
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = owner_label;
                let _ = window.set_always_on_top(always_on_top);
            }
        }
    });
}

fn finish_active<R: tauri::Runtime>(
    app: &AppHandle<R>,
    expected_id: Option<u64>,
    expected_owner: Option<&str>,
    confirmed: bool,
    restore_focus: bool,
) {
    let state = app.state::<AppState>();
    let taken = {
        let mut inner = state
            .plugins
            .confirm
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let matches = inner.active.as_ref().is_some_and(|active| {
            expected_id.is_none_or(|id| active.id == id)
                && expected_owner.is_none_or(|owner| active.owner_window.as_deref() == Some(owner))
        });
        if matches { inner.active.take() } else { None }
    };
    let Some(mut active) = taken else {
        return;
    };
    let handle = app.clone();
    let unlock = active.unlock_owner.take();
    let owner_to_focus = restore_focus.then_some(active.owner_window).flatten();
    let _ = app.run_on_main_thread(move || {
        let was_focused = handle
            .get_window(WINDOW_LABEL)
            .is_some_and(|w| crate::window::is_focused(&w));
        if let Some(unlock) = unlock {
            unlock();
        }
        if let Some(window) = handle.get_webview_window(WINDOW_LABEL) {
            let _ = window.set_always_on_top(false);
            let _ = window.hide();
        }
        if was_focused
            && let Some(owner_label) = owner_to_focus
            && let Some(owner) = handle.get_window(&owner_label)
            && owner.is_visible().unwrap_or(false)
        {
            crate::window::focus_window(&handle, &owner_label);
        }
    });
    if let Some(sender) = active.sender.take() {
        let _ = sender.send(confirmed);
    }
}

pub fn cancel_active<R: tauri::Runtime>(app: &AppHandle<R>) {
    finish_active(app, None, None, false, true);
}

pub fn cancel_for_owner<R: tauri::Runtime>(app: &AppHandle<R>, owner_label: &str) {
    finish_active(app, None, Some(owner_label), false, false);
}

struct ActiveCleanup {
    app: AppHandle,
    id: u64,
}

impl Drop for ActiveCleanup {
    fn drop(&mut self) {
        finish_active(&self.app, Some(self.id), None, false, false);
    }
}

/// 展示宿主级统一模态确认弹窗，并等待用户结果。
pub async fn show(
    app: &AppHandle,
    options: &Value,
    owner_window: Option<&str>,
) -> HostResult<bool> {
    let owner_label = owner_window
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let state = app.state::<AppState>();
    let _serial = state.plugins.confirm.serial.lock().await;

    let id = {
        let mut inner = state
            .plugins
            .confirm
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        inner.next_id = inner.next_id.wrapping_add(1).max(1);
        inner.next_id
    };
    let payload = parse_options(options, id)?;

    let _guard = DialogGuard::for_hosted_window(app, owner_label.as_deref().unwrap_or(""));
    ensure_window(app)?;

    // 等待确认窗前端完成挂载；先注册 notified 再检查 ready，避免丢失唤醒。
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let ready_notify = state
        .plugins
        .confirm
        .inner
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .ready_notify
        .clone();
    loop {
        let notified = ready_notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        {
            let inner = state
                .plugins
                .confirm
                .inner
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if inner.ready {
                break;
            }
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(HostError::new("TIMEOUT", "确认弹窗初始化超时"));
        }
        let _ = tokio::time::timeout(remaining, notified).await;
    }

    let (tx, rx) = oneshot::channel();
    {
        let mut inner = state
            .plugins
            .confirm
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        inner.active = Some(ActiveConfirm {
            id,
            payload: payload.clone(),
            owner_window: owner_label,
            unlock_owner: None,
            sender: Some(tx),
        });
    }
    let _cleanup = ActiveCleanup {
        app: app.clone(),
        id,
    };

    app.emit_to(WINDOW_LABEL, "confirm:open", &payload)
        .map_err(|_| HostError::new("IO_ERROR", "确认弹窗无法显示"))?;

    let confirmed = rx
        .await
        .map_err(|_| HostError::new("CANCELLED", "确认框已关闭"))?;
    Ok(confirmed)
}

fn confirm_window_only(webview: &tauri::Webview) -> HostResult<()> {
    if webview.label() != WINDOW_LABEL {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "仅确认弹窗窗口可调用该命令",
        ));
    }
    Ok(())
}

#[tauri::command]
pub fn confirm_dialog_ready(
    app: AppHandle,
    webview: tauri::Webview,
) -> HostResult<Option<ConfirmPayload>> {
    confirm_window_only(&webview)?;
    let state = app.state::<AppState>();
    let mut inner = state
        .plugins
        .confirm
        .inner
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    inner.ready = true;
    inner.ready_notify.notify_waiters();
    Ok(inner.active.as_ref().map(|active| active.payload.clone()))
}

#[tauri::command]
pub fn confirm_dialog_show(
    app: AppHandle,
    webview: tauri::Webview,
    id: u64,
    width: f64,
    height: f64,
) -> HostResult<()> {
    confirm_window_only(&webview)?;
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Ok(());
    }
    let state = app.state::<AppState>();
    let owner_window = {
        let inner = state
            .plugins
            .confirm
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(active) = inner.active.as_ref().filter(|a| a.id == id) else {
            return Ok(());
        };
        active.owner_window.clone()
    };

    let handle = app.clone();
    app.run_on_main_thread(move || {
        let Some(webview_window) = handle.get_webview_window(WINDOW_LABEL) else {
            return;
        };
        let Some(raw_window) = handle.get_window(WINDOW_LABEL) else {
            return;
        };
        let Some(area) = crate::window::work_area_for_owner_or_cursor(
            &handle,
            owner_window.as_deref(),
            &raw_window,
        ) else {
            return;
        };
        let owner_window_ref = owner_window
            .as_deref()
            .and_then(|label| handle.get_window(label));
        if owner_window.is_some()
            && !owner_window_ref
                .as_ref()
                .is_some_and(|w| w.is_visible().unwrap_or(false))
        {
            finish_active(&handle, Some(id), None, false, false);
            return;
        }
        let owner_always_on_top = owner_window_ref
            .as_ref()
            .is_some_and(|w| w.is_always_on_top().unwrap_or(false));
        let owner_rect = owner_window_ref
            .as_ref()
            .and_then(|w| Some((w.outer_position().ok()?, w.outer_size().ok()?)));

        let (size, position) = compute_dialog_rect(&area, owner_rect, width, height);
        #[cfg(target_os = "macos")]
        {
            let scale = if area.scale.is_finite() && area.scale > 0.0 {
                area.scale
            } else {
                1.0
            };
            let logical_w = size.width as f64 / scale;
            let logical_h = size.height as f64 / scale;
            let (logical_x, logical_y) = owner_window_ref
                .as_ref()
                .and_then(crate::platform::window_logical_frame)
                .map(|(ox, oy, ow, oh)| {
                    let area_x = area.x as f64 / scale;
                    let area_y = area.y as f64 / scale;
                    let area_w = area.width as f64 / scale;
                    let area_h = area.height as f64 / scale;
                    let raw_x = ox + (ow - logical_w) / 2.0;
                    let raw_y = oy + (oh - logical_h) / 2.0;
                    let min_x = area_x + MARGIN_LOGICAL.min((area_w - logical_w).max(0.0) / 2.0);
                    let max_x = (area_x + area_w - logical_w - MARGIN_LOGICAL).max(area_x);
                    let min_y = area_y + MARGIN_LOGICAL.min((area_h - logical_h).max(0.0) / 2.0);
                    let max_y = (area_y + area_h - logical_h - MARGIN_LOGICAL).max(area_y);
                    (
                        raw_x.clamp(min_x.min(max_x), max_x),
                        raw_y.clamp(min_y.min(max_y), max_y),
                    )
                })
                .unwrap_or((position.x as f64 / scale, position.y as f64 / scale));
            let _ = crate::platform::set_window_frame(
                &raw_window,
                logical_x,
                logical_y,
                logical_w,
                logical_h,
            );
        }
        #[cfg(not(target_os = "macos"))]
        {
            let scaled_size = crate::window::scaled_size(&raw_window, size, area.scale);
            let scaled_pos = crate::window::scaled_position(&raw_window, position, area.scale);
            let _ = raw_window.set_always_on_top(owner_always_on_top);
            let _ = raw_window.set_size(scaled_size);
            let _ = raw_window.set_position(scaled_pos);
        }

        if let Some(ref label) = owner_window {
            let locked = lock_owner_window(&handle, label);
            if locked {
                let unlock_app = handle.clone();
                let unlock_label = label.clone();
                let stored = {
                    let state = handle.state::<AppState>();
                    let mut inner = state
                        .plugins
                        .confirm
                        .inner
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if let Some(active) = inner.active.as_mut().filter(|a| a.id == id) {
                        active.unlock_owner = Some(Box::new(move || {
                            unlock_owner_window(&unlock_app, &unlock_label);
                        }));
                        true
                    } else {
                        false
                    }
                };
                if !stored {
                    // 期间 active 已被取消或替换，必须立刻解锁父窗口，避免永久冻结。
                    unlock_owner_window(&handle, label);
                    return;
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            let _ = webview_window;
            crate::platform::show_confirm_panel_on_main_thread(
                &raw_window,
                owner_window_ref.as_ref(),
                owner_always_on_top,
            );
            crate::window::focus_active_webview(&handle, WINDOW_LABEL);
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = webview_window.show();
            crate::window::bring_to_front_on_main_thread(&raw_window);
            crate::window::focus_active_webview(&handle, WINDOW_LABEL);
            crate::window::focus_window(&handle, WINDOW_LABEL);
        }
    })
    .map_err(|_| HostError::new("IO_ERROR", "无法显示确认弹窗"))?;
    Ok(())
}

#[tauri::command]
pub fn confirm_dialog_resolve(
    app: AppHandle,
    webview: tauri::Webview,
    id: u64,
    confirmed: bool,
) -> HostResult<()> {
    confirm_window_only(&webview)?;
    finish_active(&app, Some(id), None, confirmed, true);
    Ok(())
}

#[cfg(test)]
pub(crate) fn insert_active_for_test<R: tauri::Runtime>(
    app: &AppHandle<R>,
    owner_window: Option<&str>,
    sender: oneshot::Sender<bool>,
) {
    let state = app.state::<AppState>();
    let mut inner = state
        .plugins
        .confirm
        .inner
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    inner.next_id = inner.next_id.wrapping_add(1).max(1);
    let id = inner.next_id;
    inner.active = Some(ActiveConfirm {
        id,
        payload: ConfirmPayload {
            id,
            title: "测试确认".to_owned(),
            message: "确定继续吗？".to_owned(),
            tone: "default".to_owned(),
            code: None,
            confirm_label: "确定".to_owned(),
            cancel_label: "取消".to_owned(),
        },
        owner_window: owner_window.map(ToOwned::to_owned),
        unlock_owner: None,
        sender: Some(sender),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_options_validates_fields_and_defaults() {
        let parsed = parse_options(
            &json!({
                "title": "删除分组",
                "message": "确定要删除吗？",
                "tone": "destructive",
                "code": "rm -rf /tmp/demo",
                "confirmLabel": "删除",
            }),
            7,
        )
        .unwrap();
        assert_eq!(parsed.id, 7);
        assert_eq!(parsed.title, "删除分组");
        assert_eq!(parsed.tone, "destructive");
        assert_eq!(parsed.code.as_deref(), Some("rm -rf /tmp/demo"));
        assert_eq!(parsed.confirm_label, "删除");
        assert_eq!(parsed.cancel_label, "取消");

        assert!(parse_options(&json!({ "title": " ", "message": "ok" }), 1).is_err());
        assert!(
            parse_options(
                &json!({ "title": "t", "message": "m", "tone": "danger" }),
                1
            )
            .is_err()
        );
    }

    #[test]
    fn compute_dialog_rect_centers_on_owner_and_clamps_to_work_area() {
        let area = WorkArea {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
        };
        // 居中在父窗口中心
        let owner = Some((PhysicalPosition::new(500, 300), PhysicalSize::new(600, 400)));
        let (size, pos) = compute_dialog_rect(&area, owner, 400.0, 200.0);
        assert_eq!(size, PhysicalSize::new(400, 200));
        assert_eq!(pos, PhysicalPosition::new(600, 400));

        // 父窗口贴近左上角且非常矮时，仍完整保留在工作区内
        let tiny_edge_owner = Some((PhysicalPosition::new(0, 0), PhysicalSize::new(300, 100)));
        let (size, pos) = compute_dialog_rect(&area, tiny_edge_owner, 400.0, 220.0);
        assert_eq!(size, PhysicalSize::new(400, 220));
        assert!(pos.x >= 16);
        assert!(pos.y >= 16);

        // 无父窗口时居中在工作区
        let (_, centered) = compute_dialog_rect(&area, None, 400.0, 200.0);
        assert_eq!(centered, PhysicalPosition::new(760, 440));
    }
}

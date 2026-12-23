use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl};

use crate::{
    error::{HostError, HostResult},
    state::AppState,
    window::geometry::WorkArea,
};

pub const WINDOW_LABEL: &str = "sol-toast";
const MAX_PENDING: usize = 12;
const MARGIN_RIGHT_LOGICAL: f64 = 16.0;
const MARGIN_TOP_LOGICAL: f64 = 48.0;
const MIN_WIDTH_LOGICAL: f64 = 80.0;
const MAX_WIDTH_LOGICAL: f64 = 400.0;
const MIN_HEIGHT_LOGICAL: f64 = 36.0;
const MAX_HEIGHT_LOGICAL: f64 = 520.0;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToastPayload {
    pub id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub message: String,
    pub tone: String,
    pub duration: u64,
}

#[derive(Default)]
pub struct State {
    ready: bool,
    pending: VecDeque<ToastPayload>,
    anchor_window: Option<String>,
    next_id: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawToastOptions {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    message: String,
    #[serde(default)]
    tone: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
}

fn parse_options(value: &Value, id: u64) -> HostResult<Option<ToastPayload>> {
    let raw: RawToastOptions = serde_json::from_value(value.clone())
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "提示参数格式无效"))?;
    let message = raw.message.trim().to_owned();
    let title = raw
        .title
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    if message.is_empty() && title.is_none() {
        return Ok(None);
    }
    if message.chars().count() > 1024 || message.contains('\0') {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "提示正文最多 1024 字符且不得含 NUL",
        ));
    }
    if let Some(ref t) = title
        && (t.chars().count() > 80 || t.contains('\0'))
    {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "提示标题最多 80 字符且不得含 NUL",
        ));
    }
    let tone = match raw.tone.as_deref().map(str::trim) {
        None | Some("") | Some("info") => "info",
        Some("success") => "success",
        Some("warning") => "warning",
        Some("error") => "error",
        Some(_) => {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "提示类型须为 info、success、warning 或 error",
            ));
        }
    }
    .to_owned();
    let default_duration = if matches!(tone.as_str(), "error" | "warning") {
        5500
    } else {
        3500
    };
    let duration = match raw.duration {
        None => default_duration,
        Some(ms) if ms.is_finite() && ms >= 0.0 => {
            let rounded = ms.round() as u64;
            if rounded == 0 {
                default_duration
            } else {
                rounded.clamp(1000, 60_000)
            }
        }
        Some(_) => return Err(HostError::new("INVALID_ARGUMENT", "提示持续时间无效")),
    };
    Ok(Some(ToastPayload {
        id,
        title,
        message,
        tone,
        duration,
    }))
}

/// 根据目标工作区右上角锚点与内容实测逻辑尺寸计算浮层物理尺寸与位置。
pub(crate) fn compute_overlay_rect(
    area: &WorkArea,
    logical_width: f64,
    logical_height: f64,
) -> (PhysicalSize<u32>, PhysicalPosition<i32>) {
    let scale = if area.scale.is_finite() && area.scale > 0.0 {
        area.scale
    } else {
        1.0
    };
    let max_w = (area.width as f64 / scale - MARGIN_RIGHT_LOGICAL * 2.0)
        .clamp(MIN_WIDTH_LOGICAL, MAX_WIDTH_LOGICAL);
    let max_h = (area.height as f64 / scale - MARGIN_TOP_LOGICAL - MARGIN_RIGHT_LOGICAL)
        .clamp(MIN_HEIGHT_LOGICAL, MAX_HEIGHT_LOGICAL);
    let width = logical_width.clamp(MIN_WIDTH_LOGICAL.min(max_w), max_w);
    let height = logical_height.clamp(MIN_HEIGHT_LOGICAL.min(max_h), max_h);

    let phys_size = PhysicalSize::new(
        (width * scale).ceil().max(1.0) as u32,
        (height * scale).ceil().max(1.0) as u32,
    );
    let margin_right = (MARGIN_RIGHT_LOGICAL * scale).round() as i32;
    let margin_top = (MARGIN_TOP_LOGICAL * scale).round() as i32;
    let max_x = area.x + area.width.saturating_sub(phys_size.width) as i32;
    let max_y = area.y + area.height.saturating_sub(phys_size.height) as i32;
    let x = (max_x - margin_right).clamp(area.x, max_x);
    let y = (area.y + margin_top).clamp(area.y, max_y);
    (phys_size, PhysicalPosition::new(x, y))
}

#[cfg(windows)]
fn apply_no_activate_style(window: &tauri::WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TRANSPARENT,
    };
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let current = GetWindowLongPtrW(hwnd.0, GWL_EXSTYLE);
            let next = current | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT) as isize;
            if next != current {
                SetWindowLongPtrW(hwnd.0, GWL_EXSTYLE, next);
            }
        }
    }
}

#[cfg(not(windows))]
fn apply_no_activate_style(_window: &tauri::WebviewWindow) {}

#[cfg(windows)]
fn show_no_activate(window: &tauri::WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, ShowWindow};
    apply_no_activate_style(window);
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            ShowWindow(hwnd.0, SW_SHOWNOACTIVATE);
        }
        return;
    }
    let _ = window.show();
}

#[cfg(not(windows))]
fn show_no_activate(window: &tauri::WebviewWindow) {
    #[cfg(target_os = "macos")]
    {
        if let Ok(raw) = window.ns_window() {
            use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
            let ns_window = unsafe { &*raw.cast::<NSWindow>() };
            ns_window.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );
            ns_window.orderFrontRegardless();
            return;
        }
    }
    let _ = window.set_focusable(false);
    let _ = window.show();
}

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
                WebviewUrl::App("index.html#view=toast".into()),
            )
            .title("Sol Toast")
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .focused(false)
            .visible(false)
            .inner_size(396.0, 120.0);
            match builder.build() {
                Ok(window) => {
                    let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
                    let _ = window.set_ignore_cursor_events(true);
                    let _ = window.set_focusable(false);
                    apply_no_activate_style(&window);
                    Ok(())
                }
                Err(error) => {
                    log::warn!("创建全局提示浮层窗口失败：{error}");
                    Err(HostError::new("IO_ERROR", "无法创建提示窗口"))
                }
            }
        };
        let _ = tx.send(result);
    })
    .map_err(|_| HostError::new("IO_ERROR", "无法调度提示窗口创建"))?;
    rx.recv()
        .map_err(|_| HostError::new("IO_ERROR", "提示窗口创建中断"))?
}

/// 推送一条全局应用内 Toast 到独立浮层窗口。
pub fn push(app: &AppHandle, options: &Value, owner_window: Option<&str>) -> HostResult<()> {
    let state = app.state::<AppState>();
    let id = {
        let mut toast = state
            .plugins
            .toast
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        toast.next_id = toast.next_id.wrapping_add(1).max(1);
        toast.next_id
    };
    let Some(payload) = parse_options(options, id)? else {
        return Ok(());
    };

    ensure_window(app)?;

    let emit_now = {
        let mut toast = state
            .plugins
            .toast
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        toast.anchor_window = owner_window
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        if toast.ready {
            true
        } else {
            while toast.pending.len() >= MAX_PENDING {
                toast.pending.pop_front();
            }
            toast.pending.push_back(payload.clone());
            false
        }
    };

    if emit_now {
        app.emit_to(WINDOW_LABEL, "toast:push", &payload)
            .map_err(|_| HostError::new("IO_ERROR", "提示无法显示"))?;
    }
    Ok(())
}

/// 宿主内部统一自定义通知入口，供插件通知、错误上报与托盘错误共用。
pub(crate) fn notify(
    app: &AppHandle,
    title: &str,
    message: &str,
    tone: &str,
    owner_window: Option<&str>,
) -> HostResult<()> {
    let safe_title: String = title.chars().filter(|&c| c != '\0').take(80).collect();
    let safe_message: String = message.chars().filter(|&c| c != '\0').take(1024).collect();
    push(
        app,
        &serde_json::json!({
            "title": safe_title,
            "message": safe_message,
            "tone": tone,
        }),
        owner_window,
    )
}

fn toast_window_only(webview: &tauri::Webview) -> HostResult<()> {
    if webview.label() != WINDOW_LABEL {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "仅提示浮层窗口可调用该命令",
        ));
    }
    Ok(())
}

#[tauri::command]
pub fn toast_overlay_ready(
    app: AppHandle,
    webview: tauri::Webview,
) -> HostResult<Vec<ToastPayload>> {
    toast_window_only(&webview)?;
    let state = app.state::<AppState>();
    let mut toast = state
        .plugins
        .toast
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    toast.ready = true;
    Ok(toast.pending.drain(..).collect())
}

#[tauri::command]
pub fn toast_overlay_resize(
    app: AppHandle,
    webview: tauri::Webview,
    width: f64,
    height: f64,
) -> HostResult<()> {
    toast_window_only(&webview)?;
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Ok(());
    }
    let anchor = app
        .state::<AppState>()
        .plugins
        .toast
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .anchor_window
        .clone();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let Some(webview_window) = handle.get_webview_window(WINDOW_LABEL) else {
            return;
        };
        let Some(raw_window) = handle.get_window(WINDOW_LABEL) else {
            return;
        };
        let Some(area) =
            crate::window::work_area_for_owner_or_cursor(&handle, anchor.as_deref(), &raw_window)
        else {
            return;
        };
        let (size, position) = compute_overlay_rect(&area, width, height);
        let scaled_size = crate::window::scaled_size(&raw_window, size, area.scale);
        let scaled_pos = crate::window::scaled_position(&raw_window, position, area.scale);
        let _ = raw_window.set_size(scaled_size);
        let _ = raw_window.set_position(scaled_pos);
        show_no_activate(&webview_window);
    })
    .map_err(|_| HostError::new("IO_ERROR", "无法更新提示窗口位置"))?;
    Ok(())
}

#[tauri::command]
pub fn toast_overlay_hide(app: AppHandle, webview: tauri::Webview) -> HostResult<()> {
    toast_window_only(&webview)?;
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if let Some(window) = handle.get_webview_window(WINDOW_LABEL) {
            #[cfg(windows)]
            if let Ok(hwnd) = window.hwnd() {
                use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
                unsafe {
                    ShowWindow(hwnd.0, SW_HIDE);
                }
            }
            let _ = window.hide();
        }
    })
    .map_err(|_| HostError::new("IO_ERROR", "无法隐藏提示窗口"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_options_defaults_and_validation() {
        let ok = parse_options(&json!({ "message": " 已复制 " }), 1)
            .unwrap()
            .unwrap();
        assert_eq!(ok.message, "已复制");
        assert_eq!(ok.tone, "info");
        assert_eq!(ok.duration, 3500);
        assert_eq!(ok.title, None);

        let err_tone = parse_options(
            &json!({ "title": "保存失败", "message": "磁盘已满", "tone": "error" }),
            2,
        )
        .unwrap()
        .unwrap();
        assert_eq!(err_tone.title.as_deref(), Some("保存失败"));
        assert_eq!(err_tone.tone, "error");
        assert_eq!(err_tone.duration, 5500);

        let empty = parse_options(&json!({ "message": "   " }), 3).unwrap();
        assert!(empty.is_none());

        let title_only = parse_options(&json!({ "title": "测试通知", "message": "" }), 4)
            .unwrap()
            .unwrap();
        assert_eq!(title_only.title.as_deref(), Some("测试通知"));
        assert_eq!(title_only.message, "");

        let long_ok = parse_options(&json!({ "message": "x".repeat(1024) }), 5)
            .unwrap()
            .unwrap();
        assert_eq!(long_ok.message.chars().count(), 1024);

        assert!(parse_options(&json!({ "message": "x".repeat(1025) }), 6).is_err());
        assert!(parse_options(&json!({ "message": "ok", "tone": "unknown" }), 7).is_err());
        assert!(parse_options(&json!({ "message": "a\0b" }), 8).is_err());
        assert!(parse_options(&json!({ "message": "ok", "duration": -1 }), 9).is_err());
    }

    #[test]
    fn compute_overlay_rect_anchors_top_right_and_clamps() {
        let area = WorkArea {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.5,
        };
        let (size, pos) = compute_overlay_rect(&area, 160.0, 56.0);
        assert_eq!(size, PhysicalSize::new(240, 84));
        // margin_right = 16 * 1.5 = 24, margin_top = 48 * 1.5 = 72
        assert_eq!(pos, PhysicalPosition::new(1920 - 240 - 24, 72));

        // 超过最大宽度时应被限制在 MAX_WIDTH_LOGICAL。
        let (clamped, _) = compute_overlay_rect(&area, 999.0, 999.0);
        assert_eq!(clamped.width, (MAX_WIDTH_LOGICAL * 1.5) as u32);
        assert_eq!(clamped.height, (MAX_HEIGHT_LOGICAL * 1.5) as u32);
    }
}

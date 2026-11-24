use super::sessions::{self, Session};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use serde_json::{Value, json};
use std::time::Duration;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

pub(super) struct OpenMenu {
    label: String,
    session: Session,
    items: Vec<Value>,
    anchor: PhysicalPosition<f64>,
    _guard: super::bridge::DialogGuard,
}

fn items(app: &AppHandle, session: &Session) -> HostResult<Vec<Value>> {
    let english = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .value
        .language
        == "en-US";
    let label = |zh, en| if english { en } else { zh };
    let info = sessions::info(app, session)?;
    let plugin = super::installed(app, &session.plugin_id)?;
    let item =
        |id, title, shortcut| json!({"id":id,"label":title,"enabled":true,"shortcut":shortcut});
    let shortcut = if cfg!(target_os = "macos") {
        "⌘D"
    } else {
        "Ctrl+D"
    };
    let mut items = Vec::new();
    if session.presentation == "embedded" && info.detachable {
        items.push(item(
            "separate",
            label("分离为独立窗口", "Separate window"),
            shortcut,
        ));
    }
    if info.attachable {
        items.push(item(
            "attach",
            label("取消分离", "Attach to launcher"),
            shortcut,
        ));
    }
    if !items.is_empty() {
        items.push(json!({"separator":true}));
    }
    items.push(item(
        "plugin-manage",
        label("管理插件应用", "Manage plugin"),
        "",
    ));
    if plugin.commands.iter().any(|command| command.kind == "ui") {
        let preference = super::preferences::get(app, &session.plugin_id);
        let children: Vec<_> = [
            ("autoDetach", label("自动分离为独立窗口", "Detach automatically"), preference.auto_detach, info.behavior_availability.auto_detach),
            ("launchAtStartup", label("跟随主程序同时启动运行", "Launch with Sol"), preference.launch_at_startup, info.behavior_availability.launch_at_startup),
            ("pushToSearch", label("允许推送内容到搜索框", "Allow pushing content to search"), false, false),
        ].into_iter().map(|(id, title, checked, enabled)| {
            json!({"id":format!("behavior-{id}"),"label":title,"checked":checked,"enabled":enabled})
        }).collect();
        items.push(json!({"id":"behavior","label":label("运行设置", "Run settings"),"enabled":true,"children":children}));
    }
    items.push(json!({"separator":true}));
    items.push(item(
        "hide",
        label("退出到后台", "Move to background"),
        // ESC 仅在 embedded 中隐藏到后台；分离窗口的 ESC 是最小化。
        if session.presentation == "embedded" {
            "Esc"
        } else {
            ""
        },
    ));
    items.push(item("close", label("结束运行", "End session"), ""));
    Ok(items)
}

pub fn show_at(app: &AppHandle, session: &Session, position: &Value) -> HostResult<()> {
    if !matches!(
        session.presentation.as_str(),
        "embedded" | "detached" | "settings"
    ) {
        return Err(HostError::new("INVALID_CONTEXT", "此会话没有宿主菜单"));
    }
    if dismiss(app, session)? {
        return Ok(());
    }
    let owner = app
        .get_window(&session.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "插件窗口不存在"))?;
    let scale = owner.scale_factor().map_err(io)?;
    let origin = owner.inner_position().map_err(io)?;
    let anchor = match (position["x"].as_f64(), position["y"].as_f64()) {
        (Some(x), Some(y)) if x.is_finite() && y.is_finite() => {
            let offset = if position["anchor"] == true {
                PhysicalPosition::new(0., 0.)
            } else {
                session
                    .webview
                    .as_ref()
                    .and_then(|name| app.get_webview(name))
                    .ok_or_else(|| HostError::new("INVALID_CONTEXT", "插件页面不存在"))?
                    .position()
                    .map_err(io)?
                    .cast::<f64>()
            };
            PhysicalPosition::new(
                f64::from(origin.x) + offset.x + x * scale,
                f64::from(origin.y) + offset.y + y * scale,
            )
        }
        _ => owner.cursor_position().map_err(io)?,
    };
    let items = items(app, session)?;
    let theme = super::theme::current(app, None);
    let english = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .value
        .language
        == "en-US";
    let label = super::id("header-menu");
    let setup = json!({"items":items,"theme":theme.payload(),"english":english});
    let builder =
        WebviewWindowBuilder::new(app, &label, WebviewUrl::App("header-menu.html".into()))
            .title("Sol · Menu")
            .inner_size(320., 200.)
            .visible(false)
            .focused(false)
            .decorations(false)
            .resizable(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .on_navigation(|url| url.path().ends_with("/header-menu.html"))
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .on_download(|_, _| false)
            .initialization_script(format!("globalThis.__SOL_HEADER_MENU__={setup};"));
    #[cfg(windows)]
    let builder = builder.owner_raw(owner.hwnd().map_err(io)?);
    #[cfg(target_os = "macos")]
    let builder = builder.parent_raw(owner.ns_window().map_err(io)?);
    #[cfg(target_os = "linux")]
    let builder = builder.transient_for_raw(&owner.gtk_window().map_err(io)?);
    let menu = builder.build().map_err(io)?;
    super::rounded::install(&menu.as_ref().window())?;
    app.state::<AppState>()
        .plugins
        .menu_dialogs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            session.id.clone(),
            OpenMenu {
                label: label.clone(),
                session: session.clone(),
                items,
                anchor,
                _guard: super::bridge::DialogGuard::new(app, &session.window).without_focus(),
            },
        );
    let handle = app.clone();
    let observed = session.clone();
    menu.on_window_event(move |event| {
        if matches!(event, WindowEvent::Focused(false) | WindowEvent::Destroyed) {
            let handle = handle.clone();
            let session = observed.clone();
            let label = label.clone();
            let destroyed = matches!(event, WindowEvent::Destroyed);
            tauri::async_runtime::spawn(async move {
                // Let the owner button dismiss this menu before processing its blur.
                if !destroyed {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                if destroyed
                    || handle
                        .get_window(&label)
                        .is_some_and(|window| !window.is_focused().unwrap_or(false))
                {
                    finish(&handle, &session, Some(&label));
                }
            });
        }
    });
    emit_state(app, session, true);
    Ok(())
}

fn io(error: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", format!("插件菜单失败：{error}"))
}

#[tauri::command]
pub async fn plugin_menu(
    app: AppHandle,
    webview: WebviewWindow,
    action: String,
    height: Option<f64>,
) -> HostResult<()> {
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    let (session, anchor, allowed) = {
        let menus = state
            .plugins
            .menu_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let open = menus
            .values()
            .find(|open| open.label == webview.label())
            .ok_or_else(|| HostError::new("INVALID_CONTEXT", "菜单已关闭"))?;
        let allowed = open
            .items
            .iter()
            .flat_map(|item| {
                std::iter::once(item).chain(item["children"].as_array().into_iter().flatten())
            })
            .any(|item| {
                item["id"] == action && item["enabled"] == true && item.get("children").is_none()
            });
        (open.session.clone(), open.anchor, allowed)
    };
    let current = sessions::get(&app, &session.id)?;
    if current.window != session.window || current.context != session.context {
        return Err(HostError::new(
            "INVALID_CONTEXT",
            "菜单所属页面已迁移或替换",
        ));
    }
    match action.as_str() {
        "ready" | "resize" => {
            let height = height
                .filter(|height| height.is_finite() && (40. ..=480.).contains(height))
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "菜单高度无效"))?;
            let owner = app.get_window(&session.window).ok_or_else(|| io("owner"))?;
            let monitor = owner
                .monitor_from_point(anchor.x, anchor.y)
                .map_err(io)?
                .or(owner.current_monitor().map_err(io)?)
                .ok_or_else(|| io("monitor"))?;
            let area = monitor.work_area();
            if action == "ready" {
                webview.set_position(area.position).map_err(io)?;
            }
            let scale = webview.scale_factor().map_err(io)?;
            let width = (320. * scale).ceil().min(f64::from(area.size.width)) as u32;
            let height = (height * scale).ceil().min(f64::from(area.size.height)) as u32;
            webview
                .set_size(PhysicalSize::new(width, height))
                .map_err(io)?;
            webview
                .set_position(PhysicalPosition::new(
                    anchor.x.round().clamp(
                        f64::from(area.position.x),
                        f64::from(area.position.x) + f64::from(area.size.width - width),
                    ) as i32,
                    anchor.y.round().clamp(
                        f64::from(area.position.y),
                        f64::from(area.position.y) + f64::from(area.size.height - height),
                    ) as i32,
                ))
                .map_err(io)?;
            if action == "ready" {
                webview.show().map_err(io)?;
                webview.set_focus().map_err(io)?;
                #[cfg(windows)]
                watch_foreground(&app, &session, &webview)?;
            }
        }
        "dismiss" => {
            if let Some(owner) = app.get_window(&session.window) {
                owner.set_focus().map_err(io)?;
            }
            finish(&app, &session, Some(webview.label()));
        }
        _ if allowed => {
            if let Some(owner) = app.get_window(&session.window) {
                owner.set_focus().map_err(io)?;
            }
            if let Some(action) = action.strip_prefix("behavior-") {
                super::preferences::change(&app, &session.plugin_id, action)?;
            } else {
                app.emit_to(
                    &session.window,
                    "plugin:menu",
                    json!({"sessionId":session.id,"action":action}),
                )
                .map_err(io)?;
            }
            finish(&app, &session, Some(webview.label()));
        }
        _ => return Err(HostError::new("INVALID_ARGUMENT", "菜单动作无效")),
    }
    Ok(())
}

#[cfg(windows)]
fn watch_foreground(app: &AppHandle, session: &Session, menu: &WebviewWindow) -> HostResult<()> {
    let hwnd = menu.hwnd().map_err(io)?.0 as isize;
    let app = app.clone();
    let session = session.clone();
    let label = menu.label().to_owned();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let open = app
                .state::<AppState>()
                .plugins
                .menu_dialogs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&session.id)
                .is_some_and(|open| open.label == label);
            if !open {
                break;
            }
            // WebView2 can retain its cached focus after switching to another native window.
            if unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() as isize
            } != hwnd
            {
                finish(&app, &session, Some(&label));
                break;
            }
        }
    });
    Ok(())
}

pub fn dismiss(app: &AppHandle, session: &Session) -> HostResult<bool> {
    let open = app
        .state::<AppState>()
        .plugins
        .menu_dialogs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(&session.id);
    if open {
        finish(app, session, None);
    }
    Ok(open)
}

pub fn close(app: &AppHandle, session: &Session) {
    finish(app, session, None);
}

fn finish(app: &AppHandle, session: &Session, expected: Option<&str>) {
    let state = app.state::<AppState>();
    let mut menus = state
        .plugins
        .menu_dialogs
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if expected.is_some_and(|expected| {
        menus
            .get(&session.id)
            .is_none_or(|open| open.label != expected)
    }) {
        return;
    }
    let open = menus.remove(&session.id);
    drop(menus);
    let Some(open) = open else {
        return;
    };
    if let Some(window) = app.get_webview_window(&open.label) {
        let _ = window.destroy();
    }
    drop(open);
    if matches!(session.window.as_str(), "main" | "settings")
        && app.get_window(&session.window).is_some_and(|window| {
            window.is_visible().unwrap_or(false) && !window.is_focused().unwrap_or(false)
        })
    {
        crate::window::schedule_blur_hide(app, &session.window);
    }
    emit_state(app, session, false);
}

fn emit_state(app: &AppHandle, session: &Session, open: bool) {
    let _ = app.emit_to(
        &session.window,
        "plugin:menu-state",
        json!({"sessionId":session.id,"open":open}),
    );
}

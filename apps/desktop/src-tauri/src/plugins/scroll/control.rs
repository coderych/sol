use super::{Snapshot, Task, active, cancel};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "无法创建或更新长图控制器")
}
pub(crate) fn page(app: &AppHandle, label: &str, plugin: &str, id: &str) -> Option<Vec<u8>> {
    let task = super::task(app, plugin, id).ok()?;
    if task.controller.lock().ok()?.as_deref() != Some(label)
        || !super::super::installed(app, plugin).ok()?.enabled
    {
        return None;
    }
    Some(include_bytes!("control.html").to_vec())
}
pub(super) async fn create(app: &AppHandle, task: &Arc<Task>) -> HostResult<()> {
    let label = format!("scroll-control-{}", task.id);
    *task
        .controller
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(label.clone());
    let url = super::super::package_url(&task.owner, &format!("__scroll/{}", task.id));
    let theme = super::super::theme::current(app, None);
    let setup = json!({"taskId":task.id,"theme":theme.payload()});
    let window =
        WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url.parse().map_err(io)?))
            .title("Sol · 长图采集")
            .inner_size(360., 176.)
            .visible(false)
            .focused(false)
            .decorations(false)
            .shadow(false)
            .resizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .content_protected(true)
            .background_color(theme.background)
            .on_navigation(move |target| target.as_str() == url)
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .on_download(|_, _| false)
            .initialization_script(format!("globalThis.__SOL_SCROLL__={setup};"))
            .initialization_script(include_str!("control.js"))
            .build()
            .map_err(io)?;
    let parent = app
        .get_window(&task.origin.window)
        .or_else(|| app.get_window("main"))
        .ok_or_else(|| io("parent"))?;
    let center = (
        i64::from(task.rect.x) + i64::from(task.rect.width) / 2,
        i64::from(task.rect.y) + i64::from(task.rect.height) / 2,
    );
    let monitor = parent
        .available_monitors()
        .map_err(io)?
        .into_iter()
        .find(|monitor| {
            let position = monitor.position();
            let size = monitor.size();
            center.0 >= i64::from(position.x)
                && center.1 >= i64::from(position.y)
                && center.0 < i64::from(position.x) + i64::from(size.width)
                && center.1 < i64::from(position.y) + i64::from(size.height)
        })
        .or(parent.current_monitor().map_err(io)?)
        .ok_or_else(|| io("monitor"))?;
    let area = monitor.work_area();
    window
        .set_position(PhysicalPosition::new(area.position.x, area.position.y))
        .map_err(io)?;
    let scale = window.scale_factor().map_err(io)?;
    let size = PhysicalSize::new(
        ((360. * scale).ceil() as u32).min(area.size.width.saturating_sub(24).max(1)),
        ((176. * scale).ceil() as u32).min(area.size.height.saturating_sub(24).max(1)),
    );
    window.set_size(size).map_err(io)?;
    window
        .set_position(PhysicalPosition::new(
            i32::try_from(
                i64::from(area.position.x)
                    + i64::from(area.size.width.saturating_sub(size.width + 12)),
            )
            .map_err(io)?,
            i32::try_from(
                i64::from(area.position.y)
                    + i64::from(area.size.height.saturating_sub(size.height + 12)),
            )
            .map_err(io)?,
        ))
        .map_err(io)?;
    let handle = app.clone();
    let observed = task.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            if observed.cancelled.load(Ordering::Acquire) {
                return;
            }
            api.prevent_close();
            let state = observed
                .snapshot
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .state;
            if matches!(state, "completed" | "failed") {
                if let Some(label) = observed
                    .controller
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone()
                    && let Some(view) = handle.get_webview_window(&label)
                {
                    let _ = view.hide();
                }
            } else {
                cancel(&handle, &observed);
            }
        }
    });
    let mut ready = task.ready.subscribe();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !*ready.borrow() {
            active(app, task)?;
            ready.changed().await.map_err(io)?;
        }
        Ok::<_, HostError>(())
    })
    .await
    .map_err(|_| HostError::new("TIMEOUT", "长图控制器未就绪"))??;
    update(
        app,
        task,
        &task
            .snapshot
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone(),
    );
    window.show().map_err(io)
}
pub(super) fn close(app: &AppHandle, task: &Task) {
    let label = task
        .controller
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    if let Some(label) = label
        && let Some(window) = app.get_webview_window(&label)
    {
        let _ = window.close();
    }
}
pub(super) fn update(app: &AppHandle, task: &Task, snapshot: &Snapshot) {
    if let Some(label) = task
        .controller
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
        && let Some(window) = app.get_webview_window(&label)
        && let Err(error) = window.eval(format!(
            "globalThis.__SOL_SCROLL_UPDATE__?.({});",
            json!(snapshot)
        ))
    {
        log::warn!("无法更新长图控制状态：{error}");
    }
}
pub(super) struct Hidden {
    window: Option<WebviewWindow>,
    task: Arc<Task>,
}
impl Hidden {
    pub fn new(app: &AppHandle, task: &Task) -> HostResult<Self> {
        let registered = super::task(app, &task.owner, &task.id)?;
        let label = task
            .controller
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let window = label.and_then(|label| app.get_webview_window(&label));
        let window = match window {
            Some(window) if window.is_visible().map_err(io)? => {
                window.hide().map_err(io)?;
                Some(window)
            }
            _ => None,
        };
        Ok(Self {
            window,
            task: registered,
        })
    }
}
impl Drop for Hidden {
    fn drop(&mut self) {
        if let Some(window) = &self.window
            && !self.task.cancelled.load(Ordering::Acquire)
            && self
                .task
                .controller
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_deref()
                == Some(window.label())
            && let Err(error) = window.show()
        {
            log::warn!("无法恢复长图控制器：{error}");
        }
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    task_id: String,
    action: String,
}
#[tauri::command]
pub(crate) fn scroll_control(
    app: AppHandle,
    view: WebviewWindow,
    request: Request,
) -> HostResult<Value> {
    let task = app
        .state::<AppState>()
        .plugins
        .scroll
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .get(&request.task_id)
        .cloned()
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "长图控制器已结束"))?;
    let url = super::super::package_url(&task.owner, &format!("__scroll/{}", task.id));
    if task
        .controller
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_deref()
        != Some(view.label())
        || view.url().map_err(io)?.as_str() != url
    {
        return Err(HostError::new("INVALID_CONTEXT", "长图控制器身份无效"));
    }
    match request.action.as_str() {
        "ready" => {
            active(&app, &task)?;
            task.ready.send_replace(true);
        }
        "stop" => {
            active(&app, &task)?;
            task.stop.store(true, Ordering::Release);
        }
        "cancel" => cancel(&app, &task),
        "hide" => {
            view.hide().map_err(io)?;
        }
        "restore" => {
            let current = super::sessions::get(&app, &task.origin.id)
                .map_err(|_| HostError::new("NOT_FOUND", "插件页面已关闭，请重新打开插件"))?;
            if current.plugin_id != task.owner {
                return Err(HostError::new("INVALID_CONTEXT", "插件页面归属已改变"));
            }
            let window = app
                .get_window(&current.window)
                .ok_or_else(|| io("window"))?;
            window.show().map_err(io)?;
            window.set_focus().map_err(io)?;
        }
        _ => return Err(HostError::new("INVALID_ARGUMENT", "长图控制动作无效")),
    }
    Ok(Value::Null)
}

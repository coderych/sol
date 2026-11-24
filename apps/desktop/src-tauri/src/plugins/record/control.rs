use super::{
    runtime::{self, Snapshot, Task},
    worker::{Action, Tracks},
};
use crate::{
    error::{HostError, HostResult},
    plugins::{
        assets, bridge,
        sessions::{self, Session},
    },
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
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult};

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "录制控制器操作失败，任务与结果仍保留")
}
fn url(task: &Task) -> String {
    crate::plugins::package_url(
        &task.owner,
        &format!("__record/{}", runtime::snapshot(task).task_id),
    )
}
fn check(view: &WebviewWindow, task: &Task) -> HostResult<()> {
    if task
        .controller
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_deref()
        != Some(view.label())
        || view.url().map_err(io)?.as_str() != url(task)
    {
        return Err(HostError::new("INVALID_CONTEXT", "录制控制器身份无效"));
    }
    runtime::active(view.app_handle(), task)
}
pub(crate) fn page(app: &AppHandle, label: &str, owner: &str, id: &str) -> Option<Vec<u8>> {
    let task = runtime::task(app, owner, id).ok()?;
    if task.controller.lock().ok()?.as_deref() != Some(label)
        || runtime::active(app, &task).is_err()
    {
        return None;
    }
    Some(include_bytes!("control.html").to_vec())
}
pub(crate) fn result(
    app: &AppHandle,
    label: &str,
    owner: &str,
    id: &str,
) -> Option<(assets::Info, Vec<u8>)> {
    let task = runtime::task(app, owner, id).ok()?;
    let _lifecycle = task.lifecycle.lock().ok()?;
    if task.controller.lock().ok()?.as_deref() != Some(label)
        || runtime::active(app, &task).is_err()
    {
        return None;
    }
    let id = runtime::snapshot(&task).result_asset_id?;
    assets::content(app, &id, 128 * 1024 * 1024).ok()
}
pub(super) async fn create(app: &AppHandle, task: &Arc<Task>) -> HostResult<()> {
    let initial = runtime::snapshot(task);
    let label = format!("record-control-{}", initial.task_id);
    if let Some(window) = app.get_webview_window(&label) {
        return window.show().map_err(io);
    }
    task.ready.send_replace(false);
    *task
        .controller
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(label.clone());
    let page_url = url(task);
    let theme = crate::plugins::theme::current(app, None);
    let english = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .language
        == "en-US";
    let (devices, audio_error) = if initial.format == super::Format::Gif {
        (Vec::new(), None)
    } else {
        match tauri::async_runtime::spawn_blocking(super::super::audio::devices)
            .await
            .map_err(io)?
        {
            Ok(devices) => (devices, None),
            Err(error) => (Vec::new(), Some(error)),
        }
    };
    let setup = json!({"taskId":initial.task_id,"snapshot":initial,"pageUrl":page_url,"theme":theme.payload(),"english":english,"devices":devices,"audioError":audio_error});
    let navigation = page_url.clone();
    let window = WebviewWindowBuilder::new(
        app,
        &label,
        WebviewUrl::External(page_url.parse().map_err(io)?),
    )
    .title(if english {
        "Sol · Recording"
    } else {
        "Sol · 录制"
    })
    .inner_size(420., 520.)
    .visible(false)
    .focused(false)
    .decorations(false)
    .resizable(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .content_protected(true)
    .background_color(theme.background)
    .on_navigation(move |target| target.as_str() == navigation)
    .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
    .on_download(|_, _| false)
    .initialization_script(format!("globalThis.__SOL_RECORD__={setup};"))
    .initialization_script(include_str!("control.js"))
    .build()
    .map_err(io)?;
    let parent = task
        .creator
        .as_ref()
        .and_then(|(session, _)| app.get_window(&session.window))
        .or_else(|| app.get_window("main"))
        .ok_or_else(|| io("parent"))?;
    let monitor = parent
        .available_monitors()
        .map_err(io)?
        .into_iter()
        .find(|monitor| {
            task.rect.is_some_and(|rect| {
                let x = i64::from(rect.x) + i64::from(rect.width) / 2;
                let y = i64::from(rect.y) + i64::from(rect.height) / 2;
                let p = monitor.position();
                let size = monitor.size();
                x >= i64::from(p.x)
                    && y >= i64::from(p.y)
                    && x < i64::from(p.x) + i64::from(size.width)
                    && y < i64::from(p.y) + i64::from(size.height)
            })
        })
        .or(parent.current_monitor().map_err(io)?)
        .ok_or_else(|| io("monitor"))?;
    let area = monitor.work_area();
    window.set_position(area.position).map_err(io)?;
    let scale = window.scale_factor().map_err(io)?;
    let width = ((420. * scale).ceil() as u32).min(area.size.width.saturating_sub(24).max(1));
    let height = ((520. * scale).ceil() as u32).min(area.size.height.saturating_sub(24).max(1));
    window
        .set_size(PhysicalSize::new(width, height))
        .map_err(io)?;
    window
        .set_position(PhysicalPosition::new(
            i32::try_from(
                i64::from(area.position.x) + i64::from(area.size.width.saturating_sub(width + 12)),
            )
            .map_err(io)?,
            i32::try_from(
                i64::from(area.position.y)
                    + i64::from(area.size.height.saturating_sub(height + 12)),
            )
            .map_err(io)?,
        ))
        .map_err(io)?;
    let handle = app.clone();
    let observed = task.clone();
    let closing = Arc::new(std::sync::atomic::AtomicBool::new(false));
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            if observed.cancelled.load(Ordering::Acquire)
                || observed
                    .controller
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .is_none()
            {
                return;
            }
            api.prevent_close();
            if closing.swap(true, Ordering::AcqRel) {
                return;
            }
            let handle = handle.clone();
            let task = observed.clone();
            let closing = closing.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = close_requested(&handle, &task).await {
                    feedback(&handle, &task, &error);
                }
                closing.store(false, Ordering::Release);
            });
        }
    });
    let mut ready = task.ready.subscribe();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !*ready.borrow() {
            runtime::active(app, task)?;
            ready.changed().await.map_err(io)?;
        }
        Ok::<_, HostError>(())
    })
    .await
    .map_err(|_| HostError::new("TIMEOUT", "录制控制器未就绪"))??;
    update(app, task, &runtime::snapshot(task));
    window.show().map_err(io)
}
pub(super) fn close(app: &AppHandle, task: &Task) {
    let label = task
        .controller
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    if let Some(window) = label.and_then(|label| app.get_webview_window(&label)) {
        let _ = window.close();
    }
}
pub(super) fn update(app: &AppHandle, task: &Task, snapshot: &Snapshot) {
    if let Some(window) = task
        .controller
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
        .and_then(|label| app.get_webview_window(&label))
        && let Err(error) = window.eval(format!(
            "globalThis.__SOL_RECORD_UPDATE__?.({});",
            json!(snapshot)
        ))
    {
        log::warn!("录制控制器更新失败：{error}");
    }
}
fn feedback(app: &AppHandle, task: &Task, error: &HostError) {
    if let Some(window) = task
        .controller
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
        .and_then(|label| app.get_webview_window(&label))
    {
        let _ = window.show();
        let _ = window.eval(format!(
            "globalThis.__SOL_RECORD_ERROR__?.({});",
            json!(error)
        ));
    }
}
async fn save(
    app: &AppHandle,
    task: &Arc<Task>,
    view: &WebviewWindow,
    authorize: &(impl Fn() -> HostResult<()> + Sync),
) -> HostResult<bool> {
    check(view, task)?;
    authorize()?;
    let snapshot = runtime::snapshot(task);
    if snapshot.state != "completed" {
        return Err(HostError::new("CONFLICT", "请先停止录制并生成完整结果"));
    }
    let name = format!(
        "Sol-recording.{}",
        if snapshot.format == super::Format::Mp4 {
            "mp4"
        } else {
            "gif"
        }
    );
    let _guard = bridge::DialogGuard::new(app, view.label());
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_parent(view)
        .set_file_name(name)
        .save_file(move |path| {
            let _ = sender.send(path);
        });
    let path = receiver.await.map_err(io)?;
    let Some(path) = path else {
        return Ok(false);
    };
    check(view, task)?;
    authorize()?;
    let path = path.into_path().map_err(io)?;
    let app = app.clone();
    let task = task.clone();
    tauri::async_runtime::spawn_blocking(move || runtime::save_result(&app, &task, &path))
        .await
        .map_err(io)??;
    Ok(true)
}
async fn close_requested(app: &AppHandle, task: &Arc<Task>) -> HostResult<()> {
    let label = task
        .controller
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
        .ok_or_else(|| io("controller"))?;
    let view = app
        .get_webview_window(&label)
        .ok_or_else(|| io("controller"))?;
    check(&view, task)?;
    let parent = app.get_window(&label).ok_or_else(|| io("controller"))?;
    if request_close(app, task, &parent, &|| check(&view, task)).await? {
        view.hide().map_err(io)?;
    }
    Ok(())
}
async fn request_close(
    app: &AppHandle,
    task: &Arc<Task>,
    parent: &tauri::Window,
    authorize: &(impl Fn() -> HostResult<()> + Sync),
) -> HostResult<bool> {
    let _closing = task
        .closing
        .try_lock()
        .map_err(|_| HostError::new("CONFLICT", "录制页面关闭操作正在处理"))?;
    authorize()?;
    runtime::active(app, task)?;
    if matches!(
        runtime::snapshot(task).state.as_str(),
        "completed" | "failed" | "cancelled"
    ) {
        return Ok(true);
    }
    let english = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .language
        == "en-US";
    let labels = if english {
        ["Stop and save", "Continue recording", "Cancel closing"]
    } else {
        ["停止并保存", "继续录制", "取消关闭"]
    };
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let _guard = bridge::DialogGuard::new(app, parent.label());
    app.dialog()
        .message(if english {
            "Recording is active. Choose how to close this page."
        } else {
            "录制仍在进行，请选择关闭页面时的处理方式。"
        })
        .title("Sol")
        .parent(parent)
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            labels[0].into(),
            labels[1].into(),
            labels[2].into(),
        ))
        .show_with_result(move |choice| {
            let _ = sender.send(choice);
        });
    let choice = receiver.await.map_err(io)?;
    authorize()?;
    runtime::active(app, task)?;
    if choice == MessageDialogResult::Yes || choice == MessageDialogResult::Custom(labels[0].into())
    {
        runtime::native_stop(app, task).await?;
        authorize()?;
        let label = task
            .controller
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let view = label
            .and_then(|label| app.get_webview_window(&label))
            .ok_or_else(|| io("controller"))?;
        return save(app, task, &view, authorize).await;
    } else if choice == MessageDialogResult::No
        || choice == MessageDialogResult::Custom(labels[1].into())
    {
        return Ok(true);
    }
    Ok(false)
}
// 页面与任务独立持有；继续录制只隐藏页面，不销毁会话或结果授权。
pub(crate) async fn close_session(
    app: &AppHandle,
    session: &Session,
    request: Option<&bridge::Request>,
) -> HostResult<bool> {
    let Some(task) = runtime::recording_for_session(app, session) else {
        return Ok(false);
    };
    let authorize = || {
        let current = sessions::get(app, &session.id)?;
        if current.window != session.window || current.context != session.context {
            return Err(HostError::new("INVALID_CONTEXT", "录制页面已被替换或迁移"));
        }
        if let Some(request) = request {
            bridge::ensure_active(app, &session.id, request)?;
        }
        Ok(())
    };
    authorize()?;
    create(app, &task).await?;
    authorize()?;
    let parent = app
        .get_window(&session.window)
        .ok_or_else(|| io("parent"))?;
    match request_close(app, &task, &parent, &authorize).await {
        Ok(true) => {
            authorize()?;
            crate::plugins::screen::window_hidden(app, &session.window);
            if session.window == "main" {
                crate::navigation::hide_main(app, crate::navigation::HideKind::Dismissed);
            } else {
                parent.hide().map_err(io)?;
            }
        }
        Ok(false) => {}
        Err(error) => {
            feedback(app, &task, &error);
            return Err(error);
        }
    }
    Ok(true)
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    task_id: String,
    action: String,
    tracks: Option<Tracks>,
}
#[tauri::command]
pub(crate) async fn record_control(
    app: AppHandle,
    view: WebviewWindow,
    request: Request,
) -> HostResult<Value> {
    let task = app
        .state::<AppState>()
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .get(&request.task_id)
        .cloned()
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "录制控制器已结束"))?;
    check(&view, &task)?;
    if request.action != "audio" && request.tracks.is_some() {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "此录制控制动作不接受音频参数",
        ));
    }
    match request.action.as_str() {
        "ready" => {
            task.ready.send_replace(true);
        }
        "pause" => {
            runtime::native_command(&app, &task, Action::Pause).await?;
        }
        "resume" => {
            runtime::native_command(&app, &task, Action::Resume).await?;
        }
        "audio" => {
            runtime::native_command(
                &app,
                &task,
                Action::Audio(
                    request
                        .tracks
                        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "缺少音源配置"))?,
                ),
            )
            .await?;
        }
        "stop" => {
            runtime::native_stop(&app, &task).await?;
        }
        "save" => {
            let saved = save(&app, &task, &view, &|| Ok(())).await?;
            return Ok(json!({"snapshot":runtime::snapshot(&task),"saved":saved}));
        }
        "cancel" => {
            runtime::native_cancel(&app, &task).await?;
        }
        "close" => {
            close_requested(&app, &task).await?;
        }
        "hide" => {
            view.hide().map_err(io)?;
        }
        _ => return Err(HostError::new("INVALID_ARGUMENT", "录制控制动作无效")),
    }
    Ok(json!(runtime::snapshot(&task)))
}

use super::*;
use std::time::{Duration, Instant};
use tauri::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize, WebviewUrl};
use tokio::sync::mpsc;

#[derive(Clone)]
pub(crate) struct Pending {
    session: Session,
    request: bridge::Request,
    display: String,
    mode: Mode,
    focus: bool,
    sources: Vec<SourceInfo>,
    response: mpsc::Sender<Option<SelectionRequest>>,
}
struct Picker {
    app: AppHandle,
    windows: Vec<tauri::Window>,
    _hidden: Hidden,
}
#[cfg(any(target_os = "linux", test))]
struct PortalSelection {
    source: native::Source,
    preview: Option<String>,
    hidden: Hidden,
    deadline: Instant,
}
#[cfg(target_os = "linux")]
async fn select_portal(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
    mode: Mode,
    cursor: bool,
) -> HostResult<Value> {
    use base64::Engine;
    let deadline = Instant::now()
        + Duration::from_millis(request.timeout_ms.unwrap_or(30_000).clamp(1000, 120_000));
    let handle = app.clone();
    let original = session.clone();
    let hidden = tauri::async_runtime::spawn_blocking(move || Hidden::portal(&handle, &original))
        .await
        .map_err(io)??;
    let kind = if mode == Mode::Window {
        Kind::Window
    } else {
        Kind::Display
    };
    let Some((source, image)) = native::select(kind, cursor, deadline, &|| {
        bridge::ensure_active(app, &session.id, request)
    })
    .await?
    else {
        return Ok(Value::Null);
    };
    bridge::ensure_active(app, &session.id, request)?;
    let preview = if mode == Mode::Region {
        let bytes = tauri::async_runtime::spawn_blocking(move || {
            images::encode(
                &image::DynamicImage::ImageRgba8(image),
                image::ImageFormat::Png,
            )
        })
        .await
        .map_err(io)??;
        Some(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ))
    } else {
        None
    };
    finish_portal_selection(
        app,
        session,
        request,
        mode,
        PortalSelection {
            source,
            preview,
            hidden,
            deadline,
        },
    )
    .await
}
#[cfg(any(target_os = "linux", test))]
async fn finish_portal_selection(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
    mode: Mode,
    candidate: PortalSelection,
) -> HostResult<Value> {
    let PortalSelection {
        source,
        preview,
        hidden,
        deadline,
    } = candidate;
    bridge::ensure_active(app, &session.id, request)?;
    let state = app.state::<AppState>();
    let info = source_info(super::super::id("capture-source"), &source);
    let mut input = SelectionRequest {
        source_id: info.id.clone(),
        mode,
        rect: info.bounds,
    };
    if mode == Mode::Region {
        let preview = preview.ok_or_else(invalid)?;
        let english = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .value
            .language
            == "en-US";
        let (response, mut receiver) = mpsc::channel(1);
        let label = super::super::id("capture-picker");
        let mut picker = Picker {
            app: app.clone(),
            windows: Vec::new(),
            _hidden: hidden,
        };
        let window = tauri::WindowBuilder::new(app, &label)
            .title(if english {
                "Select capture area"
            } else {
                "选择捕获区域"
            })
            .visible(false)
            .focused(false)
            .resizable(false)
            .inner_size(900., 600.)
            .skip_taskbar(true)
            .build()
            .map_err(io)?;
        picker.windows.push(window.clone());
        state
            .plugins
            .pickers
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(
                label.clone(),
                Pending {
                    session: session.clone(),
                    request: request.clone(),
                    display: info.id.clone(),
                    mode,
                    focus: true,
                    sources: vec![info.clone()],
                    response: response.clone(),
                },
            );
        window.on_window_event(move |event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                let _ = response.try_send(None);
            }
        });
        let setup = json!({"mode":mode,"display":info,"sources":[info],"english":english,"preview":preview});
        window
            .add_child(
                tauri::webview::WebviewBuilder::new(&label, WebviewUrl::App("capture.html".into()))
                    .auto_resize()
                    .initialization_script(format!("globalThis.__SOL_CAPTURE_PICKER__={setup};")),
                LogicalPosition::new(0., 0.),
                LogicalSize::new(900., 600.),
            )
            .map_err(io)?;
        let selected = loop {
            bridge::ensure_active(app, &session.id, request)?;
            if Instant::now() >= deadline {
                return Err(HostError::new("TIMEOUT", "屏幕选择已超时"));
            }
            tokio::select! { selected = receiver.recv() => break selected.flatten(), _ = tokio::time::sleep(Duration::from_millis(25)) => {} }
        };
        drop(picker);
        let Some(selected) = selected else {
            return Ok(Value::Null);
        };
        input = selected;
    } else {
        drop(hidden);
    }
    bridge::ensure_active(app, &session.id, request)?;
    let _mutation = state.plugins.mutation.lock().await;
    let app = app.clone();
    let session = session.clone();
    let request = request.clone();
    tauri::async_runtime::spawn_blocking(move || {
        source.verify()?;
        input.validate(source.kind, source.bounds)?;
        bridge::ensure_active(&app, &session.id, &request)?;
        let invocation = request.invocation_id.as_deref().ok_or_else(invalid)?;
        let state = app.state::<AppState>();
        let sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if sessions
            .entries
            .get(&session.id)
            .is_none_or(|current| current.context["invocationId"] != invocation)
        {
            return Err(unavailable());
        }
        let calls = state
            .plugins
            .calls
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        calls.check(&session.id, &request.request_id)?;
        let mut grants = state
            .plugins
            .screen
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        source.verify()?;
        // Commit the candidate only after signing succeeds; cancellation or quota
        // failure must leave the previous portal source usable.
        let selection = grants.issue(&session.id, invocation, input)?;
        grants.sources.insert(
            session.id,
            HashMap::from([(selection.source_id.clone(), Arc::new(source))]),
        );
        Ok(json!(selection))
    })
    .await
    .map_err(io)?
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portal_selection_future_is_send_for_tauri_dispatch() {
        fn send<T: Send>(_: T) {}
        let check = |app: AppHandle,
                     session: Session,
                     request: bridge::Request,
                     candidate: PortalSelection| {
            send(finish_portal_selection(
                &app,
                &session,
                &request,
                Mode::Region,
                candidate,
            ));
        };
        let _ = check;
    }
}
impl Drop for Picker {
    fn drop(&mut self) {
        for window in &self.windows {
            self.app
                .state::<AppState>()
                .plugins
                .pickers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(window.label());
            let _ = window.destroy();
        }
    }
}
#[tauri::command]
pub(crate) fn screen_picker(
    app: AppHandle,
    webview: tauri::Webview,
    action: String,
    selection: Option<Value>,
) -> HostResult<()> {
    let pending = app
        .state::<AppState>()
        .plugins
        .pickers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(webview.label())
        .cloned()
        .filter(|_| webview.window().label() == webview.label())
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "此页面不是有效的宿主选择覆盖层"))?;
    bridge::ensure_active(&app, &pending.session.id, &pending.request)?;
    match action.as_str() {
        "ready" if selection.is_none() => {
            let window = webview.window();
            window.show().map_err(io)?;
            if pending.focus {
                window.set_focus().map_err(io)?;
            }
            Ok(())
        }
        "cancel" if selection.is_none() => pending
            .response
            .try_send(None)
            .map_err(|_| HostError::new("CONFLICT", "屏幕选择已结束")),
        "select" => {
            let selection: SelectionRequest =
                serde_json::from_value(selection.ok_or_else(invalid)?).map_err(|_| invalid())?;
            if selection.mode != pending.mode
                || (selection.mode != Mode::Window && selection.source_id != pending.display)
            {
                return Err(invalid());
            }
            let source = pending
                .sources
                .iter()
                .find(|source| source.id == selection.source_id)
                .ok_or_else(invalid)?;
            selection.validate(source.kind, source.bounds)?;
            pending
                .response
                .try_send(Some(selection))
                .map_err(|_| HostError::new("CONFLICT", "屏幕选择已结束"))
        }
        _ => Err(invalid()),
    }
}
pub(super) async fn select(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Input {
        mode: Mode,
        #[serde(default)]
        include_cursor: bool,
    }
    let input: Input = serde_json::from_value(request.params.clone()).map_err(|_| invalid())?;
    let mode = input.mode;
    let state = app.state::<AppState>();
    let _selection = state
        .plugins
        .screen_picker
        .try_lock()
        .map_err(|_| HostError::new("CONFLICT", "已有屏幕选择界面，请先完成或取消"))?;
    #[cfg(target_os = "linux")]
    if native::wayland() {
        return select_portal(app, session, request, mode, input.include_cursor).await;
    }
    let _ = input.include_cursor;
    let (response, mut receiver) = mpsc::channel(1);
    let handle = app.clone();
    let original = session.clone();
    let call = request.clone();
    let picker = {
        let _mutation = state.plugins.mutation.lock().await;
        bridge::ensure_active(app, &session.id, request)?;
        tauri::async_runtime::spawn_blocking(move || {
            let sources = refresh(&handle, &original, &call)?;
            let displays: Vec<_> = sources
                .iter()
                .filter(|source| source.kind == Kind::Display)
                .cloned()
                .collect();
            if displays.is_empty() {
                return Err(unavailable());
            }
            let preferred = handle
                .get_window(&original.window)
                .and_then(|window| window.current_monitor().ok().flatten())
                .map(|monitor| *monitor.position());
            let english = handle
                .state::<AppState>()
                .settings
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .value
                .language
                == "en-US";
            let mut picker = Picker {
                app: handle.clone(),
                windows: Vec::new(),
                _hidden: Hidden::new(&handle, &original)?,
            };
            for (index, display) in displays.iter().enumerate() {
                bridge::ensure_active(&handle, &original.id, &call)?;
                let label = super::super::id("capture-picker");
                let window = tauri::WindowBuilder::new(&handle, &label)
                    .title(if english {
                        "Select capture area"
                    } else {
                        "选择捕获区域"
                    })
                    .visible(false)
                    .focused(false)
                    .decorations(false)
                    .resizable(false)
                    .shadow(false)
                    .transparent(true)
                    .always_on_top(true)
                    .skip_taskbar(true)
                    .build()
                    .map_err(io)?;
                picker.windows.push(window.clone());
                window
                    .set_position(PhysicalPosition::new(display.bounds.x, display.bounds.y))
                    .map_err(io)?;
                crate::plugins::record::protect_window(&window)?;
                window
                    .set_size(PhysicalSize::new(
                        display.bounds.width,
                        display.bounds.height,
                    ))
                    .map_err(io)?;
                let focus = preferred.map_or(index == 0, |position| {
                    position.x == display.bounds.x && position.y == display.bounds.y
                });
                let pending = Pending {
                    session: original.clone(),
                    request: call.clone(),
                    display: display.id.clone(),
                    mode,
                    focus,
                    sources: sources.clone(),
                    response: response.clone(),
                };
                handle
                    .state::<AppState>()
                    .plugins
                    .pickers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(label.clone(), pending);
                let cancelled = response.clone();
                window.on_window_event(move |event| {
                    if matches!(event, tauri::WindowEvent::Destroyed) {
                        let _ = cancelled.try_send(None);
                    }
                });
                let scale = window.scale_factor().map_err(io)?;
                let setup =
                    json!({"mode":mode,"display":display,"sources":sources,"english":english});
                window
                    .add_child(
                        tauri::webview::WebviewBuilder::new(
                            &label,
                            WebviewUrl::App("capture.html".into()),
                        )
                        .transparent(true)
                        .background_color(tauri::window::Color(0, 0, 0, 0))
                        .auto_resize()
                        .initialization_script(format!(
                            "globalThis.__SOL_CAPTURE_PICKER__={setup};"
                        )),
                        LogicalPosition::new(0., 0.),
                        LogicalSize::new(
                            f64::from(display.bounds.width) / scale,
                            f64::from(display.bounds.height) / scale,
                        ),
                    )
                    .map_err(io)?;
            }
            Ok::<_, HostError>(picker)
        })
        .await
        .map_err(io)??
    };
    let deadline = Instant::now()
        + Duration::from_millis(request.timeout_ms.unwrap_or(30_000).clamp(1000, 120_000));
    let selected = loop {
        bridge::ensure_active(app, &session.id, request)?;
        if Instant::now() >= deadline {
            return Err(HostError::new("TIMEOUT", "屏幕选择已超时"));
        }
        tokio::select! {
            result = receiver.recv() => break result.flatten(),
            _ = tokio::time::sleep(Duration::from_millis(25)) => {}
        }
    };
    drop(picker);
    bridge::ensure_active(app, &session.id, request)?;
    let Some(input) = selected else {
        return Ok(Value::Null);
    };
    let _mutation = state.plugins.mutation.lock().await;
    let app = app.clone();
    let session = session.clone();
    let request = request.clone();
    tauri::async_runtime::spawn_blocking(move || {
        issue(&app, &session, &request, input).map(|selection| json!(selection))
    })
    .await
    .map_err(io)?
}

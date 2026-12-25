use super::{assets, bridge, images, sessions::Session};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc};
use tauri::{AppHandle, Listener, Manager};

#[cfg(windows)]
#[path = "screen/windows.rs"]
mod native;
#[cfg(target_os = "linux")]
#[path = "screen/linux.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "screen/macos.rs"]
mod native;

#[cfg(target_os = "macos")]
pub(in crate::plugins) use native::{at_least, kit};

#[cfg(target_os = "linux")]
pub(super) fn uses_portal() -> bool {
    native::wayland()
}
#[cfg(any(target_os = "linux", target_os = "macos", test))]
pub(in crate::plugins) mod pixels;

pub(super) fn probe() -> HostResult<()> {
    #[cfg(target_os = "linux")]
    if uses_portal() {
        return Err(HostError::new(
            "UNSUPPORTED_FEATURE",
            "当前 Wayland 会话暂不支持屏幕来源探测",
        ));
    }
    let source = native::sources()?
        .into_iter()
        .find(|source| {
            #[cfg(target_os = "linux")]
            if source.coordinate_space == Some("source") {
                return true;
            }
            source.kind == Kind::Display
        })
        .ok_or_else(|| HostError::new("TARGET_UNAVAILABLE", "没有可捕获的屏幕来源"))?;
    let rect = Rect {
        x: source.bounds.x,
        y: source.bounds.y,
        width: source.bounds.width.min(2),
        height: source.bounds.height.min(2),
    };
    // 只在原生内存验证捕获帧，不发布桌面像素或创建结果资产。
    let cursor = {
        #[cfg(target_os = "linux")]
        {
            source.cursor_included.unwrap_or(false)
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    };
    if source.capture(rect, cursor, || Ok(()))?.dimensions() != (rect.width, rect.height) {
        return Err(io("capture probe dimensions"));
    }
    Ok(())
}

fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "屏幕来源、模式或物理矩形无效")
}
#[cfg(not(windows))]
pub(super) fn probe_scroll(manual: bool) -> HostResult<()> {
    native::probe_input(manual)
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn probe_record() -> HostResult<()> {
    #[cfg(target_os = "linux")]
    if uses_portal() {
        return Err(HostError::new(
            "UNSUPPORTED_FEATURE",
            "当前 Wayland 会话暂不支持录屏探测",
        ));
    }
    let kind = if cfg!(target_os = "linux") {
        Kind::Window
    } else {
        Kind::Display
    };
    let source = native::sources()?
        .into_iter()
        .find(|source| source.kind == kind)
        .ok_or_else(|| HostError::new("TARGET_UNAVAILABLE", "没有可录制的屏幕来源"))?;
    let selected = Selected {
        rect: Rect {
            x: source.bounds.x,
            y: source.bounds.y,
            width: source.bounds.width.min(2),
            height: source.bounds.height.min(2),
        },
        source: Arc::new(source),
    };
    let cursor = {
        #[cfg(target_os = "linux")]
        {
            selected.source.cursor_included.unwrap_or(false)
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    };
    let mut stream = selected.record_stream(cursor, 10)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        if let Some((image, _)) = stream.next(deadline, || Ok(()))? {
            if image.dimensions() != (selected.rect.width, selected.rect.height) {
                return Err(io("record probe dimensions"));
            }
            return stream.stop(|| Ok(()));
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}
fn unavailable() -> HostError {
    HostError::new(
        "TARGET_UNAVAILABLE",
        "屏幕来源已关闭、移动或改变，请重新选择",
    )
}
fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "屏幕捕获或图像保存失败")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}
impl Rect {
    fn edges(self) -> HostResult<(i64, i64)> {
        let right = i64::from(self.x) + i64::from(self.width);
        let bottom = i64::from(self.y) + i64::from(self.height);
        if self.width == 0
            || self.height == 0
            || right > i64::from(i32::MAX)
            || bottom > i64::from(i32::MAX)
        {
            return Err(invalid());
        }
        Ok((right, bottom))
    }
    fn contained(self, bounds: Self) -> HostResult<()> {
        let (right, bottom) = self.edges()?;
        let (bound_right, bound_bottom) = bounds.edges()?;
        if self.x < bounds.x || self.y < bounds.y || right > bound_right || bottom > bound_bottom {
            return Err(invalid());
        }
        Ok(())
    }
    fn pixels(self) -> HostResult<()> {
        self.edges()?;
        if u64::from(self.width) * u64::from(self.height) > 32 * 1024 * 1024 {
            return Err(HostError::new("QUOTA_EXCEEDED", "截图超过 32 Mi 像素"));
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Display,
    Window,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Region,
    Window,
    Display,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceInfo {
    id: String,
    kind: Kind,
    name: String,
    bounds: Rect,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_bounds: Option<Rect>,
    scale_factor: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    coordinate_space: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor_included: Option<bool>,
}
fn source_info(id: String, source: &native::Source) -> SourceInfo {
    SourceInfo {
        id,
        kind: source.kind,
        name: source.name.clone(),
        bounds: source.bounds,
        content_bounds: {
            #[cfg(windows)]
            {
                source.content_bounds
            }
            #[cfg(not(windows))]
            {
                None
            }
        },
        scale_factor: source.scale_factor,
        coordinate_space: {
            #[cfg(target_os = "linux")]
            {
                source.coordinate_space
            }
            #[cfg(not(target_os = "linux"))]
            {
                None
            }
        },
        cursor_included: {
            #[cfg(target_os = "linux")]
            {
                source.cursor_included
            }
            #[cfg(not(target_os = "linux"))]
            {
                None
            }
        },
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SelectionRequest {
    source_id: String,
    mode: Mode,
    rect: Rect,
}
impl SelectionRequest {
    fn validate(&self, kind: Kind, bounds: Rect) -> HostResult<()> {
        self.rect.contained(bounds)?;
        if self.mode != Mode::Region
            && (self.rect != bounds
                || !matches!(
                    (self.mode, kind),
                    (Mode::Display, Kind::Display) | (Mode::Window, Kind::Window)
                ))
        {
            return Err(invalid());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Selection {
    target_id: String,
    source_id: String,
    mode: Mode,
    pub(super) rect: Rect,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Capture {
    selection: Selection,
    #[serde(default)]
    include_cursor: bool,
}
struct Target {
    invocation: String,
    selection: Selection,
}
#[derive(Default)]
pub struct Grants {
    sources: HashMap<String, HashMap<String, Arc<native::Source>>>,
    targets: HashMap<String, HashMap<String, Target>>,
    hidden: HashMap<String, (bool, u32)>,
}
impl Grants {
    fn issue(
        &mut self,
        session: &str,
        invocation: &str,
        input: SelectionRequest,
    ) -> HostResult<Selection> {
        let targets = self.targets.entry(session.into()).or_default();
        targets.retain(|_, target| target.invocation == invocation);
        if targets.len() >= 128 {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "当前调用的屏幕选择句柄超过 128 项",
            ));
        }
        let selection = Selection {
            target_id: super::id("capture-target"),
            source_id: input.source_id,
            mode: input.mode,
            rect: input.rect,
        };
        targets.insert(
            selection.target_id.clone(),
            Target {
                invocation: invocation.into(),
                selection: selection.clone(),
            },
        );
        Ok(selection)
    }
    fn check(&self, session: &str, invocation: &str, input: &Selection) -> HostResult<()> {
        let target = self
            .targets
            .get(session)
            .and_then(|targets| targets.get(&input.target_id))
            .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "屏幕选择句柄不属于当前会话"))?;
        if target.invocation != invocation {
            return Err(HostError::new(
                "INVALID_CONTEXT",
                "屏幕选择所属调用已被替换",
            ));
        }
        if target.selection != *input {
            return Err(invalid());
        }
        Ok(())
    }
    fn source(&self, session: &str, source: &str) -> HostResult<Arc<native::Source>> {
        self.sources
            .get(session)
            .and_then(|sources| sources.get(source))
            .cloned()
            .ok_or_else(unavailable)
    }
    fn revoke(&mut self, session: &str) {
        self.sources.remove(session);
        self.targets.remove(session);
    }
    fn begin_hide(&mut self, label: &str, visible: bool) {
        let (user_hidden, count) = self.hidden.entry(label.into()).or_default();
        if visible {
            *user_hidden = false;
        }
        *count += 1;
    }
    fn mark_hidden(&mut self, label: &str) {
        if let Some((user_hidden, _)) = self.hidden.get_mut(label) {
            *user_hidden = true;
        }
    }
    fn end_hide(&mut self, label: &str) -> bool {
        let Some((user_hidden, count)) = self.hidden.get_mut(label) else {
            return false;
        };
        *count -= 1;
        if *count != 0 {
            return false;
        }
        let restore = !*user_hidden;
        self.hidden.remove(label);
        restore
    }
}
pub fn revoke(app: &AppHandle, session: &str) {
    app.state::<AppState>()
        .plugins
        .screen
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .revoke(session);
}
pub(crate) fn window_hidden<R: tauri::Runtime>(app: &AppHandle<R>, label: &str) {
    app.state::<AppState>()
        .plugins
        .screen
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .mark_hidden(label);
}

fn refresh(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Vec<SourceInfo>> {
    #[cfg(target_os = "linux")]
    if native::wayland() {
        bridge::ensure_active(app, &session.id, request)?;
        let state = app.state::<AppState>();
        let mut grants = state
            .plugins
            .screen
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(sources) = grants.sources.get_mut(&session.id) else {
            return Ok(Vec::new());
        };
        sources.retain(|_, source| {
            source.coordinate_space == Some("source") && source.verify().is_ok()
        });
        return Ok(sources
            .iter()
            .map(|(id, source)| source_info(id.clone(), source))
            .collect());
    }
    #[cfg(windows)]
    let mut sources = native::sources()?;
    #[cfg(not(windows))]
    let sources = native::sources()?;
    #[cfg(windows)]
    {
        let mut excluded_hwnds = Vec::new();
        if let Some(win) = app.get_window(&session.window)
            && let Ok(hwnd) = win.hwnd()
        {
            excluded_hwnds.push(hwnd.0 as usize);
        }
        let state = app.state::<AppState>();
        let sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for entry in sessions.entries.values() {
            if entry.presentation == "overlay"
                && let Some(win) = app.get_window(&entry.window)
                && let Ok(hwnd) = win.hwnd()
            {
                excluded_hwnds.push(hwnd.0 as usize);
            }
        }
        sources.retain(|source| {
            source
                .window_handle()
                .is_none_or(|handle| !excluded_hwnds.contains(&handle))
        });
    }
    register_sources(app, session, request, sources)
}
fn register_sources(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
    sources: Vec<native::Source>,
) -> HostResult<Vec<SourceInfo>> {
    bridge::ensure_active(app, &session.id, request)?;
    let state = app.state::<AppState>();
    let sessions = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !sessions.entries.contains_key(&session.id) {
        return Err(unavailable());
    }
    let mut grants = state
        .plugins
        .screen
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let previous = grants.sources.remove(&session.id).unwrap_or_default();
    let mut next = HashMap::new();
    let mut info = Vec::new();
    for source in sources {
        let (id, source) = previous
            .iter()
            .find(|(_, old)| old.same(&source))
            .map(|(id, old)| (id.clone(), old.clone()))
            .unwrap_or_else(|| (super::id("capture-source"), Arc::new(source)));
        info.push(source_info(id.clone(), &source));
        next.insert(id, source);
    }
    grants.sources.insert(session.id.clone(), next);
    Ok(info)
}
fn issue(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
    input: SelectionRequest,
) -> HostResult<Selection> {
    let state = app.state::<AppState>();
    let source = state
        .plugins
        .screen
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .source(&session.id, &input.source_id)?;
    input.validate(source.kind, source.bounds)?;
    source.verify()?;
    bridge::ensure_active(app, &session.id, request)?;
    let invocation = request.invocation_id.as_deref().ok_or_else(invalid)?;
    let sessions = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner());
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
        .unwrap_or_else(|e| e.into_inner());
    calls.check(&session.id, &request.request_id)?;
    let mut grants = state
        .plugins
        .screen
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !Arc::ptr_eq(&grants.source(&session.id, &input.source_id)?, &source) {
        return Err(unavailable());
    }
    grants.issue(&session.id, invocation, input)
}

// 捕获期间抑制失焦隐藏；恢复只针对仍归属同一调用、同一窗口的页面。
pub(super) struct Hidden {
    app: AppHandle,
    windows: Vec<(Option<Session>, tauri::Window, bridge::DialogGuard)>,
    listener: tauri::EventId,
}
impl Hidden {
    pub(super) fn new(app: &AppHandle, session: &Session) -> HostResult<Self> {
        Self::new_with(app, session, false)
    }
    #[cfg(target_os = "linux")]
    #[allow(dead_code)]
    fn portal(app: &AppHandle, session: &Session) -> HostResult<Self> {
        Self::new_with(app, session, true)
    }
    fn new_with(app: &AppHandle, session: &Session, all: bool) -> HostResult<Self> {
        let handle = app.clone();
        let listener = app.listen("window:hidden", move |_| {
            window_hidden(&handle, "main");
        });
        let mut result = Self {
            app: app.clone(),
            windows: Vec::new(),
            listener,
        };
        let entries: Vec<_> = app
            .state::<AppState>()
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .values()
            .filter(|entry| {
                all || entry.window == "main"
                    || entry.id == session.id
                    || entry.presentation == "overlay"
            })
            .cloned()
            .collect();
        let mut entries: Vec<_> = entries
            .into_iter()
            .map(|entry| (entry.window.clone(), Some(entry)))
            .collect();
        if !entries.iter().any(|(label, _)| label == "main") {
            entries.push(("main".into(), None));
        }
        if all {
            for (label, _) in app.windows() {
                if !entries.iter().any(|(existing, _)| existing == &label) {
                    entries.push((label, None));
                }
            }
        }
        for (label, entry) in entries {
            if result
                .windows
                .iter()
                .any(|(_, window, _)| window.label() == label)
            {
                continue;
            }
            let Some(window) = app.get_window(&label) else {
                continue;
            };
            let already_hidden = app
                .state::<AppState>()
                .plugins
                .screen
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .hidden
                .contains_key(&label);
            let visible = window.is_visible().map_err(io)?;
            if (visible || already_hidden) && !window.is_minimized().map_err(io)? {
                let dialog = bridge::DialogGuard::new(app, &label);
                app.state::<AppState>()
                    .plugins
                    .screen
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .begin_hide(&label, visible);
                result.windows.push((entry, window, dialog));
                result.windows.last().unwrap().1.hide().map_err(io)?;
            }
        }
        if !result.windows.is_empty() {
            // 等待 Windows DWM 合成器完成无边框窗口隐藏帧刷新，避免截屏残影。
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
        Ok(result)
    }
}
impl Drop for Hidden {
    fn drop(&mut self) {
        self.app.unlisten(self.listener);
        for (original, window, _) in &self.windows {
            let restore = self
                .app
                .state::<AppState>()
                .plugins
                .screen
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .end_hide(window.label());
            if !restore || window.is_minimized().unwrap_or(true) {
                continue;
            }
            let unchanged = if let Some(original) = original {
                super::sessions::get(&self.app, &original.id).is_ok_and(|current| {
                    current.window == original.window
                        && current.context == original.context
                        && current.visible
                })
            } else {
                !self
                    .app
                    .state::<AppState>()
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .entries
                    .values()
                    .any(|session| session.window == window.label())
            };
            if unchanged
                && self.app.get_window(window.label()).is_some()
                && let Err(error) = window.show()
            {
                log::warn!("捕获后无法恢复原窗口：{error}");
            }
        }
    }
}

pub(super) struct Selected {
    source: Arc<native::Source>,
    pub rect: Rect,
}
pub(super) type Stream<'a> = native::Stream<'a>;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn now() -> HostResult<u64> {
    native::now()
}
impl Selected {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub fn verify(&self) -> HostResult<()> {
        self.source.verify()
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub fn record_stream(&self, cursor: bool, fps: u32) -> HostResult<Stream<'_>> {
        #[cfg(target_os = "macos")]
        {
            self.source.record_stream(self.rect, cursor, fps)
        }
        #[cfg(target_os = "linux")]
        {
            let _ = fps;
            self.source.record_stream(self.rect, cursor)
        }
    }
    #[cfg(windows)]
    pub fn stream(&self, cursor: bool) -> HostResult<Stream<'_>> {
        self.source.stream(self.rect, cursor)
    }
    pub fn capture(&self, active: impl Fn() -> HostResult<()>) -> HostResult<image::RgbaImage> {
        active()?;
        self.source.capture(self.rect, false, active)
    }
    pub fn automatic(&self) -> HostResult<native::ScrollTarget> {
        native::ScrollTarget::new(&self.source, self.rect)
    }
    pub fn manual(&self) -> HostResult<native::Wheel> {
        native::Wheel::new(&self.source, self.rect)
    }
}
pub(super) fn selected(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
    selection: &Selection,
) -> HostResult<Selected> {
    bridge::ensure_active(app, &session.id, request)?;
    selection.rect.pixels()?;
    let state = app.state::<AppState>();
    let grants = state
        .plugins
        .screen
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    grants.check(
        &session.id,
        request.invocation_id.as_deref().ok_or_else(invalid)?,
        selection,
    )?;
    let source = grants.source(&session.id, &selection.source_id)?;
    drop(grants);
    source.verify()?;
    Ok(Selected {
        source,
        rect: selection.rect,
    })
}

// 整屏 RGBA 可达数十 MiB，通过 WebView2 只读共享内存传递，避免走网络响应管道。
#[cfg(windows)]
pub(super) async fn send_frame(
    view: tauri::Webview,
    request_id: String,
    frame: Vec<u8>,
) -> HostResult<tauri::ipc::Response> {
    use webview_core::{HSTRING, Interface};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY, ICoreWebView2_17, ICoreWebView2Environment12,
    };

    let (tx, rx) = tokio::sync::oneshot::channel();
    let tag = HSTRING::from(json!({"frame": request_id}).to_string());
    view.with_webview(move |webview| {
        let post = || unsafe {
            let env = webview.environment().cast::<ICoreWebView2Environment12>()?;
            let core = webview
                .controller()
                .CoreWebView2()?
                .cast::<ICoreWebView2_17>()?;
            let buffer = env.CreateSharedBuffer(frame.len() as u64)?;
            let mut dest = std::ptr::null_mut();
            buffer.Buffer(&mut dest)?;
            // Buffer 返回同等大小的可写区域，生命周期由 buffer 持有。
            std::ptr::copy_nonoverlapping(frame.as_ptr(), dest, frame.len());
            core.PostSharedBufferToScript(
                &buffer,
                COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY,
                &tag,
            )
        };
        let _ = tx.send(post());
    })
    .map_err(io)?;
    rx.await.map_err(io)?.map_err(io)?;
    Ok(tauri::ipc::Response::new(Vec::new()))
}

pub(super) fn freeze_display(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Vec<u8>> {
    let _pending = bridge::track(app, &session.id, &request.request_id)?;
    let selection: Selection =
        serde_json::from_value(request.params["selection"].clone()).map_err(|_| invalid())?;
    if session.presentation != "overlay" || selection.mode != Mode::Display {
        return Err(invalid());
    }
    let _job = images::job()?;
    let target = selected(app, session, request, &selection)?;
    let active = || bridge::ensure_active(app, &session.id, request);
    let image = target.capture(active)?;
    target.source.verify()?;
    active()?;
    #[cfg(target_os = "macos")]
    {
        let scale = target.source.scale_factor.max(1.0);
        let logical_rect = (
            f64::from(target.source.bounds.x) / scale,
            f64::from(target.source.bounds.y) / scale,
            f64::from(target.source.bounds.width) / scale,
            f64::from(target.source.bounds.height) / scale,
        );
        crate::platform::cache_frozen_display(
            app,
            logical_rect,
            image.width(),
            image.height(),
            image.as_raw().to_vec(),
        );
    }
    Ok(image.into_raw())
}

pub async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let input = match request.method.as_str() {
        "screen.sources" => None,
        "screen.createSelection" => {
            let selection: SelectionRequest =
                serde_json::from_value(request.params["selection"].clone())
                    .map_err(|_| invalid())?;
            selection.rect.edges()?;
            Some(selection)
        }
        "screen.capture" => None,
        _ => return Err(invalid()),
    };
    let capture = if request.method == "screen.capture" {
        let input: Capture =
            serde_json::from_value(request.params["capture"].clone()).map_err(|_| invalid())?;
        input.selection.rect.pixels()?;
        Some(input)
    } else {
        None
    };
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    bridge::ensure_active(app, &session.id, request)?;
    let app = app.clone();
    let session = session.clone();
    let request = request.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let invocation = request.invocation_id.as_deref().unwrap_or("");
        let state = app.state::<AppState>();
        if request.method == "screen.sources" {
            return Ok(json!(refresh(&app, &session, &request)?));
        }
        if let Some(input) = input {
            return Ok(json!(issue(&app, &session, &request, input)?));
        }
        let input = capture.ok_or_else(invalid)?;
        let source = {
            let grants = state.plugins.screen.lock().unwrap_or_else(|e| e.into_inner());
            grants.check(&session.id, invocation, &input.selection)?;
            grants.source(&session.id, &input.selection.source_id)?
        };
        let _job = images::job()?;
        source.verify()?;
        let _hidden = if session.presentation == "overlay" {
            None
        } else {
            Some(Hidden::new(&app, &session)?)
        };
        let image = source.capture(input.selection.rect, input.include_cursor, || bridge::ensure_active(&app, &session.id, &request))?;
        source.verify()?;
        bridge::ensure_active(&app, &session.id, &request)?;
        {
            let grants = state.plugins.screen.lock().unwrap_or_else(|e| e.into_inner());
            grants.check(&session.id, invocation, &input.selection)?;
            if !Arc::ptr_eq(&grants.source(&session.id, &input.selection.source_id)?, &source) { return Err(unavailable()); }
        }
        let bytes = images::encode(&image::DynamicImage::ImageRgba8(image), image::ImageFormat::Png)?;
        std::fs::create_dir_all(assets::directory()).map_err(io)?;
        let temporary = assets::directory().join(super::id(".upload"));
        let result = (|| {
            std::fs::write(&temporary, bytes).map_err(io)?;
            let info = assets::publish(&app, &session, &request, &temporary, "image/png", Some((input.selection.rect.width, input.selection.rect.height)))?;
            Ok(json!({"kind":"image","assetId":info.id,"mimeType":"image/png","width":input.selection.rect.width,"height":input.selection.rect.height}))
        })();
        let _ = std::fs::remove_file(temporary);
        result
    }).await.map_err(io)?
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect() -> Rect {
        Rect {
            x: -1920,
            y: -100,
            width: 1920,
            height: 1080,
        }
    }
    fn input() -> SelectionRequest {
        SelectionRequest {
            source_id: "source".into(),
            mode: Mode::Region,
            rect: rect(),
        }
    }
    #[test]
    fn physical_bounds_include_negative_origins_and_reject_overflow() {
        assert!(rect().contained(rect()).is_ok());
        for value in [
            Rect { x: -1921, ..rect() },
            Rect {
                width: 1921,
                ..rect()
            },
            Rect {
                height: 0,
                ..rect()
            },
            Rect {
                x: i32::MAX,
                width: 1,
                ..rect()
            },
        ] {
            assert_eq!(
                value.contained(rect()).unwrap_err().code,
                "INVALID_ARGUMENT"
            );
        }
        assert_eq!(
            Rect {
                width: 8192,
                height: 8192,
                ..rect()
            }
            .pixels()
            .unwrap_err()
            .code,
            "QUOTA_EXCEEDED"
        );
    }
    #[test]
    fn full_source_modes_require_matching_kind_and_exact_bounds() {
        let mut request = input();
        assert!(request.validate(Kind::Window, rect()).is_ok());
        request.mode = Mode::Display;
        assert!(request.validate(Kind::Display, rect()).is_ok());
        assert!(request.validate(Kind::Window, rect()).is_err());
        request.rect.width -= 1;
        assert!(request.validate(Kind::Display, rect()).is_err());
    }
    #[test]
    fn signed_targets_reject_forgery_other_sessions_and_old_invocations() {
        let mut grants = Grants::default();
        let signed = grants.issue("session", "invocation", input()).unwrap();
        grants.check("session", "invocation", &signed).unwrap();
        assert!(grants.check("other", "invocation", &signed).is_err());
        assert_eq!(
            grants.check("session", "new", &signed).unwrap_err().code,
            "INVALID_CONTEXT"
        );
        for forged in [
            Selection {
                target_id: "fake".into(),
                ..signed.clone()
            },
            Selection {
                source_id: "other".into(),
                ..signed.clone()
            },
            Selection {
                mode: Mode::Display,
                ..signed.clone()
            },
            Selection {
                rect: Rect { width: 1, ..rect() },
                ..signed.clone()
            },
        ] {
            assert_eq!(
                grants
                    .check("session", "invocation", &forged)
                    .unwrap_err()
                    .code,
                "INVALID_ARGUMENT"
            );
        }
        grants.revoke("session");
        assert!(grants.check("session", "invocation", &signed).is_err());
    }
    #[test]
    fn selection_capacity_is_released_for_new_invocation() {
        let mut grants = Grants::default();
        for _ in 0..128 {
            grants.issue("session", "first", input()).unwrap();
        }
        assert_eq!(
            grants.issue("session", "first", input()).unwrap_err().code,
            "QUOTA_EXCEEDED"
        );
        grants.issue("session", "second", input()).unwrap();
        assert_eq!(grants.targets["session"].len(), 1);
    }
    #[test]
    fn overlapping_capture_hides_wait_for_last_owner_and_preserve_user_intent() {
        let mut grants = Grants::default();
        grants.begin_hide("main", true);
        grants.begin_hide("main", false);
        assert!(!grants.end_hide("main"));
        assert!(grants.end_hide("main"));
        grants.begin_hide("detached", true);
        grants.mark_hidden("detached");
        grants.begin_hide("detached", false);
        assert!(!grants.end_hide("detached"));
        assert!(!grants.end_hide("detached"));
        grants.begin_hide("main", true);
        grants.mark_hidden("main");
        grants.begin_hide("main", true);
        assert!(!grants.end_hide("main"));
        assert!(grants.end_hide("main"));
        assert!(grants.hidden.is_empty());
    }
    #[test]
    fn selections_reject_extra_fields_fractional_and_negative_sizes() {
        let valid = json!({"sourceId":"source","mode":"region","rect":rect()});
        assert!(serde_json::from_value::<SelectionRequest>(valid.clone()).is_ok());
        for value in [
            json!({"targetId":"fake", "sourceId":"source", "mode":"region", "rect":rect()}),
            json!({"sourceId":"source", "mode":"region", "rect":{"x":0.5,"y":0,"width":2,"height":3}}),
            json!({"sourceId":"source", "mode":"region", "rect":{"x":0,"y":0,"width":-1,"height":3}}),
        ] {
            assert!(serde_json::from_value::<SelectionRequest>(value).is_err());
        }
    }
}

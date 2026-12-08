use super::{
    assets, bridge,
    sessions::{self, Session},
};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    asset_id: String,
}
fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "置顶图片请求无效")
}
fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "无法创建或加载置顶图片窗口")
}
fn dimensions(info: &assets::Info) -> HostResult<(u32, u32)> {
    if !matches!(
        info.mime_type.as_str(),
        "image/png" | "image/jpeg" | "image/webp"
    ) {
        return Err(HostError::new(
            "UNSUPPORTED_FORMAT",
            "置顶仅支持 PNG、JPEG 或 WebP 图片",
        ));
    }
    let (width, height) = info
        .width
        .zip(info.height)
        .filter(|(w, h)| *w > 0 && *h > 0)
        .ok_or_else(invalid)?;
    if u64::from(width) * u64::from(height) > 32 * 1024 * 1024 {
        return Err(HostError::new("QUOTA_EXCEEDED", "置顶图片超过 32 Mi 像素"));
    }
    Ok((width, height))
}
fn fit_size(image: (u32, u32), room: (u32, u32), scale: f64) -> (u32, u32) {
    let factor = (f64::from(room.0) / f64::from(image.0))
        .min(f64::from(room.1) / f64::from(image.1))
        .min(1.0);
    let width = (f64::from(image.0) * factor).ceil() as u32;
    let height = (f64::from(image.1) * factor).ceil() as u32;
    (
        width.max((320. * scale).ceil() as u32).min(room.0),
        height.max((96. * scale).ceil() as u32).min(room.1),
    )
}
pub(super) fn page(app: &AppHandle, label: &str, plugin: &str, id: &str) -> Option<Vec<u8>> {
    let session = sessions::get(app, id).ok()?;
    if session.plugin_id != plugin
        || session.webview.as_deref() != Some(label)
        || session.context.get("imagePin").is_none()
        || !super::installed(app, plugin).ok()?.enabled
    {
        return None;
    }
    Some(include_bytes!("image-pin.html").to_vec())
}
struct Creating {
    app: AppHandle,
    id: String,
    committed: bool,
}
impl Drop for Creating {
    fn drop(&mut self) {
        if !self.committed {
            sessions::remove(&self.app, &self.id, "closed");
        }
    }
}

pub async fn create(
    app: &AppHandle,
    original: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let input: Request = serde_json::from_value(request.params.clone()).map_err(|_| invalid())?;
    if input.asset_id.is_empty() {
        return Err(invalid());
    }
    let metadata = assets::info(app, original, &input.asset_id)?;
    let image = dimensions(&metadata)?;
    let state = app.state::<AppState>();
    let mutation = state.plugins.mutation.lock().await;
    bridge::ensure_active(app, &original.id, request)?;
    let plugin = super::installed(app, &original.plugin_id)?;
    let id = super::id("session");
    let view_label = format!("image-pin-{id}");
    let window_label = format!("image-pin-window-{id}");
    let (entered, mut readiness) = tokio::sync::watch::channel(None);
    let session = Session {
        id: id.clone(),
        plugin_id: original.plugin_id.clone(),
        command_id: None,
        window: window_label.clone(),
        webview: Some(view_label.clone()),
        presentation: "detached".into(),
        header: "host".into(),
        chrome: "host".into(),
        title: original.plugin_id.clone(),
        window_options: Default::default(),
        window_size: None,
        context: json!({"imagePin":{"assetId":input.asset_id,"creator":original.id,"requestId":request.request_id,"invocationId":request.invocation_id}}),
        ready: true,
        precreated: false,
        shown: true,
        shell_ready: false,
        entered,
        visible: true,
        escape_enabled: true,
        idle: Default::default(),
        terminal: Some(json!({})),
        sub_input: Value::Null,
        input_resources: Default::default(),
        parent: None,
        call_chain: Vec::new(),
        paste_target: None,
        origin: None,
    };
    let token = {
        let mut sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let current = sessions
            .entries
            .get(&original.id)
            .ok_or_else(|| HostError::new("INVALID_CONTEXT", "创建图片的会话已关闭"))?;
        bridge::authorize(current, &plugin.permissions, request)?;
        let calls = state
            .plugins
            .calls
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        calls.check(&original.id, &request.request_id)?;
        let mut grants = state
            .plugins
            .assets
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        grants.check(&original.plugin_id, &original.id, &input.asset_id)?;
        grants.grant(&session.plugin_id, &session.id, &input.asset_id)?;
        let token = match grants.url(&session.plugin_id, &session.id, &input.asset_id) {
            Ok(token) => token,
            Err(error) => {
                grants.revoke(&session.id);
                return Err(error);
            }
        };
        sessions.entries.insert(id.clone(), session.clone());
        token
    };
    let mut creating = Creating {
        app: app.clone(),
        id: id.clone(),
        committed: false,
    };
    let owner = app
        .get_window(&original.window)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "创建图片的窗口已关闭"))?;
    let monitor = owner
        .current_monitor()
        .map_err(io)?
        .or(app.primary_monitor().map_err(io)?)
        .ok_or_else(|| io("monitor"))?;
    let area = *monitor.work_area();
    let window = sessions::shell(app, &session)?;
    let name = super::manifest::localize(
        &plugin.package.manifest.name,
        &super::active_locale(app),
        &plugin.package.manifest.languages,
    );
    window.set_title(&name).map_err(io)?;
    window
        .set_position(PhysicalPosition::new(area.position.x, area.position.y))
        .map_err(io)?;
    let scale = window.scale_factor().map_err(io)?;
    let outer = window.outer_size().map_err(io)?;
    let inner = window.inner_size().map_err(io)?;
    let room = (
        area.size
            .width
            .saturating_sub(outer.width.saturating_sub(inner.width) + 32)
            .max(1),
        area.size
            .height
            .saturating_sub(outer.height.saturating_sub(inner.height) + 32)
            .max(1),
    );
    let border = (2. * scale).ceil() as u32;
    let header = (56. * scale).ceil() as u32;
    let size = fit_size(
        image,
        (
            room.0.saturating_sub(border).max(1),
            room.1.saturating_sub(header + border).max(1),
        ),
        scale,
    );
    window
        .set_size(PhysicalSize::new(size.0 + border, size.1 + header + border))
        .map_err(io)?;
    let outer = window.outer_size().map_err(io)?;
    let left =
        i64::from(area.position.x) + i64::from(area.size.width.saturating_sub(outer.width) / 2);
    let top =
        i64::from(area.position.y) + i64::from(area.size.height.saturating_sub(outer.height) / 2);
    window
        .set_position(PhysicalPosition::new(
            i32::try_from(left).map_err(|_| invalid())?,
            i32::try_from(top).map_err(|_| invalid())?,
        ))
        .map_err(io)?;
    let theme = super::theme::current(app, None);
    let setup = json!({"url":super::package_url(&session.plugin_id,&format!("__assets/{token}")),"width":image.0,"height":image.1,"name":name,"theme":theme.payload()});
    let page_url = super::package_url(&session.plugin_id, &format!("__pin/{id}"));
    window
        .add_child(
            tauri::webview::WebviewBuilder::new(
                &view_label,
                WebviewUrl::External(page_url.parse().map_err(io)?),
            )
            .background_color(theme.background)
            .on_navigation(move |url| url.as_str() == page_url)
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .on_download(|_, _| false)
            .initialization_script(format!("globalThis.__SOL_PIN_IMAGE__={setup};"))
            .initialization_script(include_str!("image-pin.js")),
            tauri::LogicalPosition::new(1., 57.),
            tauri::LogicalSize::new(f64::from(size.0) / scale, f64::from(size.1) / scale),
        )
        .map_err(io)?;
    drop(mutation);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        bridge::ensure_active(app, &original.id, request)?;
        let ready = *readiness.borrow_and_update();
        match ready {
            Some(true) => {
                let _mutation = state.plugins.mutation.lock().await;
                bridge::ensure_active(app, &original.id, request)?;
                let sessions = state
                    .plugins
                    .sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let creator = sessions
                    .entries
                    .get(&original.id)
                    .ok_or_else(|| HostError::new("INVALID_CONTEXT", "创建图片的会话已关闭"))?;
                bridge::authorize(creator, &plugin.permissions, request)?;
                let calls = state
                    .plugins
                    .calls
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                calls.check(&original.id, &request.request_id)?;
                if !sessions.entries.contains_key(&id) {
                    return Err(io("closed"));
                }
                creating.committed = true;
                return Ok(json!({"sessionId":id}));
            }
            Some(false) => return Err(io("image")),
            None => {}
        }
        if Instant::now() >= deadline {
            return Err(HostError::new("TIMEOUT", "置顶图片十秒内未加载完成"));
        }
        tokio::select! { changed=readiness.changed()=>{if changed.is_err(){return Err(io("closed"));}}, _=tokio::time::sleep(Duration::from_millis(25))=>{} }
    }
}
#[tauri::command]
pub(crate) async fn image_pin(
    app: AppHandle,
    webview: tauri::Webview,
    action: String,
) -> HostResult<()> {
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    let session = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .values()
        .find(|session| {
            session.webview.as_deref() == Some(webview.label())
                && session.window == webview.window().label()
                && session.context.get("imagePin").is_some()
        })
        .cloned()
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "此页面不是宿主置顶图片窗口"))?;
    let expected = super::package_url(&session.plugin_id, &format!("__pin/{}", session.id));
    if !webview.url().is_ok_and(|url| url.as_str() == expected) {
        return Err(HostError::new("INVALID_CONTEXT", "置顶图片页面来源已改变"));
    }
    match action.as_str() {
        "close" => {
            sessions::remove(&app, &session.id, "closed");
            Ok(())
        }
        "failed" => {
            session.entered.send_replace(Some(false));
            Ok(())
        }
        "ready" => {
            let context = &session.context["imagePin"];
            let request:bridge::Request=serde_json::from_value(json!({"requestId":context["requestId"],"invocationId":context["invocationId"],"method":"window.pinImage","params":{"assetId":context["assetId"]}})).map_err(|_| invalid())?;
            bridge::ensure_active(
                &app,
                context["creator"].as_str().ok_or_else(invalid)?,
                &request,
            )?;
            let window = webview.window();
            // 图片页就绪早于外壳 Header 时，先等外壳完成首帧，避免标题栏晚到。
            if !sessions::await_shell_ready(
                &app,
                &session.id,
                &session.window,
                Duration::from_millis(1000),
            )
            .await
            {
                log::warn!("置顶图片外壳未在时限内就绪，继续显示窗口");
            }
            window.show().map_err(io)?;
            window.set_focus().map_err(io)?;
            session.entered.send_replace(Some(true));
            Ok(())
        }
        _ => Err(invalid()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_valid_image_metadata_can_open_a_pin() {
        let mut info = assets::Info {
            id: "asset".into(),
            mime_type: "image/png".into(),
            byte_size: 10,
            width: Some(80),
            height: Some(40),
        };
        assert_eq!(dimensions(&info).unwrap(), (80, 40));
        info.mime_type = "video/mp4".into();
        assert_eq!(dimensions(&info).unwrap_err().code, "UNSUPPORTED_FORMAT");
        info.mime_type = "image/png".into();
        info.width = None;
        assert_eq!(dimensions(&info).unwrap_err().code, "INVALID_ARGUMENT");
        info.width = Some(8192);
        info.height = Some(8192);
        assert_eq!(dimensions(&info).unwrap_err().code, "QUOTA_EXCEEDED");
    }
    #[test]
    fn image_window_fits_room_and_leaves_space_for_small_images() {
        assert_eq!(fit_size((1920, 1080), (960, 540), 1.), (960, 540));
        assert_eq!(fit_size((200, 100), (1920, 1080), 1.), (320, 100));
        assert_eq!(fit_size((80, 40), (1000, 800), 2.), (640, 192));
        assert_eq!(fit_size((800, 400), (120, 80), 2.), (120, 80));
    }
}

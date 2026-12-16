use super::{Installed, bridge, sessions::Session};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use serde::Deserialize;
use std::collections::HashSet;
use tauri::{AppHandle, Manager};

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Prompt {
    Screen,
    Microphone,
    PostEvents,
    ListenEvents,
}
#[derive(Default)]
pub(super) struct Requests(HashSet<Prompt>);
impl Requests {
    fn reserve(&mut self, prompt: Prompt) -> bool {
        self.0.insert(prompt)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    feature: String,
}
fn prompts(feature: &str) -> &'static [Prompt] {
    match feature {
        "screen:capture" | "screen:record" | "record:system-audio" => &[Prompt::Screen],
        "record:microphone" => &[Prompt::Microphone],
        "clipboard:paste" => &[Prompt::PostEvents],
        "screen:scroll-auto" => &[Prompt::PostEvents, Prompt::ListenEvents],
        "screen:scroll-manual" | "input:listen" => &[Prompt::ListenEvents],
        _ => &[],
    }
}
pub(super) async fn request(
    app: &AppHandle,
    session: &Session,
    _plugin: &Installed,
    request: &bridge::Request,
) -> HostResult<String> {
    let options: Options = serde_json::from_value(request.params.clone())
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "系统权限请求只允许 feature"))?;
    bridge::ensure_active(app, &session.id, request)?;
    #[cfg(target_os = "linux")]
    if matches!(options.feature.as_str(), "screen:capture" | "screen:record")
        && super::screen::uses_portal()
    {
        return Err(HostError::new(
            "UNSUPPORTED_FEATURE",
            "Wayland 门户按来源授权，当前版本未提供共享来源选择",
        ));
    }
    let app = app.clone();
    let session = session.id.clone();
    let request = request.clone();
    let feature = options.feature.clone();
    tauri::async_runtime::spawn_blocking(move || {
        for prompt in prompts(&feature) {
            bridge::ensure_active(&app, &session, &request)?;
            let reserved = app
                .state::<AppState>()
                .plugins
                .os_permission_requests
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .reserve(*prompt);
            if reserved && let Err(error) = native(*prompt) {
                app.state::<AppState>()
                    .plugins
                    .os_permission_requests
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .0
                    .remove(prompt);
                return Err(error);
            }
        }
        #[cfg(target_os = "macos")]
        guide(&feature);
        bridge::ensure_active(&app, &session, &request)
    })
    .await
    .map_err(|_| HostError::new("IO_ERROR", "系统权限请求任务异常结束"))??;
    Ok(options.feature)
}
#[cfg(target_os = "macos")]
fn guide(feature: &str) {
    // TCC 对已拒绝的权限不再弹系统确认，只能把用户带到可勾选的设置页；
    // 每次显式请求都打开，用户手动点“打开系统设置”时仍能到达。
    if feature == "clipboard:paste" && crate::clipboard::native::paste_capability().is_err() {
        open_settings(
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
        );
    } else if feature == "input:listen" && !objc2_core_graphics::CGPreflightListenEventAccess() {
        open_settings(
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent",
        );
    }
}
#[cfg(target_os = "macos")]
fn open_settings(url: &str) {
    if let Err(error) = std::process::Command::new("open").arg(url).spawn() {
        log::warn!("打开系统设置失败：{error}");
    }
}
#[cfg(target_os = "macos")]
fn native(prompt: Prompt) -> HostResult<()> {
    use objc2_core_graphics::{
        CGRequestListenEventAccess, CGRequestPostEventAccess, CGRequestScreenCaptureAccess,
    };
    match prompt {
        Prompt::Screen => {
            CGRequestScreenCaptureAccess();
        }
        Prompt::PostEvents => {
            CGRequestPostEventAccess();
        }
        Prompt::ListenEvents => {
            CGRequestListenEventAccess();
        }
        Prompt::Microphone => {
            if let Err(error) = super::record::audio::microphone_permission(true)
                && error.code != "OS_PERMISSION_DENIED"
            {
                return Err(error);
            }
        }
    }
    Ok(())
}
#[cfg(windows)]
fn native(prompt: Prompt) -> HostResult<()> {
    if prompt == Prompt::Microphone
        && super::record::audio::probe(super::record::audio::Kind::Microphone)
            .is_err_and(|error| error.code == "OS_PERMISSION_DENIED")
    {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        let verb: Vec<u16> = "open".encode_utf16().chain(Some(0)).collect();
        let uri: Vec<u16> = "ms-settings:privacy-microphone"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        if unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                uri.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        } as isize
            <= 32
        {
            return Err(HostError::new("IO_ERROR", "无法打开系统麦克风隐私设置"));
        }
    }
    Ok(())
}
#[cfg(not(any(windows, target_os = "macos")))]
fn native(_: Prompt) -> HostResult<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_prompt_reservations_are_shared_by_capability_aliases_and_only_happen_once() {
        let mut requests = Requests::default();
        assert!(requests.reserve(prompts("screen:capture")[0]));
        assert!(!requests.reserve(prompts("screen:record")[0]));
        assert!(!requests.reserve(prompts("record:system-audio")[0]));
        assert!(requests.reserve(prompts("record:microphone")[0]));
        assert!(!requests.reserve(prompts("record:microphone")[0]));
        for prompt in prompts("screen:scroll-auto") {
            assert!(requests.reserve(*prompt));
        }
        assert!(!requests.reserve(prompts("clipboard:paste")[0]));
        assert!(!requests.reserve(prompts("screen:scroll-manual")[0]));
        assert!(prompts("network:interfaces").is_empty());
        assert_eq!(requests.0.len(), 4);
    }
}

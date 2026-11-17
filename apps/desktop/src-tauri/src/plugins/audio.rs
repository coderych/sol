use super::{bridge, sessions::Session};
use crate::error::{HostError, HostResult};
use serde::Serialize;
use serde_json::Value;
use tauri::AppHandle;

#[derive(Serialize)]
pub(super) struct Device {
    id: String,
    name: String,
    kind: &'static str,
}

#[cfg(windows)]
#[path = "audio/windows.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "audio/macos.rs"]
mod native;
#[cfg(target_os = "linux")]
#[path = "audio/linux.rs"]
mod native;

pub(super) fn devices() -> HostResult<Vec<Device>> {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        native::devices()
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        Err(HostError::new(
            "UNSUPPORTED_PLATFORM",
            "此平台尚未接入录制音源",
        ))
    }
}

pub(super) async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    if request
        .params
        .as_object()
        .is_none_or(|params| !params.is_empty())
    {
        return Err(HostError::new("INVALID_ARGUMENT", "音源查询不接受额外参数"));
    }
    let result = tauri::async_runtime::spawn_blocking(devices)
        .await
        .map_err(|_| HostError::new("IO_ERROR", "音源查询任务失败"))??;
    bridge::ensure_active(app, &session.id, request)?;
    serde_json::to_value(result).map_err(|_| HostError::new("IO_ERROR", "音源查询结果无效"))
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn active_audio_endpoints_have_native_identity_and_distinct_track_kinds() {
        let devices = super::devices().unwrap();
        let mut ids = std::collections::HashSet::new();
        for device in devices {
            assert!(!device.id.is_empty() && !device.name.is_empty());
            assert!(matches!(device.kind, "system" | "microphone"));
            assert!(ids.insert(device.id));
        }
    }
}

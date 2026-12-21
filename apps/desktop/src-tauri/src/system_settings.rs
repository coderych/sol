use std::path::Path;
use std::sync::LazyLock;

use serde::Deserialize;

use crate::error::{HostError, HostResult, SETTINGS_INVALID};

#[allow(dead_code)]
#[derive(Default, Deserialize)]
pub struct PlatformUris {
    pub windows: Option<String>,
    pub macos: Option<String>,
    pub linux: Option<String>,
}

#[derive(Deserialize)]
pub struct SystemSetting {
    pub id: String,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub uri: String,
    #[serde(default)]
    pub uris: PlatformUris,
}

pub static ENTRIES: LazyLock<Vec<SystemSetting>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../packages/core/src/contracts/system-settings.json"
    ))
    .expect("内置系统设置目录无效")
});

pub fn find(id: &str) -> Option<&'static SystemSetting> {
    ENTRIES.iter().find(|entry| entry.id == id)
}

#[tauri::command]
pub async fn system_settings_icon(size: u32, dark: bool) -> HostResult<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let key = format!("system-settings:{dark}");
        #[cfg(windows)]
        {
            crate::apps::cached_icon(
                &key,
                Path::new(
                    "shell:AppsFolder\\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
                ),
                size,
                dark,
            )
        }
        #[cfg(target_os = "macos")]
        {
            let target = [
                Path::new("/System/Applications/System Settings.app"),
                Path::new("/System/Applications/System Preferences.app"),
            ]
            .into_iter()
            .find(|path| path.exists());
            match target {
                Some(path) => crate::apps::cached_icon(&key, path, size, dark),
                None => Ok(None),
            }
        }
        #[cfg(target_os = "linux")]
        {
            crate::apps::cached_icon(&key, Path::new("preferences-system"), size, dark)
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            let _ = (key, size);
            Ok(None)
        }
    })
    .await
    .map_err(|error| HostError::with_detail("icon_failed", "无法读取系统设置图标", error))?
}

#[cfg(target_os = "linux")]
fn open_linux_setting(target: &str) -> Result<(), String> {
    if let Some(panel) = target.strip_prefix("gnome-control-center:") {
        let mut command = std::process::Command::new("gnome-control-center");
        if !panel.is_empty() {
            command.arg(panel);
        }
        match command.spawn() {
            Ok(_) => return Ok(()),
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error.to_string());
            }
            Err(_) => {}
        }
        for fallback in ["systemsettings", "xfce4-settings-manager"] {
            match std::process::Command::new(fallback).spawn() {
                Ok(_) => return Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            }
        }
        return Err("未找到可用的系统设置应用（gnome-control-center / systemsettings / xfce4-settings-manager）".into());
    }
    crate::platform::open_path(Path::new(target)).map_err(|error| error.to_string())
}

pub fn open(id: &str) -> HostResult<()> {
    let entry = find(id).ok_or_else(|| HostError::new(SETTINGS_INVALID, "未知的系统设置"))?;
    #[cfg(windows)]
    {
        let target = entry.uris.windows.as_deref().unwrap_or(&entry.uri);
        crate::platform::open_path(Path::new(target))
            .map_err(|error| HostError::with_detail("open_failed", "无法打开系统设置", error))
    }
    #[cfg(target_os = "macos")]
    {
        let target = entry
            .uris
            .macos
            .as_deref()
            .ok_or_else(|| HostError::new(SETTINGS_INVALID, "当前平台不支持该系统设置"))?;
        crate::platform::open_path(Path::new(target))
            .map_err(|error| HostError::with_detail("open_failed", "无法打开系统设置", error))
    }
    #[cfg(target_os = "linux")]
    {
        let target = entry
            .uris
            .linux
            .as_deref()
            .ok_or_else(|| HostError::new(SETTINGS_INVALID, "当前平台不支持该系统设置"))?;
        open_linux_setting(target)
            .map_err(|error| HostError::with_detail("open_failed", "无法打开系统设置", error))
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = entry;
        Err(HostError::new(SETTINGS_INVALID, "当前平台不支持系统设置"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_unique_commands_and_only_settings_uris() {
        let mut ids = std::collections::HashSet::new();
        for entry in ENTRIES.iter() {
            assert!(ids.insert(&entry.id));
            assert!(entry.id.starts_with("sol:system:"));
            assert!(entry.uri.starts_with("ms-settings:"));
            if let Some(macos) = entry.uris.macos.as_deref() {
                assert!(macos.starts_with("x-apple.systempreferences:"));
            }
            if let Some(linux) = entry.uris.linux.as_deref() {
                assert!(linux.starts_with("gnome-control-center:"));
            }
        }
        assert_eq!(
            find("sol:system:proxy").unwrap().uri,
            "ms-settings:network-proxy"
        );
        assert_eq!(
            find("sol:system:background").unwrap().uri,
            "ms-settings:personalization-background"
        );
        assert!(find("sol:system:unknown").is_none());
        assert!(open("ms-settings:network-proxy").is_err());
    }
}

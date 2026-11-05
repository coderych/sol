use std::sync::LazyLock;

use serde::Deserialize;

use crate::error::{HostError, HostResult, SETTINGS_INVALID};

#[derive(Deserialize)]
pub struct SystemSetting {
    pub id: String,
    pub uri: String,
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
    if !cfg!(windows) {
        return Ok(None);
    }
    tauri::async_runtime::spawn_blocking(move || {
        crate::apps::cached_icon(
            &format!("system-settings:{dark}"),
            std::path::Path::new(
                "shell:AppsFolder\\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
            ),
            size,
            dark,
        )
    })
    .await
    .map_err(|error| HostError::with_detail("icon_failed", "无法读取系统设置图标", error))?
}

pub fn open(id: &str) -> HostResult<()> {
    let entry = find(id).ok_or_else(|| HostError::new(SETTINGS_INVALID, "未知的系统设置"))?;
    if !cfg!(windows) {
        return Err(HostError::new(
            SETTINGS_INVALID,
            "系统设置索引目前仅支持 Windows",
        ));
    }
    crate::platform::open_path(std::path::Path::new(&entry.uri))
        .map_err(|error| HostError::with_detail("open_failed", "无法打开系统设置", error))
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

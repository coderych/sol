use std::path::{Path, PathBuf};

use tauri::Manager;

/// 宿主数据统一收拢到用户目录下的 .sol，便于备份与排查。
pub fn root() -> PathBuf {
    // 原生 e2e 使用独立数据目录；发布构建仍固定使用用户的 .sol。
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("SOL_E2E_DATA_DIR") {
        return PathBuf::from(path);
    }
    dirs::home_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(".sol")
}

pub fn config_dir() -> PathBuf {
    root()
}

pub fn log_dir() -> PathBuf {
    root().join("logs")
}

pub fn cache_dir() -> PathBuf {
    root().join("cache")
}

/// 只放行可再生缓存与宿主持有的剪贴板资产，不暴露用户任意路径。
pub fn allow_asset_scope<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    for dir in [cache_dir(), clipboard_dir()] {
        if let Err(error) = app.asset_protocol_scope().allow_directory(&dir, true) {
            log::warn!("无法放行资产目录 {}：{error}", dir.display());
        }
    }
}

pub fn clipboard_dir() -> PathBuf {
    root().join("assets").join("clipboard")
}

pub fn ensure(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

pub fn data_dir(root_dir: &Path) -> PathBuf {
    root_dir.join("data")
}

pub fn plugin_data_dir(root_dir: &Path) -> PathBuf {
    data_dir(root_dir).join("files")
}

pub fn plugin_device_data_dir(root_dir: &Path) -> PathBuf {
    data_dir(root_dir).join("device-files")
}

pub fn plugin_local_data_dir(root_dir: &Path) -> PathBuf {
    data_dir(root_dir).join("local-files")
}

pub fn plugin_settings_dir(root_dir: &Path) -> PathBuf {
    data_dir(root_dir).join("settings")
}

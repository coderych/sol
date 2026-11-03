use std::path::{Path, PathBuf};

use tauri::Manager;

/// 宿主数据统一收拢到用户目录下的 .sol，便于备份与排查。
pub fn root() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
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

/// 缓存目录固定；运行时放行 asset 协议，确保预览与剪贴板资产可加载。
pub fn allow_asset_scope<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let dir = cache_dir();
    if let Err(error) = app.asset_protocol_scope().allow_directory(&dir, true) {
        log::warn!("无法放行缓存目录 {}：{error}", dir.display());
    }
}

pub fn clipboard_dir() -> PathBuf {
    cache_dir().join("clipboard")
}

pub fn ensure(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

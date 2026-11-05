use std::sync::atomic::Ordering;

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::error::{HostError, HostResult, SETTINGS_INVALID};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceResult {
    pub action: String,
    pub ok: bool,
    pub message: String,
    pub freed_bytes: u64,
}

fn directory_size(path: &std::path::Path) -> u64 {
    walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(Result::ok)
        .filter_map(|entry| entry.metadata().ok())
        .filter(|metadata| metadata.is_file())
        .map(|metadata| metadata.len())
        .sum()
}

/// 只清理可再生的图标与预览缓存；剪贴板原始资产和用户设置保持不动。
pub(crate) fn clear_cache() -> HostResult<(u64, String)> {
    let cache = crate::paths::cache_dir();
    let mut freed = 0;
    let mut removed = Vec::new();
    for name in ["icons", "previews"] {
        let target = cache.join(name);
        if !target.exists() {
            continue;
        }
        freed += directory_size(&target);
        std::fs::remove_dir_all(&target).map_err(|error| {
            HostError::io("cache_clear_failed", format!("无法清理 {name} 缓存"), error)
        })?;
        removed.push(name);
    }
    let message = if removed.is_empty() {
        "没有可清理的缓存".to_string()
    } else {
        format!("已清理 {}", removed.join("、"))
    };
    Ok((freed, message))
}

#[tauri::command]
pub async fn pick_directory(app: AppHandle, title: Option<String>) -> Option<String> {
    // 原生目录对话框会短暂抢走焦点，期间禁止失焦隐藏主窗口。
    let previous = app
        .state::<AppState>()
        .blur_suppressed
        .swap(true, Ordering::SeqCst);
    let parent_label = app
        .webview_windows()
        .iter()
        .find(|(_, window)| window.is_focused().unwrap_or(false))
        .map(|(label, _)| label.clone())
        .or_else(|| {
            app.get_webview_window(crate::window::MAIN_LABEL)
                .map(|_| crate::window::MAIN_LABEL.to_string())
        });
    let was_on_top = {
        let parent = parent_label
            .as_ref()
            .and_then(|label| app.get_webview_window(label));
        let was_on_top = parent
            .as_ref()
            .and_then(|window| window.is_always_on_top().ok())
            .unwrap_or(false);
        if was_on_top && let Some(window) = &parent {
            // 主窗口常驻置顶，打开系统对话框时临时取消，避免对话框被遮挡。
            let _ = window.set_always_on_top(false);
        }
        was_on_top
    };
    let handle = app.clone();
    let dialog_parent = parent_label.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        use tauri_plugin_dialog::DialogExt;
        let mut dialog = handle
            .dialog()
            .file()
            .set_title(title.unwrap_or_else(|| "选择目录".into()));
        if let Some(label) = dialog_parent.as_ref()
            && let Some(window) = handle.get_webview_window(label)
        {
            dialog = dialog.set_parent(&window);
        }
        dialog
            .blocking_pick_folder()
            .and_then(|folder| folder.into_path().ok())
            .map(|folder| folder.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten();
    if let Some(window) = parent_label
        .as_ref()
        .and_then(|label| app.get_webview_window(label))
    {
        if was_on_top {
            let _ = window.set_always_on_top(true);
        }
        let _ = window.set_focus();
    }
    app.state::<AppState>()
        .blur_suppressed
        .store(previous, Ordering::SeqCst);
    result
}

#[tauri::command]
pub async fn maintenance_run(
    app: AppHandle,
    state: State<'_, AppState>,
    action: String,
) -> HostResult<MaintenanceResult> {
    match action.as_str() {
        "rebuild-apps" => {
            crate::apps::start_scan(&app);
            Ok(MaintenanceResult {
                action,
                ok: true,
                message: "已开始重建应用索引".into(),
                freed_bytes: 0,
            })
        }
        "rebuild-files" => {
            let snapshot = crate::files::files_rescan(app.clone()).await;
            Ok(MaintenanceResult {
                action,
                ok: true,
                message: if snapshot.indexing {
                    format!("已开始重建 {} 个数据源", snapshot.roots.len())
                } else {
                    "文件搜索已关闭，未启动索引".into()
                },
                freed_bytes: 0,
            })
        }
        "clear-cache" => {
            let _ = &state;
            let (freed, message) = clear_cache()?;
            Ok(MaintenanceResult {
                action,
                ok: true,
                message,
                freed_bytes: freed,
            })
        }
        _ => Err(HostError::new(SETTINGS_INVALID, "未知的维护操作")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_size_sums_files() {
        let dir = std::env::temp_dir().join(format!("sol-cache-size-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        std::fs::write(dir.join("a.txt"), b"12345").unwrap();
        std::fs::write(dir.join("nested/b.txt"), b"123").unwrap();
        assert_eq!(directory_size(&dir), 8);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

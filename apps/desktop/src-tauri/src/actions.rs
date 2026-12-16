use crate::error::{HostError, HostResult, SETTINGS_INVALID};
use crate::state::AppState;
use crate::{files, settings_service, window};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

fn copy_text(state: &AppState, text: &str) -> HostResult<()> {
    #[cfg(not(target_os = "linux"))]
    use clipboard_rs::Clipboard;
    if text.is_empty() {
        return Err(HostError::new(SETTINGS_INVALID, "没有可复制的文本"));
    }
    let _capture = state
        .clipboard_capture
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::clipboard::context::get()
        .and_then(|clipboard| clipboard.set_text(text.to_owned()))
        .map_err(|error| HostError::with_detail("clipboard_unavailable", "无法复制文本", error))?;
    state
        .clipboard_history
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .suppressed_sequence = Some(crate::clipboard::current_sequence());
    Ok(())
}

fn action_paths(
    grants: &crate::grants::PathGrants,
    text: &str,
    tokens: &[String],
) -> HostResult<Vec<PathBuf>> {
    let paths = if tokens.is_empty() {
        let text = text.trim();
        let text = text
            .strip_prefix('"')
            .and_then(|text| text.strip_suffix('"'))
            .unwrap_or(text);
        vec![PathBuf::from(text)]
    } else {
        tokens
            .iter()
            .map(|token| {
                grants
                    .resolve(token)
                    .ok_or_else(|| HostError::new("file_unavailable", "路径句柄无效或已释放"))
            })
            .collect::<HostResult<Vec<_>>>()?
    };
    for path in &paths {
        if !path.is_absolute() || (!path.is_file() && !path.is_dir()) {
            return Err(HostError::new(
                "file_unavailable",
                "文件或目录不存在或不可读",
            ));
        }
    }
    Ok(paths)
}

fn run_path_action(state: &AppState, id: &str, text: &str, tokens: &[String]) -> HostResult<()> {
    let paths = action_paths(&state.grants, text, tokens)?;
    let targets: Vec<&Path> = paths
        .iter()
        .filter(|path| match id {
            "sol:open-file" => path.is_file(),
            "sol:open-directory" => path.is_dir(),
            _ => true,
        })
        .map(PathBuf::as_path)
        .collect();
    if targets.is_empty() {
        return Err(HostError::new(
            SETTINGS_INVALID,
            "没有符合该操作的文件或目录",
        ));
    }
    if id == "sol:copy-path" {
        return copy_text(
            state,
            &targets
                .iter()
                .map(|path| path.to_string_lossy())
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    for path in targets {
        let result = match id {
            "sol:reveal-path" => crate::platform::reveal_path(path),
            _ => crate::platform::open_path(path),
        };
        result
            .map_err(|error| HostError::with_detail("open_failed", "无法打开或定位路径", error))?;
    }
    Ok(())
}

fn change_setting(app: &AppHandle, field: &str) -> HostResult<()> {
    let state = app.state::<AppState>();
    let (mut value, revision) = {
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        (
            serde_json::to_value(&settings.value)
                .map_err(|error| HostError::with_detail(SETTINGS_INVALID, "无法读取设置", error))?,
            settings.revision,
        )
    };
    value[field] = if field == "displayMode" {
        serde_json::json!(if value[field] == "aggregate" {
            "list"
        } else {
            "aggregate"
        })
    } else {
        serde_json::json!(!value[field].as_bool().unwrap_or(false))
    };
    settings_service::apply(app, &state, value, revision)?;
    Ok(())
}

pub fn quit(app: &AppHandle) -> HostResult<()> {
    crate::plugins::scroll::ensure_quiescent(app, None)?;
    crate::plugins::record::ensure_quiescent(app, None)?;
    window::remember_main(app);
    app.exit(0);
    Ok(())
}

pub fn run(
    app: &AppHandle,
    id: &str,
    text: &str,
    title: Option<&str>,
    path_tokens: &[String],
) -> HostResult<()> {
    let state = app.state::<AppState>();
    match id {
        "sol:show" => crate::navigation::show_main_from_hotkey(app),
        "sol:settings" => window::show_settings(app)?,
        "sol:plugins" => window::show_settings_section(app, "plugins")?,
        "sol:settings-detached" => window::toggle_settings_detached(app)?,
        "sol:quick-center" => window::show_settings_section(app, "shortcuts")?,
        "sol:about" => window::show_settings_section(app, "about")?,
        "sol:rescan" => crate::apps::start_scan(app),
        "sol:rescan-files" => files::scan_requested_roots(app),
        "sol:clear-cache" => {
            let english = state
                .settings
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .value
                .language
                .starts_with("en");
            crate::maintenance::clear_cache(english)?;
        }
        "sol:toggle-display" => change_setting(app, "displayMode")?,
        "sol:toggle-top" => change_setting(app, "alwaysOnTop")?,
        "sol:toggle-autostart" => change_setting(app, "autostart")?,
        "sol:config" => {
            let path = crate::paths::config_dir();
            crate::paths::ensure(&path).map_err(|error| {
                HostError::with_detail("open_failed", "无法创建配置目录", error)
            })?;
            crate::platform::open_path(&path).map_err(|error| {
                HostError::with_detail("open_failed", "无法打开配置目录", error)
            })?;
        }
        "sol:logs" => {
            let path = crate::paths::log_dir();
            crate::paths::ensure(&path).map_err(|error| {
                HostError::with_detail("open_failed", "无法创建日志目录", error)
            })?;
            crate::platform::open_path(&path).map_err(|error| {
                HostError::with_detail("open_failed", "无法打开日志目录", error)
            })?;
        }
        "sol:open-url" => files::open_url(text.to_owned())?,
        "sol:open-path" | "sol:open-file" | "sol:open-directory" | "sol:reveal-path"
        | "sol:copy-path" => run_path_action(&state, id, text, path_tokens)?,
        "sol:quit" => {
            quit(app)?;
            return Ok(());
        }
        _ if crate::system_settings::find(id).is_some() => crate::system_settings::open(id)?,
        _ => return Err(HostError::new(SETTINGS_INVALID, "未知的宿主动作")),
    }
    let record = crate::usage::UsageRecordRequest {
        key: format!("command:{id}"),
        kind: "command".into(),
        title: title
            .filter(|title| !title.trim().is_empty())
            .unwrap_or(id)
            .into(),
        target: id.into(),
    };
    if let Err(error) = state.record_usage(&record) {
        log::warn!("动作使用记录写入失败：{error}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_actions_resolve_actual_files_and_directories_and_reject_expired_grants() {
        let dir = std::env::temp_dir().join(format!("sol-path-actions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("README with spaces");
        std::fs::write(&file, "fixture").unwrap();
        let folder = dir.join("folder.with.dot");
        std::fs::create_dir_all(&folder).unwrap();
        let grants = crate::grants::PathGrants::default();
        let tokens = vec![grants.grant(&file), grants.grant(&folder)];
        assert_eq!(
            action_paths(&grants, "ignored text", &tokens).unwrap(),
            vec![file.clone(), folder]
        );
        assert_eq!(
            action_paths(&grants, &format!("  \"{}\"  ", file.display()), &[]).unwrap(),
            vec![file.clone()]
        );
        grants.revoke(&tokens[0]);
        assert!(action_paths(&grants, &file.to_string_lossy(), &tokens).is_err());
        assert!(action_paths(&grants, "README with spaces", &[]).is_err());
        assert!(action_paths(&grants, &dir.join("missing").to_string_lossy(), &[]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

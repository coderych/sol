use crate::error::{HostError, HostResult, SETTINGS_INVALID};
use crate::state::AppState;
use crate::{files, settings_service, window};
use tauri::{AppHandle, Manager};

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

pub fn run(app: &AppHandle, id: &str, text: &str, title: Option<&str>) -> HostResult<()> {
    let state = app.state::<AppState>();
    match id {
        "sol:show" => window::show_main(app),
        "sol:settings" => window::show_settings(app)?,
        "sol:settings-detached" => window::toggle_settings_detached(app)?,
        "sol:quick-center" => window::show_settings_section(app, "shortcuts")?,
        "sol:about" => window::show_settings_section(app, "about")?,
        "sol:rescan" => crate::apps::start_scan(app),
        "sol:rescan-files" => files::scan_requested_roots(app),
        "sol:clear-cache" => {
            crate::maintenance::clear_cache()?;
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
        "sol:logs" => crate::platform::open_path(&crate::paths::log_dir())
            .map_err(|error| HostError::with_detail("open_failed", "无法打开日志目录", error))?,
        "sol:open-url" => files::open_url(text.to_owned())?,
        "sol:copy-text" => {
            use clipboard_rs::{Clipboard, ClipboardContext};
            if text.is_empty() {
                return Err(HostError::new(SETTINGS_INVALID, "没有可复制的文本"));
            }
            ClipboardContext::new()
                .and_then(|clipboard| clipboard.set_text(text.to_owned()))
                .map_err(|error| {
                    HostError::with_detail("clipboard_unavailable", "无法复制文本", error)
                })?;
        }
        "sol:reveal-path" => {
            files::require_known(&state, text)?;
            crate::platform::reveal_path(std::path::Path::new(text))
                .map_err(|error| HostError::with_detail("open_failed", "无法定位路径", error))?;
        }
        "sol:quit" => {
            window::remember_main(app);
            app.exit(0);
            return Ok(());
        }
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

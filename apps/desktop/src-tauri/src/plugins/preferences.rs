use super::{CommandInfo, sessions};
use crate::error::{HostError, HostResult};
use crate::settings::{PluginPreference, Settings};
use crate::state::AppState;
use serde::Serialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

pub fn change(app: &AppHandle, plugin_id: &str, action: &str) -> HostResult<()> {
    let plugin = super::installed(app, plugin_id)?;
    let state = app.state::<AppState>();
    let (mut value, revision) = {
        let current = state.settings.lock().unwrap_or_else(|e| e.into_inner());
        (current.value.clone(), current.revision)
    };
    let (_, recent) = availability_inputs(app);
    let available = availability(&plugin.commands, &value, &recent);
    let preference = value
        .plugin_preferences
        .entry(plugin_id.into())
        .or_default();
    match action {
        "autoDetach" if available.auto_detach => preference.auto_detach = !preference.auto_detach,
        "launchAtStartup" if available.launch_at_startup => {
            preference.launch_at_startup = !preference.launch_at_startup
        }
        _ if action.starts_with("idle-") => {
            let minutes = &action[5..];
            preference.session_idle_minutes = if matches!(minutes, "inherit" | "immediate") {
                json!(minutes)
            } else {
                let minutes = minutes
                    .parse::<u32>()
                    .ok()
                    .filter(|minutes| *minutes <= 1440)
                    .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "空闲回收时间无效"))?;
                json!(minutes)
            };
        }
        _ => return Err(HostError::new("INVALID_ARGUMENT", "插件行为不可用")),
    }
    let value: Value =
        serde_json::to_value(value).map_err(|_| HostError::new("IO_ERROR", "无法保存插件行为"))?;
    crate::settings_service::apply(app, &state, value, revision)?;
    Ok(())
}

pub fn get(app: &AppHandle, plugin_id: &str) -> PluginPreference {
    app.state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .value
        .plugin_preferences
        .get(plugin_id)
        .cloned()
        .unwrap_or_default()
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Availability {
    pub auto_detach: bool,
    pub launch_at_startup: bool,
}

pub fn availability(
    commands: &[CommandInfo],
    settings: &Settings,
    recent: &[String],
) -> Availability {
    Availability {
        auto_detach: commands.iter().any(|command| {
            command.kind == "ui"
                && command
                    .command
                    .presentation
                    .as_deref()
                    .unwrap_or("embedded")
                    == "embedded"
                && command.command.detachable == Some(true)
        }),
        launch_at_startup: startup_command(commands, settings, recent).is_some(),
    }
}

// 先读取设置与历史，再取 installed，避免设置保存与插件列表形成反向锁顺序。
pub fn availability_inputs(app: &AppHandle) -> (Settings, Vec<String>) {
    let state = app.state::<AppState>();
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .clone();
    let recent = state
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .and_then(|store| store.recent_commands().ok())
        .unwrap_or_default();
    (settings, recent)
}

fn startup_command(
    commands: &[CommandInfo],
    settings: &Settings,
    recent: &[String],
) -> Option<String> {
    let enabled = |command: &&CommandInfo| {
        command.kind == "ui"
            && settings
                .command_preferences
                .get(&command.id)
                .is_none_or(|preference| preference.enabled)
    };
    recent
        .iter()
        .find(|id| {
            commands
                .iter()
                .filter(enabled)
                .any(|command| &command.id == *id)
        })
        .cloned()
        .or_else(|| {
            commands
                .iter()
                .filter(enabled)
                .find(|command| {
                    command
                        .command
                        .presentation
                        .as_deref()
                        .unwrap_or("embedded")
                        == "embedded"
                        && command.command.instance.as_deref().unwrap_or("single") == "single"
                })
                .map(|command| command.id.clone())
        })
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .value
            .clone();
        let recent = state
            .usage
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|store| store.recent_commands())
            .transpose();
        let recent = match recent {
            Ok(recent) => recent.unwrap_or_default(),
            Err(error) => {
                log::warn!("启动插件历史读取失败：{}", error.code);
                return;
            }
        };
        let mut targets: Vec<_> = {
            let installed = state
                .plugins
                .installed
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut list: Vec<String> = installed
                .values()
                .filter(|plugin| {
                    plugin.enabled
                        && settings
                            .plugin_preferences
                            .get(&plugin.package.manifest.id)
                            .is_some_and(|preference| preference.launch_at_startup)
                })
                .filter_map(|plugin| startup_command(&plugin.commands, &settings, &recent))
                .collect();
            // 预热已启用的全屏覆盖层插件（如截图、录屏），确保首次唤起即 0 延时进入选区；
            // 若用户将该插件设为“关闭/隐藏立即回收”，则不进行启动预热。
            for plugin in installed.values().filter(|plugin| plugin.enabled) {
                let immediate_idle = settings
                    .plugin_preferences
                    .get(&plugin.package.manifest.id)
                    .is_some_and(|pref| pref.session_idle_minutes.as_str() == Some("immediate"));
                if immediate_idle {
                    continue;
                }
                for command in &plugin.commands {
                    if command.kind == "ui"
                        && command.command.presentation.as_deref() == Some("overlay")
                        && settings
                            .command_preferences
                            .get(&command.id)
                            .is_none_or(|preference| preference.enabled)
                    {
                        list.push(command.id.clone());
                    }
                }
            }
            list
        };
        targets.sort();
        targets.dedup();
        for command_id in targets {
            if let Err(error) = sessions::start(
                &app,
                sessions::RunRequest {
                    command_id,
                    query: String::new(),
                    input: None,
                    args: None,
                },
                "startup",
            )
            .await
            {
                log::warn!("插件预创建失败：{}", error.code);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn command(code: &str, kind: &str, presentation: &str, instance: &str) -> CommandInfo {
        CommandInfo { id: format!("org.sol.test:{code}"), plugin_id: "org.sol.test".into(), name: code.into(), kind: kind.into(), matches: None, icon_url: String::new(), variant_id: None, development: false, minimizable: kind == "ui" && presentation == "detached", command: serde_json::from_value(json!({"code":code,"name":code,"type":kind,"presentation":presentation,"instance":instance})).unwrap() }
    }

    #[test]
    fn availability_requires_detachable_embedded_and_a_precreatable_enabled_ui() {
        let mut ui = command("page", "ui", "embedded", "multiple");
        let mut settings = Settings::default();
        let check = availability(&[ui.clone()], &settings, &[]);
        assert!(!check.auto_detach && !check.launch_at_startup);
        ui.command.detachable = Some(true);
        assert!(availability(&[ui.clone()], &settings, &[]).auto_detach);
        assert!(availability(&[ui.clone()], &settings, &[ui.id.clone()]).launch_at_startup);
        settings.command_preferences.insert(
            ui.id.clone(),
            crate::settings::CommandPreference {
                enabled: false,
                minimize_to: "inherit".into(),
            },
        );
        assert!(!availability(&[ui.clone()], &settings, &[ui.id.clone()]).launch_at_startup);
        ui.command.presentation = Some("detached".into());
        assert!(!availability(&[ui], &settings, &[]).auto_detach);
    }

    #[test]
    fn startup_uses_recent_enabled_ui_then_first_enabled_embedded_single() {
        let commands = vec![
            command("script", "script", "embedded", "single"),
            command("multiple", "ui", "embedded", "multiple"),
            command("first", "ui", "embedded", "single"),
            command("last", "ui", "detached", "single"),
        ];
        let mut settings = Settings::default();
        assert_eq!(
            startup_command(&commands, &settings, &[]),
            Some(commands[2].id.clone())
        );
        assert_eq!(
            startup_command(
                &commands,
                &settings,
                &[
                    commands[0].id.clone(),
                    commands[3].id.clone(),
                    commands[2].id.clone()
                ]
            ),
            Some(commands[3].id.clone())
        );
        settings.command_preferences.insert(
            commands[3].id.clone(),
            crate::settings::CommandPreference {
                enabled: false,
                minimize_to: "inherit".into(),
            },
        );
        assert_eq!(
            startup_command(&commands, &settings, &[commands[3].id.clone()]),
            Some(commands[2].id.clone())
        );
        settings.command_preferences.insert(
            commands[2].id.clone(),
            crate::settings::CommandPreference {
                enabled: false,
                minimize_to: "inherit".into(),
            },
        );
        assert!(startup_command(&commands, &settings, &[]).is_none());
        assert_eq!(
            startup_command(&commands, &settings, &[commands[1].id.clone()]),
            Some(commands[1].id.clone())
        );
    }
}

mod imp {
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::atomic::Ordering;

    use tauri::{AppHandle, Emitter, Manager};
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

    use crate::error::{HostError, HostResult};
    use crate::settings::{QuickAction, Settings};
    use crate::state::AppState;
    use crate::window;

    fn parse(accelerator: &str) -> Result<Shortcut, String> {
        accelerator
            .parse::<Shortcut>()
            .map_err(|error| format!("无法解析快捷键 {accelerator}：{error}"))
    }

    fn binding_key(accelerator: &str) -> Result<String, String> {
        Ok(parse(accelerator)?.to_string().to_ascii_lowercase())
    }

    fn enabled(actions: &[QuickAction]) -> Vec<&QuickAction> {
        actions.iter().filter(|action| action.enabled).collect()
    }

    pub fn available(state: &AppState, settings: &Settings) -> Vec<QuickAction> {
        let main_hotkey = crate::settings::canonical_accelerator(&settings.hotkey);
        let plugins = state
            .plugins
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        settings
            .quick_actions
            .iter()
            .filter(|action| {
                action.enabled
                    && crate::settings::canonical_accelerator(&action.accelerator) != main_hotkey
                    && action.command_id.as_deref().is_none_or(|id| {
                        !crate::settings::is_plugin_command(id)
                            || (settings
                                .command_preferences
                                .get(id)
                                .is_none_or(|pref| pref.enabled)
                                && plugins.values().any(|plugin| {
                                    plugin.enabled
                                        && plugin.commands.iter().any(|command| command.id == id)
                                }))
                    })
            })
            .cloned()
            .collect()
    }

    pub fn registered(state: &AppState) -> Vec<QuickAction> {
        state
            .quick_bindings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .values()
            .cloned()
            .collect()
    }

    pub fn refresh_plugins(app: &AppHandle) {
        let (retained, next) = {
            let state = app.state::<AppState>();
            let settings = state
                .settings
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let next = available(&state, &settings.value);
            let retained: Vec<_> = registered(&state)
                .into_iter()
                .filter(|action| next.iter().any(|next| next.id == action.id))
                .collect();
            (retained, next)
        };
        if let Err(error) = replace(app, &retained, &next) {
            let _ = app.emit("quick:failed", error);
        }
    }

    fn register(app: &AppHandle, actions: &[&QuickAction]) -> Result<Vec<String>, String> {
        let mut registered: Vec<String> = Vec::new();
        for action in actions {
            let shortcut = parse(&action.accelerator)?;
            if let Err(error) = app.global_shortcut().register(shortcut) {
                for key in &registered {
                    if let Ok(shortcut) = key.parse::<Shortcut>() {
                        let _ = app.global_shortcut().unregister(shortcut);
                    }
                }
                return Err(format!(
                    "快捷动作 {} 注册失败，可能与其他应用冲突：{error}",
                    action.accelerator
                ));
            }
            registered.push(binding_key(&action.accelerator)?);
        }
        Ok(registered)
    }

    fn bindings<'a>(
        actions: impl IntoIterator<Item = &'a QuickAction>,
    ) -> Result<HashMap<String, QuickAction>, String> {
        let mut map = HashMap::new();
        for action in actions {
            map.insert(binding_key(&action.accelerator)?, action.clone());
        }
        Ok(map)
    }

    /// 启动时注册已启用的快捷动作；失败只影响对应绑定，不阻止启动器。
    pub fn setup(app: &AppHandle) {
        let settings = {
            let state = app.state::<AppState>();
            let settings = state
                .settings
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            settings.value.clone()
        };
        let actions = available(&app.state::<AppState>(), &settings);
        let hotkey = settings.hotkey;
        let actions: Vec<&QuickAction> = enabled(&actions)
            .into_iter()
            .filter(|action| {
                crate::settings::canonical_accelerator(&action.accelerator)
                    != crate::settings::canonical_accelerator(&hotkey)
            })
            .collect();
        match register(app, &actions) {
            Ok(_) => {
                let map = bindings(actions.iter().copied()).unwrap_or_default();
                *app.state::<AppState>()
                    .quick_bindings
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = map;
                log::info!("已注册 {} 个快捷动作", actions.len());
            }
            Err(error) => {
                log::warn!("{error}");
                let _ = app.emit("quick:failed", error);
            }
        }
    }

    /// 快捷动作变更时整体重建绑定：先注销旧键，再注册新键；失败时尝试恢复旧键。
    /// 整体重建避免增量 additions 在交换/复用快捷键时漏注册或残留。
    pub fn replace(
        app: &AppHandle,
        previous: &[QuickAction],
        next: &[QuickAction],
    ) -> Result<(), String> {
        let previous_actions: Vec<&QuickAction> =
            previous.iter().filter(|action| action.enabled).collect();
        let previous_map = bindings(previous_actions.iter().copied())?;
        let next_actions: Vec<&QuickAction> = next.iter().filter(|action| action.enabled).collect();
        let next_map = bindings(next_actions.iter().copied())?;

        if app
            .state::<AppState>()
            .hotkey_suspended
            .load(Ordering::SeqCst)
        {
            *app.state::<AppState>()
                .quick_bindings
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = next_map;
            return Ok(());
        }
        let current_map = app
            .state::<AppState>()
            .quick_bindings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        for key in current_map.keys() {
            if let Ok(shortcut) = key.parse::<Shortcut>() {
                let _ = app.global_shortcut().unregister(shortcut);
            }
        }

        let mut registered: Vec<String> = Vec::new();
        for action in &next_actions {
            let shortcut = parse(&action.accelerator)?;
            if let Err(error) = app.global_shortcut().register(shortcut) {
                for key in &registered {
                    if let Ok(shortcut) = key.parse::<Shortcut>() {
                        let _ = app.global_shortcut().unregister(shortcut);
                    }
                }
                for key in previous_map.keys() {
                    if let Ok(shortcut) = key.parse::<Shortcut>() {
                        let _ = app.global_shortcut().register(shortcut);
                    }
                }
                *app.state::<AppState>()
                    .quick_bindings
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = previous_map;
                return Err(format!(
                    "快捷动作 {} 注册失败，可能与其他应用冲突：{error}",
                    action.accelerator
                ));
            }
            registered.push(binding_key(&action.accelerator)?);
        }

        *app.state::<AppState>()
            .quick_bindings
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = next_map;
        log::info!("快捷动作已重建：{} 个启用项", next_actions.len());
        Ok(())
    }

    /// 录制快捷键期间临时注销所有快捷动作，避免按键直接触发已有动作。
    pub fn set_suspended<R: tauri::Runtime>(
        app: &AppHandle<R>,
        suspended: bool,
    ) -> Result<(), String> {
        let keys: Vec<String> = app
            .state::<AppState>()
            .quick_bindings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .keys()
            .cloned()
            .collect();
        let mut failure = None;
        for key in keys {
            let Ok(shortcut) = key.parse::<Shortcut>() else {
                continue;
            };
            if suspended {
                if let Err(error) = app.global_shortcut().unregister(shortcut) {
                    failure.get_or_insert_with(|| error.to_string());
                }
            } else if !app.global_shortcut().is_registered(shortcut)
                && let Err(error) = app.global_shortcut().register(shortcut)
            {
                log::warn!("恢复快捷动作 {key} 失败：{error}");
                failure.get_or_insert_with(|| error.to_string());
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// 全局快捷键按下时分派快捷动作；返回 false 表示不是快捷动作。
    pub fn handle(app: &AppHandle, accelerator: &str) -> bool {
        let key = accelerator.to_ascii_lowercase();
        let action = app
            .state::<AppState>()
            .quick_bindings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&key)
            .cloned();
        let Some(action) = action else {
            return false;
        };
        let app = app.clone();
        if action.kind == "command"
            && let Some(command_id) = action
                .command_id
                .as_deref()
                .filter(|id| crate::settings::is_plugin_command(id))
        {
            if crate::navigation::toggle_plugin_command(&app, command_id) {
                return true;
            }
            let command_id = command_id.to_owned();
            tauri::async_runtime::spawn(async move {
                if !is_current(&app, &action) {
                    return;
                }
                let result = crate::plugins::sessions::start(
                    &app,
                    crate::plugins::sessions::RunRequest {
                        command_id,
                        query: action.query.clone().unwrap_or_default(),
                        input: None,
                        args: None,
                    },
                    "shortcut",
                )
                .await
                .map(|_| ());
                report(&app, &action, result);
            });
            return true;
        }
        tauri::async_runtime::spawn_blocking(move || execute(&app, &action));
        true
    }

    fn execute(app: &AppHandle, action: &QuickAction) {
        if !is_current(app, action) {
            return;
        }
        let result = match action.kind.as_str() {
            "app" => match action.target.as_deref() {
                Some(id) => crate::apps::launch_id(app, &app.state::<AppState>(), id),
                None => Err(HostError::new(
                    "quick_action_invalid",
                    "快捷动作缺少应用目标",
                )),
            },
            "file" | "directory" => open_target(app, action),
            "settings"
                if app
                    .state::<AppState>()
                    .settings_detached
                    .load(Ordering::SeqCst) =>
            {
                window::toggle_detached_settings(app)
            }
            "settings" => crate::navigation::toggle_settings(app),
            "command" => match action.command_id.as_deref() {
                Some(id) => {
                    if crate::navigation::toggle_plugin_command(app, id) {
                        Ok(())
                    } else {
                        crate::actions::run(
                            app,
                            id,
                            action.query.as_deref().unwrap_or(""),
                            action.title.as_deref(),
                            &[],
                        )
                    }
                }
                None => Err(HostError::new(
                    "quick_action_invalid",
                    "快捷动作缺少命令目标",
                )),
            },
            "search" => {
                crate::navigation::toggle_search(app, action.query.clone());
                Ok(())
            }
            "toggle-display" => {
                crate::actions::run(app, "sol:toggle-display", "", action.title.as_deref(), &[])
            }
            "show" => {
                crate::navigation::toggle_main(app);
                Ok(())
            }
            _ => {
                crate::navigation::show_main_from_hotkey(app);
                Ok(())
            }
        };
        report(app, action, result);
    }

    fn is_current(app: &AppHandle, action: &QuickAction) -> bool {
        let state = app.state::<AppState>();
        !state.hotkey_suspended.load(Ordering::SeqCst)
            && binding_key(&action.accelerator).is_ok_and(|key| {
                state
                    .quick_bindings
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .get(&key)
                    == Some(action)
            })
    }

    fn report(app: &AppHandle, action: &QuickAction, result: HostResult<()>) {
        if let Err(error) = result {
            crate::navigation::show_main_from_hotkey(app);
            let _ = app.emit(
                "quick:failed",
                error
                    .detail
                    .clone()
                    .unwrap_or_else(|| error.message.clone()),
            );
            log::warn!("快捷动作执行失败：{error}");
        }
        let _ = app.emit("quick:triggered", action.id.clone());
    }

    fn open_target(app: &AppHandle, action: &QuickAction) -> HostResult<()> {
        let target = action
            .target
            .as_deref()
            .ok_or_else(|| HostError::new("quick_action_invalid", "快捷动作缺少路径目标"))?;
        let path = Path::new(target);
        crate::files::require_known(&app.state::<AppState>(), target)?;
        if !path.exists() {
            return Err(HostError::new(
                crate::files::FILE_NOT_FOUND,
                "快捷动作目标已不存在",
            ));
        }
        crate::platform::open_path(path).map_err(|error| {
            HostError::with_detail(crate::files::FILE_UNAVAILABLE, "无法打开目标", error)
        })?;
        let title = action
            .title
            .clone()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| target.to_string())
            });
        let kind = if path.is_dir() { "directory" } else { "file" };
        let prefix = if path.is_dir() { "dir" } else { "file" };
        let state = app.state::<AppState>();
        let request = crate::usage::UsageRecordRequest {
            key: format!("{prefix}:{}", target.to_lowercase()),
            kind: kind.into(),
            title,
            target: target.to_string(),
        };
        if let Err(error) = state.record_usage(&request) {
            log::warn!("快捷动作使用记录写入失败：{error}");
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn binding_keys_are_case_insensitive() {
            assert_eq!(
                binding_key("Alt+Shift+K").unwrap(),
                binding_key("alt+shift+k").unwrap()
            );
        }
    }
}

pub use imp::*;

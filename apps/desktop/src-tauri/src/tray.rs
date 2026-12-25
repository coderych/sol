mod imp {
    use crate::state::AppState;
    use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    use tauri::{AppHandle, Listener, Manager};

    fn plugin_tray_id(session_id: &str) -> String {
        format!("plugin-tray-{session_id}")
    }

    pub fn plugin_visible(app: &AppHandle, session_id: &str) -> bool {
        app.tray_by_id(&plugin_tray_id(session_id)).is_some()
    }

    pub enum PluginMenuEntry {
        Item { id: String, label: String },
        HostAction { id: &'static str, label: String },
        Separator,
    }

    pub struct PluginMenu {
        pub custom: bool,
        pub entries: Vec<PluginMenuEntry>,
    }

    fn menu_items(
        english: bool,
        detached: bool,
        top: bool,
        autostart: bool,
    ) -> Vec<(&'static str, &'static str, Option<bool>)> {
        let label = |zh, en| if english { en } else { zh };
        let mut items = vec![
            ("sol:show", label("显示 Sol", "Show Sol"), None),
            ("sol:settings", label("设置", "Settings"), None),
            ("sol:plugins", label("插件管理", "Plugins"), None),
            ("sol:quick-center", label("快捷中心", "Quick Center"), None),
        ];
        if detached {
            items.push((
                "sol:settings-detached",
                label("收回独立设置", "Attach Settings"),
                None,
            ));
        }
        items.extend([
            ("separator", "", None),
            (
                "sol:toggle-top",
                label("主窗口置顶", "Always on Top"),
                Some(top),
            ),
            (
                "sol:toggle-autostart",
                label("开机自启", "Launch at Startup"),
                Some(autostart),
            ),
            ("separator", "", None),
            (
                "sol:config",
                label("配置目录", "Configuration Folder"),
                None,
            ),
            ("sol:logs", label("日志", "Logs"), None),
            ("sol:about", label("关于 Sol", "About Sol"), None),
            ("separator", "", None),
            ("sol:quit", label("退出 Sol", "Quit Sol"), None),
        ]);
        items
    }

    fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
        let state = app.state::<AppState>();
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let english = settings.value.language == "en-US";
        let items = menu_items(
            english,
            state
                .settings_detached
                .load(std::sync::atomic::Ordering::SeqCst),
            settings.value.always_on_top,
            settings.value.autostart,
        );
        drop(settings);
        let menu = Menu::new(app)?;
        for (id, title) in crate::plugins::record::tray_entries(app) {
            menu.append(&MenuItem::with_id(
                app,
                format!("record:stop:{id}"),
                if english {
                    format!("Stop recording: {title}")
                } else {
                    format!("停止录制：{title}")
                },
                true,
                None::<&str>,
            )?)?;
        }
        for (id, label, checked) in items {
            if id == "separator" {
                menu.append(&PredefinedMenuItem::separator(app)?)?;
            } else if let Some(checked) = checked {
                menu.append(&CheckMenuItem::with_id(
                    app,
                    id,
                    label,
                    true,
                    checked,
                    None::<&str>,
                )?)?;
            } else {
                menu.append(&MenuItem::with_id(app, id, label, true, None::<&str>)?)?;
            }
        }
        Ok(menu)
    }

    pub fn refresh(app: &AppHandle) {
        if let Some(tray) = app.tray_by_id("sol-tray")
            && let Err(error) = menu(app).and_then(|menu| tray.set_menu(Some(menu)))
        {
            log::warn!("刷新托盘菜单失败：{error}");
        }
    }

    pub fn show_plugin(
        app: &AppHandle,
        session_id: &str,
        title: &str,
        icon: Option<tauri::image::Image<'static>>,
        menu: Option<PluginMenu>,
    ) -> tauri::Result<()> {
        let id = plugin_tray_id(session_id);
        if let Some(tray) = app.tray_by_id(&id) {
            tray.set_tooltip(Some(title))?;
            return Ok(());
        }
        let mut builder = TrayIconBuilder::with_id(id)
            .tooltip(title)
            .show_menu_on_left_click(false);
        if let Some(icon) = icon.or_else(|| app.default_window_icon().cloned()) {
            builder = builder.icon(icon);
        }
        let mut custom_menu = false;
        if let Some(menu_config) = menu {
            custom_menu = menu_config.custom;
            let menu = Menu::new(app)?;
            for entry in menu_config.entries {
                match entry {
                    PluginMenuEntry::Item { id, label } => {
                        menu.append(&MenuItem::with_id(
                            app,
                            format!("plugin-tray:{session_id}:{id}"),
                            label,
                            true,
                            None::<&str>,
                        )?)?;
                    }
                    PluginMenuEntry::HostAction { id, label } => {
                        menu.append(&MenuItem::with_id(
                            app,
                            format!("plugin-tray:{session_id}:{id}"),
                            label,
                            true,
                            None::<&str>,
                        )?)?;
                    }
                    PluginMenuEntry::Separator => {
                        menu.append(&PredefinedMenuItem::separator(app)?)?;
                    }
                }
            }
            builder = builder.menu(&menu);
        }
        let session_id = session_id.to_owned();
        let menu_session_id = session_id.clone();
        builder
            .on_tray_icon_event(move |tray, event| {
                if matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                ) {
                    let app = tray.app_handle().clone();
                    let session_id = session_id.clone();
                    tauri::async_runtime::spawn(async move {
                        let state = app.state::<AppState>();
                        let _mutation = state.plugins.mutation.lock().await;
                        if let Ok(session) = crate::plugins::sessions::get(&app, &session_id)
                            && let Err(error) =
                                crate::plugins::sessions::show_from(&app, &session, Some("tray"))
                        {
                            log::warn!("从插件托盘恢复窗口失败：{}", error.message);
                        }
                    });
                }
            })
            .on_menu_event(move |app, event| {
                let prefix = format!("plugin-tray:{}:", menu_session_id);
                let Some(action) = event.id().as_ref().strip_prefix(&prefix) else {
                    return;
                };
                if custom_menu {
                    if let Ok(session) = crate::plugins::sessions::get(app, &menu_session_id) {
                        crate::plugins::sessions::event(
                            app,
                            &session,
                            "context-menu",
                            &serde_json::json!({"id": action, "event": "click"}),
                        );
                    }
                    return;
                }
                let app = app.clone();
                let session_id = menu_session_id.clone();
                match action {
                    "show" => {
                        tauri::async_runtime::spawn(async move {
                            let state = app.state::<AppState>();
                            let _mutation = state.plugins.mutation.lock().await;
                            if let Ok(session) = crate::plugins::sessions::get(&app, &session_id)
                                && let Err(error) = crate::plugins::sessions::show_from(
                                    &app,
                                    &session,
                                    Some("tray"),
                                )
                            {
                                log::warn!("从插件托盘菜单恢复窗口失败：{}", error.message);
                            }
                        });
                    }
                    "close" => {
                        tauri::async_runtime::spawn(async move {
                            if let Ok(session) = crate::plugins::sessions::get(&app, &session_id)
                                && let Err(error) = crate::plugins::sessions::request_close(
                                    &app, &session, None, false, "closed",
                                )
                                .await
                            {
                                log::warn!("从插件托盘菜单关闭窗口失败：{}", error.message);
                            }
                        });
                    }
                    _ => {}
                }
            })
            .build(app)?;
        Ok(())
    }

    pub fn hide_plugin(app: &AppHandle, session_id: &str) {
        let _ = app.remove_tray_by_id(&plugin_tray_id(session_id));
    }

    /// 托盘与搜索、快捷动作委托同一宿主服务；后台调度避免原生菜单回调创建 WebView。
    pub fn setup(app: &AppHandle) -> tauri::Result<()> {
        let handle = app.clone();
        app.listen("settings:window-state", move |_| refresh(&handle));
        let mut builder = TrayIconBuilder::with_id("sol-tray")
            .menu(&menu(app)?)
            .tooltip("Sol")
            .show_menu_on_left_click(false);
        if let Some(icon) = app.default_window_icon() {
            builder = builder.icon(icon.clone());
        }
        #[cfg(target_os = "macos")]
        {
            builder = builder.icon_as_template(true);
        }
        builder
            .on_menu_event(|app, event| {
                let app = app.clone();
                let id = event.id().as_ref().to_string();
                if let Some(id) = id.strip_prefix("record:stop:") {
                    let id = id.to_owned();
                    tauri::async_runtime::spawn(async move {
                        if let Err(error) = crate::plugins::record::tray_stop(&app, &id).await {
                            log::warn!("托盘录制操作失败：{}", error.message);
                        }
                    });
                    return;
                }
                if id.starts_with("plugin-tray:") {
                    return;
                }
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(error) = crate::actions::run(&app, &id, "", None, &[]) {
                        log::warn!("托盘动作失败：{error}");
                        let _ = crate::plugins::toast::notify(
                            &app,
                            "Sol",
                            &error.message,
                            "error",
                            None,
                        );
                    }
                });
            })
            .on_tray_icon_event(|tray, event| {
                if matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                ) {
                    crate::navigation::show_main_from_hotkey(tray.app_handle());
                }
            })
            .build(app)?;
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn menu_is_complete_and_uses_host_actions_and_current_checks() {
            let entries = menu_items(false, true, true, false);
            for id in [
                "sol:show",
                "sol:settings",
                "sol:quick-center",
                "sol:toggle-top",
                "sol:toggle-autostart",
                "sol:config",
                "sol:logs",
                "sol:about",
                "sol:quit",
                "sol:settings-detached",
            ] {
                assert!(entries.iter().any(|entry| entry.0 == id));
            }
            for id in [
                "sol:settings",
                "sol:quick-center",
                "sol:config",
                "sol:logs",
                "sol:about",
                "sol:quit",
            ] {
                assert!(crate::settings::HOST_COMMANDS.contains(&id));
            }
            assert_eq!(
                entries
                    .iter()
                    .find(|entry| entry.0 == "sol:toggle-top")
                    .unwrap()
                    .2,
                Some(true)
            );
            assert_eq!(
                entries
                    .iter()
                    .find(|entry| entry.0 == "sol:toggle-autostart")
                    .unwrap()
                    .2,
                Some(false)
            );
            assert!(
                !menu_items(true, false, false, true)
                    .iter()
                    .any(|entry| entry.0 == "sol:settings-detached")
            );
        }
    }
}

pub use imp::*;

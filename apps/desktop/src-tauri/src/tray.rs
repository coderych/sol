use tauri::AppHandle;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use crate::window;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayAction {
    Show,
    Settings,
    Quit,
    Ignore,
}

fn action_for(id: &str) -> TrayAction {
    match id {
        "show" => TrayAction::Show,
        "settings" => TrayAction::Settings,
        "quit" => TrayAction::Quit,
        _ => TrayAction::Ignore,
    }
}

/// 托盘常驻入口：显示、设置与真正退出；退出后系统快捷键随之释放。
pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "显示 Sol", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "设置", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 Sol", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &settings, &quit])?;

    let mut builder = TrayIconBuilder::with_id("sol-tray")
        .menu(&menu)
        .tooltip("Sol")
        .show_menu_on_left_click(false);

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    #[cfg(target_os = "macos")]
    {
        builder = builder.icon_as_template(true);
    }

    let handle = app.clone();
    builder
        .on_menu_event(|app, event| match action_for(event.id().as_ref()) {
            TrayAction::Show => window::show_main(app),
            TrayAction::Settings => {
                let app = app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(error) = window::show_settings(&app) {
                        log::warn!("无法打开设置：{error}");
                    }
                });
            }
            TrayAction::Quit => {
                crate::window::remember_main(app);
                app.exit(0)
            }
            TrayAction::Ignore => {}
        })
        .on_tray_icon_event(move |_tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                window::show_main(&handle);
            }
        })
        .build(app)?;
    log::info!("系统托盘已创建");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_menu_ids_to_actions() {
        assert_eq!(action_for("show"), TrayAction::Show);
        assert_eq!(action_for("settings"), TrayAction::Settings);
        assert_eq!(action_for("quit"), TrayAction::Quit);
        assert_eq!(action_for("unknown"), TrayAction::Ignore);
    }
}

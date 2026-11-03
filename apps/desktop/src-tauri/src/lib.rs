mod apps;
mod clipboard;
mod commands;
mod diagnostics;
mod error;
mod files;
mod grants;
mod hotkey;
mod maintenance;
mod paths;
mod platform;
pub mod plugin_runtime;
mod plugins;
mod quick_actions;
mod settings;
mod state;
mod tray;
mod usage;
mod window;

use std::sync::atomic::Ordering;
use std::time::Instant;

use tauri::Manager;
use tauri_plugin_global_shortcut::ShortcutState;

use crate::state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let started = Instant::now();
    let log_plugin = tauri_plugin_log::Builder::default()
        .targets([
            tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
            tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Folder {
                path: paths::log_dir(),
                file_name: Some("sol.log".into()),
            }),
        ])
        .level(log::LevelFilter::Info)
        .build();

    let builder = tauri::Builder::default()
        .on_menu_event(|app, event| plugins::runtime::handle_menu_event(app, event.id().as_ref()))
        .plugin(log_plugin)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let state = app.state::<AppState>();
                        if state.hotkey_suspended.load(Ordering::SeqCst) {
                            return;
                        }
                        if quick_actions::handle(app, &_shortcut.to_string()) {
                            return;
                        }
                        window::toggle_main(app);
                    }
                })
                .build(),
        );
    let builder = plugins::register_protocol(builder);
    builder
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let handle = app.handle().clone();
            let settings = settings::load(&handle)?;
            paths::allow_asset_scope(&handle);
            {
                let icons = paths::cache_dir().join("icons");
                std::thread::spawn(move || apps::compact_icon_cache(&icons));
            }
            app.manage(AppState::new(settings, Default::default()));
            {
                let state = app.state::<AppState>();
                state.attach_usage(usage::open());
            }
            plugins::load_all(&handle);

            let baseline = clipboard::capture_initial();
            let sequence = baseline.sequence;
            {
                let state = app.state::<AppState>();
                *state
                    .clipboard
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = baseline;
            }

            window::setup(&handle)?;
            let log_level = {
                let state = app.state::<AppState>();
                let settings = state
                    .settings
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                settings.value.log_level.clone()
            };
            commands::apply_log_level(&log_level);
            hotkey::setup(&handle);
            quick_actions::setup(&handle);
            tray::setup(&handle)?;
            apps::start_monitor(&handle);
            files::start_monitor(&handle);
            clipboard::start_monitor(handle.clone(), sequence);
            commands::reconcile_autostart(&handle);
            let cold_start = started.elapsed().as_millis() as u64;
            app.state::<AppState>()
                .metrics
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .cold_start_ms = Some(cold_start);
            log::info!("冷启动完成：{cold_start} ms");
            Ok(())
        })
        .on_window_event(window::handle_window_event)
        .invoke_handler(tauri::generate_handler![
            apps::apps_list,
            apps::apps_rescan,
            apps::apps_launch,
            apps::apps_icon,
            apps::paths_inspect,
            apps::revoke_path_token,
            apps::file_icon,
            apps::image_preview,
            commands::settings_get,
            commands::settings_save,
            commands::settings_reset,
            commands::hotkey_status,
            hotkey::hotkey_set_recording,
            commands::window_show_settings,
            commands::app_quit,
            window::window_show,
            window::window_hide,
            window::window_toggle,
            window::window_set_size,
            window::window_set_blur_suppressed,
            window::window_open_settings,
            window::window_control,
            clipboard::clipboard_latest,
            clipboard::clipboard_read,
            clipboard::clipboard_write_text,
            clipboard::release_cached_asset,
            diagnostics::app_info,
            diagnostics::diagnostics_export,
            diagnostics::performance_metrics,
            files::files_state,
            files::files_search,
            files::files_rescan,
            files::files_icon,
            files::files_open,
            files::files_reveal,
            files::reveal_target,
            files::open_url,
            maintenance::maintenance_run,
            maintenance::pick_directory,
            commands::usage_list,
            commands::usage_remove,
            commands::notify_error,
            commands::usage_record,
            commands::commands_run,
            plugins::plugins_list,
            plugins::plugins_install,
            plugins::plugins_set_enabled,
            plugins::plugins_uninstall,
            plugins::plugins_settings_get,
            plugins::plugins_settings_save,
            plugins::plugins_settings_reset,
            plugins::plugins_secret,
            plugins::plugins_set_secret,
            plugins::plugins_remove_secret,
            plugins::plugins_match,
            plugins::plugins_run,
            plugins::plugins_show_menu,
            plugins::plugins_set_panel_bounds,
            plugins::plugins_sub_input,
            plugins::plugins_close_view,
            plugins::plugins_reload_view,
            plugins::plugins_detach_view,
            plugins::plugins_attach_view,
            plugins::plugins_session_info,
            plugins::plugins_set_command_enabled,
            plugins::plugins_set_preferred_text_search,
            plugins::plugins_open_settings,
            plugins::plugin_shell_control,
            plugins::runtime::plugin_bridge,
        ])
        .run(tauri::generate_context!())
        .expect("无法启动 Sol");
}

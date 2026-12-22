#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
compile_error!("Sol 仅支持 Windows、macOS 和 Linux");

mod actions;
mod apps;
mod backup;
mod clipboard;
mod commands;
mod config_write;
mod diagnostics;
mod error;
mod files;
mod grants;
mod hotkey;
mod logging;
mod maintenance;
mod navigation;
mod paths;
mod platform;
pub mod plugins;
mod quick_actions;
mod search_index;
mod settings;
mod settings_service;
mod settings_watch;
mod state;
mod system_settings;
mod tray;
mod usage;
mod util;
mod window;
mod workspace;

use std::sync::atomic::Ordering;
use std::time::Instant;

use tauri::Manager;
use tauri_plugin_global_shortcut::ShortcutState;

use crate::state::AppState;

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
        // 允许运行期切换日志等级；实际阈值由 logging 模块的原子过滤器控制。
        .level(log::LevelFilter::Trace)
        .filter(logging::enabled)
        .build();

    #[cfg(target_os = "macos")]
    let builder = tauri::Builder::default()
        .activate_ignoring_other_apps(false)
        .register_uri_scheme_protocol("sol-plugin", plugins::protocol::response)
        .plugin(log_plugin)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init());
    #[cfg(not(target_os = "macos"))]
    let builder = tauri::Builder::default()
        .register_uri_scheme_protocol("sol-plugin", plugins::protocol::response)
        .plugin(log_plugin)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init());
    let builder = builder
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
                        navigation::toggle_main(app);
                    }
                })
                .build(),
        );
    let builder = builder.setup(move |app| {
        #[cfg(target_os = "macos")]
        crate::platform::set_app_icon();
        let handle = app.handle().clone();
        backup::startup(&paths::root())?;
        let settings = settings::load(&handle)?;
        settings_service::apply_log_level(&settings.value.log_level);
        if let Err(error) = plugins::market::init_official_market(&handle) {
            log::warn!("官方市场目录初始化失败：{}", error.code);
        }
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
        // 卸载恢复可能已清除偏好，启动预创建前读取最终确认的设置并同步设置源与快捷键状态。
        let mut settings = settings::load(&handle)?;
        if let Err(error) = plugins::market::seed_official_source(&mut settings) {
            log::warn!("官方市场源播种失败：{}", error.code);
        }
        let settings_source = settings::read_external(&settings.file).ok().flatten();
        let log_level = settings.value.log_level.clone();
        let hotkey_accelerator = settings.value.hotkey.clone();
        {
            let state = app.state::<AppState>();
            *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings;
            *state
                .settings_source
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = settings_source;
            state
                .hotkey
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .accelerator = hotkey_accelerator;
        }
        settings_service::apply_log_level(&log_level);
        if let Err(error) = clipboard::history::recover(&handle) {
            log::warn!("剪贴板历史恢复失败：{}", error.code);
        }
        if let Err(error) = plugins::assets::recover_startup(&handle) {
            log::warn!("临时资产清理失败：{}", error.code);
        }
        if let Err(error) = plugins::record::recover_startup(&handle) {
            log::warn!("录制任务恢复失败：{}", error.code);
        }
        if let Err(error) = plugins::secrets::recover(&paths::root()) {
            log::warn!("孤立凭据清理失败：{}", error.code);
        }

        {
            let baseline = clipboard::capture_initial();
            let sequence = baseline.sequence;
            {
                let state = app.state::<AppState>();
                *state
                    .clipboard
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = baseline;
            }
            clipboard::start_monitor(handle.clone(), sequence);
        }

        window::setup(&handle)?;
        {
            hotkey::setup(&handle);
            quick_actions::setup(&handle);
            if let Err(error) = tray::setup(&handle) {
                log::warn!("系统托盘初始化失败，已降级为无托盘运行：{error}");
            }
            #[cfg(target_os = "macos")]
            crate::platform::warn_if_translocated(&handle);
        }
        plugins::notification::prepare(&handle);
        {
            apps::start_monitor(&handle);
            files::start_monitor(&handle);
        }
        plugins::config_watch::start(&handle);
        plugins::idle::start(&handle);
        plugins::preferences::start(&handle);
        plugins::schedule::init(&handle, &app.state::<AppState>().plugins.schedules);
        {
            settings_service::reconcile_autostart(&handle);
            settings_watch::start(&handle);
            workspace::start(&handle);
        }
        let cold_start = started.elapsed().as_millis() as u64;
        app.state::<AppState>()
            .metrics
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .cold_start_ms = Some(cold_start);
        log::info!("冷启动完成：{cold_start} ms");
        Ok(())
    });
    let builder = builder
        .on_window_event(window::handle_window_event)
        .invoke_handler(tauri::generate_handler![
            plugins::plugins_list,
            plugins::plugins_stop,
            backup::service::backups_export,
            backup::service::backups_prepare,
            backup::service::backups_discard,
            backup::service::backups_schedule,
            backup::service::backups_status,
            backup::service::backups_pick,
            plugins::plugins_commands,
            plugins::plugins_settings_save,
            plugins::secrets::plugins_secret,
            plugins::http::plugins_http_authorize,
            plugins::sessions::plugins_settings_open,
            plugins::plugins_pick,
            plugins::sessions::plugins_run,
            plugins::dynamic_commands::search_plugin_suggestions,
            plugins::dynamic_commands::select_plugin_suggestion,
            plugins::sessions::plugin_session,
            plugins::sessions::plugin_shell_ready,
            plugins::sessions::plugin_control,
            plugins::sessions::plugin_bounds,
            plugins::bridge::plugin_bridge,
            plugins::toast::toast_overlay_ready,
            plugins::toast::toast_overlay_resize,
            plugins::toast::toast_overlay_hide,
            plugins::confirm::confirm_dialog_ready,
            plugins::confirm::confirm_dialog_show,
            plugins::confirm::confirm_dialog_resolve,
            plugins::assets::plugin_binary,
            plugins::distribution::plugins_prepare,
            plugins::market::plugins_market,
            plugins::market::plugins_market_prepare,
            plugins::distribution::plugins_discard,
            plugins::distribution::plugins_install,
            plugins::distribution::plugins_enable,
            plugins::distribution::plugins_uninstall,
            plugins::schedule::schedules_list,
            plugins::schedule::schedule_set_enabled,
            plugins::schedule::schedule_run_now,
            plugins::schedule::schedule_remove_host,
            plugins::schedule::schedule_clear_runs,
            search_index::search_candidates,
            apps::apps_list,
            apps::apps_rescan,
            apps::apps_launch,
            apps::apps_icon,
            system_settings::system_settings_icon,
            apps::paths_inspect,
            apps::revoke_path_token,
            apps::file_icon,
            apps::image_preview,
            commands::settings_get,
            window::settings_transfer,
            window::settings_transfer_get,
            window::settings_section_get,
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
            window::window_search_geometry,
            navigation::window_escape,
            navigation::window_search,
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
            files::files_rescan,
            files::files_icon,
            files::files_open,
            files::files_reveal,
            files::reveal_target,
            files::open_url,
            maintenance::maintenance_run,
            maintenance::pick_directory,
            commands::usage_list,
            commands::pinned_list,
            commands::pinned_set,
            commands::usage_remove,
            commands::notify_error,
            commands::usage_record,
            commands::commands_run,
            workspace::workspace_status,
            workspace::workspace_overview,
            workspace::workspace_authenticate,
            workspace::workspace_cancel_github,
            workspace::workspace_sign_out,
            workspace::workspace_update,
            workspace::workspace_run,
            workspace::workspace_prepare_plugin,
        ]);
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut app = builder
        .build(tauri::generate_context!())
        .expect("无法启动 Sol");
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    app.run(|app, event| {
        if let tauri::RunEvent::ExitRequested { api, .. } = event
            && let Err(error) = plugins::scroll::ensure_quiescent(app, None)
                .and_then(|_| plugins::record::ensure_quiescent(app, None))
        {
            api.prevent_exit();
            log::warn!("退出被未处理的捕获任务阻止：{}", error.message);
        }
    });
}

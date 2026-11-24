use super::*;
use std::sync::{Arc, Mutex};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{Listener, WebviewWindowBuilder};

// Tauri's MockRuntime links TaskDialogIndirect on Windows. Unlike the application
// executable, the unit-test binary needs its own Common Controls v6 manifest.
#[cfg(target_os = "windows")]
#[used]
#[unsafe(link_section = ".drectve")]
static WINDOWS_TEST_MANIFEST: [u8; 168] = *b" /MANIFESTDEPENDENCY:\"type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'\" ";

fn test_app() -> tauri::App<MockRuntime> {
    test_app_with_settings(true)
}

#[test]
fn focus_on_a_plugin_window_does_not_hide_the_launcher_or_settings() {
    // 焦点从 main 移到分离插件窗口：插件窗口获得焦点，不属于“离开应用”。
    assert!(same_app_window_focused(
        MAIN_LABEL,
        [
            (MAIN_LABEL, false),
            (SETTINGS_LABEL, false),
            ("plugin-window-session", true),
        ]
    ));
    // 焦点从分离设置移到插件窗口或主窗口时同样保持显示。
    for focused in [MAIN_LABEL, "plugin-window-session"] {
        assert!(same_app_window_focused(
            SETTINGS_LABEL,
            [
                (MAIN_LABEL, focused == MAIN_LABEL),
                ("plugin-window-session", focused == "plugin-window-session"),
            ]
        ));
    }
    // 分离插件窗口自身失焦但主窗口仍聚焦：窗口之间互不牵连。
    assert!(same_app_window_focused(
        "plugin-window-session",
        [(MAIN_LABEL, true)]
    ));
}

#[test]
fn focus_outside_the_app_still_hides_the_launcher() {
    let windows = [
        (MAIN_LABEL, false),
        (SETTINGS_LABEL, false),
        ("plugin-window-session", false),
    ];
    assert!(!same_app_window_focused(MAIN_LABEL, windows));
    assert_eq!(
        blur_action(MAIN_LABEL, true, false, false, false),
        Some(BlurAction::Hide)
    );
    assert_eq!(
        blur_action(SETTINGS_LABEL, true, false, false, false),
        Some(BlurAction::Minimize)
    );
}

#[test]
fn launcher_layer_is_opt_in_and_blur_hiding_is_independent() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    assert_eq!(config["app"]["windows"][0]["alwaysOnTop"], false);
    let mut values = serde_json::to_value(crate::settings::Settings::default()).unwrap();
    assert_eq!(values["alwaysOnTop"], false);
    values["alwaysOnTop"] = serde_json::json!(true);
    assert!(crate::settings::validated(&values).unwrap().always_on_top);
    assert_eq!(
        blur_action(MAIN_LABEL, true, false, true, false),
        Some(BlurAction::Hide)
    );
    assert_eq!(blur_delay("never", 200), None);
}

#[test]
fn focus_loss_does_not_wait_for_the_settings_lock() {
    let app = test_app();
    let settings = app.state::<AppState>();
    let guard = settings.settings.lock().unwrap();
    let window = app.get_window(MAIN_LABEL).unwrap();
    let (done, completed) = std::sync::mpsc::channel();
    let callback = std::thread::spawn(move || {
        handle_window_event(&window, &WindowEvent::Focused(false));
        done.send(()).unwrap();
    });
    let returned = completed.recv_timeout(Duration::from_millis(200)).is_ok();
    drop(guard);
    callback.join().unwrap();
    assert!(returned, "失焦回调不能等待后台持有的设置锁");
}

fn test_app_with_settings(precreate: bool) -> tauri::App<MockRuntime> {
    let settings = crate::settings::SettingsState {
        value: Default::default(),
        revision: 0,
        diagnostics: Vec::new(),
        file: Default::default(),
    };
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    let mut context = mock_context(noop_assets());
    context.config_mut().app.windows =
        serde_json::from_value(config["app"]["windows"].clone()).unwrap();
    let app = mock_builder()
        .manage(AppState::new(settings, Default::default()))
        .build(context)
        .unwrap();
    for label in [MAIN_LABEL, SETTINGS_LABEL] {
        if label == SETTINGS_LABEL && !precreate {
            continue;
        }
        WebviewWindowBuilder::new(&app, label, Default::default())
            .build()
            .unwrap();
    }
    app
}

#[test]
fn inline_settings_does_not_allocate_a_detached_webview() {
    let app = test_app_with_settings(false);
    setup(app.handle()).unwrap();
    show_settings(app.handle()).unwrap();
    assert!(app.get_webview_window(SETTINGS_LABEL).is_none());
    assert_eq!(app.webviews().len(), 1);
}

#[test]
fn settings_transfer_is_owned_by_the_host_and_failure_keeps_the_source_window() {
    let app = test_app_with_settings(false);
    let view = SettingsViewState {
        value: Default::default(),
        revision: 3,
        section: "shortcuts".into(),
        search: "草稿".into(),
        scrolls: [("shortcuts".into(), 180.0)].into(),
        navigation_scroll: 12.0,
    };
    assert!(transfer_settings(app.handle(), MAIN_LABEL, view.clone()).is_err());
    assert!(app.get_window(MAIN_LABEL).is_some());
    assert!(
        app.state::<AppState>()
            .settings_transfer
            .lock()
            .unwrap()
            .is_none()
    );
    transfer_settings(app.handle(), SETTINGS_LABEL, view).unwrap();
    let state = app.state::<AppState>();
    let transfer = state.settings_transfer.lock().unwrap();
    let transfer = transfer.as_ref().unwrap();
    assert_eq!(transfer.target, SETTINGS_LABEL);
    assert_eq!(transfer.view.search, "草稿");
    assert_eq!(transfer.view.scrolls["shortcuts"], 180.0);
}

#[test]
fn detached_settings_is_created_on_first_use_and_reused_after_hiding() {
    let app = test_app_with_settings(false);
    open_settings(app.handle()).unwrap();
    assert_eq!(app.webviews().len(), 2);
    let shown = shown_windows(&app);
    hide_detached_settings(app.handle(), &app.get_window(SETTINGS_LABEL).unwrap());
    open_settings(app.handle()).unwrap();
    assert_eq!(app.webviews().len(), 2);
    assert_eq!(*shown.lock().unwrap(), [SETTINGS_LABEL]);
}

#[test]
fn opening_detached_settings_hides_the_launcher() {
    let app = test_app_with_settings(false);
    let hidden = Arc::new(Mutex::new(0));
    {
        let events = hidden.clone();
        app.listen("window:hidden", move |_| *events.lock().unwrap() += 1);
    }
    open_settings(app.handle()).unwrap();
    // 宿主窗口之间切焦点时失焦处理不隐藏启动器，分离设置打开后必须显式收起。
    assert_eq!(*hidden.lock().unwrap(), 1);
}

#[test]
fn repeated_open_during_creation_does_not_create_a_duplicate_window() {
    let app = test_app_with_settings(false);
    app.state::<AppState>()
        .settings_window_creating
        .store(true, Ordering::SeqCst);
    open_settings(app.handle()).unwrap();
    assert!(app.get_window(SETTINGS_LABEL).is_none());
    app.state::<AppState>()
        .settings_window_creating
        .store(false, Ordering::SeqCst);
    open_settings(app.handle()).unwrap();
    assert_eq!(app.webviews().len(), 2);
    assert!(
        !app.state::<AppState>()
            .settings_window_creating
            .load(Ordering::SeqCst)
    );
}

fn shown_windows(app: &tauri::App<MockRuntime>) -> Arc<Mutex<Vec<String>>> {
    let shown = Arc::new(Mutex::new(Vec::new()));
    for label in [MAIN_LABEL, SETTINGS_LABEL] {
        let events = shown.clone();
        app.get_webview_window(label)
            .unwrap()
            .listen("window:shown", move |_| {
                events.lock().unwrap().push(label.to_string());
            });
    }
    shown
}

#[test]
fn blur_policy_respects_never_immediate_and_delay_bounds() {
    assert_eq!(blur_delay("never", 200), None);
    assert_eq!(blur_delay("always", 2000), Some(Duration::from_millis(80)));
    for (requested, expected) in [
        (-1, 100),
        (100, 100),
        (650, 650),
        (2000, 2000),
        (9000, 2000),
    ] {
        assert_eq!(
            blur_delay("delay", requested),
            Some(Duration::from_millis(expected))
        );
    }
}

#[test]
fn launcher_hides_but_detached_window_minimizes_to_preserve_the_taskbar_entry() {
    assert_eq!(
        blur_action(MAIN_LABEL, true, false, true, false),
        Some(BlurAction::Hide)
    );
    assert_eq!(
        blur_action(SETTINGS_LABEL, true, false, false, false),
        Some(BlurAction::Minimize)
    );
}

#[test]
fn pinning_prevents_blur_minimization_and_unpinning_restores_it() {
    assert_eq!(blur_action(SETTINGS_LABEL, true, false, true, false), None);
    assert_eq!(
        blur_action(SETTINGS_LABEL, true, false, false, false),
        Some(BlurAction::Minimize)
    );
}

#[test]
fn blur_does_nothing_after_refocus_while_hidden_or_while_a_menu_is_open() {
    for label in [MAIN_LABEL, SETTINGS_LABEL] {
        for (visible, focused, suppressed) in [
            (true, true, false),
            (false, false, false),
            (true, false, true),
        ] {
            assert_eq!(
                blur_action(label, visible, focused, false, suppressed),
                None
            );
        }
    }
    assert_eq!(blur_action("other", true, false, false, false), None);
}

#[test]
fn shortcut_and_tray_entry_points_show_only_the_launcher_even_when_settings_are_detached() {
    let app = test_app();
    app.state::<AppState>()
        .settings_detached
        .store(true, Ordering::SeqCst);
    let shown = shown_windows(&app);
    let hidden = Arc::new(Mutex::new(Vec::new()));
    {
        let events = hidden.clone();
        app.listen("window:hidden", move |_| {
            events.lock().unwrap().push(MAIN_LABEL.to_string());
        });
    }

    // 托盘和主快捷键都只显示启动器；MockRuntime 的窗口可见但未聚焦时不隐藏。
    show_main(app.handle());
    assert_eq!(*shown.lock().unwrap(), [MAIN_LABEL]);
    assert!(!window_should_hide(true, false, false));
    show_main(app.handle());
    assert_eq!(*shown.lock().unwrap(), [MAIN_LABEL, MAIN_LABEL]);
    assert!(hidden.lock().unwrap().is_empty());
    assert!(
        app.state::<AppState>()
            .settings_detached
            .load(Ordering::SeqCst)
    );
}

#[test]
fn detached_window_can_reopen_without_showing_the_launcher_or_clearing_its_mode() {
    let app = test_app();
    let shown = shown_windows(&app);
    open_settings(app.handle()).unwrap();
    control_window(app.handle(), SETTINGS_LABEL, "minimize").unwrap();
    assert!(
        app.state::<AppState>()
            .settings_detached
            .load(Ordering::SeqCst)
    );
    open_settings(app.handle()).unwrap();
    assert_eq!(*shown.lock().unwrap(), [SETTINGS_LABEL, SETTINGS_LABEL]);
}

#[test]
fn separation_shortcut_toggles_back_after_the_frontend_transfers_its_state() {
    let app = test_app();
    let shown = shown_windows(&app);
    let requests = Arc::new(Mutex::new(0));
    let count = requests.clone();
    app.get_webview_window(SETTINGS_LABEL)
        .unwrap()
        .listen("settings:attach-request", move |_| {
            *count.lock().unwrap() += 1;
        });
    let navigated = Arc::new(Mutex::new(0));
    let count = navigated.clone();
    app.get_webview_window(MAIN_LABEL)
        .unwrap()
        .listen("nav:settings", move |_| {
            *count.lock().unwrap() += 1;
        });
    toggle_settings_detached(app.handle()).unwrap();
    assert!(
        app.state::<AppState>()
            .settings_detached
            .load(Ordering::SeqCst)
    );
    toggle_settings_detached(app.handle()).unwrap();
    assert_eq!(*requests.lock().unwrap(), 1);
    // 直到前端转存草稿后确认 attach，才隐藏分离窗口。
    assert!(
        app.state::<AppState>()
            .settings_detached
            .load(Ordering::SeqCst)
    );
    control_window(app.handle(), SETTINGS_LABEL, "attach").unwrap();
    assert!(
        !app.state::<AppState>()
            .settings_detached
            .load(Ordering::SeqCst)
    );
    // MockRuntime 的 is_visible 固定返回 true；验证实际路由状态与显示事件。
    assert_eq!(*shown.lock().unwrap(), [SETTINGS_LABEL, MAIN_LABEL]);
    assert_eq!(*navigated.lock().unwrap(), 1);
}

#[test]
fn titlebar_close_hides_detached_settings_without_waking_the_launcher() {
    let app = test_app();
    open_settings(app.handle()).unwrap();
    let shown = shown_windows(&app);
    control_window(app.handle(), SETTINGS_LABEL, "close").unwrap();
    assert!(
        app.state::<AppState>()
            .settings_detached
            .load(Ordering::SeqCst)
    );
    assert!(shown.lock().unwrap().is_empty());
    show_settings(app.handle()).unwrap();
    assert_eq!(*shown.lock().unwrap(), [SETTINGS_LABEL]);
}

#[test]
fn window_shortcuts_only_hide_the_focused_unminimized_window() {
    for (visible, focused, minimized, hides) in [
        (false, false, false, false),
        (true, false, false, false),
        (true, true, true, false),
        (true, true, false, true),
    ] {
        assert_eq!(window_should_hide(visible, focused, minimized), hides);
    }
}

#[test]
fn detached_settings_shortcut_restores_its_window_without_opening_the_launcher() {
    let app = test_app();
    open_settings(app.handle()).unwrap();
    hide_detached_settings(app.handle(), &app.get_window(SETTINGS_LABEL).unwrap());
    assert!(
        app.state::<AppState>()
            .settings_detached
            .load(Ordering::SeqCst)
    );
    let shown = shown_windows(&app);
    toggle_detached_settings(app.handle()).unwrap();
    assert_eq!(*shown.lock().unwrap(), [SETTINGS_LABEL]);
    assert!(
        app.state::<AppState>()
            .settings_detached
            .load(Ordering::SeqCst)
    );
}

#[test]
fn settings_entry_reuses_detached_window_until_explicitly_attached() {
    let app = test_app();
    let shown = shown_windows(&app);
    open_settings(app.handle()).unwrap();
    show_settings(app.handle()).unwrap();
    assert_eq!(*shown.lock().unwrap(), [SETTINGS_LABEL, SETTINGS_LABEL]);
    control_window(app.handle(), SETTINGS_LABEL, "attach").unwrap();
    shown.lock().unwrap().clear();
    show_settings(app.handle()).unwrap();
    assert_eq!(*shown.lock().unwrap(), [MAIN_LABEL]);
}

#[test]
fn destroying_detached_settings_does_not_wake_the_launcher() {
    let app = test_app();
    open_settings(app.handle()).unwrap();
    let shown = shown_windows(&app);
    let settings = app.get_webview_window(SETTINGS_LABEL).unwrap();
    handle_window_event(&settings.as_ref().window(), &WindowEvent::Destroyed);
    assert!(
        !app.state::<AppState>()
            .settings_detached
            .load(Ordering::SeqCst)
    );
    assert!(shown.lock().unwrap().is_empty());
}

#[test]
fn window_controls_keep_their_required_native_permissions() {
    let capability: serde_json::Value =
        serde_json::from_str(include_str!("../../capabilities/host.json")).unwrap();
    for label in [MAIN_LABEL, SETTINGS_LABEL] {
        assert!(
            capability["webviews"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!(label))
        );
    }
    assert!(
        capability.get("windows").is_none(),
        "插件子 WebView 不继承宿主窗口权限"
    );
    for permission in [
        "core:window:allow-start-dragging",
        "core:window:allow-is-maximized",
        "core:window:allow-is-always-on-top",
        "core:window:allow-set-always-on-top",
    ] {
        assert!(
            capability["permissions"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!(permission))
        );
    }
}

#[test]
fn detached_window_keeps_its_taskbar_entry_and_pin_is_opt_in() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    let settings = config["app"]["windows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|window| window["label"] == SETTINGS_LABEL)
        .unwrap();
    assert_eq!(settings["skipTaskbar"], false);
    assert_eq!(settings["alwaysOnTop"], false);
    assert_eq!(settings["create"], false);
}

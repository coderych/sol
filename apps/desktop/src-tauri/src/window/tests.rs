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
fn focus_on_a_detached_window_still_triggers_blur_action() {
    // 焦点从 main 或分离设置移到分离插件窗口时，不保留原窗口焦点，按失焦策略处理。
    assert!(!blur_keeps_focus(MAIN_LABEL, false, None, false));
    assert!(!blur_keeps_focus(
        MAIN_LABEL,
        false,
        Some("plugin-window-session"),
        true
    ));
    assert!(!blur_keeps_focus(
        SETTINGS_LABEL,
        false,
        Some("plugin-window-session"),
        true
    ));
    assert_eq!(
        blur_action(
            MAIN_LABEL,
            true,
            blur_keeps_focus(MAIN_LABEL, false, Some("plugin-window-session"), true),
            false,
            false,
            false
        ),
        Some(BlurAction::Hide)
    );
    assert_eq!(
        blur_action(
            SETTINGS_LABEL,
            true,
            blur_keeps_focus(SETTINGS_LABEL, false, Some("plugin-window-session"), true),
            false,
            false,
            false
        ),
        Some(BlurAction::Minimize)
    );
}

#[test]
fn schedule_blur_hide_hides_launcher_even_when_detached_plugin_window_exists() {
    let app = test_app();
    let detached = WebviewWindowBuilder::new(&app, "plugin-window-session", Default::default())
        .build()
        .unwrap();
    let _ = detached.set_focus();
    let (tx, rx) = std::sync::mpsc::channel();
    app.listen("window:hidden", move |_| {
        let _ = tx.send(());
    });
    let main = app.get_window(MAIN_LABEL).unwrap();
    handle_window_event(&main, &WindowEvent::Focused(false));
    assert!(
        rx.recv_timeout(Duration::from_millis(500)).is_ok(),
        "存在分离插件窗口时，主窗口失焦仍应触发隐藏"
    );
}

#[test]
fn focus_outside_the_app_still_hides_the_launcher() {
    assert!(!blur_keeps_focus(MAIN_LABEL, false, None, false));
    assert_eq!(
        blur_action(MAIN_LABEL, true, false, false, false, false),
        Some(BlurAction::Hide)
    );
    assert_eq!(
        blur_action(SETTINGS_LABEL, true, false, false, false, false),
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
        blur_action(MAIN_LABEL, true, false, true, false, false),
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
        blur_action(MAIN_LABEL, true, false, true, false, false),
        Some(BlurAction::Hide)
    );
    assert_eq!(
        blur_action(SETTINGS_LABEL, true, false, false, false, false),
        Some(BlurAction::Minimize)
    );
}

#[test]
fn pinning_prevents_blur_minimization_and_unpinning_restores_it() {
    assert_eq!(
        blur_action(SETTINGS_LABEL, true, false, true, false, false),
        None
    );
    assert_eq!(
        blur_action(SETTINGS_LABEL, true, false, false, false, false),
        Some(BlurAction::Minimize)
    );
    assert_eq!(
        blur_action("plugin-window-s1", true, false, true, false, true),
        None
    );
    assert_eq!(
        blur_action("plugin-window-s1", true, false, false, false, true),
        Some(BlurAction::HideDetachedPlugin)
    );
    assert_eq!(
        blur_action("plugin-window-s1", true, false, false, false, false),
        None
    );
}

#[test]
fn blur_does_nothing_after_refocus_while_hidden_or_while_a_menu_is_open() {
    for (label, detached_hides) in [
        (MAIN_LABEL, false),
        (SETTINGS_LABEL, false),
        ("plugin-window-s1", true),
    ] {
        for (visible, focused, suppressed) in [
            (true, true, false),
            (false, false, false),
            (true, false, true),
        ] {
            assert_eq!(
                blur_action(label, visible, focused, false, suppressed, detached_hides),
                None
            );
        }
    }
    assert_eq!(blur_action("other", true, false, false, false, false), None);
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

#[test]
fn confirm_window_allows_blur_hide_when_leaving_app_and_cancels_when_owner_hides() {
    let app = test_app();
    let handle = app.handle();
    let state = handle.state::<AppState>();

    // 仅当确认弹窗归属当前窗口且聚焦时，才不触发主窗口失焦隐藏。
    assert!(blur_keeps_focus(MAIN_LABEL, false, Some(MAIN_LABEL), true));
    // 归属分离插件窗口的确认弹窗聚焦，或主窗口的确认弹窗失焦，均允许主窗口失焦隐藏。
    assert!(!blur_keeps_focus(
        MAIN_LABEL,
        false,
        Some("plugin-window-other"),
        true
    ));
    assert!(!blur_keeps_focus(
        MAIN_LABEL,
        false,
        Some(MAIN_LABEL),
        false
    ));

    // 模拟主窗口打开了确认弹窗：隐藏主窗口时会自动取消归属它的确认弹窗。
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    crate::plugins::confirm::insert_active_for_test(handle, Some(MAIN_LABEL), tx);
    assert_eq!(
        crate::plugins::confirm::active_owner(handle).as_deref(),
        Some(MAIN_LABEL)
    );
    assert_eq!(state.active_dialogs.load(Ordering::SeqCst), 0);

    // 取消其他窗口的确认框不会影响归属主窗口的确认框。
    crate::plugins::confirm::cancel_for_owner(handle, "plugin-window-other");
    assert_eq!(
        crate::plugins::confirm::active_owner(handle).as_deref(),
        Some(MAIN_LABEL)
    );

    // 隐藏主窗口后，归属主窗口的确认框被取消并返回 false。
    let main = app.get_window(MAIN_LABEL).unwrap();
    hide_window_now(handle, &main);
    assert_eq!(crate::plugins::confirm::active_owner(handle), None);
    assert_eq!(rx.try_recv().ok(), Some(false));
}

#[test]
fn active_webview_label_tracks_authoritative_view_for_main_detached_and_confirm_windows() {
    let app = test_app();
    let handle = app.handle();
    let state = handle.state::<AppState>();

    // 默认搜索态、设置窗口与确认弹窗均聚焦自身 WebView。
    assert_eq!(
        active_webview_label(handle, MAIN_LABEL).as_deref(),
        Some(MAIN_LABEL)
    );
    assert_eq!(
        active_webview_label(handle, SETTINGS_LABEL).as_deref(),
        Some(SETTINGS_LABEL)
    );
    assert_eq!(
        active_webview_label(handle, crate::plugins::confirm::WINDOW_LABEL).as_deref(),
        Some(crate::plugins::confirm::WINDOW_LABEL)
    );

    let make_session = |id: &str, window: &str, presentation: &str, header: &str, focus: bool| {
        crate::plugins::sessions::Session {
            id: id.into(),
            plugin_id: "com.sol.demo".into(),
            command_id: Some("com.sol.demo:open".into()),
            window: window.into(),
            webview: Some(format!("plugin-{id}")),
            presentation: presentation.into(),
            header: header.into(),
            chrome: "host".into(),
            title: "Demo".into(),
            window_options: Default::default(),
            window_size: None,
            context: serde_json::Value::Null,
            ready: true,
            precreated: false,
            shown: true,
            shell_ready: true,
            entered: tokio::sync::watch::channel(Some(true)).0,
            visible: true,
            minimized: false,
            skip_taskbar: false,
            escape_enabled: true,
            launcher_return: None,
            idle: Default::default(),
            terminal: None,
            sub_input: serde_json::json!({ "focus": focus }),
            input_resources: Default::default(),
            parent: None,
            call_chain: Vec::new(),
            paste_target: None,
            overlay_return_window: None,
            origin: None,
        }
    };

    // 内嵌插件请求内容焦点时，主窗口应聚焦插件内容 WebView；仅在可见且未被导航切回搜索时生效。
    state.plugins.sessions.lock().unwrap().entries.insert(
        "s1".into(),
        make_session("s1", MAIN_LABEL, "embedded", "host", true),
    );
    state.nav.lock().unwrap().set_frames_for_test(
        vec![
            crate::navigation::Frame::Search,
            crate::navigation::Frame::Plugin("s1".into()),
        ],
        None,
    );
    assert_eq!(
        active_webview_label(handle, MAIN_LABEL).as_deref(),
        Some("plugin-s1")
    );

    // 导航退回搜索后，即使内嵌会话仍驻留，主窗口也必须聚焦 main 而不是隐藏的子 WebView。
    state
        .nav
        .lock()
        .unwrap()
        .set_frames_for_test(vec![crate::navigation::Frame::Search], None);
    assert_eq!(
        active_webview_label(handle, MAIN_LABEL).as_deref(),
        Some(MAIN_LABEL)
    );

    // 内嵌插件未请求内容焦点时（或为 header 输入），主窗口应聚焦 main Header。
    state.plugins.sessions.lock().unwrap().entries.insert(
        "s2".into(),
        make_session("s2", MAIN_LABEL, "embedded", "host", false),
    );
    state.nav.lock().unwrap().set_frames_for_test(
        vec![
            crate::navigation::Frame::Search,
            crate::navigation::Frame::Plugin("s2".into()),
        ],
        None,
    );
    assert_eq!(
        active_webview_label(handle, MAIN_LABEL).as_deref(),
        Some(MAIN_LABEL)
    );

    // 分离插件窗口：focus:true 或 header:none 聚焦内容页，否则聚焦外壳 Header。
    state.plugins.sessions.lock().unwrap().entries.insert(
        "s3".into(),
        make_session("s3", "plugin-window-s3", "detached", "host", true),
    );
    state.plugins.sessions.lock().unwrap().entries.insert(
        "s4".into(),
        make_session("s4", "plugin-window-s4", "detached", "host", false),
    );
    state.plugins.sessions.lock().unwrap().entries.insert(
        "s5".into(),
        make_session("s5", "plugin-window-s5", "detached", "none", false),
    );
    assert_eq!(
        active_webview_label(handle, "plugin-window-s3").as_deref(),
        Some("plugin-s3")
    );
    assert_eq!(
        active_webview_label(handle, "plugin-window-s4").as_deref(),
        Some("plugin-shell-s4")
    );
    assert_eq!(
        active_webview_label(handle, "plugin-window-s5").as_deref(),
        Some("plugin-s5")
    );

    // 未声明 subInput 的插件（如翻译、计算稿纸）应直接聚焦内容 WebView。
    let mut no_sub_input_embedded = make_session("s6", MAIN_LABEL, "embedded", "host", false);
    no_sub_input_embedded.sub_input = serde_json::Value::Null;
    state
        .plugins
        .sessions
        .lock()
        .unwrap()
        .entries
        .insert("s6".into(), no_sub_input_embedded);
    state.nav.lock().unwrap().set_frames_for_test(
        vec![
            crate::navigation::Frame::Search,
            crate::navigation::Frame::Plugin("s6".into()),
        ],
        None,
    );
    assert_eq!(
        active_webview_label(handle, MAIN_LABEL).as_deref(),
        Some("plugin-s6")
    );

    let mut no_sub_input_detached =
        make_session("s7", "plugin-window-s7", "detached", "host", false);
    no_sub_input_detached.sub_input = serde_json::Value::Null;
    state
        .plugins
        .sessions
        .lock()
        .unwrap()
        .entries
        .insert("s7".into(), no_sub_input_detached);
    assert_eq!(
        active_webview_label(handle, "plugin-window-s7").as_deref(),
        Some("plugin-s7")
    );
}

fn detached_test_session(
    id: &str,
    command_id: &str,
    minimize_to: Option<crate::plugins::manifest::MinimizeTarget>,
) -> crate::plugins::sessions::Session {
    let window_options = crate::plugins::manifest::WindowOptions {
        minimize_to,
        ..Default::default()
    };
    crate::plugins::sessions::Session {
        id: id.into(),
        plugin_id: "com.sol.clipboard".into(),
        command_id: Some(command_id.into()),
        window: format!("plugin-window-{id}"),
        webview: Some(format!("plugin-{id}")),
        presentation: "detached".into(),
        header: "host".into(),
        chrome: "host".into(),
        title: "Clipboard".into(),
        window_options,
        window_size: None,
        context: serde_json::Value::Null,
        ready: true,
        precreated: false,
        shown: true,
        shell_ready: true,
        entered: tokio::sync::watch::channel(Some(true)).0,
        visible: true,
        minimized: false,
        skip_taskbar: true,
        escape_enabled: true,
        launcher_return: None,
        idle: Default::default(),
        terminal: None,
        sub_input: serde_json::Value::Null,
        input_resources: Default::default(),
        parent: None,
        call_chain: Vec::new(),
        paste_target: None,
        overlay_return_window: None,
        origin: None,
    }
}

#[test]
fn detached_plugin_with_minimize_none_follows_blur_policy() {
    let app = test_app();
    let handle = app.handle();
    let state = handle.state::<AppState>();
    let command_id = "com.sol.clipboard:history";

    let detached = WebviewWindowBuilder::new(&app, "plugin-window-clip", Default::default())
        .build()
        .unwrap();
    state.plugins.sessions.lock().unwrap().entries.insert(
        "clip".into(),
        detached_test_session("clip", command_id, None),
    );
    state
        .settings
        .lock()
        .unwrap()
        .value
        .command_preferences
        .insert(
            command_id.into(),
            crate::settings::CommandPreference {
                enabled: true,
                minimize_to: "none".into(),
            },
        );

    let (confirm_tx, mut confirm_rx) = tokio::sync::oneshot::channel();
    crate::plugins::confirm::insert_active_for_test(handle, Some("plugin-window-clip"), confirm_tx);

    let (tx, rx) = std::sync::mpsc::channel();
    app.listen("plugins:sessions", move |_| {
        let _ = tx.send(());
    });

    handle_window_event(&detached.as_ref().window(), &WindowEvent::Focused(false));
    assert!(
        rx.recv_timeout(Duration::from_millis(500)).is_ok(),
        "最小化配置为不显示时，分离插件窗口失焦应遵循失焦隐藏配置自动隐藏"
    );
    let session = state
        .plugins
        .sessions
        .lock()
        .unwrap()
        .entries
        .get("clip")
        .unwrap()
        .clone();
    assert!(!session.visible);
    assert!(!session.minimized);
    assert_eq!(confirm_rx.try_recv().ok(), Some(false));
}

#[test]
fn detached_plugin_blur_hide_respects_never_policy_manifest_none_and_taskbar_target() {
    let app = test_app();
    let handle = app.handle();
    let state = handle.state::<AppState>();

    // 清单声明 minimizeTo = none 且策略为 never 时不隐藏。
    let manifest_none = WebviewWindowBuilder::new(&app, "plugin-window-m1", Default::default())
        .build()
        .unwrap();
    state.plugins.sessions.lock().unwrap().entries.insert(
        "m1".into(),
        detached_test_session(
            "m1",
            "com.sol.demo:m1",
            Some(crate::plugins::manifest::MinimizeTarget::None),
        ),
    );
    state.settings.lock().unwrap().value.blur_policy = "never".into();
    handle_window_event(
        &manifest_none.as_ref().window(),
        &WindowEvent::Focused(false),
    );
    std::thread::sleep(Duration::from_millis(150));
    assert!(
        state
            .plugins
            .sessions
            .lock()
            .unwrap()
            .entries
            .get("m1")
            .unwrap()
            .visible
    );

    // 切换为 always 后，清单声明 minimizeTo = none 的分离窗口失焦自动隐藏。
    state.settings.lock().unwrap().value.blur_policy = "always".into();
    let (tx, rx) = std::sync::mpsc::channel();
    app.listen("plugins:sessions", move |_| {
        let _ = tx.send(());
    });
    handle_window_event(
        &manifest_none.as_ref().window(),
        &WindowEvent::Focused(false),
    );
    assert!(rx.recv_timeout(Duration::from_millis(500)).is_ok());
    assert!(
        !state
            .plugins
            .sessions
            .lock()
            .unwrap()
            .entries
            .get("m1")
            .unwrap()
            .visible
    );

    // 任务栏或系统托盘模式的分离窗口不因失焦隐藏。
    let taskbar_win = WebviewWindowBuilder::new(&app, "plugin-window-t1", Default::default())
        .build()
        .unwrap();
    state.plugins.sessions.lock().unwrap().entries.insert(
        "t1".into(),
        detached_test_session(
            "t1",
            "com.sol.demo:t1",
            Some(crate::plugins::manifest::MinimizeTarget::Taskbar),
        ),
    );
    handle_window_event(&taskbar_win.as_ref().window(), &WindowEvent::Focused(false));
    std::thread::sleep(Duration::from_millis(150));
    assert!(
        state
            .plugins
            .sessions
            .lock()
            .unwrap()
            .entries
            .get("t1")
            .unwrap()
            .visible
    );
}

#[test]
fn confirm_blur_hides_owning_detached_plugin_when_minimize_none() {
    let app = test_app();
    let handle = app.handle();
    let state = handle.state::<AppState>();

    let _detached = WebviewWindowBuilder::new(&app, "plugin-window-c1", Default::default())
        .build()
        .unwrap();
    let confirm = WebviewWindowBuilder::new(
        &app,
        crate::plugins::confirm::WINDOW_LABEL,
        Default::default(),
    )
    .build()
    .unwrap();
    state.plugins.sessions.lock().unwrap().entries.insert(
        "c1".into(),
        detached_test_session(
            "c1",
            "com.sol.demo:c1",
            Some(crate::plugins::manifest::MinimizeTarget::None),
        ),
    );
    let (confirm_tx, mut confirm_rx) = tokio::sync::oneshot::channel();
    crate::plugins::confirm::insert_active_for_test(handle, Some("plugin-window-c1"), confirm_tx);

    let (tx, rx) = std::sync::mpsc::channel();
    app.listen("plugins:sessions", move |_| {
        let _ = tx.send(());
    });

    handle_window_event(&confirm.as_ref().window(), &WindowEvent::Focused(false));
    assert!(
        rx.recv_timeout(Duration::from_millis(500)).is_ok(),
        "归属不显示分离插件窗口的确认框失焦离开应用时，应隐藏该分离窗口"
    );
    assert!(
        !state
            .plugins
            .sessions
            .lock()
            .unwrap()
            .entries
            .get("c1")
            .unwrap()
            .visible
    );
    assert_eq!(confirm_rx.try_recv().ok(), Some(false));
}

use super::*;
use serde_json::json;

pub(super) struct Fixture(pub(super) std::path::PathBuf);
impl Fixture {
    pub(super) fn new() -> Self {
        let root = std::env::temp_dir().join(id("sol-plugin-test"));
        std::fs::create_dir_all(root.join("dist")).unwrap();
        std::fs::create_dir_all(root.join("public")).unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([20, 120, 80, 255]))
            .save(root.join("public/icon.png"))
            .unwrap();
        std::fs::write(root.join("dist/actions.js"), "globalThis.fixture = true;").unwrap();
        std::fs::write(
            root.join("dist/view.html"),
            "<!doctype html><html><body>fixture</body></html>",
        )
        .unwrap();
        Self(root)
    }
    pub(super) fn manifest(&self, value: &Value) {
        std::fs::write(
            self.0.join("sol.plugin.json"),
            serde_json::to_vec(value).unwrap(),
        )
        .unwrap();
    }
    pub(super) fn load(&self) -> HostResult<manifest::Package> {
        manifest::load(&self.0)
    }
    pub(super) fn load_compatible(&self) -> manifest::Package {
        self.manifest(&mixed());
        self.load().unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
pub(super) fn mixed() -> Value {
    json!({
        "engines": {"sol": "^0.1.0"},
        "id": "com.example.toolbox",
        "name": "t:name",
        "version": "0.1.0",
        "icon": "public/icon.png",
        "languages": {
            "zh-CN": {"name": "测试工具箱", "command.copy": "复制", "command.view": "查看"},
            "en-US": {"name": "Test Toolbox", "command.copy": "Copy", "command.view": "View"}
        },
        "settingsSchema": {"fields": [{"key": "prefix", "type": "input", "label": "前缀", "required": true}]},
        "commands": [
            {"code": "copy", "name": "t:command.copy", "type": "script", "runtime": "dist/actions.js", "handler": "copy", "matches": [{"type": "text", "minLength": 1}]},
            {"code": "view", "name": "t:command.view", "type": "ui", "entry": "dist/view.html", "detachable": true}
        ],
        "permissions": ["clipboard:write"]
    })
}

#[test]
fn manifest_accepts_new_contract_and_resolves_localized_text() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let package = fixture.load().unwrap();
    assert_eq!(package.manifest.engines.sol, "^0.1.0");
    assert_eq!(
        manifest::localize(&package.manifest.name, "en-US", &package.manifest.languages),
        "Test Toolbox"
    );
    assert_eq!(
        manifest::localize(
            &package.manifest.commands[0].name,
            "en-US",
            &package.manifest.languages
        ),
        "Copy"
    );
}

#[test]
fn detachable_is_allowed_for_detached_and_rejected_for_overlay() {
    let fixture = Fixture::new();
    let mut value = mixed();
    // 天生分离的指令声明 detachable 后允许「取消分离」回主窗口。
    value["commands"][1]["presentation"] = json!("detached");
    fixture.manifest(&value);
    assert!(fixture.load().is_ok());

    value["commands"][1]["presentation"] = json!("overlay");
    fixture.manifest(&value);
    let error = fixture.load().err().unwrap();
    assert!(error.message.contains("detachable"), "{}", error.message);
}

#[test]
fn development_preview_tolerates_missing_build_entries() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    std::fs::remove_file(fixture.0.join("dist/actions.js")).unwrap();
    std::fs::remove_file(fixture.0.join("dist/view.html")).unwrap();
    // 正式加载要求入口齐全；开发预览只跑界面时可以先不构建。
    assert!(fixture.load().is_err());
    assert!(manifest::load_dev(&fixture.0, true).is_ok());
}

#[test]
fn manifest_rejects_unknown_root_fields() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["schemaVersion"] = json!(1);
    fixture.manifest(&value);
    assert!(fixture.load().is_err());
}

#[test]
fn manifest_requires_engines() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value.as_object_mut().unwrap().remove("engines");
    fixture.manifest(&value);
    assert!(fixture.load().is_err());
}

#[test]
fn manifest_rejects_invalid_engines_syntax() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["engines"]["sol"] = json!("not a version range");
    fixture.manifest(&value);
    let error = fixture.load().unwrap_err();
    assert!(error.message.contains("engines.sol"));
}

#[test]
fn localize_falls_back_from_locale_to_base_then_zh_cn() {
    let languages = manifest::Languages::from([
        (
            "zh-CN".to_string(),
            std::collections::BTreeMap::from([("name".to_string(), "默认".to_string())]),
        ),
        (
            "en".to_string(),
            std::collections::BTreeMap::from([("name".to_string(), "English".to_string())]),
        ),
    ]);
    let name = manifest::LocalizedText::Plain("t:name".into());
    assert_eq!(manifest::localize(&name, "en-GB", &languages), "English");
    assert_eq!(manifest::localize(&name, "fr-FR", &languages), "默认");
    let table = manifest::LocalizedText::Table(std::collections::BTreeMap::from([
        ("zh-CN".to_string(), "表".to_string()),
        ("en-US".to_string(), "Table".to_string()),
    ]));
    assert_eq!(manifest::localize(&table, "en-GB", &languages), "表");
    assert_eq!(manifest::localize(&table, "ja-JP", &languages), "表");
}

#[test]
fn localized_metadata_falls_back_from_en_us_to_zh_cn() {
    let languages = manifest::Languages::from([(
        "zh-CN".to_string(),
        std::collections::BTreeMap::from([("name".to_string(), "仅中文".to_string())]),
    )]);
    let name = manifest::LocalizedText::Plain("t:name".into());
    assert_eq!(manifest::localize(&name, "en-US", &languages), "仅中文");
    let table = manifest::LocalizedText::Table(std::collections::BTreeMap::from([(
        "zh-CN".to_string(),
        "仅中文对象".to_string(),
    )]));
    assert_eq!(
        manifest::localize(&table, "en-US", &languages),
        "仅中文对象"
    );
}

#[test]
fn project_localizes_command_names_for_active_locale() {
    let fixture = Fixture::new();
    let package = fixture.load_compatible();
    let defaults = package.manifest.settings_defaults.clone();
    let zh = project(&package, &defaults, "zh-CN").unwrap();
    let en = project(&package, &defaults, "en-US").unwrap();
    assert_eq!(zh[0].name, "复制");
    assert_eq!(en[0].name, "Copy");
}

#[test]
fn settings_form_merges_top_level_languages() {
    let fixture = Fixture::new();
    let package = fixture.load_compatible();
    let form = plugin_settings_form(&package.manifest);
    assert_eq!(form["languages"], json!(package.manifest.languages));
    assert_eq!(form["fields"], package.manifest.settings_form["fields"]);
}

#[test]
fn session_context_carries_active_locale() {
    let command = CommandInfo {
        id: "com.example.toolbox:copy".into(),
        plugin_id: "com.example.toolbox".into(),
        name: "Copy".into(),
        kind: "script".into(),
        matches: None,
        icon_url: String::new(),
        variant_id: None,
        development: false,
        minimizable: false,
        command: serde_json::from_value(json!({"code":"copy","type":"script"})).unwrap(),
    };
    let request: sessions::RunRequest =
        serde_json::from_value(json!({"commandId":"com.example.toolbox:copy"})).unwrap();
    let context = sessions::context(
        "session",
        "invocation",
        &command,
        &request,
        "launcher",
        "en-US",
    );
    assert_eq!(context["locale"], json!("en-US"));
}

#[test]
fn manifest_rejects_unresolved_t_reference() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["name"] = json!("t:missing.name");
    fixture.manifest(&value);
    let error = fixture.load().unwrap_err();
    assert!(error.message.contains("name"));
}

#[test]
fn check_engines_accepts_current_and_rejects_too_low_or_high() {
    let fixture = Fixture::new();
    let mut value = mixed();
    fixture.manifest(&value);
    assert!(manifest::check_engines(&fixture.load().unwrap().manifest).is_ok());

    value["engines"] = json!({"sol": ">=99.0.0"});
    fixture.manifest(&value);
    let error = manifest::check_engines(&fixture.load().unwrap().manifest).unwrap_err();
    assert_eq!(error.code, "INCOMPATIBLE_SDK");

    value["engines"] = json!({"sol": "<0.0.1"});
    fixture.manifest(&value);
    assert_eq!(
        manifest::check_engines(&fixture.load().unwrap().manifest)
            .unwrap_err()
            .code,
        "INCOMPATIBLE_SDK"
    );
}

#[test]
fn settings_schema_rejects_languages() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["settingsSchema"]["languages"] = json!({"zh-CN": {"a": "b"}});
    fixture.manifest(&value);
    assert!(fixture.load().is_err());
}

#[test]
fn window_options_require_presentation_consistent_header_and_chrome() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["commands"][1]
        .as_object_mut()
        .unwrap()
        .remove("detachable");
    value["commands"][1]["presentation"] = json!("detached");
    value["commands"][1]["window"] = json!({
        "header":"none",
        "chrome":"none",
        "width":640,
        "height":480
    });
    fixture.manifest(&value);
    assert!(fixture.load().is_ok());

    value["commands"][1]["window"] = json!({
        "header":"host",
        "chrome":"system",
        "minimizeTo":"tray",
        "contextMenu":[
            {"type":"item","id":"open-project","label":"显示"},
            {"type":"separator"},
            {"type":"item","id":"archive:today","label":"关闭"}
        ]
    });
    fixture.manifest(&value);
    let package = fixture.load().unwrap();
    let options = package.manifest.commands[1].window.as_ref().unwrap();
    assert_eq!(options.minimize_target(), manifest::MinimizeTarget::Tray);
    assert_eq!(options.context_menu.as_ref().unwrap().len(), 3);

    value["commands"][1]["window"] = json!({
        "minimizeTo":"none"
    });
    fixture.manifest(&value);
    let package = fixture.load().unwrap();
    let options = package.manifest.commands[1].window.as_ref().unwrap();
    assert_eq!(options.minimize_target(), manifest::MinimizeTarget::None);

    value["commands"][1]["window"] = json!({
        "minimizeTo":"tray",
        "contextMenu":[{"type":"separator"}]
    });
    fixture.manifest(&value);
    assert!(fixture.load().is_err());

    value["commands"][1]["window"] = json!({"header":"host","chrome":"none"});
    fixture.manifest(&value);
    assert!(fixture.load().is_err());

    value["commands"][1]["window"] = json!({"width":320,"minWidth":480});
    fixture.manifest(&value);
    assert!(fixture.load().is_err());

    value["commands"][1]["presentation"] = json!("embedded");
    value["commands"][1]["window"] = json!({"header":"none"});
    fixture.manifest(&value);
    assert!(fixture.load().is_err());
}

#[test]
fn command_minimize_preference_overrides_manifest_then_inherits() {
    let mut options = manifest::WindowOptions {
        minimize_to: Some(manifest::MinimizeTarget::Tray),
        ..Default::default()
    };
    let preference = crate::settings::CommandPreference {
        enabled: true,
        minimize_to: "taskbar".into(),
    };
    assert_eq!(
        sessions::resolve_minimize_target(Some(&preference), &options),
        manifest::MinimizeTarget::Taskbar
    );
    let hidden = crate::settings::CommandPreference {
        enabled: true,
        minimize_to: "none".into(),
    };
    assert_eq!(
        sessions::resolve_minimize_target(Some(&hidden), &options),
        manifest::MinimizeTarget::None
    );
    let inherited = crate::settings::CommandPreference {
        enabled: true,
        minimize_to: "inherit".into(),
    };
    assert_eq!(
        sessions::resolve_minimize_target(Some(&inherited), &options),
        manifest::MinimizeTarget::Tray
    );
    assert_eq!(
        sessions::resolve_minimize_target(None, &options),
        manifest::MinimizeTarget::Tray
    );
    options.minimize_to = None;
    assert_eq!(
        sessions::resolve_minimize_target(None, &options),
        manifest::MinimizeTarget::Taskbar
    );
}

#[test]
fn tray_minimize_keeps_tray_and_hides_taskbar_after_restore() {
    assert_eq!(
        sessions::minimize_window_placement(manifest::MinimizeTarget::Tray, true, false),
        (true, true)
    );
    assert_eq!(
        sessions::minimize_window_placement(manifest::MinimizeTarget::Tray, false, false),
        (true, true)
    );
    assert_eq!(
        sessions::minimize_window_placement(manifest::MinimizeTarget::None, true, false),
        (true, false)
    );
    assert_eq!(
        sessions::minimize_window_placement(manifest::MinimizeTarget::None, false, false),
        (true, false)
    );
    assert_eq!(
        sessions::minimize_window_placement(manifest::MinimizeTarget::Taskbar, true, true),
        (false, false)
    );
    assert_eq!(
        sessions::minimize_window_placement(manifest::MinimizeTarget::Taskbar, false, true),
        (true, false)
    );
}

#[test]
fn tray_minimized_window_is_kept_out_of_idle_reclaim() {
    let mut entry = session();
    entry.visible = false;
    assert!(!super::idle::counts_as_visible(&entry, false));
    entry.minimized = true;
    assert!(super::idle::counts_as_visible(&entry, false));
}

#[test]
fn only_independent_window_commands_are_minimizable() {
    let command = |presentation: &str, detachable: bool| {
        serde_json::from_value::<manifest::Command>(json!({
            "code": "view",
            "name": "View",
            "type": "ui",
            "presentation": presentation,
            "detachable": detachable
        }))
        .unwrap()
    };
    assert!(command_minimizable(&command("detached", false)));
    assert!(command_minimizable(&command("embedded", true)));
    assert!(!command_minimizable(&command("embedded", false)));
    assert!(!command_minimizable(&command("overlay", false)));
}

#[test]
fn mixed_package_routes_by_command_and_never_evaluates_business_during_validation() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    std::fs::write(
        fixture.0.join("dist/actions.js"),
        "throw new Error('must not execute during validation');",
    )
    .unwrap();
    let package = fixture.load().unwrap();
    let commands = project(&package, &package.manifest.settings_defaults, "zh-CN").unwrap();
    assert_eq!(
        commands
            .iter()
            .map(|command| command.kind.as_str())
            .collect::<Vec<_>>(),
        vec!["script", "ui"]
    );
    assert_eq!(commands[0].id, "com.example.toolbox:copy");
}

#[test]
fn sdk_demo_manifest_passes_schema_and_session_kind_validation() {
    let fixture = Fixture::new();
    let value: Value = serde_json::from_str(include_str!(
        "../../../../../plugins/sdk-demo/sol.plugin.json"
    ))
    .unwrap();
    let sdk_demo_public =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/sdk-demo/public");
    for entry in std::fs::read_dir(&sdk_demo_public).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(
                entry.path(),
                fixture.0.join("public").join(entry.file_name()),
            )
            .unwrap();
        }
    }
    for entry in ["index.html", "settings.html", "windows.html"] {
        std::fs::write(
            fixture.0.join("dist").join(entry),
            "<!doctype html><title>SDK Demo</title>",
        )
        .unwrap();
    }
    fixture.manifest(&value);
    let package = fixture.load().unwrap();
    assert_eq!(package.manifest.commands.len(), 13);
}

#[test]
fn official_manifests_use_new_contract_and_resolve_all_translations() {
    fn assert_translation(
        package: &manifest::Package,
        value: &manifest::LocalizedText,
        field: &str,
    ) {
        let manifest::LocalizedText::Plain(text) = value else {
            return;
        };
        let Some(key) = text.strip_prefix("t:") else {
            return;
        };
        for locale in ["zh-CN", "en-US"] {
            let present = package
                .manifest
                .languages
                .get(locale)
                .and_then(|table| table.get(key))
                .is_some_and(|text| !text.trim().is_empty());
            assert!(
                present,
                "{}: {field} 缺少 {locale} 翻译 {key}",
                package.manifest.id
            );
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins");
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path().join("sol.plugin.json");
        if !path.exists() {
            continue;
        }
        let package = manifest::load(path.parent().unwrap()).unwrap();
        semver::Version::parse(&package.manifest.version)
            .unwrap_or_else(|_| panic!("{} 的版本号不是 SemVer", package.manifest.id));
        assert!(
            path.parent()
                .unwrap()
                .join("releases")
                .join(format!("{}.zip", package.manifest.version))
                .exists(),
            "{} 缺少 releases/{}.zip",
            package.manifest.id,
            package.manifest.version
        );
        assert_eq!(package.manifest.engines.sol, "^0.1.0");
        assert_translation(&package, &package.manifest.name, "name");
        if let Some(description) = &package.manifest.description {
            assert_translation(&package, description, "description");
        }
        if let Some(changelog) = &package.manifest.changelog {
            assert_translation(&package, changelog, "changelog");
        }
        assert!(
            !manifest::localize(&package.manifest.name, "zh-CN", &package.manifest.languages)
                .is_empty()
        );
        assert!(
            !manifest::localize(&package.manifest.name, "en-US", &package.manifest.languages)
                .is_empty()
        );
        for command in package
            .manifest
            .commands
            .iter()
            .chain(package.manifest.command_templates.iter())
        {
            assert_translation(
                &package,
                &command.name,
                &format!("commands.{}.name", command.code),
            );
            if let Some(window) = &command.window
                && let Some(title) = &window.title
            {
                assert_translation(
                    &package,
                    title,
                    &format!("commands.{}.window.title", command.code),
                );
            }
            for locale in ["zh-CN", "en-US"] {
                assert!(
                    !manifest::localize(&command.name, locale, &package.manifest.languages)
                        .starts_with("t:"),
                    "{}: {} 缺少 {locale} 指令名",
                    package.manifest.id,
                    command.code
                );
            }
        }
    }
}

#[test]
fn command_scopes_require_a_declared_capability_and_exact_unique_command_ids() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["permissions"] = json!(["commands:call"]);
    for scopes in [
        json!(["*"]),
        json!(["com.example.other:*"]),
        json!(["com.example.other:run", "com.example.other:run"]),
        json!(["sol:settings"]),
    ] {
        value["scopes"] = json!({"commands":scopes});
        fixture.manifest(&value);
        assert!(fixture.load().is_err());
    }
    value["scopes"] = json!({"commands":["com.example.other:run:stable"]});
    fixture.manifest(&value);
    assert!(fixture.load().is_ok());
    value["permissions"] = json!([]);
    fixture.manifest(&value);
    assert!(fixture.load().is_err());
}

#[test]
fn terminal_result_shape_validation_does_not_end_a_correctable_invocation() {
    let mut current = session();
    for params in [
        json!({"result":null}),
        json!({"result":{"arbitrary":"not public data"}}),
        json!({"data":1}),
    ] {
        let request: bridge::Request = serde_json::from_value(json!({"requestId":"bad","invocationId":"current","method":"commands.complete","params":params})).unwrap();
        assert!(bridge::commit_terminal(&mut current, &request).is_err());
        assert!(current.terminal.is_none());
    }
    let request: bridge::Request = serde_json::from_value(json!({"requestId":"good","invocationId":"current","method":"commands.complete","params":{}})).unwrap();
    assert!(bridge::commit_terminal(&mut current, &request).unwrap());
    assert!(!bridge::commit_terminal(&mut current, &request).unwrap());
    for (method, params) in [
        ("commands.fail", json!({})),
        ("commands.complete", json!({"result":null})),
    ] {
        let request: bridge::Request = serde_json::from_value(
            json!({"requestId":"ended","invocationId":"current","method":method,"params":params}),
        )
        .unwrap();
        assert_eq!(
            bridge::commit_terminal(&mut current, &request)
                .unwrap_err()
                .code,
            "INVALID_CONTEXT"
        );
    }
    assert_eq!(current.terminal.unwrap()["payload"]["result"], json!({}));
}

#[test]
fn schema_rejects_missing_type_and_incompatible_api() {
    let fixture = Fixture::new();
    for field in ["schemaVersion", "apiVersion"] {
        let mut value = mixed();
        value[field] = json!(2);
        fixture.manifest(&value);
        assert!(fixture.load().is_err());
    }
    let mut value = mixed();
    value["commands"][0].as_object_mut().unwrap().remove("type");
    fixture.manifest(&value);
    assert!(fixture.load().is_err());
}

#[test]
fn rejects_duplicate_codes_mutually_exclusive_fields_and_external_imports() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["commands"][1]["code"] = json!("copy");
    fixture.manifest(&value);
    assert!(fixture.load().unwrap_err().message.contains("重复"));
    let mut value = mixed();
    value["commands"][0]["entry"] = json!("dist/view.html");
    fixture.manifest(&value);
    assert!(fixture.load().is_err());
    fixture.manifest(&mixed());
    std::fs::write(
        fixture.0.join("dist/actions.js"),
        "import fs from 'node:fs';",
    )
    .unwrap();
    assert!(fixture.load().is_err());
}

#[test]
fn package_paths_and_executable_content_are_rejected() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    for path in [
        "../outside.html",
        "/absolute.html",
        "C:/outside.html",
        "dist/../view.html",
        "dist\\view.html",
    ] {
        assert!(manifest::relative_path(path).is_err());
    }
    std::fs::write(fixture.0.join("public/payload.png"), b"MZpayload").unwrap();
    assert!(fixture.load().is_err());
}

#[test]
fn overlay_requires_capture_declaration_and_single_instance() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["commands"][1]
        .as_object_mut()
        .unwrap()
        .remove("detachable");
    value["commands"][1]["presentation"] = json!("overlay");
    fixture.manifest(&value);
    assert!(fixture.load().is_err());
    value["permissions"] = json!(["screen:capture"]);
    fixture.manifest(&value);
    assert!(fixture.load().is_ok());
    value["commands"][1]["instance"] = json!("multiple");
    fixture.manifest(&value);
    assert!(fixture.load().is_err());
}

#[test]
fn draft202012_constraints_are_enforced_and_external_refs_do_not_fetch() {
    let schema = json!({"type":"object","properties":{"mode":{"enum":["a","b"]},"value":{"type":"integer"}},"required":["mode","value"],"if":{"properties":{"mode":{"const":"a"}}},"then":{"properties":{"value":{"minimum":10}}},"additionalProperties":false});
    assert!(manifest::validate_schema(&schema, &json!({"mode":"a","value":9})).is_err());
    assert!(manifest::validate_schema(&schema, &json!({"mode":"b","value":9})).is_ok());
    assert!(
        manifest::validate_schema(
            &json!({"$ref":"https://example.invalid/schema"}),
            &Value::Null
        )
        .is_err()
    );
}

#[test]
fn config_revision_conflicts_invalid_values_and_incompatible_updates_keep_old_data() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let package = fixture.load().unwrap();
    let initial = config::load(&fixture.0, &package.manifest).unwrap();
    let saved = config::save(
        &fixture.0,
        &package.manifest,
        &initial,
        &json!({"prefix":"saved"}),
        0,
    )
    .unwrap();
    assert_eq!(
        config::save(
            &fixture.0,
            &package.manifest,
            &saved,
            &json!({"prefix":"lost"}),
            0
        )
        .unwrap_err()
        .code,
        "CONFLICT"
    );
    assert!(
        config::save(
            &fixture.0,
            &package.manifest,
            &saved,
            &json!({"prefix":false}),
            1
        )
        .is_err()
    );
    assert_eq!(
        config::load(&fixture.0, &package.manifest).unwrap().values,
        json!({"prefix":"saved"})
    );
    let mut incompatible = package.manifest.clone();
    incompatible.settings_schema["properties"]["prefix"]["type"] = json!("number");
    incompatible.settings_defaults["prefix"] = json!(0);
    let reset = config::load(&fixture.0, &incompatible).unwrap();
    assert_eq!(reset.revision, 0);
    assert_eq!(reset.values, json!({"prefix":0}));
    assert!(reset.secret_refs.is_empty());
    let stored: Value =
        serde_json::from_slice(&std::fs::read(config::path(&fixture.0, &incompatible.id)).unwrap())
            .unwrap();
    assert_eq!(stored["values"], json!({"prefix":0}));
}

#[test]
fn configuration_upgrade_merges_only_missing_object_defaults_and_retains_user_values() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let mut old = fixture.load().unwrap().manifest;
    old.settings_schema = json!({"type":"object","properties":{"prefix":{"type":"string"},"service":{"type":"object"},"enabled":{"type":"boolean"},"count":{"type":"number"},"empty":{"type":"string"},"nullable":{"type":["null","string"]},"entries":{"type":"array"}},"additionalProperties":false});
    old.settings_defaults = json!({"prefix":"", "service":{}, "enabled":true, "count":5, "empty":"default", "nullable":"default", "entries":["default"]});
    let initial = config::load(&fixture.0, &old).unwrap();
    let saved = config::save(&fixture.0, &old, &initial, &json!({"prefix":"saved","service":{"url":"custom"},"enabled":false,"count":0,"empty":"","nullable":null,"entries":[]}), 0).unwrap();
    let mut new = old.clone();
    new.settings_defaults["service"] = json!({"url":"default","timeout":10});
    new.settings_defaults["newField"] = json!("added");
    new.settings_schema["properties"]["newField"] = json!({"type":"string"});
    let file = config::path(&fixture.0, &old.id);
    let original = std::fs::read(&file).unwrap();
    let upgrade = config::prepare(&fixture.0, &new).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), original, "预览不能迁移配置");
    assert_eq!(upgrade.document.revision, saved.revision + 1);
    assert_eq!(
        upgrade.document.values,
        json!({"prefix":"saved","service":{"url":"custom","timeout":10},"enabled":false,"count":0,"empty":"","nullable":null,"entries":[],"newField":"added"})
    );
    let loaded = config::prepare(&fixture.0, &new).unwrap();
    assert_eq!(loaded.document, upgrade.document);
    assert_eq!(
        config::prepare(&fixture.0, &new).unwrap().document,
        loaded.document,
        "重复预览不重复递增 revision"
    );
}

#[test]
fn configuration_upgrade_drops_removed_fields_instead_of_blocking_install() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let mut old = fixture.load().unwrap().manifest;
    old.settings_schema = json!({"type":"object","properties":{"prefix":{"type":"string"},"legacy":{"type":"string"}},"additionalProperties":false});
    old.settings_defaults = json!({"prefix":"", "legacy":"old"});
    let initial = config::load(&fixture.0, &old).unwrap();
    config::save(
        &fixture.0,
        &old,
        &initial,
        &json!({"prefix":"saved","legacy":"kept"}),
        0,
    )
    .unwrap();

    let mut new = old.clone();
    new.settings_schema = json!({"type":"object","properties":{"prefix":{"type":"string"}},"additionalProperties":false});
    new.settings_defaults = json!({"prefix":""});
    assert!(
        config::prepare(&fixture.0, &new).is_err(),
        "严格升级预览仍应拒绝含已删除字段的旧配置"
    );
    let upgrade = config::prepare_for_install(&fixture.0, &new).unwrap();
    assert_eq!(upgrade.document.values, json!({"prefix":"saved"}));

    // 字段类型改变时回退到新默认值，而不是让安装失败。
    new.settings_schema["properties"]["prefix"] = json!({"type":"number"});
    new.settings_defaults["prefix"] = json!(0);
    let reset = config::prepare_for_install(&fixture.0, &new).unwrap();
    assert_eq!(reset.document.values, json!({"prefix":0}));
}

#[test]
fn config_document_uses_four_fields_and_resets_old_shape() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let package = fixture.load().unwrap();
    let path = config::path(&fixture.0, &package.manifest.id);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        r#"{"pluginId":"com.example.toolbox","schemaVersion":1,"revision":7,"values":{"prefix":"stale"},"secretRefs":{}}"#,
    )
    .unwrap();
    let document = config::load(&fixture.0, &package.manifest).unwrap();
    assert_eq!(document.revision, 0);
    assert_eq!(document.values, package.manifest.settings_defaults);
    assert!(document.secret_refs.is_empty());
    let stored: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(stored.as_object().unwrap().len(), 4);
    assert!(stored.get("schemaVersion").is_none());
    assert_eq!(stored["pluginId"], json!("com.example.toolbox"));
    assert_eq!(stored["revision"], json!(0));
}

#[test]
fn config_revision_only_changes_with_values_or_secrets() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let manifest = fixture.load().unwrap().manifest;
    let first = config::prepare(&fixture.0, &manifest).unwrap();
    assert_eq!(first.document.revision, 0);
    assert_eq!(
        config::prepare(&fixture.0, &manifest).unwrap().document,
        first.document,
        "重复预览不递增 revision"
    );
    let saved = config::save(
        &fixture.0,
        &manifest,
        &first.document,
        &json!({"prefix":"saved"}),
        0,
    )
    .unwrap();
    assert_eq!(saved.revision, 1);
    let unchanged = config::prepare(&fixture.0, &manifest).unwrap();
    assert_eq!(unchanged.document, saved, "值未变化时 revision 不变");
    let changed = config::save(
        &fixture.0,
        &manifest,
        &saved,
        &json!({"prefix":"changed"}),
        saved.revision,
    )
    .unwrap();
    assert_eq!(changed.revision, 2);
    assert_eq!(
        config::read(&config::path(&fixture.0, &manifest.id))
            .unwrap()
            .revision,
        2
    );
    // 凭据引用同样只由真实变化驱动：prepare 只合并且保留引用与 revision。
    let secrets = Fixture::new();
    secrets.manifest(&lists());
    let manifest = secrets.load().unwrap().manifest;
    let defaults = config::load(&secrets.0, &manifest).unwrap();
    let mut document = defaults.clone();
    document.secret_refs.insert(
        "providers.abc-1.apiKey".into(),
        uuid::Uuid::new_v4().to_string(),
    );
    config::persist(&secrets.0, &manifest, &defaults, &document).unwrap();
    let preview = config::prepare(&secrets.0, &manifest).unwrap();
    assert_eq!(preview.document.secret_refs, document.secret_refs);
    assert_eq!(preview.document.revision, document.revision);
}

#[test]
fn activation_journal_omits_version_and_accepts_current_document() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let manifest = fixture.load().unwrap().manifest;
    let upgrade = config::prepare(&fixture.0, &manifest).unwrap();
    assert!(upgrade.previous.is_none());
    assert_eq!(upgrade.document.revision, 0);
    assert!(upgrade.document.secret_refs.is_empty());
    let file =
        crate::paths::plugin_settings_dir(&fixture.0).join(format!(".{}.activation", manifest.id));
    config::write_atomic(
        &file,
        &json!({"directory": manifest.version, "upgrade": upgrade.clone()}),
    )
    .unwrap();
    assert!(activation::recover(&fixture.0, &[], "0.1.0").is_empty());
    assert!(!file.exists(), "无版本的激活日志应被接受并回滚");
    config::write_atomic(
        &file,
        &json!({"version": manifest.version, "directory": manifest.version, "upgrade": upgrade}),
    )
    .unwrap();
    assert_eq!(
        activation::recover(&fixture.0, &[], "0.1.0").len(),
        1,
        "带版本的旧激活日志应被拒绝"
    );
    assert!(file.exists());
}

#[test]
fn uninstall_sentinel_omits_settings_version() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let manifest = fixture.load().unwrap().manifest;
    let target = fixture
        .0
        .join("plugins")
        .join(&manifest.id)
        .join(&manifest.version);
    std::fs::create_dir_all(&target).unwrap();
    distribution::copy_build(&fixture.0, &target).unwrap();
    let package = manifest::load(&target).unwrap();
    let document = config::load(&fixture.0, &manifest).unwrap();
    let plugin = Installed {
        package,
        enabled: true,
        permissions: vec![],
        scopes: json!({}),
        source: None,
        commands: vec![],
        document,
        development: None,
        compatible: true,
        incompatible: None,
    };
    let target = uninstall::Target::from_installed(&plugin, "zh-CN").unwrap();
    assert!(
        uninstall::run(&fixture.0, &target, true, || {
            Err(HostError::new("IO_ERROR", "测试中断卸载"))
        })
        .is_err()
    );
    let journal: Value =
        serde_json::from_slice(&std::fs::read(uninstall::path(&fixture.0, &manifest.id)).unwrap())
            .unwrap();
    assert!(journal.get("settingsVersion").is_none());
    assert!(journal.get("settings_version").is_none());
    assert_eq!(journal["pluginId"], json!("com.example.toolbox"));
    assert_eq!(journal["version"], json!("0.1.0"));
    let staged = std::fs::read_dir(fixture.0.join("plugins/.staging"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let sentinel: Value =
        serde_json::from_slice(&std::fs::read(staged.join(".sol-uninstall.json")).unwrap())
            .unwrap();
    assert_eq!(sentinel.as_object().unwrap().len(), 2);
    assert_eq!(sentinel["pluginId"], json!("com.example.toolbox"));
    assert!(uninstall::recover(&fixture.0, Some(&[]), "0.1.0").is_empty());
    assert!(!fixture.0.join("plugins").join(&manifest.id).exists());
    assert!(!config::path(&fixture.0, &manifest.id).exists());
}

#[test]
fn upgrade_rejects_removed_values_credentials_and_invalid_types_without_rewriting() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["settingsSchema"]["fields"]
        .as_array_mut()
        .unwrap()
        .push(json!({"key":"token","type":"password"}));
    fixture.manifest(&value);
    let old = fixture.load().unwrap().manifest;
    let mut document = config::load(&fixture.0, &old).unwrap();
    document.values["prefix"] = json!("saved");
    document
        .secret_refs
        .insert("token".into(), uuid::Uuid::new_v4().to_string());
    let file = config::path(&fixture.0, &old.id);
    config::write_atomic(&file, &json!(document)).unwrap();
    let original = std::fs::read(&file).unwrap();
    for field in ["prefix", "token"] {
        let mut new = old.clone();
        new.settings_schema["properties"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(config::prepare(&fixture.0, &new).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), original);
    }
    let mut new = old.clone();
    new.settings_schema["properties"]["prefix"]["type"] = json!("boolean");
    new.settings_defaults["prefix"] = json!(false);
    assert!(config::prepare(&fixture.0, &new).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), original);
}

#[test]
fn upgrade_preview_checks_revision_and_size_limits() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let mut manifest = fixture.load().unwrap().manifest;
    let file = config::path(&fixture.0, &manifest.id);
    let saved =
        json!({"pluginId":manifest.id,"revision":7,"values":{"prefix":"saved"},"secretRefs":{}});
    config::write_atomic(&file, &saved).unwrap();
    let original = std::fs::read(&file).unwrap();
    assert_eq!(
        config::prepare(&fixture.0, &manifest)
            .unwrap()
            .document
            .revision,
        7
    );
    assert_eq!(std::fs::read(&file).unwrap(), original);
    let mut max = config::read(&file).unwrap();
    max.revision = u64::MAX;
    config::write_atomic(&file, &json!(max)).unwrap();
    let mut changed = manifest.clone();
    changed.settings_schema["properties"]["added"] = json!({"type":"string"});
    changed.settings_defaults["added"] = json!("trigger");
    assert_eq!(
        config::prepare(&fixture.0, &changed).unwrap_err().code,
        "CONFLICT"
    );
    config::write_atomic(&file, &saved).unwrap();
    manifest.settings_schema["properties"]["added"] = json!({"type":"string"});
    manifest.settings_defaults["added"] = json!("x".repeat(1024 * 1024));
    assert_eq!(
        config::prepare(&fixture.0, &manifest).unwrap_err().code,
        "QUOTA_EXCEEDED"
    );
    assert_eq!(std::fs::read(&file).unwrap(), original);
}

#[test]
fn nested_secret_fields_are_not_ordinary_values() {
    for additional in [false, true] {
        let schema = json!({"type":"object","properties":{"service":{"type":"object","properties":{"token":{"type":"string","writeOnly":true,"x-sol-secret":true}},"required":["token"],"additionalProperties":additional}},"additionalProperties":additional});
        assert_eq!(config::secret_fields(&schema, ""), vec!["service.token"]);
        assert!(
            manifest::validate_schema(&config::ordinary_schema(&schema), &json!({"service":{}}))
                .is_ok()
        );
        let error = manifest::validate_schema(
            &config::ordinary_schema(&schema),
            &json!({"service":{"token":"do not store"}}),
        )
        .unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(!error.message.contains("do not store"));
    }
}

#[test]
fn secret_declarations_require_stable_unique_string_fields() {
    let secret = json!({"type":"string","writeOnly":true,"x-sol-secret":true});
    for schema in [
        json!({"type":"object","properties":{"token":{"type":"string","x-sol-secret":true}}}),
        json!({"type":"object","properties":{"token":{"type":"number","writeOnly":true,"x-sol-secret":true}}}),
        json!({"type":"object","properties":{"items":{"type":"array","items":{"type":"object","properties":{"token":secret}}}}}),
        json!({"type":"object","properties":{"service.token":secret,"service":{"type":"object","properties":{"token":secret}}}}),
        json!({"allOf":[{"type":"object","properties":{"token":secret}}]}),
    ] {
        assert_eq!(
            config::validate_secrets(&schema).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
    }
    config::validate_secrets(&json!({"type":"object","properties":{"service":{"type":"object","properties":{"token":secret}}}})).unwrap();
}

#[test]
fn plugin_config_persists_current_document_and_rejects_external_edits() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let manifest = fixture.load().unwrap().manifest;
    let file = config::path(&fixture.0, &manifest.id);
    config::write_atomic(
        &file,
        &json!({"pluginId":manifest.id,"revision":7,"values":{"prefix":"saved before upgrade"},"secretRefs":{}}),
    )
    .unwrap();
    let document = config::load(&fixture.0, &manifest).unwrap();
    assert_eq!(document.revision, 7);
    assert_eq!(document.plugin_id, manifest.id);
    assert_eq!(document.values["prefix"], "saved before upgrade");
    let raw: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(raw.as_object().unwrap().len(), 4);
    assert!(raw.get("schemaVersion").is_none());
    assert_eq!(raw["secretRefs"], json!({}));
    let mut external = document.clone();
    external.values["prefix"] = json!("external edit without revision bump");
    config::write_atomic(&file, &json!(external)).unwrap();
    assert_eq!(
        config::save(
            &fixture.0,
            &manifest,
            &document,
            &json!({"prefix":"overwrite"}),
            7
        )
        .unwrap_err()
        .code,
        "CONFLICT"
    );
    assert_eq!(config::read(&file).unwrap(), external);
}

#[test]
fn plugin_storage_rejects_oversized_values_and_preserves_other_plugins() {
    let fixture = Fixture::new();
    let store = crate::usage::test_store(&fixture.0.join("sol.db"));
    let payload = json!("a".repeat(1024));
    store
        .plugin_storage("one", "storage.set", "key-0", &payload)
        .unwrap();
    // 宿主单值上限 16 MiB（JSON 序列化后再计长度）。
    assert_eq!(
        store
            .plugin_storage(
                "one",
                "storage.set",
                "oversized",
                &json!("a".repeat(16 * 1024 * 1024 + 1))
            )
            .unwrap_err()
            .code,
        "QUOTA_EXCEEDED"
    );
    assert_eq!(
        store
            .plugin_storage("one", "storage.get", "key-0", &Value::Null)
            .unwrap(),
        payload
    );
    store
        .plugin_storage("two", "storage.set", "key-0", &json!("isolated"))
        .unwrap();
    store
        .plugin_storage("one", "storage.remove", "key-0", &Value::Null)
        .unwrap();
    assert_eq!(
        store
            .plugin_storage("two", "storage.get", "key-0", &Value::Null)
            .unwrap(),
        json!("isolated")
    );
}

#[test]
fn dynamic_commands_use_stable_ids_and_deletion_invalidates_projection() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["commandTemplates"] = json!([{"code":"variant","type":"script","runtime":"dist/actions.js","handler":"variant","itemsSetting":"items","matches":[{"type":"text"}]}]);
    fixture.manifest(&value);
    let mut package = fixture.load().unwrap();
    package.manifest.settings_schema = json!({"type":"object","properties":{"items":{"type":"array"}},"required":["items"],"additionalProperties":false});
    package.manifest.settings_defaults = json!({"items":[]});
    let commands = project(
        &package,
        &json!({"items":[{"id":"stable","name":"first"}]}),
        "zh-CN",
    )
    .unwrap();
    assert_eq!(
        commands.last().unwrap().id,
        "com.example.toolbox:variant:stable"
    );
    let renamed = project(
        &package,
        &json!({"items":[{"id":"stable","name":"renamed"}]}),
        "zh-CN",
    )
    .unwrap();
    assert_eq!(renamed.last().unwrap().id, commands.last().unwrap().id);
    let rules = renamed.last().unwrap().matches.as_ref().unwrap();
    assert!(
        rules.iter().any(|rule| rule["type"] == "keyword"
            && rule["value"] == "renamed"
            && rule["mode"] == "fuzzy"),
        "模板声明内容规则后仍应按配置项名称检索"
    );
    assert_eq!(
        project(&package, &json!({"items":[]}), "zh-CN")
            .unwrap()
            .len(),
        2
    );
    assert!(
        project(
            &package,
            &json!({"items":[{"id":"same","name":"a"},{"id":"same","name":"b"}]}),
            "zh-CN",
        )
        .is_err()
    );
}

#[test]
fn dynamic_commands_without_rules_keep_name_only_search() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["commandTemplates"] = json!([{"code":"site","type":"script","runtime":"dist/actions.js","handler":"open","itemsSetting":"items"}]);
    fixture.manifest(&value);
    let mut package = fixture.load().unwrap();
    package.manifest.settings_schema = json!({"type":"object","properties":{"items":{"type":"array"}},"required":["items"],"additionalProperties":false});
    package.manifest.settings_defaults = json!({"items":[]});
    let commands = project(
        &package,
        &json!({"items":[{"id":"one","name":"Example"}]}),
        "zh-CN",
    )
    .unwrap();
    let command = commands.last().unwrap();
    assert_eq!(command.name, "Example");
    assert_eq!(command.matches, None, "省略规则时沿用名称检索");
}

#[test]
fn dynamic_commands_derive_site_favicon_without_blocking_invalid_urls() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["commandTemplates"] = json!([{"code":"site","type":"script","runtime":"dist/actions.js","handler":"open","itemsSetting":"items","iconFrom":"url"}]);
    fixture.manifest(&value);
    let mut package = fixture.load().unwrap();
    package.manifest.settings_schema = json!({"type":"object","properties":{"items":{"type":"array"}},"required":["items"],"additionalProperties":false});
    package.manifest.settings_defaults = json!({"items":[]});
    let commands = project(
        &package,
        &json!({"items":[
            {"id":"one","name":"Example","url":"https://example.com/docs"},
            {"id":"two","name":"Port","url":"http://127.0.0.1:5173/app"},
            {"id":"three","name":"Broken","url":"javascript:alert(1)"}
        ]}),
        "zh-CN",
    )
    .unwrap();
    let items: Vec<_> = commands
        .iter()
        .filter(|command| command.variant_id.is_some())
        .collect();
    assert_eq!(items[0].icon_url, "https://example.com/favicon.ico");
    assert_eq!(items[1].icon_url, "http://127.0.0.1:5173/favicon.ico");
    assert!(
        !items[2].icon_url.starts_with("javascript:"),
        "非 http(s) 地址回退默认图标"
    );
    assert!(!items[2].icon_url.is_empty());
}

fn session() -> sessions::Session {
    sessions::Session {
        precreated: false,
        shown: true,
        id: "session".into(),
        plugin_id: "com.example.toolbox".into(),
        command_id: Some("command".into()),
        window: "main".into(),
        webview: Some("plugin-session".into()),
        presentation: "embedded".into(),
        header: "host".into(),
        chrome: "host".into(),
        title: "Toolbox".into(),
        window_options: Default::default(),
        window_size: None,
        context: json!({"invocationId":"current"}),
        ready: true,
        shell_ready: false,
        entered: tokio::sync::watch::channel(Some(true)).0,
        visible: true,
        minimized: false,
        skip_taskbar: false,
        escape_enabled: true,
        launcher_return: None,
        idle: Default::default(),
        terminal: None,
        sub_input: Value::Null,
        input_resources: Default::default(),
        parent: None,
        call_chain: vec!["com.example.toolbox:view".into()],
        paste_target: None,
        overlay_return_window: None,
        origin: None,
    }
}

#[test]
fn only_interactive_selection_overlays_take_escape_from_sol() {
    let mut entry = session();
    assert!(!entry.takes_overlay_keys());
    entry.presentation = "overlay".into();
    entry.skip_taskbar = true;
    assert!(entry.takes_overlay_keys());
    entry.visible = false;
    assert!(!entry.takes_overlay_keys());
    entry.visible = true;
    entry.window_options.ignore_cursor_events = Some(true);
    assert!(!entry.takes_overlay_keys());
    entry.window_options.ignore_cursor_events = Some(false);
    entry.skip_taskbar = false;
    assert!(!entry.takes_overlay_keys());
}

#[test]
fn session_identity_follows_the_invoked_command() {
    let command = CommandInfo {
        id: "com.example.toolbox:beta".into(),
        plugin_id: "com.example.toolbox".into(),
        name: "VS Code 最近项目".into(),
        kind: "ui".into(),
        matches: None,
        icon_url: "data:image/png;base64,COMMAND".into(),
        variant_id: None,
        development: false,
        minimizable: true,
        command: serde_json::from_value(json!({
            "code": "beta",
            "name": "t:command.beta",
            "type": "ui",
            "entry": "dist/view.html"
        }))
        .unwrap(),
    };
    let plugin_icon = "data:image/png;base64,PLUGIN";

    // 命中带图标的指令：名称与图标都跟随指令（含动态指令名与站点 favicon）。
    let (name, icon) = sessions::command_identity("项目管理", plugin_icon, Some(&command));
    assert_eq!(name, "VS Code 最近项目");
    assert_eq!(icon, "data:image/png;base64,COMMAND");

    // 未命中指令（如设置页会话）回退插件身份。
    let (name, icon) = sessions::command_identity("项目管理", plugin_icon, None);
    assert_eq!(name, "项目管理");
    assert_eq!(icon, plugin_icon);

    // 指令未声明图标时回退插件图标。
    let mut plain = command.clone();
    plain.icon_url = String::new();
    let (_, icon) = sessions::command_identity("项目管理", plugin_icon, Some(&plain));
    assert_eq!(icon, plugin_icon);
}

#[test]
fn effective_window_size_prefers_plugin_declaration() {
    let mut current = session();
    current.window_options.width = Some(840);
    current.window_options.height = Some(600);
    assert_eq!(sessions::effective_window_size(&current), (840, 600));
    current.window_size = Some((880.4, 719.6));
    assert_eq!(sessions::effective_window_size(&current), (880, 720));
    current.window_options.width = None;
    current.window_options.height = None;
    current.window_size = None;
    assert_eq!(sessions::effective_window_size(&current), (720, 500));
}

#[test]
fn embedded_content_starts_at_target_size_instead_of_launcher_size() {
    let mut current = session();
    current.window = "main".into();
    current.presentation = "embedded".into();
    current.window_options.width = Some(1180);
    current.window_options.height = Some(720);
    assert_eq!(
        sessions::content_view_size(&current, (720., 58.)),
        (1180., 720.)
    );
    current.window_size = Some((840., 380.));
    assert_eq!(
        sessions::content_view_size(&current, (720., 58.)),
        (840., 380.)
    );
    current.window = "plugin-window-session".into();
    current.presentation = "detached".into();
    assert_eq!(
        sessions::content_view_size(&current, (840., 600.)),
        (840., 600.)
    );
}

#[test]
fn declared_window_size_is_stored_on_the_session() {
    use tauri::Manager;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    let settings = crate::settings::SettingsState {
        value: Default::default(),
        revision: 0,
        diagnostics: Vec::new(),
        file: Default::default(),
    };
    let app = mock_builder()
        .manage(crate::state::AppState::new(settings, Default::default()))
        .build(mock_context(noop_assets()))
        .unwrap();
    app.state::<crate::state::AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap()
        .entries
        .insert("session".into(), session());
    sessions::set_window_size(app.handle(), "session", (960., 700.));
    let stored = app
        .state::<crate::state::AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap()
        .entries
        .get("session")
        .unwrap()
        .window_size;
    assert_eq!(stored, Some((960., 700.)));
}

#[test]
fn window_icon_only_decodes_local_command_data_urls() {
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode([1u8, 2, 3, 4]);
    assert_eq!(
        sessions::decode_icon_data_url(&format!("data:image/png;base64,{encoded}")),
        Some(vec![1, 2, 3, 4])
    );
    assert_eq!(
        sessions::decode_icon_data_url("https://example.com/favicon.ico"),
        None
    );
    assert_eq!(
        sessions::decode_icon_data_url("data:image/svg+xml,%3Csvg%2F%3E"),
        None
    );
}

#[test]
fn official_window_icons_keep_transparent_corners() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins");
    for entry in std::fs::read_dir(root).unwrap() {
        let dir = entry.unwrap().path();
        if !dir.join("sol.plugin.json").exists() {
            continue;
        }
        let package = manifest::load(&dir).unwrap();
        let manifest = &package.manifest;
        let icons = std::iter::once(&manifest.icon)
            .chain(manifest.commands.iter().filter_map(|cmd| cmd.icon.as_ref()));
        for path in icons {
            let bytes = std::fs::read(dir.join(path)).unwrap();
            let icon = sessions::decode_window_icon(&bytes).unwrap();
            assert_eq!((icon.width(), icon.height()), (256, 256));
            let alpha = |x: usize, y: usize| icon.rgba()[(y * 256 + x) * 4 + 3];
            for (x, y) in [(0, 0), (255, 0), (0, 255), (255, 255)] {
                assert_eq!(alpha(x, y), 0, "{}: {path}", manifest.id);
            }
            assert_eq!(alpha(128, 128), 255, "{}: {path}", manifest.id);
        }
    }
}

#[test]
fn window_icon_decodes_svg_icons_into_square_rgba() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 48"><rect width="24" height="48" fill="#3b82f6"/></svg>"##;
    let icon = sessions::decode_window_icon(svg).expect("SVG 图标应能光栅化为窗口图标");
    #[cfg(target_os = "macos")]
    {
        let native = sessions::miniwindow_image(&icon).expect("应能创建最小化窗口图标");
        assert_eq!(native.size().width, 256.);
        assert_eq!(native.size().height, 256.);
    }
    assert_eq!(icon.width(), 256);
    assert_eq!(icon.height(), 256);
    assert_eq!(icon.rgba().len(), 256 * 256 * 4);
    // 中心像素应被蓝色矩形覆盖，确保 SVG 实际已居中渲染。
    let center = (128 * 256 + 128) * 4;
    assert_eq!(&icon.rgba()[center..center + 4], &[0x3b, 0x82, 0xf6, 0xff]);
}

#[cfg(target_os = "macos")]
#[test]
fn dock_icon_adds_macos_safe_area_padding_without_double_shrinking() {
    // 满铺 256×256 插件图标应按 macOS HIG（824/1024）居中缩放到 206×206，四边留出约 25px 透明安全边距。
    let full = tauri::image::Image::new_owned(vec![0xff; 256 * 256 * 4], 256, 256);
    let png = sessions::encode_dock_icon_png(&full).expect("应能编码 macOS Dock 图标");
    let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(decoded.dimensions(), (256, 256));
    assert_eq!(decoded.get_pixel(0, 0)[3], 0);
    assert_eq!(decoded.get_pixel(12, 128)[3], 0);
    assert_eq!(decoded.get_pixel(243, 128)[3], 0);
    assert_eq!(decoded.get_pixel(128, 128)[3], 255);

    // 已经自带安全边距的图标不应再次缩小。
    let mut padded = image::RgbaImage::new(256, 256);
    for y in 26..230 {
        for x in 26..230 {
            padded.put_pixel(x, y, image::Rgba([0x22, 0x66, 0xaa, 0xff]));
        }
    }
    let already_padded = tauri::image::Image::new_owned(padded.into_raw(), 256, 256);
    let kept_png = sessions::encode_dock_icon_png(&already_padded).expect("应保留已留白图标");
    let kept = image::load_from_memory(&kept_png).unwrap().to_rgba8();
    assert_eq!(kept.get_pixel(26, 128)[3], 255);
    assert_eq!(kept.get_pixel(25, 128)[3], 0);
}

#[test]
fn showing_a_detached_session_emits_window_shown_for_its_own_window_only() {
    use std::sync::{Arc, Mutex};
    use tauri::test::{mock_builder, mock_context, noop_assets};
    use tauri::{Listener, Manager, WebviewWindowBuilder};

    let settings = crate::settings::SettingsState {
        value: Default::default(),
        revision: 0,
        diagnostics: Vec::new(),
        file: Default::default(),
    };
    let app = mock_builder()
        .manage(crate::state::AppState::new(settings, Default::default()))
        .build(mock_context(noop_assets()))
        .unwrap();
    let shown = Arc::new(Mutex::new(Vec::new()));
    for label in ["main", "plugin-window-session"] {
        WebviewWindowBuilder::new(&app, label, Default::default())
            .build()
            .unwrap();
        let events = shown.clone();
        app.get_webview_window(label)
            .unwrap()
            .listen("window:shown", move |_| events.lock().unwrap().push(label));
    }
    let mut current = session();
    current.window = "plugin-window-session".into();
    current.presentation = "detached".into();
    current.webview = None;
    sessions::notify_shown(app.handle(), &current);
    // 只通知会话自己的窗口：主窗口由 show_main 负责，不能重复送达。
    assert_eq!(*shown.lock().unwrap(), ["plugin-window-session"]);
}

#[test]
fn detached_window_readiness_belongs_to_the_shell_page_of_its_own_window() {
    use tauri::Manager;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    let settings = crate::settings::SettingsState {
        value: Default::default(),
        revision: 0,
        diagnostics: Vec::new(),
        file: Default::default(),
    };
    let app = mock_builder()
        .manage(crate::state::AppState::new(settings, Default::default()))
        .build(mock_context(noop_assets()))
        .unwrap();
    let mut current = session();
    current.window = "plugin-window-session".into();
    current.presentation = "detached".into();
    current.webview = None;
    app.state::<crate::state::AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap()
        .entries
        .insert(current.id.clone(), current.clone());
    // 迁移出来的内容页先绘制完成不代表外壳 Header 就绪；窗口要等外壳页主动上报。
    assert!(!sessions::shell_ready(
        app.handle(),
        &current.id,
        "plugin-window-session"
    ));
    sessions::mark_shell_ready(app.handle(), &current.id);
    assert!(sessions::shell_ready(
        app.handle(),
        &current.id,
        "plugin-window-session"
    ));
    // 会话移到其他窗口后，旧外壳的就绪状态不能复用。
    assert!(!sessions::shell_ready(app.handle(), &current.id, "main"));
}

fn detached_return_app(current: sessions::Session) -> tauri::App<tauri::test::MockRuntime> {
    use tauri::Manager;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    let settings = crate::settings::SettingsState {
        value: Default::default(),
        revision: 0,
        diagnostics: Vec::new(),
        file: Default::default(),
    };
    let app = mock_builder()
        .manage(crate::state::AppState::new(settings, Default::default()))
        .build(mock_context(noop_assets()))
        .unwrap();
    app.state::<crate::state::AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap()
        .entries
        .insert(current.id.clone(), current);
    app
}

fn detached_session() -> sessions::Session {
    let mut current = session();
    current.window = "plugin-window-session".into();
    current.presentation = "detached".into();
    current.webview = None;
    current
}

#[test]
fn launcher_open_records_query_for_recent_detached_return_once() {
    use tauri::Manager;

    let current = detached_session();
    let app = detached_return_app(current.clone());
    sessions::record_launcher_return(app.handle(), &current, "launcher", "剪贴板");
    let state = app.state::<crate::state::AppState>();
    let stored = state
        .plugins
        .sessions
        .lock()
        .unwrap()
        .entries
        .get(&current.id)
        .unwrap()
        .clone();
    assert_eq!(
        stored
            .launcher_return
            .as_ref()
            .map(|value| value.query.as_str()),
        Some("剪贴板")
    );
    assert_eq!(
        sessions::take_recent_launcher_return(app.handle(), &current).as_deref(),
        Some("剪贴板")
    );
    assert!(sessions::take_recent_launcher_return(app.handle(), &current).is_none());
    assert!(
        state
            .plugins
            .sessions
            .lock()
            .unwrap()
            .entries
            .get(&current.id)
            .unwrap()
            .launcher_return
            .is_none()
    );
}

#[test]
fn launcher_open_records_query_for_recent_embedded_return_once() {
    use tauri::Manager;

    let current = session();
    let app = detached_return_app(current.clone());
    sessions::record_launcher_return(app.handle(), &current, "launcher", "计算");
    assert_eq!(
        sessions::take_recent_launcher_return(app.handle(), &current).as_deref(),
        Some("计算")
    );
    assert!(sessions::take_recent_launcher_return(app.handle(), &current).is_none());
    assert!(
        app.state::<crate::state::AppState>()
            .plugins
            .sessions
            .lock()
            .unwrap()
            .entries
            .get(&current.id)
            .unwrap()
            .launcher_return
            .is_none()
    );
}

#[test]
fn launcher_return_expires_at_three_seconds() {
    use std::time::Duration;
    use tauri::Manager;

    let current = detached_session();
    let app = detached_return_app(current.clone());
    sessions::record_launcher_return(app.handle(), &current, "launcher", "剪贴板");
    app.state::<crate::state::AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap()
        .entries
        .get_mut(&current.id)
        .unwrap()
        .launcher_return
        .as_mut()
        .unwrap()
        .opened_at -= Duration::from_secs(3);

    assert!(sessions::take_recent_launcher_return(app.handle(), &current).is_none());
    let state = app.state::<crate::state::AppState>();
    let stored = state
        .plugins
        .sessions
        .lock()
        .unwrap()
        .entries
        .get(&current.id)
        .unwrap()
        .clone();
    assert!(stored.launcher_return.is_none());
}

#[test]
fn non_launcher_or_non_detached_open_clears_launcher_return() {
    use tauri::Manager;

    let current = detached_session();
    let app = detached_return_app(current.clone());
    sessions::record_launcher_return(app.handle(), &current, "launcher", "项目");
    assert!(
        app.state::<crate::state::AppState>()
            .plugins
            .sessions
            .lock()
            .unwrap()
            .entries
            .get(&current.id)
            .unwrap()
            .launcher_return
            .is_some()
    );
    sessions::record_launcher_return(app.handle(), &current, "shortcut", "项目");
    assert!(
        app.state::<crate::state::AppState>()
            .plugins
            .sessions
            .lock()
            .unwrap()
            .entries
            .get(&current.id)
            .unwrap()
            .launcher_return
            .is_none()
    );
    let mut overlay = current;
    overlay.presentation = "overlay".into();
    sessions::record_launcher_return(app.handle(), &overlay, "launcher", "项目");
    assert!(
        app.state::<crate::state::AppState>()
            .plugins
            .sessions
            .lock()
            .unwrap()
            .entries
            .get(&overlay.id)
            .unwrap()
            .launcher_return
            .is_none()
    );
}

#[test]
fn bridge_refuses_missing_permission_cross_invocation_and_body_identity() {
    let current = session();
    let mut request:bridge::Request=serde_json::from_value(json!({"requestId":"request","method":"clipboard.writeText","invocationId":"current","params":{"text":"value"}})).unwrap();
    assert_eq!(
        bridge::authorize(&current, &[], &request).unwrap_err().code,
        "PERMISSION_DENIED"
    );
    request.invocation_id = Some("old".into());
    assert_eq!(
        bridge::authorize(&current, &["clipboard:write".into()], &request)
            .unwrap_err()
            .code,
        "INVALID_CONTEXT"
    );
    assert!(
        serde_json::from_value::<bridge::Request>(
            json!({"requestId":"request","pluginId":"forged","method":"settings.get"})
        )
        .is_err()
    );
    request.invocation_id = None;
    assert!(bridge::authorize(&current, &["clipboard:write".into()], &request).is_err());
}

#[test]
fn clipboard_paste_requires_both_permissions() {
    let session = session();
    let request:bridge::Request=serde_json::from_value(json!({"requestId":"paste","method":"clipboard.paste","invocationId":"current","params":{"itemId":"item"}})).unwrap();
    for permissions in [
        vec![],
        vec!["clipboard:paste".into()],
        vec!["clipboard:history".into()],
    ] {
        assert_eq!(
            bridge::authorize(&session, &permissions, &request)
                .unwrap_err()
                .code,
            "PERMISSION_DENIED"
        );
    }
    bridge::authorize(
        &session,
        &["clipboard:paste".into(), "clipboard:history".into()],
        &request,
    )
    .unwrap();
}

#[test]
fn window_create_skips_normal_reuse_even_when_the_main_window_is_gone() {
    let mut current = session();
    assert!(current.can_reuse("command", false));
    assert!(!current.can_reuse("command", true));
    current.precreated = true;
    assert!(current.can_reuse("command", true));
    current.precreated = false;
    current.presentation = "detached".into();
    assert!(current.can_reuse("command", false));
    current.context["trigger"] = json!("window");
    assert!(!current.can_reuse("command", false));
    assert!(!current.can_reuse("command", true));
}

#[test]
fn window_create_only_accepts_current_ui_command_and_args() {
    let mut current = session();
    let mut request: bridge::Request = serde_json::from_value(
        json!({"requestId":"new","method":"window.create","params":{"args":{"note":"a"}}}),
    )
    .unwrap();
    bridge::authorize(&current, &[], &request).unwrap();
    for presentation in ["overlay", "settings", "script"] {
        current.presentation = presentation.into();
        assert_eq!(
            bridge::authorize(&current, &[], &request).unwrap_err().code,
            "INVALID_CONTEXT"
        );
    }
    current.presentation = "detached".into();
    bridge::authorize(&current, &[], &request).unwrap();
    request.params = json!({"commandId":"another:command"});
    assert_eq!(
        bridge::authorize(&current, &[], &request).unwrap_err().code,
        "INVALID_ARGUMENT"
    );
}

#[test]
fn precreated_pages_cannot_run_business_or_acknowledge_an_enter_before_first_open() {
    let mut current = session();
    current.precreated = true;
    for method in ["host.getInfo", "settings.get", "commands.ready"] {
        let request =
            serde_json::from_value(json!({"requestId":"startup","method":method})).unwrap();
        bridge::authorize(&current, &[], &request).unwrap();
    }
    for method in [
        "commands.entered",
        "storage.get",
        "storage.set",
        "window.show",
        "clipboard.writeText",
        "host.capabilities",
        "host.requestOsPermission",
        "log.write",
        "assets.read",
        "commands.complete",
    ] {
        let request = serde_json::from_value(
            json!({"requestId":"startup","method":method,"invocationId":"current"}),
        )
        .unwrap();
        assert_eq!(
            bridge::authorize(&current, &["clipboard:write".into()], &request)
                .unwrap_err()
                .code,
            "INVALID_CONTEXT"
        );
    }
}

#[test]
fn os_permission_requests_require_current_calls_and_underlying_capability_grants() {
    let mut current = session();
    for (feature, permission) in [
        ("record:microphone", "screen:record"),
        ("screen:scroll-manual", "screen:capture"),
        ("network:interfaces", "network:interfaces"),
    ] {
        let request = serde_json::from_value(json!({
            "requestId":"permission","invocationId":"current",
            "method":"host.requestOsPermission","params":{"feature":feature}
        }))
        .unwrap();
        assert_eq!(
            bridge::authorize(&current, &[], &request).unwrap_err().code,
            "PERMISSION_DENIED"
        );
        bridge::authorize(&current, &[permission.into()], &request).unwrap();
    }
    let mut request: bridge::Request = serde_json::from_value(json!({
        "requestId":"permission","invocationId":"current",
        "method":"host.requestOsPermission","params":{"feature":"clipboard:paste"}
    }))
    .unwrap();
    assert_eq!(
        bridge::authorize(&current, &["clipboard:paste".into()], &request)
            .unwrap_err()
            .code,
        "PERMISSION_DENIED"
    );
    request.params = json!({"feature":"network:interfaces"});
    request.invocation_id = None;
    assert_eq!(
        bridge::authorize(&current, &["network:interfaces".into()], &request)
            .unwrap_err()
            .code,
        "INVALID_CONTEXT"
    );
    current.presentation = "settings".into();
    bridge::authorize(&current, &["network:interfaces".into()], &request).unwrap();
    current.presentation = "embedded".into();
    current.terminal = Some(json!({"method":"commands.complete"}));
    request.invocation_id = Some("current".into());
    assert_eq!(
        bridge::authorize(&current, &["network:interfaces".into()], &request)
            .unwrap_err()
            .code,
        "INVALID_CONTEXT"
    );
}

#[test]
fn capture_target_apis_share_capture_or_record_permission_but_not_their_operations() {
    let current = session();
    for method in ["screen.sources", "screen.createSelection"] {
        let request: bridge::Request = serde_json::from_value(json!({
            "requestId":"target", "method":method, "invocationId":"current"
        }))
        .unwrap();
        assert_eq!(
            bridge::authorize(&current, &[], &request).unwrap_err().code,
            "PERMISSION_DENIED"
        );
        for grant in ["screen:capture", "screen:record"] {
            bridge::authorize(&current, &[grant.into()], &request).unwrap();
        }
        let mut script = current.clone();
        script.presentation = "script".into();
        script.webview = None;
        if method == "screen.sources" {
            bridge::authorize(&script, &["screen:record".into()], &request).unwrap();
        } else {
            assert_eq!(
                bridge::authorize(&script, &["screen:record".into()], &request)
                    .unwrap_err()
                    .code,
                "INVALID_CONTEXT"
            );
        }
    }
    for (method, wrong, allowed) in [
        ("screen.capture", "screen:record", "screen:capture"),
        ("screen.record.start", "screen:capture", "screen:record"),
    ] {
        let request: bridge::Request = serde_json::from_value(json!({
            "requestId":"operation", "method":method, "invocationId":"current"
        }))
        .unwrap();
        assert_eq!(
            bridge::authorize(&current, &[wrong.into()], &request)
                .unwrap_err()
                .code,
            "PERMISSION_DENIED"
        );
        bridge::authorize(&current, &[allowed.into()], &request).unwrap();
    }
}

#[test]
fn fixed_system_actions_cannot_borrow_each_others_grants_or_accept_shell_commands() {
    let current = session();
    for (action, granted) in [
        ("lock", "system:lock"),
        ("sleep", "system:sleep"),
        ("empty-recycle-bin", "system:empty-recycle-bin"),
    ] {
        let mut request: bridge::Request = serde_json::from_value(json!({"requestId":"system","method":"system.run","invocationId":"current","params":{"action":action}})).unwrap();
        bridge::authorize(&current, &[granted.into()], &request).unwrap();
        assert_eq!(
            bridge::authorize(&current, &["system:other".into()], &request)
                .unwrap_err()
                .code,
            "PERMISSION_DENIED"
        );
        request.params["action"] = json!("cmd /c anything");
        assert_eq!(
            bridge::authorize(&current, &[granted.into()], &request)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
    }
}

#[test]
fn open_url_requires_its_own_grant_and_a_business_invocation() {
    let current = session();
    let request: bridge::Request = serde_json::from_value(json!({
        "requestId":"open", "method":"system.openUrl", "invocationId":"current",
        "params":{"url":"https://example.com"}
    }))
    .unwrap();
    bridge::authorize(&current, &["system:open-url".into()], &request).unwrap();
    assert_eq!(
        bridge::authorize(&current, &["system:lock".into()], &request)
            .unwrap_err()
            .code,
        "PERMISSION_DENIED"
    );
    let mut missing = request;
    missing.invocation_id = None;
    assert_eq!(
        bridge::authorize(&current, &["system:open-url".into()], &missing)
            .unwrap_err()
            .code,
        "INVALID_CONTEXT"
    );
}

#[test]
fn only_the_settings_http_test_can_omit_a_business_invocation() {
    let mut current = session();
    let request: bridge::Request =
        serde_json::from_value(json!({"requestId":"http","method":"http.request","params":{}}))
            .unwrap();
    assert_eq!(
        bridge::authorize(&current, &["http".into()], &request)
            .unwrap_err()
            .code,
        "INVALID_CONTEXT"
    );
    current.presentation = "settings".into();
    current.context = json!({});
    bridge::authorize(&current, &["http".into()], &request).unwrap();
    assert_eq!(
        bridge::authorize(&current, &[], &request).unwrap_err().code,
        "PERMISSION_DENIED"
    );
    let file: bridge::Request =
        serde_json::from_value(json!({"requestId":"file","method":"files.select","params":{}}))
            .unwrap();
    assert_eq!(
        bridge::authorize(&current, &["files:read".into()], &file)
            .unwrap_err()
            .code,
        "INVALID_CONTEXT"
    );
}

#[test]
fn development_remote_patterns_accept_local_ports() {
    use tauri::utils::acl::RemoteUrlPattern;
    for (pattern, url) in [
        ("http://127.0.0.1:*/*", "http://127.0.0.1:5173/index.html"),
        ("http://localhost:*/*", "http://localhost:3000/src/main.ts"),
    ] {
        let pattern: RemoteUrlPattern = pattern.parse().expect("有效来源模式");
        assert!(
            pattern.test(&url.parse().unwrap()),
            "{pattern:?} 应匹配 {url}"
        );
    }
}

#[test]
fn ui_source_checks_actual_origin_and_plugin_path() {
    assert!(sessions::valid_url(
        &tauri::Url::parse("sol-plugin://localhost/com.example.toolbox/dist/view.html").unwrap(),
        "com.example.toolbox",
        None
    ));
    for url in [
        "https://example.com/com.example.toolbox/dist/view.html",
        "http://sol-plugin.localhost:8080/com.example.toolbox/dist/view.html",
        "http://user@sol-plugin.localhost/com.example.toolbox/dist/view.html",
        "sol-plugin://localhost/com.example.other/dist/view.html",
    ] {
        assert!(!sessions::valid_url(
            &tauri::Url::parse(url).unwrap(),
            "com.example.toolbox",
            None
        ));
    }
    assert!(sessions::valid_url(
        &tauri::Url::parse("http://localhost:5173/src/main.ts").unwrap(),
        "com.example.toolbox",
        Some("http://localhost:5173")
    ));
    assert!(!sessions::valid_url(
        &tauri::Url::parse("http://localhost:5174/src/main.ts").unwrap(),
        "com.example.toolbox",
        Some("http://localhost:5173")
    ));
}

#[test]
fn file_tokens_bind_plugin_session_access_and_selected_file() {
    let fixture = Fixture::new();
    let mut grants = files::Grants::default();
    let token = grants
        .grant("plugin", "session", &fixture.0, true, files::Access::Read)
        .unwrap();
    assert!(
        grants
            .resolve("plugin", "session", &token, "dist/actions.js", false)
            .is_ok()
    );
    // 空相对路径表示目录令牌根本身（打包输出位置就是这种用法）。
    assert!(
        grants
            .resolve("plugin", "session", &token, "", false)
            .is_ok()
    );
    for (plugin, session, relative, write) in [
        ("other", "session", "dist/actions.js", false),
        ("plugin", "other", "dist/actions.js", false),
        ("plugin", "session", "../outside", false),
        ("plugin", "session", "dist/actions.js", true),
    ] {
        assert!(
            grants
                .resolve(plugin, session, &token, relative, write)
                .is_err()
        );
    }
    let file = grants
        .grant(
            "plugin",
            "session",
            &fixture.0.join("dist/actions.js"),
            false,
            files::Access::ReadWrite,
        )
        .unwrap();
    assert!(
        grants
            .resolve("plugin", "session", &file, "", false)
            .is_ok()
    );
    assert!(
        grants
            .resolve("plugin", "session", &file, "other.js", false)
            .is_err()
    );
    assert!(grants.root("plugin", "session", &file, false).is_err());
    grants.revoke_session("session");
    assert!(
        grants
            .resolve("plugin", "session", &token, "dist/actions.js", false)
            .is_err()
    );
}

#[test]
fn file_text_writes_are_atomic_and_do_not_overwrite_without_opt_in() {
    let fixture = Fixture::new();
    let file = fixture.0.join("text.txt");
    files::write_text(&file, "first", false).unwrap();
    assert_eq!(
        files::write_text(&file, "second", false).unwrap_err().code,
        "CONFLICT"
    );
    assert_eq!(files::read_text(&file).unwrap(), "first");
    files::write_text(&file, "replacement", true).unwrap();
    assert_eq!(files::read_text(&file).unwrap(), "replacement");
    std::fs::write(&file, [0xff]).unwrap();
    assert_eq!(
        files::read_text(&file).unwrap_err().code,
        "UNSUPPORTED_FORMAT"
    );
    assert_eq!(
        files::write_text(&file, &"x".repeat(4 * 1024 * 1024 + 1), true)
            .unwrap_err()
            .code,
        "QUOTA_EXCEEDED"
    );
    assert_eq!(std::fs::read(&file).unwrap(), vec![0xff]);
    assert!(!std::fs::read_dir(&fixture.0).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".sol-write")
    }));
}

#[test]
fn file_binary_reads_raw_bytes_and_enforces_permission_and_limit() {
    let fixture = Fixture::new();
    let png = fixture.0.join("sample.png");
    let raw = vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0xff];
    std::fs::write(&png, &raw).unwrap();
    assert_eq!(files::read_binary(&png).unwrap(), raw);
    assert_eq!(
        files::read_binary(&fixture.0).unwrap_err().code,
        "INVALID_ARGUMENT"
    );
    let oversized = fixture.0.join("huge.bin");
    std::fs::write(&oversized, vec![0u8; files::BINARY_LIMIT + 1]).unwrap();
    assert_eq!(
        files::read_binary(&oversized).unwrap_err().code,
        "QUOTA_EXCEEDED"
    );

    let current = session();
    let request: bridge::Request = serde_json::from_value(json!({
        "requestId": "bin-read",
        "invocationId": "current",
        "method": "files.readBinary",
        "params": { "pathToken": "file-1", "relativePath": "sample.png" }
    }))
    .unwrap();
    assert_eq!(
        bridge::authorize(&current, &[], &request).unwrap_err().code,
        "PERMISSION_DENIED"
    );
    bridge::authorize(&current, &["files:read".into()], &request).unwrap();
}

#[test]
fn file_mkdir_creates_directory_and_enforces_write_permission_and_conflict() {
    let fixture = Fixture::new();
    let mut grants = files::Grants::default();
    let token = grants
        .grant(
            "plugin",
            "session",
            &fixture.0,
            true,
            files::Access::ReadWrite,
        )
        .unwrap();

    let resolved = grants
        .resolve("plugin", "session", &token, "sub-folder", true)
        .unwrap();
    files::mkdir(&resolved).unwrap();
    assert!(fixture.0.join("sub-folder").is_dir());
    assert_eq!(files::mkdir(&resolved).unwrap_err().code, "CONFLICT");

    let current = session();
    let request: bridge::Request = serde_json::from_value(json!({
        "requestId": "mkdir-1",
        "invocationId": "current",
        "method": "files.mkdir",
        "params": { "pathToken": token, "relativePath": "sub-folder" }
    }))
    .unwrap();
    assert_eq!(
        bridge::authorize(&current, &["files:read".into()], &request)
            .unwrap_err()
            .code,
        "PERMISSION_DENIED"
    );
    bridge::authorize(&current, &["files:write".into()], &request).unwrap();

    // 验证 files::remove 可删除普通文件与非空子目录
    let nested = resolved.join("nested.txt");
    std::fs::write(&nested, "hello").unwrap();
    files::remove(&resolved).unwrap();
    assert!(!fixture.0.join("sub-folder").exists());
}

#[cfg(windows)]
#[test]
fn file_tokens_recheck_junctions_and_reject_root_replacement() {
    let fixture = Fixture::new();
    let outside = Fixture::new();
    let mut grants = files::Grants::default();
    let token = grants
        .grant(
            "plugin",
            "session",
            &fixture.0,
            true,
            files::Access::ReadWrite,
        )
        .unwrap();
    let link = fixture.0.join("linked");
    // 原生 junction 无需管理员权限；路径来自本测试生成的临时目录。
    assert!(
        std::process::Command::new("cmd.exe")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside.0)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        grants
            .resolve("plugin", "session", &token, "linked/dist/actions.js", false)
            .is_err()
    );
    assert!(
        grants
            .resolve("plugin", "session", &token, "linked/new.txt", true)
            .is_err()
    );
    std::fs::remove_dir(&link).unwrap();
    let selected = fixture.0.join("selected");
    std::fs::create_dir(&selected).unwrap();
    let token = grants
        .grant(
            "plugin",
            "session",
            &selected,
            true,
            files::Access::ReadWrite,
        )
        .unwrap();
    std::fs::remove_dir(&selected).unwrap();
    assert!(
        std::process::Command::new("cmd.exe")
            .args(["/C", "mklink", "/J"])
            .arg(&selected)
            .arg(&outside.0)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(grants.root("plugin", "session", &token, true).is_err());
    std::fs::remove_dir(selected).unwrap();
}

#[test]
fn pending_requests_are_session_bound_and_cancellation_is_sticky() {
    let mut calls = bridge::PendingCalls::default();
    calls.begin("one", "id").unwrap();
    calls.begin("two", "id").unwrap();
    assert_eq!(calls.begin("one", "id").unwrap_err().code, "CONFLICT");
    calls.cancel("one", "id");
    assert_eq!(calls.check("one", "id").unwrap_err().code, "CANCELLED");
    calls.check("two", "id").unwrap();
    calls.cancel("two", "other");
    calls.check("two", "id").unwrap();
    assert_eq!(calls.check("missing", "id").unwrap_err().code, "CANCELLED");
}

#[test]
fn bridge_accepts_bounded_file_text_without_expanding_other_request_limits() {
    let current = session();
    let mut request = bridge::Request {
        timeout_ms: None,
        request_id: "text".into(),
        invocation_id: Some("current".into()),
        method: "files.writeText".into(),
        params: json!({"pathToken":"token","relativePath":"text.txt","overwrite":false,"text":"\n".repeat(1024 * 1024)}),
    };
    bridge::authorize(&current, &["files:write".into()], &request).unwrap();
    request.method = "storage.set".into();
    assert_eq!(
        bridge::authorize(&current, &[], &request).unwrap_err().code,
        "INVALID_ARGUMENT"
    );
}

#[test]
fn asset_access_and_url_leases_are_separate_and_session_bound() {
    let mut grants = assets::Grants::default();
    grants.grant("one", "session", "asset").unwrap();
    assert!(grants.check("two", "session", "asset").is_err());
    assert!(grants.check("one", "other", "asset").is_err());
    let url = grants.url("one", "session", "asset").unwrap();
    grants.release_url("one", "session", &url).unwrap();
    grants.check("one", "session", "asset").unwrap();
    assert!(grants.resolve_url("one", "session", &url).is_err());
    let url = grants.url("one", "session", "asset").unwrap();
    grants.retain("one", "session", "asset").unwrap();
    grants.release("one", "session", "asset").unwrap();
    grants.release("one", "session", "asset").unwrap();
    assert_eq!(grants.resolve_url("one", "session", &url).unwrap(), "asset");
    grants.grant("one", "other", "asset").unwrap();
    grants.revoke("session");
    assert!(grants.resolve_url("one", "session", &url).is_err());
    grants.check("one", "other", "asset").unwrap();
    grants.release("one", "other", "asset").unwrap();
    assert!(grants.check("one", "other", "asset").is_err());
}

#[test]
fn history_asset_access_is_separate_from_the_plugin_quota() {
    let mut grants = assets::Grants::default();
    for index in 0..256 {
        grants
            .grant("one", "session", &format!("asset-{index}"))
            .unwrap();
    }
    assert_eq!(
        grants.grant("one", "session", "overflow").unwrap_err().code,
        "QUOTA_EXCEEDED"
    );
    let mut history_urls = Vec::new();
    for index in 0..300 {
        let id = format!("history-{index}");
        grants.observe_history("one", "session", &id).unwrap();
        history_urls.push(grants.url("one", "session", &id).unwrap());
    }
    let url = grants.url("one", "session", "asset-0").unwrap();
    grants.release_url("one", "session", &url).unwrap();
    let held = grants.held_ids("one", "session");
    assert_eq!(held.len(), 256);
    assert!(held.iter().all(|id| id.starts_with("asset-")));
    grants.release("one", "session", "history-0").unwrap();
    grants.check("one", "session", "history-0").unwrap();
    grants
        .release_url("one", "session", &history_urls[0])
        .unwrap();
    assert!(grants.check("one", "session", "history-0").is_err());
}

#[test]
fn history_observations_have_a_separate_limit() {
    let mut grants = assets::Grants::default();
    for index in 0..assets::SESSION_HISTORY_LIMIT {
        grants
            .observe_history("one", "session", &format!("history-{index}"))
            .unwrap();
    }
    assert_eq!(
        grants
            .observe_history("one", "session", "overflow")
            .unwrap_err()
            .code,
        "QUOTA_EXCEEDED"
    );
    grants.observe_history("one", "other", "asset").unwrap();
}

#[test]
fn assets_copy_content_persist_metadata_and_publish_without_overwriting() {
    let fixture = Fixture::new();
    let store = crate::usage::test_store(&fixture.0.join("sol.db"));
    let source = fixture.0.join("binary");
    let bytes: Vec<u8> = (0..=255).cycle().take(8192).collect();
    std::fs::write(&source, &bytes).unwrap();
    let root = fixture.0.join("stored");
    let info =
        assets::import_file(&store, &root, "plugin", &source, "application/zip", None).unwrap();
    std::fs::write(&source, "replaced").unwrap();
    assert_eq!(std::fs::read(root.join(&info.id)).unwrap(), bytes);
    assert_eq!(info.byte_size, 8192);
    let exported = fixture.0.join("export.zip");
    assets::write_file(&exported, &bytes, false).unwrap();
    assert_eq!(
        assets::write_file(&exported, b"changed", false)
            .unwrap_err()
            .code,
        "CONFLICT"
    );
    assert_eq!(std::fs::read(&exported).unwrap(), bytes);
    assets::write_file(&exported, b"changed", true).unwrap();
    assert_eq!(std::fs::read(&exported).unwrap(), b"changed");
}

#[test]
fn replacing_input_releases_only_its_implicit_hold() {
    let mut grants = assets::Grants::default();
    grants.grant_input("plugin", "session", "input").unwrap();
    grants.retain("plugin", "session", "input").unwrap();
    grants.end_input("plugin", "session", "input");
    grants.check("plugin", "session", "input").unwrap();
    grants.release("plugin", "session", "input").unwrap();
    assert!(grants.check("plugin", "session", "input").is_err());
    grants.grant_input("plugin", "session", "input").unwrap();
    let url = grants.url("plugin", "session", "input").unwrap();
    grants.release("plugin", "session", "input").unwrap();
    grants.retain("plugin", "session", "input").unwrap();
    grants.end_input("plugin", "session", "input");
    grants.release_url("plugin", "session", &url).unwrap();
    grants.check("plugin", "session", "input").unwrap();
    grants.release("plugin", "session", "input").unwrap();
    assert!(grants.check("plugin", "session", "input").is_err());
    grants.grant_input("plugin", "session", "input").unwrap();
    grants.end_input("plugin", "session", "input");
    assert!(grants.check("plugin", "session", "input").is_err());
}

#[test]
fn image_assets_validate_decoded_bytes_instead_of_trusting_mime_or_headers() {
    let fixture = Fixture::new();
    let png = std::fs::read(fixture.0.join("public/icon.png")).unwrap();
    assert_eq!(assets::image_dimensions(&png, "image/png").unwrap(), (2, 2));
    assert_eq!(
        assets::image_dimensions(&png, "image/jpeg")
            .unwrap_err()
            .code,
        "UNSUPPORTED_FORMAT"
    );
    assert_eq!(
        assets::image_dimensions(b"<script>alert(1)</script>", "image/png")
            .unwrap_err()
            .code,
        "UNSUPPORTED_FORMAT"
    );
    assert!(assets::image_dimensions(&png[..png.len() / 2], "image/png").is_err());
}

#[test]
fn plugin_archives_only_include_validated_build_resources() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    std::fs::create_dir(fixture.0.join("src")).unwrap();
    std::fs::write(fixture.0.join("src/source.ts"), "source").unwrap();
    std::fs::write(fixture.0.join(".env"), "credential").unwrap();
    std::fs::write(fixture.0.join("settings.json"), "private").unwrap();
    let archive = fixture.0.join("package.zip");
    distribution::package(&fixture.0, &archive, "0.1.0").unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&archive).unwrap()).unwrap();
    let names: Vec<_> = (0..zip.len())
        .map(|index| zip.by_index(index).unwrap().name().unwrap().into_owned())
        .collect();
    assert!(names.iter().all(|name| name == "sol.plugin.json"
        || name.starts_with("dist/")
        || name.starts_with("assets/")
        || name.starts_with("public/")));
    let before = std::fs::read(&archive).unwrap();
    assert!(distribution::package(&fixture.0, &archive, "0.1.0").is_err());
    assert_eq!(std::fs::read(&archive).unwrap(), before);
}

#[test]
fn asset_recovery_removes_crash_leftovers_but_keeps_database_references() {
    let fixture = Fixture::new();
    let store = crate::usage::test_store(&fixture.0.join("sol.db"));
    let root = fixture.0.join("stored");
    let source = fixture.0.join("public/icon.png");
    let temporary =
        assets::import_file(&store, &root, "plugin", &source, "image/png", Some((2, 2))).unwrap();
    let retained =
        assets::import_file(&store, &root, "plugin", &source, "image/png", Some((2, 2))).unwrap();
    {
        let db = store.connection.lock().unwrap();
        db.execute_batch("CREATE TABLE retained_asset(asset_id TEXT REFERENCES asset(id));")
            .unwrap();
        db.execute("INSERT INTO retained_asset VALUES(?1)", [&retained.id])
            .unwrap();
    }
    let orphan = root.join(id("asset"));
    std::fs::write(&orphan, b"partial").unwrap();
    let unrelated = root.join("personal.png");
    std::fs::write(&unrelated, b"leave alone").unwrap();
    assets::recover(&store, &root).unwrap();
    assert!(!root.join(temporary.id).exists());
    assert!(!orphan.exists());
    assert_eq!(
        std::fs::read(root.join(retained.id)).unwrap(),
        std::fs::read(source).unwrap()
    );
    assert!(unrelated.is_file());
}

fn lists() -> Value {
    json!({
        "engines":{"sol":"^0.1.0"},"id":"com.example.providers","name":"列表测试","version":"0.1.0","icon":"public/icon.png",
        "settingsSchema":{"fields":[
            {"key":"target","type":"input","value":"zh-CN"},
            {"key":"providers","type":"list","label":"供应商","maxItems":3,
             "item":{"title":"供应商","fields":[
                {"key":"name","type":"input"},
                {"key":"baseUrl","type":"input"},
                {"key":"apiKey","type":"password"}
             ]}}
        ]},
        "commands":[],
        "permissions":["http"],
        "scopes":{"http":[{"originSetting":"providers[].baseUrl","paths":["/*"]}]}
    })
}

fn list_document(manifest: &manifest::Manifest, values: Value) -> Value {
    json!({
        "pluginId":manifest.id,
        "revision":0,
        "values":values,
        "secretRefs":{}
    })
}

#[test]
fn list_secrets_resolve_by_stable_item_id() {
    let fixture = Fixture::new();
    fixture.manifest(&lists());
    let package = fixture.load().unwrap();
    let manifest = &package.manifest;
    let schema = &manifest.settings_schema;
    let secret = config::secret_schema(schema, "providers.abc-1.apiKey").unwrap();
    assert_eq!(secret["x-sol-secret"], json!(true));
    assert!(config::secret_schema(schema, "providers.abc/1.apiKey").is_none());
    assert!(config::secret_schema(schema, "providers.apiKey").is_none());
    assert!(config::secret_schema(schema, "providers.abc-1.id").is_none());
    let mut document = list_document(
        manifest,
        json!({"target":"zh-CN","providers":[
            {"id":"abc-1","name":"A","baseUrl":"https://a.example.com"}
        ]}),
    );
    document["secretRefs"] = json!({"providers.abc-1.apiKey": uuid::Uuid::new_v4().to_string()});
    config::checked_document(manifest, &document).unwrap();
    let mut leaky = document;
    leaky["values"]["providers"][0]["apiKey"] = json!("do not store");
    let error = config::checked_document(manifest, &leaky).unwrap_err();
    assert_eq!(error.code, "INVALID_ARGUMENT");
    assert!(!error.message.contains("do not store"));
}

#[test]
fn list_documents_require_unique_valid_item_ids() {
    let fixture = Fixture::new();
    fixture.manifest(&lists());
    let manifest = fixture.load().unwrap().manifest;
    let save =
        |values: Value| config::checked_document(&manifest, &list_document(&manifest, values));
    save(json!({"target":"zh-CN","providers":[]})).unwrap();
    save(json!({"target":"zh-CN","providers":[
        {"id":"a","name":"A"},{"id":"b","name":"B"}
    ]}))
    .unwrap();
    let duplicate = save(json!({"target":"zh-CN","providers":[{"id":"a"},{"id":"a"}]}));
    assert_eq!(duplicate.unwrap_err().code, "INVALID_ARGUMENT");
    let missing = save(json!({"target":"zh-CN","providers":[{"name":"A"}]}));
    assert!(missing.unwrap_err().message.contains("ID"));
    let invalid = save(json!({"target":"zh-CN","providers":[{"id":"a/b"}]}));
    assert!(invalid.unwrap_err().message.contains("ID"));
    let too_many = save(json!({"target":"zh-CN","providers":[
        {"id":"a"},{"id":"b"},{"id":"c"},{"id":"d"}
    ]}));
    assert_eq!(too_many.unwrap_err().code, "INVALID_ARGUMENT");
}

#[test]
fn list_definitions_require_valid_form_fields() {
    let fixture = Fixture::new();
    let invalid = |mutate: fn(&mut Value), message: &str| {
        let mut value = lists();
        mutate(&mut value);
        fixture.manifest(&value);
        let error = fixture.load().unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(
            error.message.contains(message),
            "{}: {}",
            message,
            error.message
        );
    };
    invalid(
        |value| value["settingsSchema"]["fields"][1]["maxItems"] = json!(33),
        "schema",
    );
    invalid(
        |value| value["settingsSchema"]["fields"][1]["item"] = json!({}),
        "schema",
    );
    invalid(
        |value| value["settingsSchema"]["fields"][1]["item"]["fields"][0]["key"] = json!("id"),
        "id",
    );
    invalid(
        |value| value["settingsSchema"]["fields"][1]["item"]["fields"][0]["unknown"] = json!(1),
        "schema",
    );
    invalid(
        |value| value["settingsSchema"]["fields"][1]["item"]["fields"][2]["value"] = json!("x"),
        "默认值",
    );
    invalid(
        |value| value["settingsSchema"]["fields"][0]["type"] = json!("date"),
        "schema",
    );
}

#[test]
fn translate_manifest_lists_providers_with_stable_ids() {
    let fixture = Fixture::new();
    let value: Value = serde_json::from_str(include_str!(
        "../../../../../plugins/translate/sol.plugin.json"
    ))
    .unwrap();
    std::fs::write(
        fixture.0.join("dist/index.html"),
        "<!doctype html><html><body>translate</body></html>",
    )
    .unwrap();
    fixture.manifest(&value);
    let package = fixture.load().unwrap();
    let schema = &package.manifest.settings_schema;
    assert_eq!(
        schema["properties"]["providers"]["x-sol-list"]["id"],
        json!("id")
    );
    assert!(config::secret_schema(schema, "providers.6f1c.apiKey").is_some());
    let resolved = http::resolve(
        &package.manifest,
        &json!({
            "target":"zh-CN",
            "activeProvider":"a",
            "providers":[
                {"id":"a","baseUrl":"https://a.example.com"},
                {"id":"b","baseUrl":""},
                {"id":"c","baseUrl":"https://c.example.com"}
            ]
        }),
    )
    .unwrap();
    assert_eq!(resolved["http"].as_array().unwrap().len(), 2);
}

fn incompatible_package(fixture: &Fixture) -> manifest::Package {
    let mut value = mixed();
    value["engines"] = json!({"sol": ">=99.0.0"});
    fixture.manifest(&value);
    fixture.load().unwrap()
}

fn installed_record(manifest: &manifest::Manifest) -> store::InstalledRecord {
    store::InstalledRecord {
        id: manifest.id.clone(),
        version: manifest.version.clone(),
        enabled: true,
        source: Some("test".into()),
        permissions: manifest.permissions.clone(),
        scopes: manifest.scopes.clone(),
        development: None,
    }
}

#[test]
fn incompatible_installed_is_disabled_without_commands_or_configuration() {
    let fixture = Fixture::new();
    let package = incompatible_package(&fixture);
    let manifest = package.manifest.clone();
    let installed = incompatible_installed(package, installed_record(&manifest));
    assert!(!installed.compatible);
    assert!(!installed.enabled, "运行时强制禁用，不写入 DB");
    assert!(installed.commands.is_empty());
    assert_eq!(installed.document.revision, 0);
    assert_eq!(installed.document.values, manifest.settings_defaults);
    assert!(installed.document.secret_refs.is_empty());
    assert_eq!(installed.permissions, manifest.permissions);
    assert_eq!(installed.source.as_deref(), Some("test"));
    let incompatible = installed.incompatible.expect("不兼容原因");
    assert_eq!(incompatible.required, ">=99.0.0");
    assert_eq!(incompatible.current, manifest::HOST_SDK_VERSION);
    assert!(incompatible.message.contains(">=99.0.0"));
    assert!(incompatible.message.contains(manifest::HOST_SDK_VERSION));
    assert!(
        !crate::paths::plugin_settings_dir(&fixture.0).exists(),
        "不得读取或写入配置"
    );
}

#[test]
fn ensure_compatible_rejects_incompatible_plugin_and_accepts_loaded_plugin() {
    let fixture = Fixture::new();
    let package = incompatible_package(&fixture);
    let manifest = package.manifest.clone();
    let installed = incompatible_installed(package, installed_record(&manifest));
    let error = ensure_compatible(&installed).unwrap_err();
    assert_eq!(error.code, "INCOMPATIBLE_SDK");
    assert!(error.message.contains(">=99.0.0"));
    assert!(error.message.contains(manifest::HOST_SDK_VERSION));

    let compatible = Installed {
        package: fixture.load_compatible(),
        enabled: true,
        permissions: vec![],
        scopes: json!({}),
        source: None,
        document: config::Document {
            plugin_id: "com.example.toolbox".into(),
            revision: 0,
            values: json!({"prefix": ""}),
            secret_refs: Default::default(),
        },
        commands: vec![],
        development: None,
        compatible: true,
        incompatible: None,
    };
    ensure_compatible(&compatible).unwrap();
}

#[test]
fn uninstall_broken_record_clears_stale_journals_and_removes_data() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let manifest = fixture.load().unwrap().manifest;
    let target = fixture
        .0
        .join("plugins")
        .join(&manifest.id)
        .join(&manifest.version);
    std::fs::create_dir_all(&target).unwrap();
    distribution::copy_build(&fixture.0, &target).unwrap();
    let config_file = config::path(&fixture.0, &manifest.id);
    std::fs::create_dir_all(config_file.parent().unwrap()).unwrap();
    std::fs::write(
        &config_file,
        json!({"pluginId":manifest.id,"schemaVersion":1,"revision":2,"values":{"prefix":"saved"},"secretRefs":{}})
            .to_string(),
    )
    .unwrap();
    let activation =
        crate::paths::plugin_settings_dir(&fixture.0).join(format!(".{}.activation", manifest.id));
    std::fs::write(
        &activation,
        json!({"version":"0.1.0","directory":manifest.version,"upgrade":{"previous":null,"document":{"pluginId":manifest.id,"revision":0,"values":{"prefix":""},"secretRefs":{}}}})
            .to_string(),
    )
    .unwrap();
    let store = crate::usage::test_store(&fixture.0.join("sol.db"));
    store
        .connection
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO config_write_journal(item_key,config_json) VALUES(?1,?2)",
            rusqlite::params![format!("plugin:{}:settings", manifest.id), "{}"],
        )
        .unwrap();
    drop(store);
    let record = installed_record(&manifest);
    let target = uninstall::Target::from_record(&fixture.0, &record).unwrap();
    assert_eq!(target.name, "测试工具箱");
    assert_eq!(target.directory, manifest.version);
    assert_eq!(
        activation::ensure_ready(&fixture.0, &manifest.id)
            .unwrap_err()
            .code,
        "CONFLICT",
        "旧格式激活日志会永久阻塞卸载"
    );
    assert_eq!(
        uninstall::run(&fixture.0, &target, true, || Ok(()))
            .unwrap_err()
            .code,
        "CONFLICT"
    );
    activation::discard_stale(&fixture.0, &manifest.id).unwrap();
    crate::config_write::discard(&fixture.0, crate::config_write::Item::Plugin(&manifest.id))
        .unwrap();
    uninstall::run(&fixture.0, &target, true, || Ok(())).unwrap();
    assert!(!fixture.0.join("plugins").join(&manifest.id).exists());
    assert!(!config_file.exists());
    assert!(!activation.exists());
    assert!(!uninstall::path(&fixture.0, &manifest.id).exists());
    assert!(
        crate::config_write::pending(&fixture.0, crate::config_write::Item::Plugin(&manifest.id))
            .unwrap()
            .is_none()
    );
}

#[test]
fn reinstall_prepare_discards_stale_journals_for_broken_records() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let package = fixture.load().unwrap();
    let plugin_id = &package.manifest.id;
    // 旧格式激活日志与配置写入日志会让安装预览一直返回 CONFLICT。
    let settings_dir = crate::paths::plugin_settings_dir(&fixture.0);
    std::fs::create_dir_all(&settings_dir).unwrap();
    let activation = settings_dir.join(format!(".{plugin_id}.activation"));
    std::fs::write(
        &activation,
        json!({"version":"0.1.0","directory":"0.1.0","upgrade":{"previous":null,"document":{"pluginId":plugin_id,"revision":0,"values":{"prefix":""},"secretRefs":{}}}})
            .to_string(),
    )
    .unwrap();
    let store = crate::usage::test_store(&fixture.0.join("sol.db"));
    store
        .connection
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO config_write_journal(item_key,config_json) VALUES(?1,?2)",
            rusqlite::params![format!("plugin:{plugin_id}:settings"), "{}"],
        )
        .unwrap();
    drop(store);
    // 旧本机 5 字段配置按默认值重建，不阻塞重装。
    std::fs::write(
        config::path(&fixture.0, plugin_id),
        json!({"pluginId":plugin_id,"schemaVersion":1,"revision":2,"values":{"prefix":"saved"},"secretRefs":{}})
            .to_string(),
    )
    .unwrap();
    assert_eq!(
        distribution::prepare_configuration_at(&fixture.0, &package, false)
            .unwrap_err()
            .code,
        "CONFLICT",
        "残留日志会永久阻塞重装"
    );
    let upgrade = distribution::prepare_configuration_at(&fixture.0, &package, true).unwrap();
    assert_eq!(upgrade.document.revision, 0);
    assert_eq!(upgrade.document.values, package.manifest.settings_defaults);
    assert!(upgrade.previous.is_none());
    assert!(!activation.exists());
    assert!(
        crate::config_write::pending(&fixture.0, crate::config_write::Item::Plugin(plugin_id))
            .unwrap()
            .is_none()
    );
}

/// 构造硬切换后无法解析的旧清单安装，模拟 broken 记录。
fn broken_install(fixture: &Fixture) -> (manifest::Manifest, store::InstalledRecord) {
    fixture.manifest(&mixed());
    let manifest = fixture.load().unwrap().manifest;
    let directory = fixture
        .0
        .join("plugins")
        .join(&manifest.id)
        .join(&manifest.version);
    std::fs::create_dir_all(&directory).unwrap();
    distribution::copy_build(&fixture.0, &directory).unwrap();
    std::fs::write(
        directory.join("sol.plugin.json"),
        json!({"id": manifest.id, "version": manifest.version}).to_string(),
    )
    .unwrap();
    assert!(
        manifest::load(&directory).is_err(),
        "旧清单必须不可解析才能覆盖 broken 记录"
    );
    let record = installed_record(&manifest);
    (manifest, record)
}

#[test]
fn uninstall_broken_record_retries_manifestless_journal_and_restores_directory() {
    let fixture = Fixture::new();
    let (manifest, record) = broken_install(&fixture);
    let source = fixture.0.join("plugins").join(&manifest.id);
    let directory = source.join(&manifest.version);
    let target = uninstall::Target::from_record(&fixture.0, &record).unwrap();
    assert!(target.manifestless);
    // 模拟日志写入后、提交安装数据库前中断：目录已移入回收站。
    assert!(
        uninstall::run(&fixture.0, &target, true, || {
            Err(HostError::new("IO_ERROR", "模拟中断卸载"))
        })
        .is_err()
    );
    assert!(
        uninstall::read(&fixture.0, &manifest.id)
            .unwrap()
            .manifestless
    );
    assert!(!source.exists());
    // 旧清单不可解析，但重试必须恢复目录并清理日志。
    assert!(
        uninstall::recover(&fixture.0, Some(std::slice::from_ref(&record)), "0.1.0").is_empty()
    );
    assert!(directory.join("sol.plugin.json").exists());
    assert!(!uninstall::path(&fixture.0, &manifest.id).exists());
    assert!(
        fixture
            .0
            .join("plugins/.staging")
            .read_dir()
            .unwrap()
            .next()
            .is_none()
    );
    // 恢复后再次卸载可完整完成。
    let target = uninstall::Target::from_record(&fixture.0, &record).unwrap();
    uninstall::run(&fixture.0, &target, true, || Ok(())).unwrap();
    assert!(!source.exists());
    assert!(!uninstall::path(&fixture.0, &manifest.id).exists());
}

#[test]
fn uninstall_broken_record_clears_journal_when_staging_blocks_rename() {
    let fixture = Fixture::new();
    let (manifest, record) = broken_install(&fixture);
    let source = fixture.0.join("plugins").join(&manifest.id);
    let directory = source.join(&manifest.version);
    // 回收站目录被同名文件占用：日志写入后的目录重命名必然失败。
    std::fs::write(fixture.0.join("plugins/.staging"), b"blocked").unwrap();
    let target = uninstall::Target::from_record(&fixture.0, &record).unwrap();
    assert!(
        uninstall::run(&fixture.0, &target, true, || Ok(())).is_err(),
        "重命名失败必须保留日志"
    );
    assert!(source.exists());
    assert!(
        uninstall::read(&fixture.0, &manifest.id)
            .unwrap()
            .manifestless
    );
    // 目录仍在原位：重试只需清理日志，不得因旧清单解析失败而永久 CONFLICT。
    assert!(
        uninstall::recover(&fixture.0, Some(std::slice::from_ref(&record)), "0.1.0").is_empty()
    );
    assert!(!uninstall::path(&fixture.0, &manifest.id).exists());
    assert!(directory.join("sol.plugin.json").exists());
    // 解除占用后再次卸载可完整完成。
    std::fs::remove_file(fixture.0.join("plugins/.staging")).unwrap();
    let target = uninstall::Target::from_record(&fixture.0, &record).unwrap();
    uninstall::run(&fixture.0, &target, true, || Ok(())).unwrap();
    assert!(!source.exists());
    assert!(!uninstall::path(&fixture.0, &manifest.id).exists());
}

const UNINSTALL_MARKER: &str = ".sol-uninstall.json";

/// 构造常规（清单可解析）安装，并因提交前中断在回收站留下目录与日志。
fn interrupted_regular_install(
    fixture: &Fixture,
) -> (
    manifest::Manifest,
    store::InstalledRecord,
    std::path::PathBuf,
) {
    fixture.manifest(&mixed());
    let manifest = fixture.load().unwrap().manifest;
    let source = fixture.0.join("plugins").join(&manifest.id);
    let directory = source.join(&manifest.version);
    std::fs::create_dir_all(&directory).unwrap();
    distribution::copy_build(&fixture.0, &directory).unwrap();
    let package = manifest::load(&directory).unwrap();
    let record = installed_record(&manifest);
    let installed = Installed {
        package,
        enabled: true,
        permissions: vec![],
        scopes: json!({}),
        source: None,
        commands: vec![],
        document: config::Document {
            plugin_id: manifest.id.clone(),
            revision: 0,
            values: json!({"prefix": ""}),
            secret_refs: Default::default(),
        },
        development: None,
        compatible: true,
        incompatible: None,
    };
    let target = uninstall::Target::from_installed(&installed, "zh-CN").unwrap();
    assert!(!target.manifestless);
    assert!(
        uninstall::run(&fixture.0, &target, true, || {
            Err(HostError::new("IO_ERROR", "模拟中断卸载"))
        })
        .is_err()
    );
    assert!(!source.exists());
    let journal = uninstall::read(&fixture.0, &manifest.id).unwrap();
    assert!(!journal.manifestless, "常规日志必须按清单校验身份");
    (manifest, record, directory)
}

fn staging_entries(fixture: &Fixture) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(fixture.0.join("plugins/.staging"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

#[test]
fn uninstall_regular_record_recovers_when_marker_is_missing() {
    let fixture = Fixture::new();
    let (manifest, record, directory) = interrupted_regular_install(&fixture);
    let staging = staging_entries(&fixture);
    assert_eq!(staging.len(), 1);
    let trash = &staging[0];
    // 模拟“重命名成功后标记写入失败”：目录已在回收站，标记文件不存在。
    std::fs::remove_file(trash.join(UNINSTALL_MARKER)).unwrap();
    assert!(
        uninstall::recover(&fixture.0, Some(std::slice::from_ref(&record)), "0.1.0").is_empty()
    );
    assert!(directory.join("sol.plugin.json").exists());
    assert!(!uninstall::path(&fixture.0, &manifest.id).exists());
    assert!(staging_entries(&fixture).is_empty());
}

#[test]
fn uninstall_regular_record_conflicts_when_marker_and_expected_directory_missing() {
    let fixture = Fixture::new();
    let (manifest, record, directory) = interrupted_regular_install(&fixture);
    let staging = staging_entries(&fixture);
    assert_eq!(staging.len(), 1);
    let trash = &staging[0];
    std::fs::remove_file(trash.join(UNINSTALL_MARKER)).unwrap();
    std::fs::remove_dir_all(trash.join(&manifest.version)).unwrap();
    let journal = uninstall::read(&fixture.0, &manifest.id).unwrap();
    assert_eq!(
        uninstall::recover_one(&fixture.0, &journal, std::slice::from_ref(&record), "0.1.0")
            .unwrap_err()
            .code,
        "CONFLICT",
        "标记缺失且预期目录不存在时必须保留恢复记录"
    );
    let pending = uninstall::recover(&fixture.0, Some(std::slice::from_ref(&record)), "0.1.0");
    assert_eq!(pending.len(), 1);
    assert!(pending[0].error.contains("缺少卸载身份标记"));
    assert!(!directory.exists());
    assert!(trash.exists());
    assert!(uninstall::path(&fixture.0, &manifest.id).exists());
}

#[test]
fn translate_manifest_accepts_custom_provider_base_url_with_path() {
    let fixture = Fixture::new();
    let value: Value = serde_json::from_str(include_str!(
        "../../../../../plugins/translate/sol.plugin.json"
    ))
    .unwrap();
    std::fs::write(
        fixture.0.join("dist/index.html"),
        "<!doctype html><html><body>translate</body></html>",
    )
    .unwrap();
    fixture.manifest(&value);
    let package = fixture.load().unwrap();
    let resolved = http::resolve(
        &package.manifest,
        &json!({
            "target":"zh-CN",
            "activeProvider":"a",
            "providers":[{"id":"a","baseUrl":"https://example.com/v1"}]
        }),
    )
    .unwrap();
    assert_eq!(resolved["http"][0]["origin"], json!("https://example.com"));
}

#[cfg(windows)]
#[test]
fn overlay_tool_window_ex_style_toggles_tool_and_app_flags_without_clobbering_other_bits() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    };
    let preserved =
        (WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize;
    let initial = preserved | WS_EX_APPWINDOW as isize;

    let overlay_style = sessions::overlay_tool_window_ex_style(initial, true);
    assert_ne!(overlay_style & WS_EX_TOOLWINDOW as isize, 0);
    assert_ne!(overlay_style & WS_EX_NOACTIVATE as isize, 0);
    assert_eq!(overlay_style & WS_EX_APPWINDOW as isize, 0);
    assert_eq!(overlay_style & preserved, preserved);

    let preview_style = sessions::overlay_tool_window_ex_style(overlay_style, false);
    assert_eq!(preview_style & WS_EX_TOOLWINDOW as isize, 0);
    assert_eq!(preview_style & WS_EX_NOACTIVATE as isize, 0);
    assert_ne!(preview_style & WS_EX_APPWINDOW as isize, 0);
    assert_eq!(preview_style & preserved, preserved);
}

#[cfg(windows)]
#[test]
fn overlay_ignore_cursor_ex_style_toggles_click_through_while_preserving_overlay_bits() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    };
    let base =
        (WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize;

    let click_through = sessions::overlay_ignore_cursor_ex_style(base, true, true);
    assert_ne!(click_through & WS_EX_LAYERED as isize, 0);
    assert_ne!(click_through & WS_EX_TRANSPARENT as isize, 0);
    assert_ne!(click_through & WS_EX_TOOLWINDOW as isize, 0);
    assert_ne!(click_through & WS_EX_NOACTIVATE as isize, 0);
    assert_ne!(click_through & WS_EX_NOREDIRECTIONBITMAP as isize, 0);
    assert_ne!(click_through & WS_EX_TOPMOST as isize, 0);
    assert_eq!(click_through & WS_EX_APPWINDOW as isize, 0);

    let interactive = sessions::overlay_ignore_cursor_ex_style(click_through, false, true);
    assert_eq!(interactive & WS_EX_LAYERED as isize, 0);
    assert_eq!(interactive & WS_EX_TRANSPARENT as isize, 0);
    assert_ne!(interactive & WS_EX_TOOLWINDOW as isize, 0);
    assert_ne!(interactive & WS_EX_NOACTIVATE as isize, 0);
    assert_ne!(interactive & WS_EX_NOREDIRECTIONBITMAP as isize, 0);
    assert_ne!(interactive & WS_EX_TOPMOST as isize, 0);
    assert_eq!(interactive & WS_EX_APPWINDOW as isize, 0);
}

use super::*;
use serde_json::json;

pub(super) struct Fixture(pub(super) std::path::PathBuf);
impl Fixture {
    pub(super) fn new() -> Self {
        let root = std::env::temp_dir().join(id("sol-plugin-test"));
        std::fs::create_dir_all(root.join("dist")).unwrap();
        std::fs::create_dir_all(root.join("assets")).unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([20, 120, 80, 255]))
            .save(root.join("assets/icon.png"))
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
        manifest::load(&self.0, "0.1.0")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
pub(super) fn mixed() -> Value {
    json!({"schemaVersion":1,"apiVersion":1,"id":"com.example.toolbox","name":"测试工具箱","version":"0.1.0","icon":"assets/icon.png","settingsSchema":{"type":"object","properties":{"prefix":{"type":"string"}},"required":["prefix"],"additionalProperties":false},"settingsVersion":1,"settingsDefaults":{"prefix":""},"commands":[{"code":"copy","name":"复制","type":"script","runtime":"dist/actions.js","handler":"copy","matches":[{"type":"text","minLength":1}]},{"code":"view","name":"查看","type":"ui","entry":"dist/view.html","detachable":true}],"permissions":["clipboard:write"]})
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
    let commands = project(&package, &package.manifest.settings_defaults).unwrap();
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
    std::fs::write(
        fixture.0.join("assets/icon.svg"),
        include_str!("../../../../../plugins/sdk-demo/assets/icon.svg"),
    )
    .unwrap();
    for entry in ["index.html", "settings.html"] {
        std::fs::write(
            fixture.0.join("dist").join(entry),
            "<!doctype html><title>SDK Demo</title>",
        )
        .unwrap();
    }
    fixture.manifest(&value);
    let package = fixture.load().unwrap();
    assert_eq!(package.manifest.commands.len(), 4);
    assert!(super::developer::is_official_id(&package.manifest.id));
    assert!(!super::developer::is_official_id("com.example.sdk-demo"));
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
    std::fs::write(fixture.0.join("assets/payload.png"), b"MZpayload").unwrap();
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
    incompatible.settings_version = 2;
    incompatible.settings_schema["properties"]["prefix"]["type"] = json!("number");
    incompatible.settings_defaults["prefix"] = json!(0);
    assert_eq!(
        config::load(&fixture.0, &incompatible).unwrap_err().code,
        "INVALID_ARGUMENT"
    );
}

#[test]
fn configuration_upgrade_merges_only_missing_object_defaults_and_retains_user_values() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["settingsSchema"] = json!({"type":"object","properties":{"prefix":{"type":"string"},"service":{"type":"object"},"enabled":{"type":"boolean"},"count":{"type":"number"},"empty":{"type":"string"},"nullable":{"type":["null","string"]},"entries":{"type":"array"}},"additionalProperties":false});
    value["settingsDefaults"] = json!({"prefix":"", "service":{}, "enabled":true, "count":5, "empty":"default", "nullable":"default", "entries":["default"]});
    fixture.manifest(&value);
    let old = fixture.load().unwrap().manifest;
    let initial = config::load(&fixture.0, &old).unwrap();
    let saved = config::save(&fixture.0, &old, &initial, &json!({"prefix":"saved","service":{"url":"custom"},"enabled":false,"count":0,"empty":"","nullable":null,"entries":[]}), 0).unwrap();
    let mut new = old.clone();
    new.settings_version = 3;
    new.settings_defaults["service"] = json!({"url":"default","timeout":10});
    new.settings_defaults["newField"] = json!("added");
    new.settings_schema["properties"]["newField"] = json!({"type":"string"});
    let file = config::path(&fixture.0, &old.id);
    let original = std::fs::read(&file).unwrap();
    let upgrade = config::prepare(&fixture.0, &new).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), original, "预览不能迁移配置");
    assert_eq!(upgrade.document.revision, saved.revision + 1);
    assert_eq!(upgrade.document.settings_version, 3);
    assert_eq!(
        upgrade.document.values,
        json!({"prefix":"saved","service":{"url":"custom","timeout":10},"enabled":false,"count":0,"empty":"","nullable":null,"entries":[],"newField":"added"})
    );
    let loaded = config::load(&fixture.0, &new).unwrap();
    assert_eq!(loaded, upgrade.document);
    assert_eq!(
        config::load(&fixture.0, &new).unwrap(),
        loaded,
        "重启不重复递增 revision"
    );
    assert!(
        config::prepare(&fixture.0, &old).is_err(),
        "新版配置不能无校验回退旧包"
    );
}

#[test]
fn upgrade_rejects_removed_values_credentials_and_invalid_types_without_rewriting() {
    let fixture = Fixture::new();
    let mut value = mixed();
    value["settingsSchema"]["properties"]["token"] =
        json!({"type":"string","writeOnly":true,"x-sol-secret":true});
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
        new.settings_version = 2;
        new.settings_schema["properties"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(config::prepare(&fixture.0, &new).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), original);
    }
    let mut new = old.clone();
    new.settings_version = 2;
    new.settings_schema["properties"]["prefix"]["type"] = json!("boolean");
    new.settings_defaults["prefix"] = json!(false);
    assert!(config::prepare(&fixture.0, &new).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), original);
}

#[test]
fn upgrade_preview_preserves_legacy_files_and_checks_revision_and_size_limits() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let mut manifest = fixture.load().unwrap().manifest;
    let legacy = fixture
        .0
        .join("config")
        .join(format!("{}.json", manifest.id));
    config::write_atomic(
        &legacy,
        &json!({"settingsVersion":1,"revision":7,"values":{"prefix":"saved"}}),
    )
    .unwrap();
    let original = std::fs::read(&legacy).unwrap();
    manifest.settings_version = 2;
    assert_eq!(
        config::prepare(&fixture.0, &manifest)
            .unwrap()
            .document
            .revision,
        8
    );
    assert_eq!(std::fs::read(&legacy).unwrap(), original);
    assert!(!config::path(&fixture.0, &manifest.id).exists());
    let mut max = config::read(&legacy).unwrap();
    max.revision = u64::MAX;
    config::write_atomic(&legacy, &json!(max)).unwrap();
    assert_eq!(
        config::prepare(&fixture.0, &manifest).unwrap_err().code,
        "CONFLICT"
    );
    config::write_atomic(
        &legacy,
        &json!({"settingsVersion":1,"revision":7,"values":{"prefix":"saved"}}),
    )
    .unwrap();
    manifest.settings_schema["properties"]["added"] = json!({"type":"string"});
    manifest.settings_defaults["added"] = json!("x".repeat(1024 * 1024));
    assert_eq!(
        config::prepare(&fixture.0, &manifest).unwrap_err().code,
        "QUOTA_EXCEEDED"
    );
    assert_eq!(std::fs::read(&legacy).unwrap(), original);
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
fn plugin_config_migrates_without_losing_values_and_rejects_external_edits() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let manifest = fixture.load().unwrap().manifest;
    let legacy = fixture
        .0
        .join("config")
        .join(format!("{}.json", manifest.id));
    config::write_atomic(
        &legacy,
        &json!({"settingsVersion":1,"revision":7,"values":{"prefix":"saved before upgrade"}}),
    )
    .unwrap();
    let document = config::load(&fixture.0, &manifest).unwrap();
    assert_eq!(document.revision, 7);
    assert_eq!(document.plugin_id, manifest.id);
    assert_eq!(document.values["prefix"], "saved before upgrade");
    assert!(!legacy.exists());
    let file = config::path(&fixture.0, &manifest.id);
    let raw: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(raw["schemaVersion"], 1);
    assert_eq!(raw["secretRefs"], json!({}));
    assert!(raw.get("settingsVersion").is_none());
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
fn plugin_storage_limits_count_utf8_bytes_and_preserve_other_plugins() {
    let fixture = Fixture::new();
    let store = crate::usage::test_store(&fixture.0.join("sol.db"));
    let payload = json!("汉".repeat(21844)); // 65,534 UTF-8 bytes including JSON quotes.
    for index in 0..16 {
        store
            .plugin_storage("one", "storage.set", &format!("key-{index}"), &payload)
            .unwrap();
    }
    assert_eq!(
        store
            .plugin_storage("one", "storage.set", "overflow", &json!("汉".repeat(20)))
            .unwrap_err()
            .code,
        "QUOTA_EXCEEDED"
    );
    assert_eq!(
        store
            .plugin_storage("one", "storage.set", "key-0", &json!("a".repeat(65535)))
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
    value["settingsSchema"] =
        json!({"type":"object","properties":{"items":{"type":"array"}},"required":["items"]});
    value["settingsDefaults"] = json!({"items":[]});
    value["commandTemplates"] = json!([{"code":"variant","type":"script","runtime":"dist/actions.js","handler":"variant","itemsSetting":"items","matches":[{"type":"text"}]}]);
    fixture.manifest(&value);
    let package = fixture.load().unwrap();
    let commands = project(&package, &json!({"items":[{"id":"stable","name":"first"}]})).unwrap();
    assert_eq!(
        commands.last().unwrap().id,
        "com.example.toolbox:variant:stable"
    );
    let renamed = project(
        &package,
        &json!({"items":[{"id":"stable","name":"renamed"}]}),
    )
    .unwrap();
    assert_eq!(renamed.last().unwrap().id, commands.last().unwrap().id);
    assert_eq!(project(&package, &json!({"items":[]})).unwrap().len(), 2);
    assert!(
        project(
            &package,
            &json!({"items":[{"id":"same","name":"a"},{"id":"same","name":"b"}]})
        )
        .is_err()
    );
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
        context: json!({"invocationId":"current"}),
        ready: true,
        entered: tokio::sync::watch::channel(Some(true)).0,
        visible: true,
        escape_enabled: true,
        idle: Default::default(),
        terminal: None,
        sub_input: Value::Null,
        input_resources: Default::default(),
        parent: None,
        call_chain: vec!["com.example.toolbox:view".into()],
        paste_target: None,
    }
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
    for method in ["screen.sources", "screen.select", "screen.createSelection"] {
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
fn image_pins_require_capture_permission_and_a_page_session() {
    let current = session();
    let request = serde_json::from_value(json!({
        "requestId":"pin", "method":"window.pinImage", "params":{"assetId":"image"}
    }))
    .unwrap();
    for permissions in [vec![], vec!["screen:record".into()]] {
        assert_eq!(
            bridge::authorize(&current, &permissions, &request)
                .unwrap_err()
                .code,
            "PERMISSION_DENIED"
        );
    }
    bridge::authorize(&current, &["screen:capture".into()], &request).unwrap();
    let mut script = current;
    script.presentation = "script".into();
    script.webview = None;
    assert_eq!(
        bridge::authorize(&script, &["screen:capture".into()], &request)
            .unwrap_err()
            .code,
        "INVALID_CONTEXT"
    );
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
fn ui_source_checks_actual_origin_and_plugin_path() {
    assert!(sessions::valid_url(
        &tauri::Url::parse("sol-plugin://localhost/com.example.toolbox/dist/view.html").unwrap(),
        "com.example.toolbox"
    ));
    for url in [
        "https://example.com/com.example.toolbox/dist/view.html",
        "http://sol-plugin.localhost:8080/com.example.toolbox/dist/view.html",
        "http://user@sol-plugin.localhost/com.example.toolbox/dist/view.html",
        "sol-plugin://localhost/com.example.other/dist/view.html",
    ] {
        assert!(!sessions::valid_url(
            &tauri::Url::parse(url).unwrap(),
            "com.example.toolbox"
        ));
    }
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
fn project_creation_rejects_nonempty_roots_invalid_metadata_and_paths() {
    let fixture = Fixture::new();
    let project = developer::Project {
        root_token: "token".into(),
        template: "mixed".into(),
        id: "com.example.generated".into(),
        name: "生成工程".into(),
    };
    let files = developer::project_files(&project).unwrap();
    assert_eq!(
        developer::create(&fixture.0, &files).unwrap_err().code,
        "CONFLICT"
    );
    let root = fixture.0.join("empty");
    std::fs::create_dir(&root).unwrap();
    let bad = std::collections::BTreeMap::from([("../outside.txt".into(), "outside".into())]);
    assert!(developer::create(&root, &bad).is_err());
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    developer::create(&root, &files).unwrap();
    assert!(root.join("src/commands/actions.ts").is_file());
    assert!(root.join("src/views/App.vue").is_file());
    assert!(root.join("assets/icon.svg").is_file());
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(root.join("sol.plugin.json")).unwrap()).unwrap();
    assert_eq!(manifest["id"], project.id);
    assert_eq!(manifest["commands"].as_array().unwrap().len(), 2);
    let invalid = developer::Project {
        id: "../../outside".into(),
        ..project
    };
    assert!(developer::project_files(&invalid).is_err());
}

#[test]
fn all_templates_declare_their_actual_build_entries() {
    for template in ["script", "ui", "mixed"] {
        let project = developer::Project {
            root_token: "token".into(),
            template: template.into(),
            id: "com.example.generated".into(),
            name: "工程".into(),
        };
        let files = developer::project_files(&project).unwrap();
        assert_eq!(
            files.contains_key("src/commands/actions.ts"),
            template != "ui"
        );
        assert_eq!(
            files.contains_key("src/views/App.vue"),
            template != "script"
        );
        let manifest: Value = serde_json::from_str(&files["sol.plugin.json"]).unwrap();
        manifest::validate_schema(&serde_json::from_str(manifest::SCHEMA).unwrap(), &manifest)
            .unwrap();
        assert!(files["vite.config.ts"].contains("defineConfig"));
    }
}

#[test]
fn development_origins_are_explicit_loopback_only_and_never_probed_in_release() {
    assert!(developer::local_origin(None, false).unwrap().is_none());
    for origin in [
        "http://localhost:5173",
        "http://127.0.0.1:4000",
        "http://[::1]:8080",
    ] {
        assert!(developer::local_origin(Some(origin), true).is_ok());
        assert_eq!(
            developer::local_origin(Some(origin), false)
                .unwrap_err()
                .code,
            "INVALID_CONTEXT"
        );
    }
    for origin in [
        "https://example.com",
        "http://localhost.example.com",
        "http://user@localhost:5173",
        "http://127.0.0.1:5173/src",
        "http://localhost?url=x",
        "http://localhost#hash",
        "file:///tmp/index.html",
    ] {
        assert_eq!(
            developer::local_origin(Some(origin), true)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
    }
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
    let png = std::fs::read(fixture.0.join("assets/icon.png")).unwrap();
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
        || name.starts_with("assets/")));
    let before = std::fs::read(&archive).unwrap();
    assert!(distribution::package(&fixture.0, &archive, "0.1.0").is_err());
    assert_eq!(std::fs::read(&archive).unwrap(), before);
}

#[test]
fn asset_recovery_removes_crash_leftovers_but_keeps_database_references() {
    let fixture = Fixture::new();
    let store = crate::usage::test_store(&fixture.0.join("sol.db"));
    let root = fixture.0.join("stored");
    let source = fixture.0.join("assets/icon.png");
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

#[test]
fn development_reload_preserves_entry_identity_and_cannot_expand_grants() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let package = fixture.load().unwrap();
    let old = Installed {
        permissions: package.manifest.permissions.clone(),
        scopes: package.manifest.scopes.clone(),
        document: config::Document {
            plugin_id: package.manifest.id.clone(),
            settings_version: 1,
            revision: 0,
            values: json!({"prefix":""}),
            secret_refs: Default::default(),
        },
        package,
        commands: vec![],
        enabled: true,
        source: None,
        official: false,
        development: None,
    };
    let mut new = old.package.manifest.clone();
    new.name = "重命名".into();
    new.version = "0.2.0".into();
    developer::check_reload(&old, &new).unwrap();
    new.permissions.push("files:write".into());
    assert_eq!(
        developer::check_reload(&old, &new).unwrap_err().code,
        "PERMISSION_DENIED"
    );
    new.permissions.pop();
    new.scopes = json!({"http":[{"origin":"https://example.com"}]});
    assert_eq!(
        developer::check_reload(&old, &new).unwrap_err().code,
        "PERMISSION_DENIED"
    );
    new.scopes = old.scopes.clone();
    new.commands[0].runtime = Some("dist/other.js".into());
    assert_eq!(
        developer::check_reload(&old, &new).unwrap_err().code,
        "CONFLICT"
    );
    new.commands = old.package.manifest.commands.clone();
    new.id = "com.example.other".into();
    assert_eq!(
        developer::check_reload(&old, &new).unwrap_err().code,
        "CONFLICT"
    );
}

#[test]
fn development_registration_persists_atomically_and_is_removed_on_package_install() {
    let fixture = Fixture::new();
    fixture.manifest(&mixed());
    let manifest = fixture.load().unwrap().manifest;
    let store = crate::usage::test_store(&fixture.0.join("sol.db"));
    let registration = developer::Registration {
        root: fixture.0.clone(),
        origin: None,
        snapshot: "dev-test".into(),
    };
    store
        .plugin_activate(
            &manifest,
            &manifest.permissions,
            &manifest.scopes,
            None,
            Some(&registration),
        )
        .unwrap();
    let records = store.plugin_records().unwrap();
    assert_eq!(records[0].development.as_ref().unwrap().root, fixture.0);
    assert_eq!(records[0].permissions, manifest.permissions);
    store
        .plugin_activate(&manifest, &[], &manifest.scopes, None, None)
        .unwrap();
    let records = store.plugin_records().unwrap();
    assert!(records[0].development.is_none());
    assert!(records[0].permissions.is_empty());
}

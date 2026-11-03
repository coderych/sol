use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::manifest::{self, KeywordType, MatchRule, PluginKeyword};
use super::matcher::{self, FileFacts, MatchInput};
use super::{PluginCommandInfo, ResolvedCommand};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../plugins")
        .join(name)
}

fn temp_dir(label: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("sol-plugin-{}-{stamp}-{label}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_plugin(dir: &Path, manifest: Value) {
    std::fs::write(
        dir.join("sol.plugin.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("settings.schema.json"),
        r#"{"type":"object","additionalProperties":false,"properties":{}}"#,
    )
    .unwrap();
    std::fs::write(dir.join("settings.defaults.json"), "{}").unwrap();
    std::fs::write(dir.join("runtime.js"), "void 0;\n").unwrap();
    std::fs::write(dir.join("view.html"), "<!doctype html>").unwrap();
}

fn base_manifest(id: &str) -> Value {
    json!({
        "schemaVersion": 2,
        "apiVersion": 2,
        "type": "script",
        "id": id,
        "name": "测试插件",
        "version": "0.1.0",
        "runtime": "runtime.js",
        "settingsSchema": "settings.schema.json",
        "settingsVersion": 1,
        "settingsDefaults": "settings.defaults.json",
        "commands": [{
            "code": "run",
            "name": "Run",
            "handler": "run",
            "afterSuccess": "keep"
        }]
    })
}

#[test]
fn loads_demo_plugins_with_inline_configuration() {
    let ui = manifest::load(&fixture("demo"), &json!({})).unwrap();
    assert_eq!(ui.manifest.id, "dev.sol.demo");
    assert_eq!(ui.manifest.plugin_type, manifest::PluginType::Ui);
    assert_eq!(ui.commands.len(), 11);
    assert_eq!(ui.secret_fields, vec!["apiKey".to_string()]);
    assert!(
        ui.commands
            .iter()
            .all(|command| command.info.plugin_type == "ui" && command.entry.is_some())
    );

    let script = manifest::load(&fixture("demo-script"), &json!({})).unwrap();
    assert_eq!(script.manifest.id, "dev.sol.demo-script");
    assert_eq!(script.manifest.plugin_type, manifest::PluginType::Script);
    assert_eq!(script.commands.len(), 5);
    assert!(script.runtime.as_ref().is_some_and(|path| path.exists()));
    let echo = script
        .commands
        .iter()
        .find(|command| command.info.code == "echo")
        .unwrap();
    assert_eq!(echo.info.after_success, "hide");
    assert!(echo.args_schema.is_some());
    assert!(echo.result_schema.is_some());
    assert!(
        script
            .commands
            .iter()
            .all(|command| command.info.plugin_type == "script" && command.handler.is_some())
    );
}

#[test]
fn sdk_versions_share_a_protocol_and_newer_protocols_are_rejected() {
    for params in [
        json!({}),
        json!({"apiVersion":2,"sdkVersion":"0.1.0"}),
        json!({"apiVersion":2,"sdkVersion":"9.0.0"}),
    ] {
        assert!(super::runtime::check_protocol(&params).is_ok());
    }
    assert!(super::runtime::check_protocol(&json!({"apiVersion":1})).is_err());
    assert!(super::runtime::check_protocol(&json!({"apiVersion":"2"})).is_err());
}

#[test]
fn rejects_a_plugin_requiring_a_newer_host() {
    let dir = temp_dir("host-version");
    let mut value = base_manifest("dev.test.hostversion");
    value["minHostVersion"] = json!("999.0.0");
    write_plugin(&dir, value);
    assert!(
        manifest::load(&dir, &json!({}))
            .unwrap_err()
            .iter()
            .any(|message| message.contains("minHostVersion"))
    );
}

#[test]
fn rejects_path_traversal_and_executables() {
    let dir = temp_dir("paths");
    let mut value = base_manifest("dev.test.paths");
    value["icon"] = json!("../outside.png");
    write_plugin(&dir, value);
    let error = manifest::load(&dir, &json!({})).unwrap_err();
    assert!(error.iter().any(|item| item.contains("相对路径")));

    let exe_dir = temp_dir("exe");
    write_plugin(&exe_dir, base_manifest("dev.test.exe"));
    std::fs::write(exe_dir.join("payload.exe"), b"MZ").unwrap();
    let error = manifest::load(&exe_dir, &json!({})).unwrap_err();
    assert!(error.iter().any(|item| item.contains("可执行文件")));
}

#[test]
fn rejects_invalid_command_fields_and_protocol_versions() {
    let dir = temp_dir("kind");
    let mut value = base_manifest("dev.test.kind");
    value["commands"][0]["entry"] = json!("view.html");
    write_plugin(&dir, value);
    let error = manifest::load(&dir, &json!({})).unwrap_err();
    assert!(error.iter().any(|item| item.contains("script 指令禁止")));

    let version_dir = temp_dir("version");
    let mut value = base_manifest("dev.test.version");
    value["apiVersion"] = json!(99);
    write_plugin(&version_dir, value);
    let error = manifest::load(&version_dir, &json!({})).unwrap_err();
    assert!(error.iter().any(|item| item.contains("apiVersion")));
}

#[test]
fn settings_schema_checks_types_secrets_and_defaults() {
    let schema = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["count"],
        "properties": {
            "count": { "type": "integer", "minimum": 1, "maximum": 5 },
            "mode": { "type": "string", "enum": ["fast", "safe"] },
            "service": {
                "type": "object",
                "properties": {
                    "apiKey": { "type": "string", "writeOnly": true, "x-sol-secret": true }
                }
            }
        }
    });
    let mut secrets = Vec::new();
    super::schema::collect_secret_fields(&schema, "", &mut secrets);
    assert_eq!(secrets, vec!["service.apiKey".to_string()]);

    let mut issues = Vec::new();
    super::schema::validate_value(
        &schema,
        &json!({ "count": 9, "mode": "x" }),
        "values",
        &mut issues,
    );
    assert_eq!(issues.len(), 2);
    let mut issues = Vec::new();
    super::schema::validate_value(
        &schema,
        &json!({ "count": 2, "mode": "fast" }),
        "values",
        &mut issues,
    );
    assert!(issues.is_empty());
    assert_eq!(
        super::schema::merge_defaults(&json!({ "mode": "safe" }), &json!({})),
        json!({ "mode": "safe" })
    );
}

fn command(keywords: Vec<PluginKeyword>, matches: Vec<MatchRule>) -> ResolvedCommand {
    ResolvedCommand {
        info: PluginCommandInfo {
            id: "dev.test:run".into(),
            plugin_id: "dev.test".into(),
            code: "run".into(),
            name: "Run".into(),
            plugin_type: "script".into(),
            presentation: "embedded".into(),
            detachable: false,
            multiple: false,
            keywords: keywords.clone(),
            matches: matches.clone(),
            after_success: "keep".into(),
            enabled: true,
            role: Some("text-search".into()),
            variant_id: None,
            icon_url: None,
            entry_url: None,
        },
        handler: Some("run".into()),
        entry: None,
        args_schema: None,
        result_schema: None,
        keywords,
        matches,
    }
}

#[test]
fn matcher_uses_keywords_and_declarative_rules() {
    let run = command(
        vec![PluginKeyword {
            name: "sum".into(),
            keyword_type: KeywordType::Prefix,
        }],
        vec![MatchRule::Text {
            min_length: Some(2),
            max_length: None,
            regexp: None,
            format: None,
        }],
    );
    assert!(
        matcher::score(
            &run,
            &MatchInput {
                query: "sum".into(),
                ..Default::default()
            }
        )
        .is_some()
    );
    assert!(
        matcher::score(
            &run,
            &MatchInput {
                query: "x".into(),
                ..Default::default()
            }
        )
        .is_none()
    );

    let files = command(
        vec![],
        vec![MatchRule::File {
            extensions: Some(vec!["md".into()]),
            max_count: Some(2),
        }],
    );
    let input = MatchInput {
        input_kinds: vec!["files".into()],
        has_input: true,
        files: vec![FileFacts {
            kind: "file".into(),
            name: "notes.md".into(),
        }],
        ..Default::default()
    };
    assert!(matcher::score(&files, &input).is_some());
    let wrong = MatchInput {
        files: vec![FileFacts {
            kind: "file".into(),
            name: "notes.txt".into(),
        }],
        ..input
    };
    assert!(matcher::score(&files, &wrong).is_none());
}

#[test]
fn text_rules_accept_typed_and_pasted_text_but_not_image_only_input() {
    let ip = command(
        vec![],
        vec![MatchRule::Text {
            min_length: None,
            max_length: None,
            regexp: None,
            format: Some("ip".into()),
        }],
    );
    assert!(
        matcher::score(
            &ip,
            &MatchInput {
                query: "192.168.1.1".into(),
                ..Default::default()
            }
        )
        .is_some()
    );
    assert!(
        matcher::score(
            &ip,
            &MatchInput {
                text: Some("192.168.1.1".into()),
                input_kinds: vec!["text".into()],
                has_input: true,
                ..Default::default()
            }
        )
        .is_some()
    );
    assert!(
        matcher::score(
            &ip,
            &MatchInput {
                query: "999.1.1.1".into(),
                ..Default::default()
            }
        )
        .is_none()
    );
    let plain = command(
        vec![],
        vec![MatchRule::Text {
            min_length: None,
            max_length: None,
            regexp: None,
            format: None,
        }],
    );
    assert!(
        matcher::score(
            &plain,
            &MatchInput {
                has_input: true,
                input_kinds: vec!["image".into()],
                ..Default::default()
            }
        )
        .is_none()
    );
}

#[test]
fn dynamic_template_projection_follows_settings() {
    let dir = temp_dir("template");
    let mut value = base_manifest("dev.test.template");
    value["runtime"] = json!("runtime.js");
    value["commands"] = json!([]);
    value["commandTemplates"] = json!([{
        "code": "variant",
        "handler": "executeVariant",
        "itemsSetting": "variants",
        "afterSuccess": "hide"
    }]);
    write_plugin(&dir, value);
    std::fs::write(
        dir.join("settings.schema.json"),
        r#"{"type":"object","properties":{"variants":{"type":"array","items":{"type":"object","properties":{"id":{"type":"string"},"name":{"type":"string"},"keywords":{"type":"array","items":{"type":"string"}}}}}}}"#,
    )
    .unwrap();
    std::fs::write(dir.join("settings.defaults.json"), r#"{"variants":[]}"#).unwrap();
    let loaded = manifest::load(&dir, &json!({})).unwrap();
    let values = json!({"variants":[
        {"id":"one","name":"One","keywords":["uno"]},
        {"id":"two","name":"Two","keywords":["dos"]}
    ]});
    let commands = super::resolve_commands(&loaded, &values);
    assert_eq!(commands.len(), 2);
    assert_eq!(commands[0].info.id, "dev.test.template:variant:one");
    assert_eq!(commands[1].info.variant_id.as_deref(), Some("two"));

    let reduced = json!({"variants":[{"id":"one","name":"Renamed"}]});
    let commands = super::resolve_commands(&loaded, &reduced);
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].info.name, "Renamed");
    assert_eq!(commands[0].info.id, "dev.test.template:variant:one");
}

#[test]
fn plugin_name_is_searchable_for_each_command() {
    for name in ["demo", "demo-script"] {
        let plugin = manifest::load(&fixture(name), &json!({})).unwrap();
        let commands = super::resolve_commands(&plugin, &json!({}));
        assert!(commands.iter().all(|command| {
            command
                .keywords
                .iter()
                .any(|keyword| keyword.name == plugin.manifest.name)
        }));
        let hit = matcher::score(
            &commands[0],
            &MatchInput {
                query: plugin.manifest.name.clone(),
                ..Default::default()
            },
        );
        assert!(hit.is_some());
    }
}

#[test]
fn navigation_and_asset_isolation_rules() {
    let own = tauri::Url::parse("sol-plugin://localhost/dev.a/dist/view.html").unwrap();
    assert!(super::runtime::allowed_navigation(&own, "dev.a"));
    let cross = tauri::Url::parse("sol-plugin://localhost/dev.b/dist/view.html").unwrap();
    assert!(!super::runtime::allowed_navigation(&cross, "dev.a"));
    let external = tauri::Url::parse("https://example.com/").unwrap();
    assert!(!super::runtime::allowed_navigation(&external, "dev.a"));

    let request = |dest: &str, referer: &str| {
        let mut builder =
            tauri::http::Request::builder().uri("http://sol-plugin.localhost/dev.a/icon.png");
        if !dest.is_empty() {
            builder = builder.header("sec-fetch-dest", dest);
        }
        if !referer.is_empty() {
            builder = builder.header("referer", referer);
        }
        builder.body(Vec::new()).unwrap()
    };
    assert!(super::request_allowed("dev.a", &request("", "")));
    assert!(super::request_allowed(
        "dev.a",
        &request("image", "http://sol-plugin.localhost/dev.a/dist/view.html")
    ));
    assert!(!super::request_allowed(
        "dev.a",
        &request("image", "http://sol-plugin.localhost/dev.b/dist/view.html")
    ));
    assert!(!super::request_allowed("dev.a", &request("script", "")));
    assert!(super::request_allowed(
        "dev.a",
        &request("image", "http://tauri.localhost/")
    ));

    assert!(super::runtime::contains_transfer_handle(
        &json!({"items":[{"assetId":"a1"}]})
    ));
    assert!(!super::runtime::contains_transfer_handle(
        &json!({"items":[{"name":"safe"}]})
    ));
}

#[test]
fn copy_package_skips_dependency_directories() {
    let source = temp_dir("copy-source");
    let target = temp_dir("copy-target");
    std::fs::create_dir_all(source.join("node_modules/@sol/core")).unwrap();
    std::fs::write(source.join("node_modules/@sol/core/index.js"), "x").unwrap();
    std::fs::create_dir_all(source.join(".git")).unwrap();
    std::fs::write(source.join("sol.plugin.json"), "{}").unwrap();
    super::copy_package(&source, &target).unwrap();
    assert!(target.join("sol.plugin.json").exists());
    assert!(!target.join("node_modules").exists());
    assert!(!target.join(".git").exists());
}

#[test]
fn plugin_command_ids_are_strict() {
    assert!(manifest::is_plugin_command_id("dev.fixture.action:echo"));
    assert!(manifest::is_plugin_command_id(
        "dev.fixture.mixed:variant:one"
    ));
    assert!(!manifest::is_plugin_command_id("shell:rm -rf"));
    assert!(!manifest::is_plugin_command_id("sol:settings"));
    assert!(!manifest::is_plugin_command_id("dev.fixture.action"));
}

#[test]
fn plugin_manifest_helpers_are_stable() {
    assert_eq!(
        super::manifest::plugin_asset_url("dev.test", "assets/icon.png"),
        super::manifest::plugin_asset_url("dev.test", "assets/icon.png")
    );
    assert!(super::manifest::is_valid_code("variant-1"));
    assert!(!super::manifest::is_valid_code("Bad Code"));
}

#[test]
fn host_icon_requests_are_allowed_without_fetch_dest() {
    let request = tauri::http::Request::builder()
        .uri("http://sol-plugin.localhost/dev.a/assets/icon.png")
        .header("referer", "http://127.0.0.1:1420/")
        .body(Vec::new())
        .unwrap();
    assert!(super::request_allowed("dev.a", &request));
    let cross = tauri::http::Request::builder()
        .uri("http://sol-plugin.localhost/dev.a/assets/icon.png")
        .header("sec-fetch-dest", "image")
        .header("referer", "http://sol-plugin.localhost/dev.b/view.html")
        .body(Vec::new())
        .unwrap();
    assert!(!super::request_allowed("dev.a", &cross));
}

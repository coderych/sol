use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{HostError, HostResult};

pub const SCHEMA: &str =
    include_str!("../../../../../packages/core/src/contracts/plugin-manifest.schema.json");

static MANIFEST_VALIDATOR: LazyLock<jsonschema::Validator> = LazyLock::new(|| {
    let schema: Value = serde_json::from_str(SCHEMA).expect("内置清单 schema");
    jsonschema::draft202012::new(&schema).expect("内置清单 schema 校验器")
});

static MATCH_VALIDATOR: LazyLock<jsonschema::Validator> = LazyLock::new(|| {
    let schema: Value = serde_json::from_str(SCHEMA).expect("内置清单 schema");
    let match_schema = json!({"$defs": schema["$defs"], "$ref": "#/$defs/match"});
    jsonschema::draft202012::new(&match_schema).expect("内置 match schema 校验器")
});

static JS_IMPORT_REGEX: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"(?m)(?:^|[;\n])\s*(?:import\s|export\s)|\b(?:import|require)\s*\("#)
        .expect("内置正则")
});

/// 宿主插件桥接协议版本；与 Tauri 应用版本及包元数据解耦。
pub const HOST_SDK_VERSION: &str = "0.1.0";

/// 清单 `engines` 使用 Node.js 范围语法，唯一兼容门禁是 `engines.sol`。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Engines {
    pub sol: String,
}

pub type Languages = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LocalizedText {
    Plain(String),
    Table(BTreeMap<String, String>),
}

impl Default for LocalizedText {
    fn default() -> Self {
        Self::Plain(String::new())
    }
}

impl From<&str> for LocalizedText {
    fn from(value: &str) -> Self {
        Self::Plain(value.into())
    }
}

impl From<String> for LocalizedText {
    fn from(value: String) -> Self {
        Self::Plain(value)
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowInsets {
    pub top: f64,
    pub left: f64,
    pub right: f64,
    pub bottom: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MinimizeTarget {
    #[default]
    Taskbar,
    Tray,
    None,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum WindowContextMenuItem {
    Item { id: String, label: LocalizedText },
    Separator,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WindowOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub center: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resizable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub always_on_top: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transparent: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignore_cursor_events: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimize_to: Option<MinimizeTarget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_menu: Option<Vec<WindowContextMenuItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chrome: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<LocalizedText>,
}

impl WindowOptions {
    pub fn minimize_target(&self) -> MinimizeTarget {
        self.minimize_to.unwrap_or_default()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    pub code: String,
    #[serde(default)]
    pub name: LocalizedText,
    #[serde(rename = "type")]
    pub kind: String,
    pub icon: Option<String>,
    pub runtime: Option<String>,
    pub handler: Option<String>,
    pub entry: Option<String>,
    pub presentation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowOptions>,
    pub instance: Option<String>,
    pub detachable: Option<bool>,
    pub after_success: Option<String>,
    pub suggest: Option<bool>,
    pub matches: Option<Vec<Value>>,
    pub args_schema: Option<Value>,
    pub result_schema: Option<Value>,
    pub items_setting: Option<String>,
    pub icon_from: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub name: LocalizedText,
    pub version: String,
    pub engines: Engines,
    pub description: Option<LocalizedText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changelog: Option<LocalizedText>,
    pub icon: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub languages: Languages,
    #[serde(default = "default_settings_schema")]
    pub settings_schema: Value,
    #[serde(default)]
    pub settings_form: Value,
    #[serde(default)]
    pub settings_defaults: Value,
    pub settings_entry: Option<String>,
    pub permissions: Vec<String>,
    #[serde(default)]
    pub scopes: Value,
    pub commands: Vec<Command>,
    #[serde(default)]
    pub command_templates: Vec<Command>,
}

fn default_settings_schema() -> Value {
    json!({"fields": []})
}

impl Manifest {
    pub fn compile_settings(&mut self) -> HostResult<()> {
        let compiled = super::settings_form::compile(&self.settings_schema)?;
        self.settings_schema = compiled.schema;
        self.settings_form = compiled.form;
        self.settings_defaults = compiled.defaults;
        Ok(())
    }

    /// 存储与分发使用作者面 DSL，运行时使用编译后的校验 schema。
    pub fn stored(&self) -> Value {
        let mut value = json!({
            "id": self.id,
            "name": self.name,
            "version": self.version,
            "engines": self.engines,
            "description": self.description,
            "icon": self.icon,
            "settingsSchema": self.settings_form,
            "settingsEntry": self.settings_entry,
            "permissions": self.permissions,
            "scopes": self.scopes,
            "commands": self.commands,
            "commandTemplates": self.command_templates
        });
        if let Some(changelog) = &self.changelog {
            value["changelog"] = json!(changelog);
        }
        if !self.languages.is_empty() {
            value["languages"] = json!(self.languages);
        }
        value
    }
}

#[derive(Clone, Debug)]
pub struct Package {
    pub root: PathBuf,
    pub manifest: Manifest,
}

fn invalid(message: impl Into<String>) -> HostError {
    HostError::new("INVALID_ARGUMENT", message)
}

pub fn validate_schema(schema: &Value, value: &Value) -> HostResult<()> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<jsonschema::Validator>>>> = OnceLock::new();

    reject_external_references(schema)?;
    let key = serde_json::to_string(schema).map_err(|_| invalid("JSON Schema 序列化失败"))?;
    let validator = {
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let cached = cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
            .cloned();
        if let Some(v) = cached {
            v
        } else {
            let compiled = Arc::new(
                jsonschema::draft202012::new(schema)
                    .map_err(|_| invalid("JSON Schema 无效或引用不可用"))?,
            );
            let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
            if map.len() >= 128 {
                map.clear();
            }
            map.insert(key, Arc::clone(&compiled));
            compiled
        }
    };
    if let Some(error) = validator.iter_errors(value).next() {
        // 不返回 validator 的原始错误文本，避免把实例中的凭据带入错误。
        return Err(invalid(format!(
            "{}: 值不符合 schema",
            error.instance_path()
        )));
    }
    Ok(())
}

fn reject_external_references(value: &Value) -> HostResult<()> {
    match value {
        Value::Object(map) => {
            if map
                .get("$ref")
                .and_then(Value::as_str)
                .is_some_and(|value| !value.starts_with('#'))
            {
                return Err(invalid("schema 只允许文档内引用"));
            }
            for child in map.values() {
                reject_external_references(child)?;
            }
        }
        Value::Array(items) => {
            for child in items {
                reject_external_references(child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn relative_path(value: &str) -> HostResult<PathBuf> {
    if value.is_empty() || value.contains(['\\', ':', '\0']) {
        return Err(invalid("必须使用包内相对路径"));
    }
    let path = Path::new(value);
    if path
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
        || value
            .split('/')
            .any(|part| part == "." || part == ".." || part.is_empty())
    {
        return Err(invalid("路径越界或格式无效"));
    }
    Ok(path.to_path_buf())
}

pub fn resolve(root: &Path, value: &str) -> HostResult<PathBuf> {
    let relative = relative_path(value)?;
    let path = root.join(&relative);
    let canonical = path
        .canonicalize()
        .map_err(|_| invalid(format!("{value}: 文件不存在")))?;
    if !canonical.starts_with(root) || !canonical.is_file() {
        return Err(invalid(format!("{value}: 不属于插件包")));
    }
    let mut parent = root.to_path_buf();
    for part in relative.components() {
        parent.push(part);
        if std::fs::symlink_metadata(&parent)
            .map_err(|_| invalid("资源无法读取"))?
            .file_type()
            .is_symlink()
        {
            return Err(invalid("插件资源不允许符号链接"));
        }
    }
    Ok(canonical)
}

fn valid_locale(value: &str) -> bool {
    let mut parts = value.split('-');
    let Some(language) = parts.next() else {
        return false;
    };
    (2..=8).contains(&language.len())
        && language
            .chars()
            .all(|character| character.is_ascii_alphabetic())
        && parts.all(|part| {
            (1..=8).contains(&part.len())
                && part
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric())
        })
}

fn valid_translation_key(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
}

fn validate_languages(languages: &Languages) -> HostResult<()> {
    if languages.is_empty() {
        return Ok(());
    }
    if languages.len() > 16 {
        return Err(invalid("languages: 最多 16 种语言"));
    }
    for (locale, entries) in languages {
        if !valid_locale(locale) {
            return Err(invalid(format!("languages: 无效语言标记 {locale}")));
        }
        if entries.is_empty() || entries.len() > 1024 {
            return Err(invalid(format!(
                "languages.{locale}: 必须是 1–1024 条文案的对象"
            )));
        }
        for (key, text) in entries {
            if !valid_translation_key(key) {
                return Err(invalid(format!("languages.{locale}: 键 {key} 无效")));
            }
            if text.trim().is_empty() || text.chars().count() > 20000 {
                return Err(invalid(format!(
                    "languages.{locale}.{key}: 必须非空且不超过 20000 字符"
                )));
            }
        }
    }
    Ok(())
}

fn check_reference(text: &str, path: &str, languages: &Languages) -> HostResult<()> {
    let Some(key) = text.strip_prefix("t:") else {
        return Ok(());
    };
    if languages
        .values()
        .any(|entries| entries.get(key).is_some_and(|text| !text.trim().is_empty()))
    {
        Ok(())
    } else {
        Err(invalid(format!("{path}: 缺少翻译键 {key}")))
    }
}

fn check_localized(value: &LocalizedText, path: &str, languages: &Languages) -> HostResult<()> {
    match value {
        LocalizedText::Plain(text) => check_reference(text, path, languages),
        LocalizedText::Table(table) => {
            for (locale, text) in table {
                check_reference(text, &format!("{path}.{locale}"), languages)?;
            }
            Ok(())
        }
    }
}

fn check_localized_value(value: &Value, path: &str, languages: &Languages) -> HostResult<()> {
    match value {
        Value::String(text) => check_reference(text, path, languages),
        Value::Object(entries) => {
            for (locale, text) in entries {
                if let Value::String(text) = text {
                    check_reference(text, &format!("{path}.{locale}"), languages)?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn validate_field_references(
    fields: &[Value],
    path: &str,
    languages: &Languages,
) -> HostResult<()> {
    for (index, field) in fields.iter().enumerate() {
        let base = format!("{path}[{index}]");
        for name in ["label", "description", "addLabel"] {
            if let Some(value) = field.get(name) {
                check_localized_value(value, &format!("{base}.{name}"), languages)?;
            }
        }
        if let Some(options) = field.get("options").and_then(Value::as_array) {
            for (option_index, option) in options.iter().enumerate() {
                if let Some(label) = option.get("label") {
                    check_localized_value(
                        label,
                        &format!("{base}.options[{option_index}].label"),
                        languages,
                    )?;
                }
            }
        }
        if let Some(item) = field.get("item") {
            if let Some(title) = item.get("title") {
                check_localized_value(title, &format!("{base}.item.title"), languages)?;
            }
            if let Some(inner) = item.get("fields").and_then(Value::as_array) {
                validate_field_references(inner, &format!("{base}.item.fields"), languages)?;
            }
        }
        if let Some(inner) = field.get("fields").and_then(Value::as_array) {
            validate_field_references(inner, &format!("{base}.fields"), languages)?;
        }
    }
    Ok(())
}

fn validate_localized_references(manifest: &Manifest) -> HostResult<()> {
    let languages = &manifest.languages;
    check_localized(&manifest.name, "name", languages)?;
    if let Some(description) = &manifest.description {
        check_localized(description, "description", languages)?;
    }
    if let Some(changelog) = &manifest.changelog {
        check_localized(changelog, "changelog", languages)?;
    }
    for (collection, commands) in [
        ("commands", &manifest.commands),
        ("commandTemplates", &manifest.command_templates),
    ] {
        for (index, command) in commands.iter().enumerate() {
            check_localized(
                &command.name,
                &format!("{collection}[{index}].name"),
                languages,
            )?;
            if let Some(title) = command
                .window
                .as_ref()
                .and_then(|window| window.title.as_ref())
            {
                check_localized(
                    title,
                    &format!("{collection}[{index}].window.title"),
                    languages,
                )?;
            }
            if let Some(items) = command
                .window
                .as_ref()
                .and_then(|window| window.context_menu.as_ref())
            {
                for (item_index, item) in items.iter().enumerate() {
                    if let WindowContextMenuItem::Item { label, .. } = item {
                        check_localized(
                            label,
                            &format!(
                                "{collection}[{index}].window.contextMenu[{item_index}].label"
                            ),
                            languages,
                        )?;
                    }
                }
            }
        }
    }
    if let Some(fields) = manifest.settings_form["fields"].as_array() {
        validate_field_references(fields, "settingsSchema.fields", languages)?;
    }
    Ok(())
}

fn language_candidates(locale: &str) -> Vec<&str> {
    let mut candidates = vec![locale];
    if let Some(base) = locale.split('-').next()
        && base != locale
    {
        candidates.push(base);
    }
    for fallback in ["zh-CN", "en-US"] {
        if !candidates.contains(&fallback) {
            candidates.push(fallback);
        }
    }
    candidates
}

fn reference_text(languages: &Languages, locale: &str, key: &str) -> Option<String> {
    for candidate in language_candidates(locale) {
        if let Some(text) = languages
            .get(candidate)
            .and_then(|entries| entries.get(key))
            .filter(|text| !text.trim().is_empty())
        {
            return Some(text.clone());
        }
    }
    languages.values().find_map(|entries| {
        entries
            .get(key)
            .filter(|text| !text.trim().is_empty())
            .cloned()
    })
}

pub fn localize(value: &LocalizedText, locale: &str, languages: &Languages) -> String {
    let resolve = |text: &str| match text.strip_prefix("t:") {
        Some(key) => reference_text(languages, locale, key).unwrap_or_else(|| key.to_string()),
        None => text.to_string(),
    };
    match value {
        LocalizedText::Plain(text) => resolve(text),
        LocalizedText::Table(table) => {
            for candidate in language_candidates(locale) {
                if let Some(text) = table.get(candidate) {
                    return resolve(text);
                }
            }
            table
                .values()
                .find(|text| !text.trim().is_empty())
                .map(|text| resolve(text))
                .unwrap_or_default()
        }
    }
}

pub fn check_engines_spec(engines: &Engines) -> HostResult<()> {
    let range = node_semver::Range::parse(&engines.sol)
        .map_err(|_| invalid("engines.sol: 必须是有效的 Node.js 版本范围"))?;
    let current = node_semver::Version::parse(HOST_SDK_VERSION).expect("内置宿主 SDK 版本必须有效");
    if !range.satisfies(&current) {
        return Err(HostError::new(
            "INCOMPATIBLE_SDK",
            format!("需要 Sol SDK {}，当前 {}", engines.sol, HOST_SDK_VERSION),
        ));
    }
    Ok(())
}

pub fn check_engines(manifest: &Manifest) -> HostResult<()> {
    check_engines_spec(&manifest.engines)
}

pub fn load(root: &Path) -> HostResult<Package> {
    load_with(root, false)
}

/// 开发来源的界面入口由本机开发服务器提供，允许快照中缺失 HTML 文件；
/// 脚本入口仍必须是本地构建产物。
pub fn load_dev(root: &Path, remote_ui: bool) -> HostResult<Package> {
    load_with(root, remote_ui)
}

/// 只校验清单本身，不检查入口文件；供开发者工具读取未构建的工程。
pub fn load_meta(root: &Path) -> HostResult<Package> {
    let (root, manifest) = parse(root)?;
    Ok(Package { root, manifest })
}

fn parse(root: &Path) -> HostResult<(PathBuf, Manifest)> {
    let root = root.canonicalize().map_err(|_| invalid("插件目录不存在"))?;
    let raw = std::fs::read(resolve(&root, "sol.plugin.json")?)
        .map_err(|_| invalid("无法读取插件清单"))?;
    if raw.len() > 1024 * 1024 {
        return Err(invalid("插件清单过大"));
    }
    let value: Value =
        serde_json::from_slice(&raw).map_err(|_| invalid("sol.plugin.json: JSON 无效"))?;
    if let Some(error) = MANIFEST_VALIDATOR.iter_errors(&value).next() {
        return Err(invalid(format!(
            "{}: 值不符合 schema",
            error.instance_path()
        )));
    }
    let mut manifest: Manifest =
        serde_json::from_value(value).map_err(|_| invalid("清单字段无效"))?;
    manifest.compile_settings()?;
    semver::Version::parse(&manifest.version).map_err(|_| invalid("version: 必须是 SemVer"))?;
    node_semver::Range::parse(&manifest.engines.sol)
        .map_err(|_| invalid("engines.sol: 必须是有效的 Node.js 版本范围"))?;
    validate_languages(&manifest.languages)?;
    validate_localized_references(&manifest)?;
    validate_icon(&root, &manifest.icon)?;
    super::config::validate_secrets(&manifest.settings_schema)?;
    super::config::validate_lists_schema(&manifest.settings_schema)?;
    super::http::validate(&manifest)?;
    super::command_calls::validate_scopes(&manifest)?;
    validate_schema(
        &super::config::ordinary_schema(&manifest.settings_schema),
        &manifest.settings_defaults,
    )?;
    super::config::validate_lists(&manifest.settings_schema, &manifest.settings_defaults)?;
    Ok((root, manifest))
}

fn load_with(root: &Path, remote_ui: bool) -> HostResult<Package> {
    let (root, manifest) = parse(root)?;
    if let Some(entry) = &manifest.settings_entry {
        validate_entry(&root, entry, "html", remote_ui)?;
    }
    let mut codes = HashSet::new();
    for (index, command) in manifest
        .commands
        .iter()
        .chain(&manifest.command_templates)
        .enumerate()
    {
        if !codes.insert(&command.code) {
            return Err(invalid(format!("commands[{index}].code: 重复 code")));
        }
        validate_command(&root, &manifest, command, remote_ui)?;
    }
    scan(&root)?;
    Ok(Package { root, manifest })
}

fn validate_window(command: &Command, presentation: &str) -> HostResult<()> {
    validate_window_options(command.window.as_ref(), presentation, &command.code)
}

pub(super) fn validate_window_options(
    window: Option<&WindowOptions>,
    presentation: &str,
    label: &str,
) -> HostResult<()> {
    let Some(window) = window else {
        return Ok(());
    };
    if let Some(items) = &window.context_menu {
        if items.len() > 16 {
            return Err(invalid(format!("{}: 托盘菜单最多 16 项", label)));
        }
        let mut ids = HashSet::new();
        let mut previous_separator = false;
        for (index, item) in items.iter().enumerate() {
            match item {
                WindowContextMenuItem::Separator => {
                    if index == 0 || index + 1 == items.len() || previous_separator {
                        return Err(invalid(format!(
                            "{}: 托盘菜单分隔线不能位于首尾或连续出现",
                            label
                        )));
                    }
                    previous_separator = true;
                }
                WindowContextMenuItem::Item { id, .. } => {
                    if !ids.insert(id) {
                        return Err(invalid(format!("{}: 托盘菜单 ID 不能重复", label)));
                    }
                    previous_separator = false;
                }
            }
        }
    }
    if window
        .header
        .as_deref()
        .is_some_and(|value| !matches!(value, "host" | "none"))
        || window
            .chrome
            .as_deref()
            .is_some_and(|value| !matches!(value, "host" | "system" | "none"))
    {
        return Err(invalid(format!("{}: Header 或 Chrome 取值无效", label)));
    }
    if presentation == "embedded"
        && (window
            .header
            .as_deref()
            .is_some_and(|value| value != "host")
            || window
                .chrome
                .as_deref()
                .is_some_and(|value| value != "host"))
    {
        return Err(invalid(format!(
            "{}: embedded 仅支持宿主 Header 和宿主窗口按钮",
            label
        )));
    }
    if presentation == "overlay"
        && (window
            .header
            .as_deref()
            .is_some_and(|value| value != "none")
            || window
                .chrome
                .as_deref()
                .is_some_and(|value| value != "none"))
    {
        return Err(invalid(format!(
            "{}: overlay 必须使用 header=none、chrome=none",
            label
        )));
    }
    if presentation == "detached"
        && window.chrome.as_deref() == Some("none")
        && window.header.as_deref() != Some("none")
    {
        return Err(invalid(format!(
            "{}: chrome=none 时必须同时使用 header=none",
            label
        )));
    }
    if window.transparent == Some(true)
        && (!matches!(presentation, "detached" | "overlay")
            || window.header.as_deref() != Some("none")
            || window.chrome.as_deref() != Some("none"))
    {
        return Err(invalid(format!(
            "{}: transparent=true 仅支持 detached/overlay 且须 header=none、chrome=none",
            label
        )));
    }
    let borderless_floating = matches!(presentation, "detached" | "overlay")
        && window.header.as_deref() == Some("none")
        && window.chrome.as_deref() == Some("none");
    let dimensions = [
        window.width,
        window.height,
        window.min_width,
        window.min_height,
    ];
    if dimensions
        .into_iter()
        .flatten()
        .any(|value| !(48..=4096).contains(&value))
    {
        return Err(invalid(format!("{}: 窗口尺寸必须在 48–4096 之间", label)));
    }
    if !borderless_floating
        && (window.width.is_some_and(|w| w < 320)
            || window.height.is_some_and(|h| h < 240)
            || window.min_width.is_some_and(|w| w < 160)
            || window.min_height.is_some_and(|h| h < 120))
    {
        return Err(invalid(format!(
            "{}: 普通窗口最小尺寸须满足 width>=320、height>=240、minWidth>=160、minHeight>=120",
            label
        )));
    }
    if let (Some(width), Some(minimum)) = (window.width, window.min_width)
        && minimum > width
    {
        return Err(invalid(format!("{}: minWidth 不能大于 width", label)));
    }
    if let (Some(height), Some(minimum)) = (window.height, window.min_height)
        && minimum > height
    {
        return Err(invalid(format!("{}: minHeight 不能大于 height", label)));
    }
    Ok(())
}

pub(crate) fn validate_entry(
    root: &Path,
    entry: &str,
    extension: &str,
    allow_remote: bool,
) -> HostResult<()> {
    let relative = relative_path(entry)?;
    if relative.extension().and_then(|value| value.to_str()) != Some(extension) {
        return Err(invalid(format!("{entry}: 入口扩展名必须是 {extension}")));
    }
    // 开发预览只提供界面时不必先构建：界面走开发服务器，尚未产出的入口留到调用时报错。
    if allow_remote && (extension == "html" || !root.join(&relative).is_file()) {
        return Ok(());
    }
    let path = resolve(root, entry)?;
    let bytes = std::fs::read(&path).map_err(|_| invalid("入口无法读取"))?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err(invalid("入口文件过大"));
    }
    if extension == "js" {
        let source =
            std::str::from_utf8(&bytes).map_err(|_| invalid("runtime: 必须是 UTF-8 JS"))?;
        if JS_IMPORT_REGEX.is_match(source) {
            return Err(invalid("runtime: 必须是无外部模块的自包含 bundle"));
        }
    }
    Ok(())
}

fn validate_command(
    root: &Path,
    manifest: &Manifest,
    command: &Command,
    remote_ui: bool,
) -> HostResult<()> {
    if command.kind == "script" {
        if command.entry.is_some()
            || command.presentation.is_some()
            || command.window.is_some()
            || command.instance.is_some()
            || command.detachable.is_some()
        {
            return Err(invalid(format!("{}: script 不允许 UI 字段", command.code)));
        }
        let runtime = command
            .runtime
            .as_deref()
            .ok_or_else(|| invalid("runtime: script 必填"))?;
        if command
            .handler
            .as_deref()
            .is_none_or(|handler| handler.trim().is_empty())
        {
            return Err(invalid("handler: script 必填"));
        }
        validate_entry(root, runtime, "js", remote_ui)?;
    } else {
        if command.runtime.is_some() || command.handler.is_some() || command.after_success.is_some()
        {
            return Err(invalid(format!("{}: ui 不允许 script 字段", command.code)));
        }
        validate_entry(
            root,
            command
                .entry
                .as_deref()
                .ok_or_else(|| invalid("entry: ui 必填"))?,
            "html",
            remote_ui,
        )?;
        let presentation = command.presentation.as_deref().unwrap_or("embedded");
        if command.detachable.is_some() && !matches!(presentation, "embedded" | "detached") {
            return Err(invalid("detachable: 仅 embedded 或 detached 可配置"));
        }
        if presentation == "overlay"
            && (command.instance.as_deref() == Some("multiple")
                || !manifest.permissions.iter().any(|permission| {
                    matches!(permission.as_str(), "screen:capture" | "screen:record")
                }))
        {
            return Err(invalid("overlay: 需要捕获/录制权限且仅限 single"));
        }
        validate_window(command, presentation)?;
    }
    if let Some(icon) = &command.icon {
        validate_icon(root, icon)?;
    }
    for rule in command.matches.iter().flatten() {
        validate_match(rule)?;
    }
    for schema in [command.args_schema.as_ref(), command.result_schema.as_ref()]
        .into_iter()
        .flatten()
    {
        reject_external_references(schema)?;
        jsonschema::draft202012::new(schema).map_err(|_| invalid("指令参数/结果 schema 无效"))?;
    }
    Ok(())
}

pub fn validate_match(rule: &Value) -> HostResult<()> {
    if let Some(error) = MATCH_VALIDATOR.iter_errors(rule).next() {
        return Err(invalid(format!(
            "{}: 值不符合 schema",
            error.instance_path()
        )));
    }
    for suffix in ["Length", "Count", "Width", "Height"] {
        if let (Some(min), Some(max)) = (
            rule[format!("min{suffix}")].as_u64(),
            rule[format!("max{suffix}")].as_u64(),
        ) && min > max
        {
            return Err(invalid(format!("min{suffix}: 不能大于 max{suffix}")));
        }
    }
    let pattern = if rule["type"] == "keyword" && rule["mode"] == "regexp" {
        rule["value"].as_str()
    } else if rule["type"] == "window" {
        rule["titleRegexp"].as_str()
    } else {
        rule["regexp"].as_str()
    };
    if let Some(pattern) = pattern {
        regex::RegexBuilder::new(pattern)
            .size_limit(1024 * 1024)
            .build()
            .map_err(|_| invalid("matches: 正则无效或过大"))?;
    }
    Ok(())
}

fn scan(root: &Path) -> HostResult<()> {
    let mut total = 0u64;
    let walker = walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            let name = entry.file_name().to_str();
            // The host's ZIP and digest are not part of the unpacked release quota.
            let archive_cache = entry.depth() == 1
                && entry.file_type().is_file()
                && matches!(
                    name,
                    Some(super::distribution::ARCHIVE_FILE | super::distribution::HASH_FILE)
                );
            entry.depth() == 0 || (!archive_cache && !matches!(name, Some("node_modules" | ".git")))
        });
    for (count, entry) in walker.enumerate() {
        let entry = entry.map_err(|_| invalid("插件包无法完整读取"))?;
        if count > 5000 || entry.file_type().is_symlink() {
            return Err(invalid("插件包超出文件限额或包含符号链接"));
        }
        if !entry.file_type().is_file() {
            continue;
        }
        total += entry
            .metadata()
            .map_err(|_| invalid("资源元数据不可用"))?
            .len();
        if total > 128 * 1024 * 1024 {
            return Err(invalid("插件包超过 128 MiB"));
        }
        let extension = entry
            .path()
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(
            extension.as_str(),
            "exe" | "dll" | "node" | "so" | "dylib" | "bat" | "cmd" | "ps1" | "sh"
        ) {
            return Err(invalid("插件包禁止携带可执行文件"));
        }
        use std::io::Read;
        let mut magic = [0u8; 4];
        let mut file = std::fs::File::open(entry.path()).map_err(|_| invalid("资源无法读取"))?;
        let length = file.read(&mut magic).map_err(|_| invalid("资源无法读取"))?;
        if length >= 2 && magic.starts_with(b"MZ")
            || length == 4
                && [
                    *b"\x7fELF",
                    [0xcf, 0xfa, 0xed, 0xfe],
                    [0xfe, 0xed, 0xfa, 0xcf],
                ]
                .contains(&magic)
        {
            return Err(invalid("插件包检测到原生可执行内容"));
        }
    }
    Ok(())
}

pub(crate) fn validate_svg_bytes(bytes: &[u8]) -> HostResult<()> {
    if bytes.len() > 1024 * 1024 {
        return Err(invalid("icon: SVG 过大"));
    }
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut root_seen = false;
    loop {
        match reader
            .read_event()
            .map_err(|_| invalid("icon: SVG XML 无效"))?
        {
            quick_xml::events::Event::Start(element) | quick_xml::events::Event::Empty(element) => {
                let name = element.name();
                if !root_seen {
                    if name.as_ref() != "svg" {
                        return Err(invalid("icon: 必须是 SVG 文档"));
                    }
                    root_seen = true;
                }
                if !matches!(
                    name.as_ref(),
                    "svg"
                        | "g"
                        | "path"
                        | "rect"
                        | "circle"
                        | "ellipse"
                        | "line"
                        | "polyline"
                        | "polygon"
                        | "defs"
                        | "linearGradient"
                        | "radialGradient"
                        | "stop"
                        | "clipPath"
                        | "mask"
                        | "title"
                        | "desc"
                ) {
                    return Err(invalid("icon: SVG 必须为静态图形"));
                }
                for attribute in element.attributes() {
                    let attribute = attribute.map_err(|_| invalid("icon: SVG 属性无效"))?;
                    if attribute.key.as_ref().starts_with("on")
                        || matches!(
                            attribute.key.as_ref(),
                            "href" | "xlink:href" | "src" | "style"
                        )
                    {
                        return Err(invalid("icon: SVG 不允许执行脚本或引用外部资源"));
                    }
                }
            }
            quick_xml::events::Event::DocType(_) | quick_xml::events::Event::PI(_) => {
                return Err(invalid("icon: SVG 不允许文档实体或处理指令"));
            }
            quick_xml::events::Event::Eof => break,
            _ => {}
        }
    }
    if !root_seen {
        return Err(invalid("icon: SVG 缺少根元素"));
    }
    Ok(())
}

pub(crate) fn validate_icon(root: &Path, relative: &str) -> HostResult<()> {
    let path = resolve(root, relative)?;
    if path.extension().and_then(|extension| extension.to_str()) == Some("svg") {
        let bytes = std::fs::read(path).map_err(|_| invalid("icon: 无法读取"))?;
        validate_svg_bytes(&bytes)?;
    } else {
        let mut reader = image::ImageReader::open(path)
            .map_err(|_| invalid("icon: 无法读取"))?
            .with_guessed_format()
            .map_err(|_| invalid("icon: 图像格式无效"))?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(64 * 1024 * 1024);
        reader.limits(limits);
        reader
            .decode()
            .map_err(|_| invalid("icon: 图像无效或超出尺寸限制"))?;
    }
    Ok(())
}

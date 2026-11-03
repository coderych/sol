use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use walkdir::WalkDir;

use super::schema;

pub const MANIFEST_NAME: &str = "sol.plugin.json";
pub const MANIFEST_SCHEMA_VERSION: u32 = 2;
pub const PLUGIN_API_VERSION: u32 = 2;

const ALLOWED_PERMISSIONS: &[&str] = &[
    "secrets:read",
    "icons:read",
    "assets:export",
    "clipboard:read",
    "clipboard:write",
    "clipboard:history",
    "clipboard:paste",
    "network:interfaces",
    "browser:open",
    "http",
    "process:list",
    "process:terminate",
    "system:lock",
    "system:sleep",
    "system:empty-recycle-bin",
    "screen:capture",
    "screen:record",
    "ocr:recognize",
    "commands:call",
];

const EXECUTABLE_EXTENSIONS: &[&str] = &[
    "exe", "dll", "so", "dylib", "bat", "cmd", "ps1", "sh", "msi", "com", "scr", "app",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginKeyword {
    pub name: String,
    #[serde(rename = "type")]
    pub keyword_type: KeywordType,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeywordType {
    Exact,
    Prefix,
    Fuzzy,
    Regexp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum MatchRule {
    Text {
        min_length: Option<usize>,
        max_length: Option<usize>,
        regexp: Option<String>,
        format: Option<String>,
    },
    Image {
        mime_types: Option<Vec<String>>,
        min_width: Option<u32>,
        min_height: Option<u32>,
        max_width: Option<u32>,
        max_height: Option<u32>,
    },
    File {
        extensions: Option<Vec<String>>,
        max_count: Option<usize>,
    },
    Folder {
        max_count: Option<usize>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginType {
    Script,
    Ui,
}

impl PluginType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Script => "script",
            Self::Ui => "ui",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Presentation {
    Embedded,
    Detached,
    Overlay,
}

impl Presentation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Embedded => "embedded",
            Self::Detached => "detached",
            Self::Overlay => "overlay",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstanceMode {
    Single,
    Multiple,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AfterSuccess {
    Hide,
    Keep,
}

impl AfterSuccess {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hide => "hide",
            Self::Keep => "keep",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommandManifest {
    pub code: String,
    pub name: String,
    pub handler: Option<String>,
    pub entry: Option<String>,
    pub presentation: Option<Presentation>,
    pub instance: Option<InstanceMode>,
    pub multiple: Option<bool>,
    pub detachable: Option<bool>,
    pub keywords: Option<Vec<PluginKeyword>>,
    pub matches: Option<Vec<MatchRule>>,
    pub args_schema: Option<Value>,
    pub result_schema: Option<Value>,
    pub icon: Option<String>,
    pub after_success: Option<AfterSuccess>,
    pub role: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommandTemplate {
    pub code: String,
    pub handler: Option<String>,
    pub entry: Option<String>,
    pub presentation: Option<Presentation>,
    pub instance: Option<InstanceMode>,
    pub multiple: Option<bool>,
    pub detachable: Option<bool>,
    pub items_setting: String,
    pub keywords: Option<Vec<PluginKeyword>>,
    pub matches: Option<Vec<MatchRule>>,
    pub after_success: Option<AfterSuccess>,
    pub role: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginScopes {
    pub commands: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub schema_version: u32,
    pub api_version: u32,
    #[serde(rename = "type")]
    pub plugin_type: PluginType,
    pub min_host_version: Option<String>,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub runtime: Option<String>,
    pub settings_schema: Value,
    pub settings_version: u32,
    pub settings_defaults: Value,
    pub settings_entry: Option<String>,
    #[serde(default)]
    pub commands: Vec<CommandManifest>,
    #[serde(default)]
    pub command_templates: Vec<CommandTemplate>,
    #[serde(default)]
    pub permissions: Vec<String>,
    pub scopes: Option<PluginScopes>,
}

#[derive(Clone, Debug)]
pub struct ValidatedCommand {
    pub info: super::PluginCommandInfo,
    pub handler: Option<String>,
    pub entry: Option<PathBuf>,
    pub args_schema: Option<Value>,
    pub result_schema: Option<Value>,
    pub keywords: Vec<PluginKeyword>,
    pub matches: Vec<MatchRule>,
}

#[derive(Clone, Debug)]
pub struct ValidatedTemplate {
    pub manifest: CommandTemplate,
    pub entry: Option<PathBuf>,
    pub keywords: Vec<PluginKeyword>,
    pub matches: Vec<MatchRule>,
}

#[derive(Clone, Debug)]
pub struct ValidatedPlugin {
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub runtime: Option<PathBuf>,
    pub settings_schema: Value,
    pub settings_defaults: Value,
    pub secret_fields: Vec<String>,
    pub commands: Vec<ValidatedCommand>,
    pub templates: Vec<ValidatedTemplate>,
}

fn id_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"^[a-z0-9]+(\.[a-z0-9][a-z0-9-]*)+$").expect("插件 ID 正则有效")
    })
}

fn code_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"^[a-z0-9][a-z0-9-]{0,63}$").expect("命令 code 正则有效"))
}

fn version_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z.-]+)?$")
            .expect("SemVer 正则有效")
    })
}

/// 插件侧正则只允许 Rust regex 子集，并限制编译体积与表达式长度。
pub fn compile_regex(pattern: &str) -> Result<Regex, String> {
    if pattern.is_empty() || pattern.chars().count() > 256 {
        return Err("正则长度必须在 1 到 256 之间".into());
    }
    if pattern.contains("(?=")
        || pattern.contains("(?!")
        || pattern.contains("(?<=")
        || pattern.contains("(?<!")
        || pattern.contains(r"\1")
    {
        return Err("不支持后顾、前后断言或回引".into());
    }
    regex::RegexBuilder::new(pattern)
        .size_limit(1 << 20)
        .build()
        .map_err(|error| error.to_string())
}

pub fn plugin_asset_url(plugin_id: &str, relative: &str) -> String {
    let path = relative.replace('\\', "/");
    #[cfg(target_os = "windows")]
    {
        format!("http://sol-plugin.localhost/{plugin_id}/{path}")
    }
    #[cfg(not(target_os = "windows"))]
    {
        format!("sol-plugin://localhost/{plugin_id}/{path}")
    }
}

/// WebView 加载统一使用自定义协议 URL；Tauri 在 Windows 上自动映射为 http 源。
pub fn plugin_scheme_url(plugin_id: &str, relative: &str) -> String {
    format!(
        "sol-plugin://localhost/{plugin_id}/{}",
        relative.replace('\\', "/")
    )
}

/// 读取并校验插件目录；返回逐条诊断，不执行插件代码。
pub fn load(dir: &Path, settings_values: &Value) -> Result<ValidatedPlugin, Vec<String>> {
    let mut issues = Vec::new();
    let manifest_path = dir.join(MANIFEST_NAME);
    let raw = std::fs::read_to_string(&manifest_path)
        .map_err(|error| vec![format!("无法读取 {MANIFEST_NAME}：{error}")])?;
    let manifest: Manifest =
        serde_json::from_str(&raw).map_err(|error| vec![format!("清单解析失败：{error}")])?;

    let dir = std::fs::canonicalize(dir).map_err(|error| vec![format!("插件目录无效：{error}")])?;
    validate_header(&manifest, &mut issues);
    validate_permissions(&manifest, &mut issues);

    let (settings_schema, settings_defaults, secret_fields) =
        load_settings(&dir, &manifest, &mut issues);
    let icon = manifest.icon.as_deref().and_then(|icon| {
        resolve_asset(
            &dir,
            icon,
            Some(&["png", "jpg", "jpeg", "webp", "svg"]),
            &mut issues,
        )
    });

    let runtime = match manifest.plugin_type {
        PluginType::Script => {
            if manifest.runtime.is_none() {
                issues.push("runtime: script 插件必须声明自包含 JS 入口".into());
            }
            manifest
                .runtime
                .as_deref()
                .and_then(|runtime| resolve_asset(&dir, runtime, Some(&["js", "mjs"]), &mut issues))
        }
        PluginType::Ui => {
            if manifest.runtime.is_some() {
                issues.push("runtime: ui 插件不能声明脚本入口".into());
            }
            None
        }
    };
    if manifest.plugin_type == PluginType::Script && manifest.settings_entry.is_some() {
        issues.push("settingsEntry: 仅 ui 插件可用".into());
    }

    let mut commands = Vec::new();
    let mut codes = HashSet::new();
    for (index, command) in manifest.commands.iter().enumerate() {
        let path = format!("commands[{index}]");
        if !codes.insert(command.code.clone()) {
            issues.push(format!("{path}.code: 插件内命令 code 必须唯一"));
            continue;
        }
        if let Some(command) = validate_command(
            &dir,
            &manifest,
            command,
            settings_values,
            icon.as_deref(),
            &mut issues,
        ) {
            commands.push(command);
        }
    }

    let mut templates = Vec::new();
    let mut template_codes = HashSet::new();
    for (index, template) in manifest.command_templates.iter().enumerate() {
        let path = format!("commandTemplates[{index}]");
        if !codes.contains(&template.code) && !template_codes.insert(template.code.clone()) {
            issues.push(format!("{path}.code: 模板 code 必须唯一"));
            continue;
        }
        if manifest.plugin_type == PluginType::Script && template.handler.is_none() {
            issues.push(format!("{path}.handler: script 模板必须声明 handler"));
            continue;
        }
        if !valid_settings_array(&settings_schema, &template.items_setting) {
            issues.push(format!(
                "{path}.itemsSetting: 配置 schema 必须声明对象数组 {}",
                template.items_setting
            ));
        }
        if let Some(template) = validate_template(
            &dir,
            &manifest,
            template,
            settings_values,
            icon.as_deref(),
            &mut issues,
        ) {
            templates.push(template);
        }
    }

    if commands.is_empty() && templates.is_empty() {
        issues.push("插件必须至少声明一个命令或命令模板".into());
    }
    scan_package(&dir, &mut issues);

    if issues.is_empty() {
        Ok(ValidatedPlugin {
            dir,
            manifest,
            runtime,
            settings_schema,
            settings_defaults,
            secret_fields,
            commands,
            templates,
        })
    } else {
        Err(issues)
    }
}

fn validate_header(manifest: &Manifest, issues: &mut Vec<String>) {
    if let Some(required) = &manifest.min_host_version {
        match semver::Version::parse(required) {
            Ok(minimum) if minimum > semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap() => {
                issues.push(format!(
                    "minHostVersion: 此插件需要 Sol {required} 或更高版本"
                ))
            }
            Err(_) => issues.push("minHostVersion: 必须是 SemVer".into()),
            _ => {}
        }
    }
    if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
        issues.push(format!(
            "schemaVersion: 只支持 {MANIFEST_SCHEMA_VERSION}，收到 {}",
            manifest.schema_version
        ));
    }
    if manifest.api_version != PLUGIN_API_VERSION {
        issues.push(format!(
            "apiVersion: 只支持 {PLUGIN_API_VERSION}，收到 {}",
            manifest.api_version
        ));
    }
    if !id_regex().is_match(&manifest.id) {
        issues.push("id: 必须是安装唯一的稳定反向域名".into());
    }
    if manifest.name.trim().is_empty() || manifest.name.chars().count() > 80 {
        issues.push("name: 长度必须在 1 到 80 之间".into());
    }
    if !version_regex().is_match(&manifest.version) {
        issues.push("version: 必须是 SemVer，例如 0.1.0".into());
    }
    if manifest.settings_version == 0 {
        issues.push("settingsVersion: 必须为正整数".into());
    }
    if let Some(description) = &manifest.description
        && description.chars().count() > 2000
    {
        issues.push("description: 不能超过 2000 字".into());
    }
    if let Some(scopes) = &manifest.scopes {
        for command in &scopes.commands {
            if command.is_empty() || command.chars().count() > 160 {
                issues.push("scopes.commands: 目标命令 ID 无效".into());
            }
        }
    }
}

fn allows_capture(manifest: &Manifest) -> bool {
    manifest
        .permissions
        .iter()
        .any(|permission| permission == "screen:capture" || permission == "screen:record")
}

fn validate_permissions(manifest: &Manifest, issues: &mut Vec<String>) -> Vec<String> {
    let mut permissions = Vec::new();
    for permission in &manifest.permissions {
        if !ALLOWED_PERMISSIONS.contains(&permission.as_str()) {
            issues.push(format!("permissions: 未知能力 {permission}"));
        } else if !permissions.contains(permission) {
            permissions.push(permission.clone());
        }
    }
    permissions
}

fn load_settings(
    dir: &Path,
    manifest: &Manifest,
    issues: &mut Vec<String>,
) -> (Value, Value, Vec<String>) {
    let settings_schema =
        load_json_source(dir, &manifest.settings_schema, "settingsSchema", issues)
            .unwrap_or_else(|| serde_json::json!({}));
    let settings_defaults =
        load_json_source(dir, &manifest.settings_defaults, "settingsDefaults", issues)
            .unwrap_or_else(|| serde_json::json!({}));
    if let Some(path) = manifest.settings_entry.as_deref() {
        let _ = resolve_asset(dir, path, Some(&["html"]), issues);
    }
    let mut secret_fields = Vec::new();
    schema::collect_secret_fields(&settings_schema, "", &mut secret_fields);
    let mut default_issues = Vec::new();
    schema::validate_value(
        &settings_schema,
        &settings_defaults,
        "settingsDefaults",
        &mut default_issues,
    );
    for field in &secret_fields {
        if find_path(&settings_defaults, field).is_some() {
            default_issues.push(format!("settingsDefaults.{field}: 凭据字段不能有默认值"));
        }
    }
    issues.extend(default_issues);
    (settings_schema, settings_defaults, secret_fields)
}

fn find_path<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = value;
    for part in path.split('.') {
        current = current.get(part)?;
    }
    Some(current)
}

fn valid_settings_array(schema: &Value, key: &str) -> bool {
    let Some(property) = schema
        .as_object()
        .and_then(|object| object.get("properties"))
        .and_then(Value::as_object)
        .and_then(|properties| properties.get(key))
        .and_then(Value::as_object)
    else {
        return false;
    };
    property.get("type").and_then(Value::as_str) == Some("array")
        && property
            .get("items")
            .and_then(Value::as_object)
            .and_then(|items| items.get("type"))
            .and_then(Value::as_str)
            == Some("object")
}

#[allow(clippy::too_many_arguments)]
fn validate_command(
    dir: &Path,
    manifest: &Manifest,
    command: &CommandManifest,
    settings_values: &Value,
    plugin_icon: Option<&Path>,
    issues: &mut Vec<String>,
) -> Option<ValidatedCommand> {
    let path = format!("commands.{}", command.code);
    if !code_regex().is_match(&command.code) {
        issues.push(format!("{path}.code: 只能使用小写字母、数字和短横线"));
        return None;
    }
    if command.name.trim().is_empty() || command.name.chars().count() > 80 {
        issues.push(format!("{path}.name: 长度必须在 1 到 80 之间"));
    }
    let (keywords, matches) = validate_matchers(command, &path, issues);
    let icon_path = command
        .icon
        .as_deref()
        .and_then(|icon| {
            resolve_asset(
                dir,
                icon,
                Some(&["png", "jpg", "jpeg", "webp", "svg"]),
                issues,
            )
        })
        .or_else(|| plugin_icon.map(Path::to_path_buf));
    let icon_url = icon_path.map(|icon| plugin_asset_url(&manifest.id, &relative_to(dir, &icon)));
    let args_schema = load_optional_schema(
        dir,
        command.args_schema.as_ref(),
        &path,
        "argsSchema",
        issues,
    );
    let result_schema = load_optional_schema(
        dir,
        command.result_schema.as_ref(),
        &path,
        "resultSchema",
        issues,
    );

    let (entry, presentation, detachable, multiple) = match manifest.plugin_type {
        PluginType::Script => {
            if command.handler.as_deref().unwrap_or("").is_empty() {
                issues.push(format!("{path}.handler: script 指令必须声明 handler"));
            }
            if command.entry.is_some()
                || command.presentation.is_some()
                || command.instance.is_some()
                || command.multiple.is_some()
                || command.detachable.is_some()
            {
                issues.push(format!(
                    "{path}: script 指令禁止 entry/presentation/instance/detachable"
                ));
            }
            (None, Presentation::Embedded, false, false)
        }
        PluginType::Ui => {
            if command.handler.is_some() {
                issues.push(format!("{path}.handler: ui 指令不能声明 handler"));
            }
            if command.after_success.is_some() {
                issues.push(format!("{path}.afterSuccess: 仅 script 指令可用"));
            }
            let entry = command
                .entry
                .as_deref()
                .and_then(|entry| resolve_asset(dir, entry, Some(&["html"]), issues));
            if entry.is_none() {
                issues.push(format!("{path}.entry: ui 指令必须声明包内 HTML 入口"));
            }
            let presentation = command.presentation.unwrap_or(Presentation::Embedded);
            let detachable = command.detachable.unwrap_or(false);
            if detachable && presentation != Presentation::Embedded {
                issues.push(format!("{path}.detachable: 只对 embedded 有效"));
            }
            let multiple = command.multiple.unwrap_or(false)
                || command.instance == Some(InstanceMode::Multiple);
            if presentation == Presentation::Overlay {
                if multiple {
                    issues.push(format!("{path}.instance: overlay 只允许 single"));
                }
                if !allows_capture(manifest) {
                    issues.push(format!(
                        "{path}.presentation: overlay 需要 screen:capture 或 screen:record"
                    ));
                }
            }
            (entry, presentation, detachable, multiple)
        }
    };
    if command
        .role
        .as_deref()
        .is_some_and(|role| role != "text-search")
    {
        issues.push(format!("{path}.role: 只支持 text-search"));
    }
    let _ = settings_values;
    let presentation = if manifest.plugin_type == PluginType::Script {
        "script"
    } else {
        presentation.as_str()
    };
    Some(ValidatedCommand {
        info: super::PluginCommandInfo {
            id: format!("{}:{}", manifest.id, command.code),
            plugin_id: manifest.id.clone(),
            code: command.code.clone(),
            name: command.name.clone(),
            plugin_type: manifest.plugin_type.as_str().into(),
            presentation: presentation.into(),
            detachable,
            multiple,
            keywords: keywords.clone(),
            matches: matches.clone(),
            after_success: command
                .after_success
                .unwrap_or(AfterSuccess::Hide)
                .as_str()
                .into(),
            enabled: true,
            role: command.role.clone(),
            variant_id: None,
            icon_url,
            entry_url: entry
                .as_ref()
                .map(|entry| plugin_asset_url(&manifest.id, &relative_to(dir, entry))),
        },
        handler: command.handler.clone(),
        entry,
        args_schema,
        result_schema,
        keywords,
        matches,
    })
}

fn validate_template(
    dir: &Path,
    manifest: &Manifest,
    template: &CommandTemplate,
    settings_values: &Value,
    plugin_icon: Option<&Path>,
    issues: &mut Vec<String>,
) -> Option<ValidatedTemplate> {
    let path = format!("commandTemplates.{}", template.code);
    if !code_regex().is_match(&template.code) {
        issues.push(format!("{path}.code: 只能使用小写字母、数字和短横线"));
        return None;
    }
    let entry = template
        .entry
        .as_deref()
        .and_then(|entry| resolve_asset(dir, entry, Some(&["html"]), issues));
    match manifest.plugin_type {
        PluginType::Script => {
            if template.handler.as_deref().unwrap_or("").is_empty() {
                issues.push(format!("{path}.handler: script 模板必须声明 handler"));
            }
            if template.entry.is_some()
                || template.presentation.is_some()
                || template.instance.is_some()
                || template.multiple.is_some()
                || template.detachable.is_some()
            {
                issues.push(format!(
                    "{path}: script 模板禁止 entry/presentation/instance/detachable"
                ));
            }
        }
        PluginType::Ui => {
            if template.handler.is_some() {
                issues.push(format!("{path}.handler: ui 模板不能声明 handler"));
            }
            if template.after_success.is_some() {
                issues.push(format!("{path}.afterSuccess: 仅 script 模板可用"));
            }
            if entry.is_none() {
                issues.push(format!("{path}.entry: ui 模板必须声明包内 HTML 入口"));
            }
            let presentation = template.presentation.unwrap_or(Presentation::Embedded);
            let detachable = template.detachable.unwrap_or(false);
            if detachable && presentation != Presentation::Embedded {
                issues.push(format!("{path}.detachable: 只对 embedded 有效"));
            }
            if presentation == Presentation::Overlay {
                if template.multiple == Some(true)
                    || template.instance == Some(InstanceMode::Multiple)
                {
                    issues.push(format!("{path}.instance: overlay 只允许 single"));
                }
                if !allows_capture(manifest) {
                    issues.push(format!(
                        "{path}.presentation: overlay 需要 screen:capture 或 screen:record"
                    ));
                }
            }
        }
    }
    let _ = (settings_values, plugin_icon);
    let (keywords, matches) = validate_matchers_template(template, &path, issues);
    Some(ValidatedTemplate {
        manifest: template.clone(),
        entry,
        keywords,
        matches,
    })
}

fn validate_matchers(
    command: &CommandManifest,
    path: &str,
    issues: &mut Vec<String>,
) -> (Vec<PluginKeyword>, Vec<MatchRule>) {
    validate_keywords(command.keywords.as_deref(), path, issues);
    validate_matches(command.matches.as_deref(), path, issues);
    (
        command.keywords.clone().unwrap_or_default(),
        command.matches.clone().unwrap_or_default(),
    )
}

fn validate_matchers_template(
    template: &CommandTemplate,
    path: &str,
    issues: &mut Vec<String>,
) -> (Vec<PluginKeyword>, Vec<MatchRule>) {
    validate_keywords(template.keywords.as_deref(), path, issues);
    validate_matches(template.matches.as_deref(), path, issues);
    (
        template.keywords.clone().unwrap_or_default(),
        template.matches.clone().unwrap_or_default(),
    )
}

fn validate_keywords(keywords: Option<&[PluginKeyword]>, path: &str, issues: &mut Vec<String>) {
    let Some(keywords) = keywords else {
        return;
    };
    if keywords.len() > 16 {
        issues.push(format!("{path}.keywords: 最多 16 个关键词"));
    }
    for (index, keyword) in keywords.iter().enumerate() {
        if keyword.name.trim().is_empty() || keyword.name.chars().count() > 64 {
            issues.push(format!(
                "{path}.keywords[{index}].name: 长度必须在 1 到 64 之间"
            ));
        }
        if keyword.keyword_type == KeywordType::Regexp
            && let Err(error) = compile_regex(&keyword.name)
        {
            issues.push(format!("{path}.keywords[{index}]: 正则无效（{error}）"));
        }
    }
}

fn validate_matches(matches: Option<&[MatchRule]>, path: &str, issues: &mut Vec<String>) {
    let Some(matches) = matches else {
        return;
    };
    if matches.len() > 8 {
        issues.push(format!("{path}.matches: 最多 8 条内容规则"));
    }
    for (index, rule) in matches.iter().enumerate() {
        match rule {
            MatchRule::Text {
                min_length,
                max_length,
                regexp,
                format,
            } => {
                if min_length.is_some_and(|min| min > max_length.unwrap_or(usize::MAX)) {
                    issues.push(format!(
                        "{path}.matches[{index}]: minLength 不能大于 maxLength"
                    ));
                }
                if format.as_deref().is_some_and(|format| format != "ip") {
                    issues.push(format!("{path}.matches[{index}].format: 只支持 ip"));
                }
                if let Some(regexp) = regexp
                    && let Err(error) = compile_regex(regexp)
                {
                    issues.push(format!(
                        "{path}.matches[{index}].regexp: 正则无效（{error}）"
                    ));
                }
            }
            MatchRule::Image { mime_types, .. } => {
                if let Some(types) = mime_types {
                    for mime in types {
                        if !mime.starts_with("image/") {
                            issues.push(format!("{path}.matches[{index}]: MIME 必须是 image/*"));
                        }
                    }
                }
            }
            MatchRule::File { extensions, .. } => {
                if let Some(extensions) = extensions {
                    for extension in extensions {
                        if extension.is_empty()
                            || extension.chars().any(|c| !c.is_ascii_alphanumeric())
                        {
                            issues.push(format!("{path}.matches[{index}]: 扩展名格式无效"));
                        }
                    }
                }
            }
            MatchRule::Folder { .. } => {}
        }
    }
}

fn load_optional_schema(
    dir: &Path,
    source: Option<&Value>,
    path: &str,
    label: &str,
    issues: &mut Vec<String>,
) -> Option<Value> {
    load_json_source(dir, source?, &format!("{path}.{label}"), issues)
}

// 内联为新格式；继续读取旧版包内 JSON 文件，兼容已经发布的插件。
fn load_json_source(
    dir: &Path,
    source: &Value,
    label: &str,
    issues: &mut Vec<String>,
) -> Option<Value> {
    if source.is_object() {
        return Some(source.clone());
    }
    if let Some(relative) = source.as_str() {
        let path = resolve_asset(dir, relative, Some(&["json"]), issues)?;
        match std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|raw| serde_json::from_str::<Value>(&raw).map_err(|e| e.to_string()))
        {
            Ok(value) if value.is_object() => return Some(value),
            Ok(_) => {}
            Err(error) => {
                issues.push(format!("{label}: 解析失败（{error}）"));
                return None;
            }
        }
    }
    issues.push(format!(
        "{label}: 必须是内联 JSON 对象或旧版包内 JSON 文件路径"
    ));
    None
}
fn resolve_asset(
    dir: &Path,
    relative: &str,
    extensions: Option<&[&str]>,
    issues: &mut Vec<String>,
) -> Option<PathBuf> {
    let raw = Path::new(relative);
    if raw.is_absolute()
        || raw
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        issues.push(format!("{relative}: 必须是包内相对路径"));
        return None;
    }
    if let Some(extensions) = extensions {
        let extension = raw
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !extensions.contains(&extension.as_str()) {
            issues.push(format!(
                "{relative}: 扩展名必须是 {}",
                extensions.join(" / ")
            ));
            return None;
        }
    }
    let joined = dir.join(raw);
    let Ok(canonical) = std::fs::canonicalize(&joined) else {
        issues.push(format!("{relative}: 文件不存在"));
        return None;
    };
    if !canonical.starts_with(dir) {
        issues.push(format!("{relative}: 越出插件包目录"));
        return None;
    }
    if !canonical.is_file() {
        issues.push(format!("{relative}: 必须是文件"));
        return None;
    }
    Some(canonical)
}

fn relative_to(dir: &Path, path: &Path) -> String {
    path.strip_prefix(dir)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// 插件包不得携带任意原生可执行文件；也拒绝指向包外的符号链接。
fn scan_package(dir: &Path, issues: &mut Vec<String>) {
    let mut count = 0;
    let walker = WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            let name = entry.file_name().to_string_lossy();
            entry.depth() == 0 || (name != "node_modules" && name != ".git")
        });
    for entry in walker.filter_map(Result::ok) {
        count += 1;
        if count > 5000 {
            issues.push("插件包文件数量超过 5000".into());
            return;
        }
        let path = entry.path();
        if entry.file_type().is_symlink() {
            issues.push(format!("{}: 不允许符号链接", relative_to(dir, path)));
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if EXECUTABLE_EXTENSIONS.contains(&extension.as_str()) {
            issues.push(format!(
                "{}: 插件包不允许携带原生可执行文件",
                relative_to(dir, path)
            ));
            continue;
        }
        if let Ok(mut file) = std::fs::File::open(path) {
            use std::io::Read;
            let mut magic = [0u8; 4];
            if file.read_exact(&mut magic).is_ok()
                && (magic.starts_with(b"MZ") || magic == [0x7f, b'E', b'L', b'F'])
            {
                issues.push(format!("{}: 检测到原生可执行文件", relative_to(dir, path)));
            }
        }
    }
}

pub fn is_valid_code(code: &str) -> bool {
    code_regex().is_match(code)
}

/// 插件命令 ID：反向域名插件 ID + 一到两段稳定 code，不接受任意 shell 形式。
pub fn is_plugin_command_id(command_id: &str) -> bool {
    if command_id.starts_with("sol:") {
        return false;
    }
    let mut parts = command_id.split(':');
    let Some(plugin_id) = parts.next() else {
        return false;
    };
    let mut codes = parts.peekable();
    if codes.peek().is_none() {
        return false;
    }
    id_regex().is_match(plugin_id) && codes.all(|code| code_regex().is_match(code))
}

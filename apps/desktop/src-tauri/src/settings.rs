use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter};

use crate::error::{HostError, HostResult, SETTINGS_CONFLICT, SETTINGS_INVALID, SETTINGS_IO};

pub const SETTINGS_VERSION: u64 = 1;

pub const DEFAULT_HOTKEY: &str = "Shift+Space";

pub const OFFICIAL_SOURCE_ID: &str = "sol-official-market";
pub const OFFICIAL_SOURCE_URL: &str = "sol://official-market";

/// 快捷中心可执行目标白名单；命令由宿主路由，不执行任意 shell。
pub const HOST_COMMANDS: &[&str] = &[
    "sol:show",
    "sol:quick-center",
    "sol:toggle-top",
    "sol:toggle-autostart",
    "sol:config",
    "sol:logs",
    "sol:about",
    "sol:settings",
    "sol:plugins",
    "sol:settings-detached",
    "sol:rescan",
    "sol:rescan-files",
    "sol:clear-cache",
    "sol:toggle-display",
    "sol:open-url",
    "sol:copy-text",
    "sol:reveal-path",
    "sol:open-path",
    "sol:open-file",
    "sol:open-directory",
    "sol:copy-path",
    "sol:quit",
];

pub fn is_host_command(id: &str) -> bool {
    HOST_COMMANDS.contains(&id) || crate::system_settings::find(id).is_some()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuickAction {
    pub id: String,
    pub accelerator: String,
    pub kind: String,
    pub command_id: Option<String>,
    pub query: Option<String>,
    pub target: Option<String>,
    pub title: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CommandPreference {
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginPreference {
    /// 旧版「退出即结束」开关，仅用于读取旧配置，不再参与行为。
    #[serde(default, skip_serializing)]
    pub terminate_on_background: bool,
    pub auto_detach: bool,
    pub launch_at_startup: bool,
    pub session_idle_minutes: Value,
}

impl Default for PluginPreference {
    fn default() -> Self {
        Self {
            terminate_on_background: false,
            auto_detach: false,
            launch_at_startup: false,
            session_idle_minutes: json!("inherit"),
        }
    }
}

fn read_plugin_preferences(
    value: Option<&Value>,
    issues: &mut Vec<SettingsIssue>,
) -> BTreeMap<String, PluginPreference> {
    let parsed = value
        .cloned()
        .and_then(|value| serde_json::from_value::<BTreeMap<String, PluginPreference>>(value).ok());
    if let Some(parsed) = parsed.filter(|prefs| {
        prefs.len() <= 4096
            && prefs.iter().all(|(id, pref)| {
                is_plugin_command(&format!("{id}:check"))
                    && (matches!(
                        pref.session_idle_minutes.as_str(),
                        Some("inherit" | "immediate")
                    ) || pref
                        .session_idle_minutes
                        .as_i64()
                        .is_some_and(|minutes| (0..=1440).contains(&minutes)))
            })
    }) {
        return parsed;
    }
    issues.push(issue(
        "pluginPreferences",
        "插件偏好须使用有效插件 ID、两个布尔开关及 inherit、immediate 或 0–1440 整数分钟，最多 4096 项",
    ));
    BTreeMap::new()
}

pub fn is_plugin_command(id: &str) -> bool {
    let parts: Vec<_> = id.split(':').collect();
    let valid_part = |part: &str| {
        !part.is_empty()
            && part.len() <= 64
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    };
    matches!(parts.len(), 2 | 3)
        && parts[0].len() <= 128
        && parts[0].contains('.')
        && parts[0].split('.').all(|part| {
            part.starts_with(|c: char| c.is_ascii_lowercase())
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
        && valid_part(parts[1])
        && parts[1].starts_with(|c: char| c.is_ascii_alphanumeric())
        && (parts.len() == 2 || valid_part(parts[2]))
}

fn read_command_preferences(
    value: Option<&Value>,
    issues: &mut Vec<SettingsIssue>,
) -> BTreeMap<String, CommandPreference> {
    let parsed = value.cloned().and_then(|value| {
        serde_json::from_value::<BTreeMap<String, CommandPreference>>(value).ok()
    });
    if let Some(parsed) =
        parsed.filter(|prefs| prefs.len() <= 4096 && prefs.keys().all(|id| is_plugin_command(id)))
    {
        return parsed;
    }
    issues.push(issue(
        "commandPreferences",
        "指令偏好须使用有效插件指令 ID 和 enabled 布尔值，最多 4096 项",
    ));
    BTreeMap::new()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PluginMarketSource {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub enabled: bool,
}

pub fn valid_relative_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path.contains(['\\', ':', '\0'])
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipboardHistorySettings {
    pub max_items: u64,
    pub retention_days: u64,
    pub max_file_bytes: u64,
    pub max_total_file_bytes: u64,
}

impl Default for ClipboardHistorySettings {
    fn default() -> Self {
        Self {
            max_items: 1000,
            retention_days: 30,
            max_file_bytes: 100 * 1024 * 1024,
            max_total_file_bytes: 1024 * 1024 * 1024,
        }
    }
}

fn read_clipboard_history(
    value: Option<&Value>,
    issues: &mut Vec<SettingsIssue>,
) -> ClipboardHistorySettings {
    if let Some(settings) = value
        .cloned()
        .and_then(|value| serde_json::from_value::<ClipboardHistorySettings>(value).ok())
        .filter(|settings| {
            (1..=10000).contains(&settings.max_items)
                && (1..=3650).contains(&settings.retention_days)
                && (1..=128 * 1024 * 1024).contains(&settings.max_file_bytes)
                && (1..=8 * 1024 * 1024 * 1024).contains(&settings.max_total_file_bytes)
                && settings.max_file_bytes <= settings.max_total_file_bytes
        })
    {
        return settings;
    }
    issues.push(issue("clipboardHistory", "历史数量须为 1–10000、期限 1–3650 天，单文件最多 128 MiB、总量最多 8 GiB，单文件不得超过总量"));
    ClipboardHistorySettings::default()
}

fn read_plugin_sources(
    value: Option<&Value>,
    issues: &mut Vec<SettingsIssue>,
) -> Vec<PluginMarketSource> {
    let parsed = value
        .cloned()
        .and_then(|value| serde_json::from_value::<Vec<PluginMarketSource>>(value).ok());
    let mut ids = std::collections::BTreeSet::new();
    let mut locations = std::collections::BTreeSet::new();
    let valid_location = |location: &str| {
        if location.encode_utf16().count() > 2048 || location.chars().any(|c| (c as u32) < 32) {
            return false;
        }
        if location == OFFICIAL_SOURCE_URL {
            return true;
        }
        let bytes = location.as_bytes();
        let absolute = location.starts_with('/')
            || location.starts_with("\\\\")
            || (bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && matches!(bytes[2], b'/' | b'\\'));
        absolute
            || tauri::Url::parse(location).is_ok_and(|url| {
                matches!(url.scheme(), "http" | "https" | "file")
                    && url.username().is_empty()
                    && url.password().is_none()
            })
    };
    if let Some(parsed) = parsed.filter(|sources| {
        sources.len() <= 16
            && value.and_then(Value::as_array).is_some_and(|items| {
                items.iter().all(|item| {
                    item.get("reference").is_none_or(Value::is_string)
                        && item.get("path").is_none_or(Value::is_string)
                })
            })
            && sources.iter().all(|source| {
                !source.id.is_empty()
                    && source.id.len() <= 64
                    && source.id.as_bytes()[0].is_ascii_alphanumeric()
                    && source
                        .id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                    && ids.insert(source.id.clone())
                    && !source.name.trim().is_empty()
                    && source.name.encode_utf16().count() <= 128
                    && matches!(source.kind.as_str(), "index" | "directory" | "git")
                    && valid_location(&source.url)
                    && locations.insert(format!(
                        "{}\n{}\n{}",
                        source.url,
                        source.reference.as_deref().unwrap_or(""),
                        source.path.as_deref().unwrap_or("")
                    ))
                    && source.reference.as_ref().is_none_or(|reference| {
                        source.kind == "git"
                            && !reference.is_empty()
                            && reference.len() <= 256
                            && reference.as_bytes()[0].is_ascii_alphanumeric()
                            && reference.bytes().all(|c| {
                                c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'/' | b'-')
                            })
                            && !reference.contains("..")
                    })
                    && source
                        .path
                        .as_ref()
                        .is_none_or(|path| source.kind == "git" && valid_relative_path(path))
            })
    }) {
        return parsed;
    }
    issues.push(issue("pluginSources", "市场源最多 16 个，ID 唯一，URL、分支与路径组合唯一；填写名称、类型和无内嵌凭据的 URL 或绝对路径，reference 与 path 仅用于 Git 来源"));
    Vec::new()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub theme: String,
    pub language: String,
    pub hotkey: String,
    pub blur_policy: String,
    pub blur_delay_ms: i64,
    pub auto_paste_seconds: i64,
    pub clear_query_after_launch: bool,
    pub space_to_open: bool,
    pub clear_search_idle: String,
    pub return_to_search: String,
    pub return_to_search_after_execute: bool,
    pub plugin_escape_behavior: String,
    pub plugin_session_idle_minutes: i64,
    pub plugin_preferences: BTreeMap<String, PluginPreference>,
    pub plugin_sources: Vec<PluginMarketSource>,
    pub official_market_seeded: bool,
    pub clipboard_history: ClipboardHistorySettings,
    pub show_hotkey_hint: bool,
    pub show_result_path: bool,
    pub show_host_commands: bool,
    pub show_recent: bool,
    pub display_mode: String,
    pub log_level: String,
    pub file_search_enabled: bool,
    pub file_search_directories: Vec<String>,
    pub quick_actions: Vec<QuickAction>,
    pub command_preferences: BTreeMap<String, CommandPreference>,
    pub max_results: i64,
    pub animations_enabled: bool,
    pub placeholder: String,
    pub window_position: String,
    pub window_top: i64,
    pub autostart: bool,
    pub always_on_top: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            language: "zh-CN".into(),
            hotkey: DEFAULT_HOTKEY.into(),
            blur_policy: "always".into(),
            blur_delay_ms: 200,
            auto_paste_seconds: 3,
            clear_query_after_launch: true,
            space_to_open: false,
            clear_search_idle: "3m".into(),
            return_to_search: "3m".into(),
            return_to_search_after_execute: true,
            plugin_escape_behavior: "returnToSearch".into(),
            plugin_session_idle_minutes: 10,
            plugin_preferences: BTreeMap::new(),
            plugin_sources: Vec::new(),
            official_market_seeded: false,
            clipboard_history: ClipboardHistorySettings::default(),
            show_hotkey_hint: false,
            show_result_path: true,
            show_host_commands: true,
            show_recent: true,
            display_mode: "aggregate".into(),
            log_level: "info".into(),
            file_search_enabled: true,
            file_search_directories: Vec::new(),
            quick_actions: vec![QuickAction {
                id: "open-settings".into(),
                accelerator: "Ctrl+Shift+S".into(),
                kind: "settings".into(),
                command_id: None,
                query: None,
                target: None,
                title: None,
                enabled: true,
            }],
            command_preferences: BTreeMap::new(),
            max_results: 20,
            animations_enabled: true,
            placeholder: String::new(),
            window_position: "cursor".into(),
            window_top: 120,
            autostart: true,
            always_on_top: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsDiagnostic {
    pub level: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyStatus {
    pub accelerator: String,
    pub registered: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSnapshot {
    pub value: Settings,
    pub revision: u64,
    pub diagnostics: Vec<SettingsDiagnostic>,
    pub hotkey: HotkeyStatus,
}

pub struct SettingsState {
    pub value: Settings,
    pub revision: u64,
    pub diagnostics: Vec<SettingsDiagnostic>,
    pub file: PathBuf,
}

#[derive(Debug)]
struct SettingsIssue {
    field: &'static str,
    message: String,
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn issue(field: &'static str, message: impl Into<String>) -> SettingsIssue {
    SettingsIssue {
        field,
        message: message.into(),
    }
}

fn read_enum(
    value: Option<&Value>,
    allowed: &[&str],
    field: &'static str,
    fallback: &str,
    issues: &mut Vec<SettingsIssue>,
) -> String {
    if let Some(candidate) = value.and_then(Value::as_str)
        && allowed.contains(&candidate)
    {
        return candidate.to_string();
    }
    issues.push(issue(field, format!("必须是 {} 之一", allowed.join(" / "))));
    fallback.to_string()
}

fn read_bool(
    value: Option<&Value>,
    field: &'static str,
    fallback: bool,
    issues: &mut Vec<SettingsIssue>,
) -> bool {
    if let Some(candidate) = value.and_then(Value::as_bool) {
        return candidate;
    }
    issues.push(issue(field, "必须是布尔值"));
    fallback
}

fn read_integer(
    value: Option<&Value>,
    field: &'static str,
    min: i64,
    max: i64,
    fallback: i64,
    issues: &mut Vec<SettingsIssue>,
) -> i64 {
    if let Some(candidate) = value.and_then(Value::as_i64)
        && candidate >= min
        && candidate <= max
    {
        return candidate;
    }
    issues.push(issue(field, format!("必须是 {min} 到 {max} 之间的整数")));
    fallback
}

fn read_choice_integer(
    value: Option<&Value>,
    allowed: &[i64],
    field: &'static str,
    fallback: i64,
    issues: &mut Vec<SettingsIssue>,
) -> i64 {
    if let Some(candidate) = value.and_then(Value::as_i64)
        && allowed.contains(&candidate)
    {
        return candidate;
    }
    let choices = allowed
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(" / ");
    issues.push(issue(field, format!("必须是 {choices} 之一")));
    fallback
}

fn read_text(
    value: Option<&Value>,
    field: &'static str,
    max_length: usize,
    fallback: &str,
    issues: &mut Vec<SettingsIssue>,
) -> String {
    if let Some(candidate) = value.and_then(Value::as_str)
        && candidate.chars().count() <= max_length
    {
        return candidate.to_string();
    }
    issues.push(issue(
        field,
        format!("必须是长度不超过 {max_length} 的字符串"),
    ));
    fallback.to_string()
}

fn read_string_list(
    value: Option<&Value>,
    field: &'static str,
    max_items: usize,
    issues: &mut Vec<SettingsIssue>,
) -> Vec<String> {
    let Some(items) = value.and_then(Value::as_array) else {
        issues.push(issue(field, "必须是字符串数组"));
        return Vec::new();
    };
    if items.len() > max_items {
        issues.push(issue(field, format!("最多 {max_items} 个路径")));
    }
    let mut unique = Vec::new();
    for item in items.iter().take(max_items) {
        let Some(text) = item.as_str().map(str::trim).filter(|text| !text.is_empty()) else {
            issues.push(issue(field, "路径必须是非空字符串"));
            continue;
        };
        if !unique.iter().any(|existing: &String| existing == text) {
            unique.push(text.to_string());
        }
    }
    unique
}

/// 统一修饰键别名，避免 "Ctrl+Space" 与 "Control+Space" 绕过冲突检查。
pub fn canonical_accelerator(value: &str) -> String {
    value
        .split('+')
        .map(|part| match part.trim().to_ascii_lowercase().as_str() {
            "control" => "ctrl".to_string(),
            "meta" | "cmd" | "command" => "super".to_string(),
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn read_quick_actions(
    value: Option<&Value>,
    hotkey: &str,
    issues: &mut Vec<SettingsIssue>,
) -> Vec<QuickAction> {
    let Some(items) = value.and_then(Value::as_array) else {
        issues.push(issue("quickActions", "必须是数组"));
        return Vec::new();
    };
    if items.len() > 12 {
        issues.push(issue("quickActions", "最多 12 个快捷动作"));
    }
    let mut actions: Vec<QuickAction> = Vec::new();
    let mut seen = vec![canonical_accelerator(hotkey)];
    let mut ids: Vec<String> = Vec::new();
    for (index, item) in items.iter().take(12).enumerate() {
        let Some(object) = item.as_object() else {
            issues.push(issue("quickActions", "动作必须是对象"));
            continue;
        };
        let kind = object.get("kind").and_then(Value::as_str).unwrap_or("");
        if ![
            "show",
            "settings",
            "command",
            "toggle-display",
            "search",
            "app",
            "file",
            "directory",
        ]
        .contains(&kind)
        {
            issues.push(issue("quickActions", "未知的动作类型"));
            continue;
        }
        let accelerator = object
            .get("accelerator")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if !is_valid_hotkey(&accelerator) {
            issues.push(issue("quickActions", "快捷键必须包含修饰键"));
            continue;
        }
        let command_id = object
            .get("commandId")
            .and_then(Value::as_str)
            .map(str::to_string);
        if kind == "command" {
            let valid = command_id
                .as_deref()
                .is_some_and(|id| is_host_command(id) || is_plugin_command(id));
            if !valid {
                issues.push(issue("quickActions", "命令目标无效"));
                continue;
            }
        }
        let query = object.get("query").and_then(Value::as_str);
        if kind == "search" && query.map(|text| text.trim().is_empty()).unwrap_or(true) {
            issues.push(issue("quickActions", "搜索内容不能为空"));
            continue;
        }
        let target = object
            .get("target")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if matches!(kind, "app" | "file" | "directory") && target.is_none() {
            issues.push(issue("quickActions", "目标不能为空"));
            continue;
        }
        let title = object
            .get("title")
            .and_then(Value::as_str)
            .map(|value| value.chars().take(200).collect());
        let enabled = object
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if enabled {
            let normalized = canonical_accelerator(&accelerator);
            if seen.contains(&normalized) {
                issues.push(issue("quickActions", "快捷键与已有绑定冲突"));
                continue;
            }
            seen.push(normalized);
        }
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("qa-{index}"));
        if ids.contains(&id) {
            issues.push(issue("quickActions", "动作 id 必须唯一"));
            continue;
        }
        ids.push(id.clone());
        actions.push(QuickAction {
            id,
            accelerator,
            kind: kind.to_string(),
            command_id,
            query: query.map(|text| text.chars().take(200).collect()),
            target,
            title,
            enabled,
        });
    }
    actions
}

pub fn is_valid_hotkey(value: &str) -> bool {
    let parts: Vec<&str> = value
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() < 2 {
        return false;
    }
    let split = parts.len() - 1;
    let (modifiers, keys) = parts.split_at(split);
    !keys[0].is_empty()
        && modifiers.iter().all(|part| {
            matches!(
                part.to_ascii_lowercase().as_str(),
                "alt" | "ctrl" | "control" | "shift" | "super" | "meta" | "cmd"
            )
        })
}

/// 校验并归一化设置；加载与保存共用同一组规则。
fn normalize(value: &Value) -> (Settings, Vec<SettingsIssue>) {
    let defaults = Settings::default();
    let mut issues = Vec::new();
    let Some(object) = value.as_object() else {
        issues.push(issue("$", "设置必须是对象"));
        return (defaults, issues);
    };

    let hotkey = read_text(
        object.get("hotkey"),
        "hotkey",
        48,
        &defaults.hotkey,
        &mut issues,
    );
    let quick_actions = read_quick_actions(object.get("quickActions"), &hotkey, &mut issues);

    let settings = Settings {
        plugin_preferences: read_plugin_preferences(object.get("pluginPreferences"), &mut issues),
        plugin_sources: read_plugin_sources(object.get("pluginSources"), &mut issues),
        official_market_seeded: read_bool(
            object.get("officialMarketSeeded"),
            "officialMarketSeeded",
            false,
            &mut issues,
        ),
        clipboard_history: read_clipboard_history(object.get("clipboardHistory"), &mut issues),
        return_to_search_after_execute: read_bool(
            object.get("returnToSearchAfterExecute"),
            "returnToSearchAfterExecute",
            true,
            &mut issues,
        ),
        plugin_escape_behavior: read_enum(
            object.get("pluginEscapeBehavior"),
            &["returnToSearch", "hide"],
            "pluginEscapeBehavior",
            "returnToSearch",
            &mut issues,
        ),
        command_preferences: read_command_preferences(
            object.get("commandPreferences"),
            &mut issues,
        ),
        theme: read_enum(
            object.get("theme"),
            &["system", "light", "dark"],
            "theme",
            &defaults.theme,
            &mut issues,
        ),
        language: read_enum(
            object.get("language"),
            &["zh-CN", "en-US"],
            "language",
            &defaults.language,
            &mut issues,
        ),
        hotkey,
        blur_policy: read_enum(
            object.get("blurPolicy"),
            &["always", "never", "delay"],
            "blurPolicy",
            &defaults.blur_policy,
            &mut issues,
        ),
        blur_delay_ms: read_integer(
            object.get("blurDelayMs"),
            "blurDelayMs",
            100,
            2000,
            defaults.blur_delay_ms,
            &mut issues,
        ),
        clear_query_after_launch: read_bool(
            object.get("clearQueryAfterLaunch"),
            "clearQueryAfterLaunch",
            defaults.clear_query_after_launch,
            &mut issues,
        ),
        space_to_open: read_bool(
            object.get("spaceToOpen"),
            "spaceToOpen",
            defaults.space_to_open,
            &mut issues,
        ),
        auto_paste_seconds: read_choice_integer(
            object.get("autoPasteSeconds"),
            &[0, 1, 3, 5, 10],
            "autoPasteSeconds",
            defaults.auto_paste_seconds,
            &mut issues,
        ),
        clear_search_idle: read_enum(
            object.get("clearSearchIdle"),
            &[
                "onShow",
                "immediate",
                "1m",
                "2m",
                "3m",
                "5m",
                "10m",
                "never",
            ],
            "clearSearchIdle",
            &defaults.clear_search_idle,
            &mut issues,
        ),
        return_to_search: read_enum(
            object.get("returnToSearch"),
            &["immediate", "30s", "1m", "3m", "5m", "10m", "never"],
            "returnToSearch",
            &defaults.return_to_search,
            &mut issues,
        ),
        show_hotkey_hint: read_bool(
            object.get("showHotkeyHint"),
            "showHotkeyHint",
            defaults.show_hotkey_hint,
            &mut issues,
        ),
        plugin_session_idle_minutes: read_integer(
            object.get("pluginSessionIdleMinutes"),
            "pluginSessionIdleMinutes",
            0,
            1440,
            defaults.plugin_session_idle_minutes,
            &mut issues,
        ),
        show_result_path: read_bool(
            object.get("showResultPath"),
            "showResultPath",
            defaults.show_result_path,
            &mut issues,
        ),
        show_host_commands: read_bool(
            object.get("showHostCommands"),
            "showHostCommands",
            defaults.show_host_commands,
            &mut issues,
        ),
        show_recent: read_bool(
            object.get("showRecent"),
            "showRecent",
            defaults.show_recent,
            &mut issues,
        ),
        display_mode: read_enum(
            object.get("displayMode"),
            &["list", "aggregate"],
            "displayMode",
            &defaults.display_mode,
            &mut issues,
        ),
        log_level: read_enum(
            object.get("logLevel"),
            &["error", "warn", "info", "debug"],
            "logLevel",
            &defaults.log_level,
            &mut issues,
        ),
        file_search_enabled: read_bool(
            object.get("fileSearchEnabled"),
            "fileSearchEnabled",
            defaults.file_search_enabled,
            &mut issues,
        ),
        file_search_directories: read_string_list(
            object.get("fileSearchDirectories"),
            "fileSearchDirectories",
            8,
            &mut issues,
        ),
        quick_actions,
        max_results: read_integer(
            object.get("maxResults"),
            "maxResults",
            1,
            100,
            defaults.max_results,
            &mut issues,
        ),
        animations_enabled: read_bool(
            object.get("animationsEnabled"),
            "animationsEnabled",
            defaults.animations_enabled,
            &mut issues,
        ),
        placeholder: read_text(
            object.get("placeholder"),
            "placeholder",
            80,
            &defaults.placeholder,
            &mut issues,
        ),
        window_position: read_enum(
            object.get("windowPosition"),
            &["cursor", "primary", "lastActive", "remember"],
            "windowPosition",
            &defaults.window_position,
            &mut issues,
        ),
        window_top: read_integer(
            object.get("windowTop"),
            "windowTop",
            0,
            2000,
            defaults.window_top,
            &mut issues,
        ),
        always_on_top: read_bool(
            object.get("alwaysOnTop"),
            "alwaysOnTop",
            defaults.always_on_top,
            &mut issues,
        ),
        autostart: read_bool(
            object.get("autostart"),
            "autostart",
            defaults.autostart,
            &mut issues,
        ),
    };

    if !is_valid_hotkey(&settings.hotkey) {
        issues.push(issue("hotkey", "快捷键必须包含修饰键，例如 Alt+Space"));
    }
    (settings, issues)
}

/// 读取旧文件时先补齐新增字段，避免把“尚未存在”误报为非法值。
fn merge_defaults(value: &Value) -> Value {
    let mut merged = serde_json::to_value(Settings::default()).unwrap_or_else(|_| json!({}));
    if let (Some(target), Some(source)) = (merged.as_object_mut(), value.as_object()) {
        for (key, item) in source {
            target.insert(key.clone(), item.clone());
        }
    }
    merged
}

fn config_path() -> HostResult<PathBuf> {
    let dir = crate::paths::config_dir();
    crate::paths::ensure(&dir)
        .map_err(|error| HostError::io(SETTINGS_IO, "无法创建配置目录", error))?;
    Ok(dir.join("settings.json"))
}

fn backup(path: &Path) -> Option<PathBuf> {
    let name = format!("settings.json.bak-{}", now_millis());
    let target = path.with_file_name(name);
    fs::copy(path, &target).ok().map(|_| target)
}

fn read_value(path: &Path) -> HostResult<Option<(Value, u64, Option<SettingsDiagnostic>)>> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(HostError::io(SETTINGS_IO, "无法读取设置文件", error));
        }
    };
    let parsed: Value = match serde_json::from_str(
        raw.as_str()
            .strip_prefix('\u{feff}')
            .unwrap_or(raw.as_str()),
    ) {
        Ok(parsed) => parsed,
        Err(error) => {
            let backup_detail = backup(path)
                .map(|path| format!("已备份到 {}", path.display()))
                .unwrap_or_else(|| "无法创建备份".into());
            return Ok(Some((
                json!({}),
                0,
                Some(SettingsDiagnostic {
                    level: "error".into(),
                    code: "settings_corrupt".into(),
                    message: format!(
                        "设置 JSON 损坏，已使用默认值；{backup_detail}。原因：{error}"
                    ),
                }),
            )));
        }
    };

    let (revision, value) = match parsed.get("values").or_else(|| parsed.get("value")) {
        Some(value) => (
            parsed.get("revision").and_then(Value::as_u64).unwrap_or(0),
            value.clone(),
        ),
        None => (0, parsed),
    };
    Ok(Some((value, revision, None)))
}

pub fn load(_app: &AppHandle) -> HostResult<SettingsState> {
    let file = config_path()?;
    let recovery = crate::config_write::recover(
        file.parent().unwrap(),
        crate::config_write::Item::Settings,
        |value| checked_recovery_document(value).map(|_| ()),
    );
    let loaded = read_value(&file)?;
    let loaded = if recovery.is_err() {
        let target_revision = crate::config_write::pending(
            file.parent().unwrap(),
            crate::config_write::Item::Settings,
        )
        .ok()
        .flatten()
        .and_then(|value| value["revision"].as_u64());
        // 替换后的文件尚未确认，不能在启动时把它发布为已保存；更旧文件仍可作为最后有效快照。
        loaded.filter(|(_, revision, _)| target_revision.is_some_and(|target| *revision < target))
    } else {
        loaded
    };
    let mut state = match loaded {
        None => Ok(SettingsState {
            value: Settings::default(),
            revision: 0,
            diagnostics: vec![],
            file,
        }),
        Some((value, revision, parse_diagnostic)) => {
            let (settings, issues) = normalize(&merge_defaults(&value));
            let mut diagnostics = Vec::new();
            if let Some(diagnostic) = parse_diagnostic {
                diagnostics.push(diagnostic);
            }
            for issue in issues {
                diagnostics.push(SettingsDiagnostic {
                    level: "warning".into(),
                    code: format!("settings_field:{}", issue.field),
                    message: format!("{}：{}", issue.field, issue.message),
                });
            }
            Ok(SettingsState {
                value: settings,
                revision,
                diagnostics,
                file,
            })
        }
    }?;
    if let Err(error) = recovery {
        state.diagnostics.push(SettingsDiagnostic {
            level: "error".into(),
            code: "settings_recovery".into(),
            message: error.message,
        });
    }
    Ok(state)
}

fn write_atomic(
    file: &Path,
    revision: u64,
    value: &Settings,
    expected_revision: u64,
    external: Option<&Value>,
) -> HostResult<()> {
    let envelope =
        json!({ "schemaVersion": SETTINGS_VERSION, "revision": revision, "values": value });
    let root = file.parent().unwrap();
    crate::config_write::update_settings(root, |current| {
        if external.is_some_and(|expected| current.as_ref() != Some(expected))
            || (external.is_none()
                && current
                    .as_ref()
                    .and_then(|document| document["revision"].as_u64())
                    .unwrap_or(0)
                    != expected_revision)
        {
            return Err(HostError::new(
                SETTINGS_CONFLICT,
                "设置文件在保存期间改变，请重新读取后重试",
            ));
        }
        Ok(Some(envelope))
    })
    .map_err(|error| {
        HostError::new(
            if error.code == "CONFLICT" || error.code == SETTINGS_CONFLICT {
                SETTINGS_CONFLICT
            } else {
                SETTINGS_IO
            },
            error.message,
        )
    })
}

pub(crate) fn clear_plugin_preferences(root: &Path, plugin_id: &str) -> HostResult<()> {
    crate::config_write::recover(root, crate::config_write::Item::Settings, |value| {
        checked_recovery_document(value).map(|_| ())
    })?;
    crate::config_write::update_settings(root, |document| {
        let Some(document) = document else {
            return Ok(None);
        };
        if document["values"]["pluginPreferences"]
            .get(plugin_id)
            .is_none()
        {
            return Ok(None);
        }
        let (mut settings, revision) = checked_recovery_document(&document)?;
        if settings.plugin_preferences.remove(plugin_id).is_none() {
            return Ok(None);
        }
        let revision = revision
            .checked_add(1)
            .ok_or_else(|| HostError::new(SETTINGS_CONFLICT, "设置 revision 超出范围"))?;
        Ok(Some(
            json!({"schemaVersion": SETTINGS_VERSION, "revision": revision, "values": settings}),
        ))
    })
}

fn recovery_values(value: &Value) -> Value {
    let mut values = merge_defaults(value);
    if let Some(preferences) = values
        .get_mut("pluginPreferences")
        .and_then(Value::as_object_mut)
    {
        for preference in preferences.values_mut() {
            if let Some(preference) = preference.as_object_mut() {
                // 旧版开关已停用，读取时忽略且不再回写。
                preference.remove("terminateOnBackground");
            }
        }
    }
    values
}

pub(crate) fn checked_document(value: &Value) -> HostResult<(Settings, u64)> {
    if value.as_object().is_none_or(|fields| fields.len() != 3)
        || value["schemaVersion"] != SETTINGS_VERSION
    {
        return Err(HostError::new(
            SETTINGS_INVALID,
            "待恢复设置版本或文档字段无效",
        ));
    }
    let revision = value["revision"]
        .as_u64()
        .ok_or_else(|| HostError::new(SETTINGS_INVALID, "待恢复设置 revision 无效"))?;
    let values = recovery_values(&value["values"]);
    let settings = validated(&values)?;
    if serde_json::to_value(&settings)
        .map_err(|_| HostError::new(SETTINGS_INVALID, "待恢复设置无效"))?
        != values
    {
        return Err(HostError::new(
            SETTINGS_INVALID,
            "待恢复设置必须包含完整有效 values",
        ));
    }
    Ok((settings, revision))
}

pub(crate) fn checked_recovery_document(value: &Value) -> HostResult<(Settings, u64)> {
    checked_document(value)
}

// 手动编辑不创建备份或修改文件；无效文档由监听服务保留并报告。
pub(crate) fn read_external(file: &Path) -> HostResult<Option<Value>> {
    let handle = match fs::File::open(file) {
        Ok(handle) => handle,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(HostError::new(SETTINGS_IO, "无法读取手动编辑的设置文件")),
    };
    let mut bytes = Vec::new();
    handle
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| HostError::new(SETTINGS_IO, "无法读取手动编辑的设置文件"))?;
    if bytes.len() > 1024 * 1024 {
        return Err(HostError::new(SETTINGS_INVALID, "设置文件超过 1 MiB"));
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    serde_json::from_slice(bytes)
        .map(Some)
        .map_err(|_| HostError::new(SETTINGS_INVALID, "手动编辑的设置 JSON 无效"))
}

pub(crate) fn recover(state: &mut SettingsState, expected: &Value) -> HostResult<()> {
    let recovered = crate::config_write::recover(
        state.file.parent().unwrap(),
        crate::config_write::Item::Settings,
        |value| {
            checked_recovery_document(value)?;
            if value != expected {
                return Err(HostError::new(SETTINGS_CONFLICT, "待恢复设置已改变"));
            }
            Ok(())
        },
    )?
    .ok_or_else(|| HostError::new(SETTINGS_CONFLICT, "待恢复设置已改变"))?;
    let (value, revision) = checked_recovery_document(&recovered)?;
    state.value = value;
    state.revision = revision;
    state.diagnostics.clear();
    Ok(())
}

/// 严格校验单个值，供保存前决定副作用；不写盘。
pub fn validated(value: &Value) -> HostResult<Settings> {
    let (settings, issues) = normalize(value);
    if issues.is_empty() {
        return Ok(settings);
    }
    let detail = issues
        .iter()
        .map(|issue| format!("{}：{}", issue.field, issue.message))
        .collect::<Vec<_>>()
        .join("；");
    Err(HostError::with_detail(
        SETTINGS_INVALID,
        "设置校验失败",
        detail,
    ))
}

/// 严格校验后原子写入；调用方负责 hotkey/autostart 副作用及失败回滚。
pub fn persist(state: &mut SettingsState, value: &Value, expected_revision: u64) -> HostResult<()> {
    persist_inner(state, value, expected_revision, None)
}

pub(crate) fn persist_external(
    state: &mut SettingsState,
    document: &Value,
    expected_revision: u64,
) -> HostResult<()> {
    checked_document(document)?;
    persist_inner(
        state,
        &document["values"],
        expected_revision,
        Some(document),
    )
}

fn persist_inner(
    state: &mut SettingsState,
    value: &Value,
    expected_revision: u64,
    external: Option<&Value>,
) -> HostResult<()> {
    crate::config_write::ensure_clear(
        state.file.parent().unwrap(),
        crate::config_write::Item::Settings,
    )
    .map_err(|error| HostError::new(SETTINGS_CONFLICT, error.message))?;
    if state.revision != expected_revision {
        return Err(HostError::with_detail(
            SETTINGS_CONFLICT,
            "设置已在其他窗口更新，请重新读取后再保存",
            format!("当前 revision 为 {}", state.revision),
        ));
    }
    let (settings, issues) = normalize(value);
    if !issues.is_empty() {
        let detail = issues
            .iter()
            .map(|issue| format!("{}：{}", issue.field, issue.message))
            .collect::<Vec<_>>()
            .join("；");
        return Err(HostError::with_detail(
            SETTINGS_INVALID,
            "设置校验失败",
            detail,
        ));
    }
    let base_revision = match external {
        Some(document) => {
            if read_external(&state.file)?.as_ref() != Some(document) {
                return Err(HostError::new(
                    SETTINGS_CONFLICT,
                    "设置文件在应用期间再次改变",
                ));
            }
            state.revision.max(document["revision"].as_u64().unwrap())
        }
        None => state.revision,
    };
    let next_revision = base_revision
        .checked_add(1)
        .ok_or_else(|| HostError::new(SETTINGS_CONFLICT, "设置 revision 超出范围"))?;
    write_atomic(
        &state.file,
        next_revision,
        &settings,
        state.revision,
        external,
    )?;
    state.value = settings;
    state.revision = next_revision;
    state.diagnostics.clear();
    Ok(())
}

pub fn reset_value(value: &Settings, scope: &str) -> Settings {
    let defaults = Settings::default();
    match scope {
        "theme" => Settings {
            theme: defaults.theme,
            ..value.clone()
        },
        "language" => Settings {
            language: defaults.language,
            ..value.clone()
        },
        "hotkey" => Settings {
            hotkey: defaults.hotkey,
            ..value.clone()
        },
        "general" => Settings {
            hotkey: value.hotkey.clone(),
            quick_actions: value.quick_actions.clone(),
            plugin_preferences: value.plugin_preferences.clone(),
            plugin_sources: value.plugin_sources.clone(),
            official_market_seeded: value.official_market_seeded,
            command_preferences: value.command_preferences.clone(),
            ..defaults
        },
        _ => defaults,
    }
}

pub fn emit_changed(app: &AppHandle, snapshot: &SettingsSnapshot) {
    let _ = app.emit("settings:changed", snapshot);
}

pub fn snapshot(state: &SettingsState, hotkey: HotkeyStatus) -> SettingsSnapshot {
    SettingsSnapshot {
        value: state.value.clone(),
        revision: state.revision,
        diagnostics: state.diagnostics.clone(),
        hotkey,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn market_sources_enforce_the_limit_and_preserve_all_valid_sources() {
        let mut value = serde_json::to_value(super::Settings::default()).unwrap();
        let sources: Vec<_> = (0..16)
            .map(|index| {
                serde_json::json!({
                    "id":format!("source-{index}"),"name":format!("来源 {index}"),"kind":"index",
                    "url":format!("https://example.com/{index}/index.json"),"enabled":true
                })
            })
            .collect();
        value["pluginSources"] = serde_json::json!(sources);
        assert_eq!(super::validated(&value).unwrap().plugin_sources.len(), 16);
        value["pluginSources"].as_array_mut().unwrap().push(serde_json::json!({
            "id":"extra","name":"额外","kind":"index","url":"https://example.com/extra","enabled":true
        }));
        assert_eq!(
            super::validated(&value).unwrap_err().code,
            crate::error::SETTINGS_INVALID
        );
    }

    #[test]
    fn market_sources_combine_repository_branch_and_path_for_uniqueness() {
        let mut value = serde_json::to_value(super::Settings::default()).unwrap();
        value["pluginSources"] = serde_json::json!([
            {"id":"a","name":"A","kind":"git","url":"https://example.com/repo.git","reference":"main","path":"plugins/a","enabled":true},
            {"id":"b","name":"B","kind":"git","url":"https://example.com/repo.git","reference":"main","path":"plugins/b","enabled":true}
        ]);
        let settings = super::validated(&value).unwrap();
        assert_eq!(settings.plugin_sources.len(), 2);
        assert_eq!(
            settings.plugin_sources[0].path.as_deref(),
            Some("plugins/a")
        );
        value["pluginSources"][1]["path"] = serde_json::json!("plugins/a");
        assert_eq!(
            super::validated(&value).unwrap_err().code,
            crate::error::SETTINGS_INVALID
        );
    }

    #[test]
    fn git_source_paths_must_stay_relative_and_inside_the_repository() {
        for path in [
            "../escape",
            "/absolute",
            "a\\b",
            "a//b",
            "./a",
            "a/./b",
            "a/../b",
        ] {
            let mut value = serde_json::to_value(super::Settings::default()).unwrap();
            value["pluginSources"] = serde_json::json!([
                {"id":"a","name":"A","kind":"git","url":"https://example.com/repo.git","path":path,"enabled":true}
            ]);
            assert!(
                super::validated(&value).is_err(),
                "{path} should be rejected"
            );
        }
        let mut value = serde_json::to_value(super::Settings::default()).unwrap();
        value["pluginSources"] = serde_json::json!([
            {"id":"a","name":"A","kind":"index","url":"https://example.com/index.json","path":"plugins/a","enabled":true}
        ]);
        assert!(super::validated(&value).is_err());
    }

    #[test]
    fn official_source_sentinel_is_valid_and_seeding_defaults_to_false() {
        let mut value = serde_json::to_value(super::Settings::default()).unwrap();
        assert_eq!(value["officialMarketSeeded"], serde_json::json!(false));
        value["pluginSources"] = serde_json::json!([
            {"id":super::OFFICIAL_SOURCE_ID,"name":"官方插件","kind":"directory","url":super::OFFICIAL_SOURCE_URL,"enabled":true}
        ]);
        assert_eq!(super::validated(&value).unwrap().plugin_sources.len(), 1);
        value["pluginSources"][0]["url"] = serde_json::json!("sol://other");
        assert!(super::validated(&value).is_err());
    }

    use super::*;
    #[test]
    fn host_commands_match_the_shared_contract() {
        let expected: Vec<String> = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/host-commands.json"
        ))
        .unwrap();
        let actual: Vec<&str> = HOST_COMMANDS
            .iter()
            .copied()
            .chain(
                crate::system_settings::ENTRIES
                    .iter()
                    .map(|entry| entry.id.as_str()),
            )
            .collect();
        assert_eq!(actual, expected);
    }

    fn defaults_value() -> Value {
        serde_json::to_value(Settings::default()).unwrap()
    }

    #[test]
    fn defaults_match_schema_rules() {
        let (settings, issues) = normalize(&defaults_value());
        assert!(issues.is_empty());
        assert_eq!(settings, Settings::default());
        assert_eq!(settings.hotkey, "Shift+Space");
        assert_eq!(settings.display_mode, "aggregate");
        assert_eq!(settings.clear_search_idle, "3m");
        assert_eq!(settings.return_to_search, "3m");
        assert!(settings.autostart);
        assert!(!settings.show_hotkey_hint);
        assert_eq!(settings.quick_actions.len(), 1);
        assert_eq!(settings.quick_actions[0].accelerator, "Ctrl+Shift+S");
        assert_eq!(settings.quick_actions[0].kind, "settings");
    }

    #[test]
    fn changed_defaults_do_not_overwrite_explicit_saved_preferences() {
        let value = json!({
            "hotkey": "Alt+Space", "displayMode": "list", "autostart": false,
            "showHotkeyHint": true, "clearSearchIdle": "onShow", "returnToSearch": "never",
            "quickActions": [],
        });
        let (settings, issues) = normalize(&merge_defaults(&value));
        assert!(issues.is_empty());
        assert_eq!(settings.hotkey, "Alt+Space");
        assert_eq!(settings.display_mode, "list");
        assert!(!settings.autostart);
        assert!(settings.show_hotkey_hint);
        assert_eq!(settings.clear_search_idle, "onShow");
        assert_eq!(settings.return_to_search, "never");
        assert!(settings.quick_actions.is_empty());
    }

    #[test]
    fn invalid_fields_are_reported() {
        let mut value = defaults_value();
        value["blurPolicy"] = json!("sometimes");
        value["blurDelayMs"] = json!(5);
        value["autoPasteSeconds"] = json!(2);
        let (_, issues) = normalize(&value);
        let fields: Vec<&str> = issues.iter().map(|issue| issue.field).collect();
        assert!(fields.contains(&"blurPolicy"));
        assert!(fields.contains(&"blurDelayMs"));
        assert!(fields.contains(&"autoPasteSeconds"));
    }

    #[test]
    fn shared_settings_contract() {
        let fixtures: Vec<Value> =
            serde_json::from_str(include_str!("../../../../tests/fixtures/settings.json")).unwrap();
        for fixture in fixtures {
            let (settings, issues) = normalize(&merge_defaults(&fixture["input"]));
            let actual = serde_json::to_value(settings).unwrap();
            for (field, expected) in fixture["expected"].as_object().unwrap() {
                assert_eq!(&actual[field], expected, "{}: {field}", fixture["name"]);
            }
            let mut actual_fields: Vec<&str> = issues.iter().map(|issue| issue.field).collect();
            let mut expected_fields: Vec<&str> = fixture["issues"]
                .as_array()
                .unwrap()
                .iter()
                .map(|field| field.as_str().unwrap())
                .collect();
            actual_fields.sort_unstable();
            expected_fields.sort_unstable();
            assert_eq!(actual_fields, expected_fields, "{}", fixture["name"]);
        }
    }

    #[test]
    fn missing_fields_fall_back_without_diagnostics() {
        let value = json!({ "theme": "dark" });
        let (settings, issues) = normalize(&merge_defaults(&value));
        assert!(issues.is_empty());
        assert_eq!(settings.theme, "dark");
        assert_eq!(
            settings.auto_paste_seconds,
            Settings::default().auto_paste_seconds
        );
    }

    #[test]
    fn legacy_terminate_switch_is_accepted_but_not_serialized() {
        let value = json!({"pluginPreferences":{"org.sol.test":{"terminateOnBackground":true,"autoDetach":false,"launchAtStartup":false,"sessionIdleMinutes":"inherit"}}});
        let (settings, issues) = normalize(&merge_defaults(&value));
        assert!(issues.is_empty());
        let serialized = serde_json::to_value(&settings).unwrap();
        assert_eq!(
            serialized["pluginPreferences"]["org.sol.test"]["autoDetach"],
            json!(false)
        );
        assert!(
            serialized["pluginPreferences"]["org.sol.test"]
                .get("terminateOnBackground")
                .is_none()
        );
    }

    #[test]
    fn invalid_hotkey_is_rejected() {
        let mut value = defaults_value();
        value["hotkey"] = json!("Space");
        let (_, issues) = normalize(&value);
        assert!(issues.iter().any(|issue| issue.field == "hotkey"));
    }

    #[test]
    fn quick_actions_reject_main_hotkey_and_duplicates() {
        let mut value = defaults_value();
        value["quickActions"] = json!([{
            "id": "a",
            "accelerator": DEFAULT_HOTKEY,
            "kind": "show",
            "commandId": null,
            "query": null,
            "enabled": true
        }]);
        let (_, issues) = normalize(&value);
        assert!(issues.iter().any(|issue| issue.field == "quickActions"));

        let mut value = defaults_value();
        value["quickActions"] = json!([
            {
                "id": "a",
                "accelerator": "Ctrl+Alt+1",
                "kind": "show",
                "commandId": null,
                "query": null,
                "enabled": true
            },
            {
                "id": "b",
                "accelerator": "Control+Alt+1",
                "kind": "settings",
                "commandId": null,
                "query": null,
                "enabled": true
            }
        ]);
        let (_, issues) = normalize(&value);
        assert!(issues.iter().any(|issue| issue.field == "quickActions"));
    }

    #[test]
    fn quick_action_targets_require_a_target() {
        let mut value = defaults_value();
        value["quickActions"] = json!([{
            "id": "a",
            "accelerator": "Ctrl+Alt+1",
            "kind": "app",
            "commandId": null,
            "query": null,
            "target": null,
            "title": "ZTools",
            "enabled": true
        }]);
        let (_, issues) = normalize(&value);
        assert!(issues.iter().any(|issue| issue.field == "quickActions"));

        value["quickActions"] = json!([{
            "id": "a",
            "accelerator": "Ctrl+Alt+1",
            "kind": "app",
            "commandId": null,
            "query": null,
            "target": "app-id",
            "title": "ZTools",
            "enabled": true
        }]);
        let (settings, issues) = normalize(&value);
        assert!(issues.is_empty());
        assert_eq!(settings.quick_actions[0].target.as_deref(), Some("app-id"));
    }

    #[test]
    fn quick_action_commands_must_be_whitelisted() {
        let mut value = defaults_value();
        value["quickActions"] = json!([{
            "id": "a",
            "accelerator": "Ctrl+Alt+2",
            "kind": "command",
            "commandId": "shell:rm -rf",
            "query": null,
            "enabled": true
        }]);
        let (_, issues) = normalize(&value);
        assert!(issues.iter().any(|issue| issue.field == "quickActions"));
    }

    #[test]
    fn new_fields_are_validated() {
        let mut value = defaults_value();
        value["displayMode"] = json!("grid");
        value["logLevel"] = json!("trace");
        let (_, issues) = normalize(&value);
        let fields: Vec<&str> = issues.iter().map(|issue| issue.field).collect();
        assert!(fields.contains(&"displayMode"));
        assert!(fields.contains(&"logLevel"));
    }

    #[test]
    fn retired_font_size_is_ignored_and_not_persisted() {
        let mut value = defaults_value();
        value["fontSize"] = json!(40);
        let (settings, issues) = normalize(&value);
        assert!(issues.is_empty());
        assert!(
            serde_json::to_value(settings)
                .unwrap()
                .get("fontSize")
                .is_none()
        );
    }

    #[test]
    fn retired_native_effect_is_ignored_and_not_persisted() {
        let mut value = defaults_value();
        value["nativeEffect"] = json!("acrylic");
        let (settings, issues) = normalize(&value);
        assert!(issues.is_empty());
        assert!(
            serde_json::to_value(settings)
                .unwrap()
                .get("nativeEffect")
                .is_none()
        );
    }

    #[test]
    fn recovery_accepts_legacy_terminate_on_background_and_missing_defaults() {
        let mut values = serde_json::to_value(Settings::default()).unwrap();
        values
            .as_object_mut()
            .unwrap()
            .remove("officialMarketSeeded");
        values["pluginPreferences"] = json!({
            "org.sol.test": {
                "terminateOnBackground": true,
                "autoDetach": false,
                "launchAtStartup": false,
                "sessionIdleMinutes": "inherit"
            }
        });
        let document = json!({
            "schemaVersion": SETTINGS_VERSION,
            "revision": 7,
            "values": values
        });
        let (settings, revision) = checked_document(&document).unwrap();
        assert_eq!(revision, 7);
        assert!(!settings.official_market_seeded);
        assert!(!settings.plugin_preferences["org.sol.test"].auto_detach);
    }

    #[test]
    fn general_reset_keeps_shortcut_and_plugin_configuration() {
        let custom_actions = vec![QuickAction {
            id: "custom".into(),
            accelerator: "Ctrl+Alt+8".into(),
            kind: "show".into(),
            command_id: None,
            query: None,
            target: None,
            title: None,
            enabled: true,
        }];
        let custom_preferences = BTreeMap::from([(
            "org.sol.test".into(),
            PluginPreference {
                terminate_on_background: false,
                auto_detach: true,
                launch_at_startup: true,
                session_idle_minutes: json!(5),
            },
        )]);
        let custom_sources = vec![PluginMarketSource {
            id: "custom-source".into(),
            name: "自定义来源".into(),
            kind: "index".into(),
            url: "https://example.com/index.json".into(),
            reference: None,
            path: None,
            enabled: true,
        }];
        let custom_commands = BTreeMap::from([(
            "org.sol.test:run".into(),
            CommandPreference { enabled: false },
        )]);
        let value = Settings {
            theme: "dark".into(),
            language: "en-US".into(),
            blur_policy: "never".into(),
            log_level: "debug".into(),
            hotkey: "Ctrl+Shift+Space".into(),
            quick_actions: custom_actions.clone(),
            plugin_preferences: custom_preferences.clone(),
            plugin_sources: custom_sources.clone(),
            official_market_seeded: true,
            command_preferences: custom_commands.clone(),
            ..Settings::default()
        };

        let reset = reset_value(&value, "general");
        assert_eq!(reset.theme, Settings::default().theme);
        assert_eq!(reset.language, Settings::default().language);
        assert_eq!(reset.blur_policy, Settings::default().blur_policy);
        assert_eq!(reset.log_level, Settings::default().log_level);
        assert_eq!(reset.hotkey, "Ctrl+Shift+Space");
        assert_eq!(reset.quick_actions, custom_actions);
        assert_eq!(reset.plugin_preferences, custom_preferences);
        assert_eq!(reset.plugin_sources, custom_sources);
        assert!(reset.official_market_seeded);
        assert_eq!(reset.command_preferences, custom_commands);
    }

    #[test]
    fn reset_scopes_keep_other_values() {
        let mut value = Settings {
            hotkey: "Ctrl+Shift+Space".into(),
            theme: "dark".into(),
            ..Settings::default()
        };
        let reset_theme = reset_value(&value, "theme");
        assert_eq!(reset_theme.theme, "system");
        assert_eq!(reset_theme.hotkey, "Ctrl+Shift+Space");

        value = reset_value(&value, "hotkey");
        assert_eq!(value.hotkey, DEFAULT_HOTKEY);
        assert_eq!(value.theme, "dark");
    }

    fn temp_state(label: &str) -> SettingsState {
        let dir = std::env::temp_dir().join(format!(
            "sol-settings-{}-{}-{label}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&dir).unwrap();
        SettingsState {
            value: Settings::default(),
            revision: 0,
            diagnostics: vec![],
            file: dir.join("settings.json"),
        }
    }

    fn cleanup(state: &SettingsState) {
        if let Some(dir) = state.file.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn bom_prefixed_file_is_parsed() {
        let state = temp_state("bom");
        let envelope = json!({ "revision": 7, "value": Settings::default() });
        fs::write(&state.file, format!("\u{feff}{envelope}")).unwrap();
        let (value, revision, diagnostic) = read_value(&state.file).unwrap().unwrap();
        assert_eq!(revision, 7);
        assert!(diagnostic.is_none());
        assert_eq!(value["theme"], "system");
        cleanup(&state);
    }

    #[test]
    fn persist_increments_revision_and_rejects_stale_write() {
        let mut state = temp_state("persist");
        let mut value = defaults_value();
        value["spaceToOpen"] = json!(true);
        persist(&mut state, &value, 0).unwrap();
        assert_eq!(state.revision, 1);

        let stored: Value =
            serde_json::from_str(&fs::read_to_string(&state.file).unwrap()).unwrap();
        assert_eq!(stored["revision"], 1);
        assert_eq!(stored["schemaVersion"], SETTINGS_VERSION);
        assert_eq!(stored["values"], value);
        assert!(stored.get("value").is_none());
        let (loaded, revision, diagnostic) = read_value(&state.file).unwrap().unwrap();
        assert_eq!(loaded, value);
        assert_eq!(revision, 1);
        assert!(diagnostic.is_none());

        let error = persist(&mut state, &value, 0).unwrap_err();
        assert_eq!(error.code, SETTINGS_CONFLICT);
        assert_eq!(state.revision, 1);
        cleanup(&state);
    }

    #[test]
    fn invalid_save_keeps_previous_file_and_revision() {
        let mut state = temp_state("invalid");
        let value = defaults_value();
        persist(&mut state, &value, 0).unwrap();
        let before = fs::read_to_string(&state.file).unwrap();

        let mut invalid = defaults_value();
        invalid["blurPolicy"] = json!("sometimes");
        let error = persist(&mut state, &invalid, 1).unwrap_err();
        assert_eq!(error.code, SETTINGS_INVALID);
        assert_eq!(state.revision, 1);
        assert_eq!(fs::read_to_string(&state.file).unwrap(), before);
        cleanup(&state);
    }

    #[test]
    fn external_edit_uses_monotonic_revision_and_rechecks_the_disk_document() {
        let mut state = temp_state("external");
        persist(&mut state, &defaults_value(), 0).unwrap();
        let candidate = json!({"schemaVersion":SETTINGS_VERSION,"revision":8,"values":Settings { theme:"dark".into(), ..Settings::default() }});
        fs::write(&state.file, format!("\u{feff}{candidate}")).unwrap();
        persist_external(&mut state, &candidate, 1).unwrap();
        assert_eq!(state.revision, 9);
        assert_eq!(state.value.theme, "dark");
        let mut next = candidate.clone();
        next["revision"] = json!(2);
        fs::write(&state.file, next.to_string()).unwrap();
        persist_external(&mut state, &next, 9).unwrap();
        assert_eq!(state.revision, 10);

        let bytes = fs::read(&state.file).unwrap();
        assert_eq!(
            persist_external(&mut state, &candidate, 10)
                .unwrap_err()
                .code,
            SETTINGS_CONFLICT
        );
        assert_eq!(fs::read(&state.file).unwrap(), bytes);
        assert!(
            crate::config_write::pending(
                state.file.parent().unwrap(),
                crate::config_write::Item::Settings
            )
            .unwrap()
            .is_none()
        );
        cleanup(&state);
    }

    #[test]
    fn invalid_external_edits_preserve_bytes_and_do_not_create_a_journal() {
        let mut state = temp_state("external-invalid");
        persist(&mut state, &defaults_value(), 0).unwrap();
        let valid =
            json!({"schemaVersion":SETTINGS_VERSION,"revision":1,"values":Settings::default()});
        let mut invalid = valid.clone();
        invalid["values"]["maxResults"] = json!(101);
        fs::write(&state.file, invalid.to_string()).unwrap();
        let bytes = fs::read(&state.file).unwrap();
        assert_eq!(
            persist_external(&mut state, &invalid, 1).unwrap_err().code,
            SETTINGS_INVALID
        );
        assert_eq!(fs::read(&state.file).unwrap(), bytes);
        assert_eq!(state.revision, 1);
        assert!(
            crate::config_write::pending(
                state.file.parent().unwrap(),
                crate::config_write::Item::Settings
            )
            .unwrap()
            .is_none()
        );
        for bytes in [b"{invalid".to_vec(), vec![b' '; 1024 * 1024 + 1]] {
            fs::write(&state.file, &bytes).unwrap();
            assert_eq!(
                read_external(&state.file).unwrap_err().code,
                SETTINGS_INVALID
            );
            assert_eq!(fs::read(&state.file).unwrap(), bytes);
        }
        cleanup(&state);
    }

    #[test]
    fn revision_overflow_does_not_create_a_journal_or_change_settings() {
        let mut state = temp_state("revision-overflow");
        state.revision = u64::MAX;
        assert_eq!(
            persist(&mut state, &defaults_value(), u64::MAX)
                .unwrap_err()
                .code,
            SETTINGS_CONFLICT
        );
        assert!(!state.file.exists());
        assert!(!state.file.with_file_name("sol.db").exists());
        assert_eq!(state.revision, u64::MAX);
        cleanup(&state);
    }

    #[test]
    fn corrupt_file_reports_diagnostic_and_creates_backup() {
        let state = temp_state("corrupt");
        fs::write(&state.file, "{not-valid-json").unwrap();

        let (value, revision, diagnostic) = read_value(&state.file).unwrap().unwrap();
        assert_eq!(value, json!({}));
        assert_eq!(revision, 0);
        let diagnostic = diagnostic.unwrap();
        assert_eq!(diagnostic.code, "settings_corrupt");

        let dir = state.file.parent().unwrap();
        let backed_up = fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("settings.json.bak-")
            });
        assert!(backed_up);
        cleanup(&state);
    }
}

pub mod manifest;
pub mod matcher;
pub mod runtime;
pub mod schema;
pub mod secrets;
pub mod settings;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager};
use walkdir::WalkDir;

use crate::error::{
    HostError, HostResult, PLUGIN_DISABLED, PLUGIN_INVALID, PLUGIN_IO, PLUGIN_NOT_FOUND,
};
use crate::state::AppState;
use crate::usage::{StoredPlugin, UsageStore};

use manifest::{AfterSuccess, KeywordType, MatchRule, PluginKeyword, ValidatedPlugin};
use settings::PluginSettingsDocument;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCommandInfo {
    pub id: String,
    pub plugin_id: String,
    pub code: String,
    pub name: String,
    #[serde(rename = "type")]
    pub plugin_type: String,
    pub presentation: String,
    pub detachable: bool,
    pub multiple: bool,
    pub keywords: Vec<PluginKeyword>,
    pub matches: Vec<MatchRule>,
    pub after_success: String,
    pub enabled: bool,
    pub role: Option<String>,
    pub variant_id: Option<String>,
    pub icon_url: Option<String>,
    pub entry_url: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingsDetails {
    pub revision: u64,
    pub schema: Value,
    pub defaults: Value,
    pub values: Value,
    pub secrets: Vec<String>,
    pub schema_version: u32,
    pub entry_url: Option<String>,
    pub fields: Vec<schema::FormField>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPluginInfo {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub plugin_type: String,
    pub version: String,
    pub description: Option<String>,
    pub icon_url: Option<String>,
    pub enabled: bool,
    pub installed_at: u64,
    pub source: Option<String>,
    pub permissions: Vec<String>,
    pub commands: Vec<PluginCommandInfo>,
    pub settings: PluginSettingsDetails,
    pub diagnostics: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSessionInfo {
    pub session_id: String,
    pub plugin_id: String,
    pub command_id: String,
    pub name: String,
    pub command_name: String,
    pub icon_url: Option<String>,
    pub presentation: String,
    pub detached: bool,
    pub detachable: bool,
    pub sub_input: Option<Value>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRunResult {
    pub command_id: String,
    pub plugin_id: String,
    #[serde(rename = "type")]
    pub plugin_type: String,
    pub invocation_id: String,
    pub session_id: String,
    pub after_success: String,
    pub duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reused: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginMatchHit {
    pub command_id: String,
    pub score: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRunRequest {
    pub command_id: String,
    #[serde(default)]
    pub query: String,
    pub input: Option<Value>,
    pub trigger: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInstallRequest {
    pub path: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginEnableRequest {
    pub plugin_id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginUninstallRequest {
    pub plugin_id: String,
    pub remove_data: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingsSaveRequest {
    pub plugin_id: String,
    pub values: Value,
    pub expected_revision: u64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingsResetRequest {
    pub plugin_id: String,
    pub expected_revision: u64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSecretRequest {
    pub plugin_id: String,
    pub field: String,
    pub value: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginMatchRequest {
    pub query: String,
    #[serde(default)]
    pub input_kinds: Vec<String>,
    #[serde(default)]
    pub has_input: bool,
    pub text: Option<String>,
    pub image: Option<matcher::ImageFacts>,
    #[serde(default)]
    pub files: Vec<matcher::FileFacts>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelBoundsRequest {
    pub session_id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub radius: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubInputRequest {
    pub session_id: String,
    pub value: String,
    pub event: String,
}

#[derive(Clone, Debug)]
pub struct ResolvedCommand {
    pub info: PluginCommandInfo,
    pub handler: Option<String>,
    pub entry: Option<PathBuf>,
    pub args_schema: Option<Value>,
    pub result_schema: Option<Value>,
    pub keywords: Vec<PluginKeyword>,
    pub matches: Vec<MatchRule>,
}

#[derive(Clone, Debug)]
pub struct InstalledPlugin {
    pub validated: ValidatedPlugin,
    pub enabled: bool,
    pub installed_at: u64,
    pub source_id: Option<String>,
    pub document: PluginSettingsDocument,
    pub diagnostics: Vec<String>,
    pub commands: Vec<ResolvedCommand>,
}

impl InstalledPlugin {
    pub fn id(&self) -> &str {
        &self.validated.manifest.id
    }

    pub fn command(&self, command_id: &str) -> Option<&ResolvedCommand> {
        self.commands
            .iter()
            .find(|command| command.info.id == command_id)
    }

    pub fn has_permission(&self, permission: &str) -> bool {
        self.validated
            .manifest
            .permissions
            .iter()
            .any(|declared| declared == permission)
    }

    pub fn icon_url(&self) -> Option<String> {
        self.validated
            .manifest
            .icon
            .as_deref()
            .map(|icon| manifest::plugin_asset_url(self.id(), &icon.replace('\\', "/")))
    }
}

pub struct PluginRegistry {
    pub installed: Mutex<HashMap<String, InstalledPlugin>>,
    pub sessions: Mutex<runtime::SessionStore>,
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self {
            installed: Mutex::new(HashMap::new()),
            sessions: Mutex::new(runtime::SessionStore::default()),
        }
    }
}

impl PluginRegistry {
    pub fn plugins(&self) -> Vec<InstalledPlugin> {
        let guard = self
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut plugins: Vec<InstalledPlugin> = guard.values().cloned().collect();
        plugins.sort_by(|left, right| {
            left.validated
                .manifest
                .name
                .cmp(&right.validated.manifest.name)
        });
        plugins
    }

    pub fn plugin(&self, plugin_id: &str) -> Option<InstalledPlugin> {
        self.installed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(plugin_id)
            .cloned()
    }

    pub fn find_command(&self, command_id: &str) -> Option<(InstalledPlugin, ResolvedCommand)> {
        let guard = self
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for plugin in guard.values() {
            if let Some(command) = plugin.command(command_id) {
                return Some((plugin.clone(), command.clone()));
            }
        }
        None
    }

    pub fn insert(&self, plugin: InstalledPlugin) {
        self.installed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(plugin.id().to_string(), plugin);
    }

    pub fn remove(&self, plugin_id: &str) -> Option<InstalledPlugin> {
        self.installed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(plugin_id)
    }
}

pub fn plugins_root() -> PathBuf {
    crate::paths::config_dir().join("plugins")
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn copy_package(source: &Path, target: &Path) -> Result<(), String> {
    let mut count = 0;
    let walker = WalkDir::new(source)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            let name = entry.file_name().to_string_lossy();
            entry.depth() == 0 || (name != "node_modules" && name != ".git")
        });
    for entry in walker {
        let entry = entry.map_err(|error| error.to_string())?;
        let relative = entry
            .path()
            .strip_prefix(source)
            .map_err(|error| error.to_string())?;
        if relative.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::RootDir
            )
        }) {
            return Err("插件包包含越界路径".into());
        }
        if entry.file_type().is_symlink() {
            return Err(format!("不允许符号链接：{}", entry.path().display()));
        }
        count += 1;
        if count > 5000 {
            return Err("插件包文件数量超过 5000".into());
        }
        let destination = target.join(relative);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&destination).map_err(|error| error.to_string())?;
        } else {
            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            std::fs::copy(entry.path(), &destination).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn load_from_record(record: &StoredPlugin) -> Result<InstalledPlugin, Vec<String>> {
    let dir = plugins_root().join(&record.id).join(&record.version);
    let validated = manifest::load(&dir, &Value::Object(Default::default()))?;
    let (document, mut diagnostics) = settings::load(&validated);
    let commands = resolve_commands(&validated, &document.values);
    diagnostics.extend(record_diagnostics(&validated, &commands));
    Ok(InstalledPlugin {
        validated,
        enabled: record.enabled,
        installed_at: record.installed_at,
        source_id: record.source_id.clone(),
        document,
        diagnostics,
        commands,
    })
}

fn record_diagnostics(plugin: &ValidatedPlugin, commands: &[ResolvedCommand]) -> Vec<String> {
    let mut diagnostics = Vec::new();
    if commands.is_empty() {
        diagnostics.push("插件没有可用的命令".into());
    }
    if plugin.manifest.settings_version == 0 {
        diagnostics.push("settingsVersion 无效".into());
    }
    diagnostics
}

pub fn load_all(app: &AppHandle) {
    let records = {
        let state = app.state::<AppState>();
        let guard = state
            .usage
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match guard.as_ref() {
            Some(store) => match store.plugins() {
                Ok(records) => records,
                Err(error) => {
                    log::warn!("读取插件注册失败：{error}");
                    Vec::new()
                }
            },
            None => Vec::new(),
        }
    };
    let state = app.state::<AppState>();
    for record in records {
        match load_from_record(&record) {
            Ok(plugin) => state.plugins.insert(plugin),
            Err(issues) => {
                log::warn!(
                    "插件 {} {} 加载失败：{}",
                    record.id,
                    record.version,
                    issues.join("；")
                );
            }
        }
    }
}

/// 插件名称自动成为每条指令的模糊关键词，输入插件名即可找到其指令。
fn plugin_named_keywords(
    plugin: &ValidatedPlugin,
    mut keywords: Vec<PluginKeyword>,
) -> Vec<PluginKeyword> {
    let name = plugin.manifest.name.trim();
    if !name.is_empty()
        && !keywords
            .iter()
            .any(|keyword| keyword.name.eq_ignore_ascii_case(name))
    {
        keywords.insert(
            0,
            PluginKeyword {
                name: name.to_string(),
                keyword_type: KeywordType::Fuzzy,
            },
        );
    }
    keywords
}

pub fn resolve_commands(plugin: &ValidatedPlugin, settings_values: &Value) -> Vec<ResolvedCommand> {
    let mut commands: Vec<ResolvedCommand> = plugin
        .commands
        .iter()
        .map(|command| {
            let keywords = plugin_named_keywords(plugin, command.keywords.clone());
            let mut info = command.info.clone();
            info.keywords = keywords.clone();
            ResolvedCommand {
                info,
                handler: command.handler.clone(),
                entry: command.entry.clone(),
                args_schema: command.args_schema.clone(),
                result_schema: command.result_schema.clone(),
                keywords,
                matches: command.matches.clone(),
            }
        })
        .collect();

    for template in &plugin.templates {
        let Some(items) = settings_values
            .get(&template.manifest.items_setting)
            .and_then(Value::as_array)
        else {
            continue;
        };
        for item in items {
            let Some(item_id) = item.get("id").and_then(Value::as_str) else {
                continue;
            };
            if !manifest::is_valid_code(item_id) {
                continue;
            }
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(item_id)
                .to_string();
            let mut keywords = template.keywords.clone();
            if let Some(entries) = item.get("keywords").and_then(Value::as_array) {
                for entry in entries {
                    if let Some(name) = entry.as_str() {
                        keywords.push(PluginKeyword {
                            name: name.to_string(),
                            keyword_type: KeywordType::Fuzzy,
                        });
                    } else if let Ok(keyword) =
                        serde_json::from_value::<PluginKeyword>(entry.clone())
                    {
                        keywords.push(keyword);
                    }
                }
            }
            let id = format!(
                "{}:{}:{item_id}",
                plugin.manifest.id, template.manifest.code
            );
            let presentation = if plugin.manifest.plugin_type == manifest::PluginType::Script {
                "script".to_string()
            } else {
                template
                    .manifest
                    .presentation
                    .unwrap_or(manifest::Presentation::Embedded)
                    .as_str()
                    .to_string()
            };
            let info = PluginCommandInfo {
                id,
                plugin_id: plugin.manifest.id.clone(),
                code: format!("{}:{item_id}", template.manifest.code),
                name,
                plugin_type: plugin.manifest.plugin_type.as_str().into(),
                presentation,
                detachable: plugin.manifest.plugin_type == manifest::PluginType::Ui
                    && template.manifest.detachable.unwrap_or(false)
                    && template
                        .manifest
                        .presentation
                        .unwrap_or(manifest::Presentation::Embedded)
                        == manifest::Presentation::Embedded,
                multiple: template.manifest.multiple.unwrap_or(false)
                    || template.manifest.instance == Some(manifest::InstanceMode::Multiple),
                keywords: keywords.clone(),
                matches: template.matches.clone(),
                after_success: template
                    .manifest
                    .after_success
                    .unwrap_or(AfterSuccess::Hide)
                    .as_str()
                    .into(),
                enabled: true,
                role: template.manifest.role.clone(),
                variant_id: Some(item_id.to_string()),
                icon_url: plugin
                    .manifest
                    .icon
                    .as_deref()
                    .map(|icon| manifest::plugin_asset_url(&plugin.manifest.id, icon)),
                entry_url: template.entry.as_ref().map(|entry| {
                    manifest::plugin_asset_url(
                        &plugin.manifest.id,
                        &entry
                            .strip_prefix(&plugin.dir)
                            .unwrap_or(entry)
                            .to_string_lossy()
                            .replace('\\', "/"),
                    )
                }),
            };
            commands.push(ResolvedCommand {
                info,
                handler: template.manifest.handler.clone(),
                entry: template.entry.clone(),
                args_schema: None,
                result_schema: None,
                keywords,
                matches: template.matches.clone(),
            });
        }
    }
    commands
}

fn settings_details(plugin: &InstalledPlugin) -> PluginSettingsDetails {
    PluginSettingsDetails {
        revision: plugin.document.revision,
        schema: plugin.validated.settings_schema.clone(),
        defaults: plugin.validated.settings_defaults.clone(),
        values: plugin.document.values.clone(),
        secrets: plugin.validated.secret_fields.clone(),
        schema_version: plugin.validated.manifest.settings_version,
        entry_url: plugin
            .validated
            .manifest
            .settings_entry
            .as_deref()
            .map(|entry| manifest::plugin_asset_url(plugin.id(), entry)),
        fields: schema::form_fields(&plugin.validated.settings_schema),
    }
}

fn effective_command(
    plugin: &InstalledPlugin,
    command: &ResolvedCommand,
    preferences: &HashMap<String, bool>,
) -> PluginCommandInfo {
    let mut info = command.info.clone();
    info.enabled = plugin.enabled && preferences.get(&info.id).copied().unwrap_or(true);
    info
}

fn preferences(app: &AppHandle) -> HashMap<String, bool> {
    let state = app.state::<AppState>();
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    settings
        .value
        .command_preferences
        .iter()
        .map(|(key, value)| (key.clone(), *value))
        .collect()
}

fn preferred_text_search(app: &AppHandle) -> Option<String> {
    let state = app.state::<AppState>();
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    settings.value.preferred_text_search_command_id.clone()
}

pub fn list(app: &AppHandle) -> Vec<InstalledPluginInfo> {
    let preferences = preferences(app);
    let registry = &app.state::<AppState>().plugins;
    registry
        .plugins()
        .into_iter()
        .map(|plugin| {
            let commands = if plugin.enabled {
                plugin
                    .commands
                    .iter()
                    .map(|command| effective_command(&plugin, command, &preferences))
                    .collect()
            } else {
                Vec::new()
            };
            InstalledPluginInfo {
                id: plugin.id().to_string(),
                name: plugin.validated.manifest.name.clone(),
                plugin_type: plugin.validated.manifest.plugin_type.as_str().into(),
                version: plugin.validated.manifest.version.clone(),
                description: plugin.validated.manifest.description.clone(),
                icon_url: plugin.icon_url(),
                enabled: plugin.enabled,
                installed_at: plugin.installed_at,
                source: plugin.source_id.clone(),
                permissions: plugin.validated.manifest.permissions.clone(),
                commands,
                settings: settings_details(&plugin),
                diagnostics: plugin.diagnostics.clone(),
            }
        })
        .collect()
}

pub fn match_commands(app: &AppHandle, request: &PluginMatchRequest) -> Vec<PluginMatchHit> {
    let input = matcher::MatchInput {
        query: request.query.clone(),
        input_kinds: request.input_kinds.clone(),
        has_input: request.has_input,
        text: request.text.clone(),
        image: request.image.clone(),
        files: request.files.clone(),
    };
    let preferences = preferences(app);
    let preferred = preferred_text_search(app);
    let registry = &app.state::<AppState>().plugins;
    let guard = registry
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut hits = Vec::new();
    for plugin in guard.values().filter(|plugin| plugin.enabled) {
        for command in &plugin.commands {
            if !preferences.get(&command.info.id).copied().unwrap_or(true) {
                continue;
            }
            if let Some(mut score) = matcher::score(command, &input) {
                if preferred.as_deref() == Some(command.info.id.as_str())
                    && command.info.role.as_deref() == Some("text-search")
                {
                    score = score.saturating_add(120);
                }
                hits.push(PluginMatchHit {
                    command_id: command.info.id.clone(),
                    score,
                });
            }
        }
    }
    drop(guard);
    hits.sort_by_key(|hit| std::cmp::Reverse(hit.score));
    hits
}

fn store_guard<'a>(state: &'a AppState) -> std::sync::MutexGuard<'a, Option<UsageStore>> {
    state
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn invalid_plugin(error: Vec<String>) -> HostError {
    HostError::with_detail(PLUGIN_INVALID, "插件清单校验失败", error.join("；"))
}

pub fn install(app: &AppHandle, request: &PluginInstallRequest) -> HostResult<InstalledPluginInfo> {
    let source = PathBuf::from(request.path.trim());
    if !source.is_dir() {
        return Err(HostError::new(PLUGIN_INVALID, "请选择插件目录"));
    }
    let validated =
        manifest::load(&source, &Value::Object(Default::default())).map_err(invalid_plugin)?;
    let id = validated.manifest.id.clone();
    let version = validated.manifest.version.clone();
    let root = plugins_root();
    crate::paths::ensure(&root)
        .map_err(|error| HostError::io(PLUGIN_IO, "无法创建插件目录", error))?;
    let staging = root.join(format!(".staging-{id}-{}", now_millis()));
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    copy_package(&source, &staging).map_err(|error| HostError::new(PLUGIN_INVALID, error))?;
    let staged =
        manifest::load(&staging, &Value::Object(Default::default())).map_err(|errors| {
            let _ = std::fs::remove_dir_all(&staging);
            invalid_plugin(errors)
        })?;
    let _ = staged;
    let target = root.join(&id).join(&version);
    if let Some(parent) = target.parent() {
        crate::paths::ensure(parent)
            .map_err(|error| HostError::io(PLUGIN_IO, "无法创建插件版本目录", error))?;
    }
    let backup = target.with_extension(format!("backup-{}", now_millis()));
    if target.exists() {
        std::fs::rename(&target, &backup)
            .map_err(|error| HostError::io(PLUGIN_IO, "无法暂存旧插件包", error))?;
    }
    if let Err(error) = std::fs::rename(&staging, &target) {
        if backup.exists() {
            let _ = std::fs::rename(&backup, &target);
        }
        return Err(HostError::io(PLUGIN_IO, "无法激活插件包", error));
    }
    if backup.exists() {
        let _ = std::fs::remove_dir_all(&backup);
    }

    // 目录已移动到最终位置，必须重新校验以取得真实的包根路径。
    let staged =
        manifest::load(&target, &Value::Object(Default::default())).map_err(invalid_plugin)?;
    let (document, diagnostics) = settings::load(&staged);
    let commands = resolve_commands(&staged, &document.values);
    let stored = InstalledPlugin {
        validated: staged,
        enabled: true,
        installed_at: now_millis(),
        source_id: Some(source.display().to_string()),
        document,
        diagnostics,
        commands,
    };
    let manifest_json = serde_json::to_string(&stored.validated.manifest)
        .map_err(|error| HostError::io(PLUGIN_INVALID, "无法序列化插件清单", error))?;
    {
        let state = app.state::<AppState>();
        let guard = store_guard(&state);
        let store = guard
            .as_ref()
            .ok_or_else(|| HostError::new(PLUGIN_IO, "插件注册库不可用"))?;
        store.plugin_upsert(
            &id,
            &version,
            true,
            stored.source_id.as_deref(),
            &manifest_json,
        )?;
    }
    runtime::close_plugin_sessions(app, &id, "disabled");
    app.state::<AppState>().plugins.insert(stored);
    let _ = app.emit("plugins:changed", ());
    list(app)
        .into_iter()
        .find(|plugin| plugin.id == id)
        .ok_or_else(|| HostError::new(PLUGIN_IO, "插件安装后不可见"))
}

pub fn set_enabled(app: &AppHandle, request: &PluginEnableRequest) -> HostResult<()> {
    {
        let state = app.state::<AppState>();
        let guard = store_guard(&state);
        let store = guard
            .as_ref()
            .ok_or_else(|| HostError::new(PLUGIN_IO, "插件注册库不可用"))?;
        store.plugin_set_enabled(&request.plugin_id, request.enabled)?;
    }
    if !request.enabled {
        runtime::close_plugin_sessions(app, &request.plugin_id, "disabled");
    }
    let state = app.state::<AppState>();
    {
        let mut guard = state
            .plugins
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let plugin = guard
            .get_mut(&request.plugin_id)
            .ok_or_else(|| HostError::new(PLUGIN_NOT_FOUND, "插件未安装"))?;
        plugin.enabled = request.enabled;
    }
    let _ = app.emit("plugins:changed", ());
    Ok(())
}

pub fn uninstall(app: &AppHandle, request: &PluginUninstallRequest) -> HostResult<()> {
    runtime::close_plugin_sessions(app, &request.plugin_id, "disabled");
    {
        let state = app.state::<AppState>();
        let guard = store_guard(&state);
        let store = guard
            .as_ref()
            .ok_or_else(|| HostError::new(PLUGIN_IO, "插件注册库不可用"))?;
        store.plugin_remove(&request.plugin_id)?;
        if request.remove_data {
            store.storage_clear(&request.plugin_id)?;
        }
    }
    let removed = app.state::<AppState>().plugins.remove(&request.plugin_id);
    let Some(plugin) = removed else {
        return Err(HostError::new(PLUGIN_NOT_FOUND, "插件未安装"));
    };
    let version_dir = plugin.validated.dir.parent().map(Path::to_path_buf);
    if let Some(parent) = version_dir.as_deref() {
        let _ = std::fs::remove_dir_all(parent);
    }
    if request.remove_data {
        let _ = std::fs::remove_file(settings::settings_path(&request.plugin_id));
        let _ = secrets::clear(&request.plugin_id);
    }
    let _ = app.emit("plugins:changed", ());
    Ok(())
}

fn plugin_for(app: &AppHandle, plugin_id: &str) -> HostResult<InstalledPlugin> {
    app.state::<AppState>()
        .plugins
        .plugin(plugin_id)
        .ok_or_else(|| HostError::new(PLUGIN_NOT_FOUND, "插件未安装"))
}

pub fn save_settings(
    app: &AppHandle,
    request: &PluginSettingsSaveRequest,
) -> HostResult<PluginSettingsDetails> {
    let registry = &app.state::<AppState>().plugins;
    let plugin = plugin_for(app, &request.plugin_id)?;
    let document = settings::save(
        &plugin.validated,
        request.values.clone(),
        request.expected_revision,
        &plugin.document,
    )?;
    let commands = resolve_commands(&plugin.validated, &document.values);
    {
        let mut guard = registry
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(plugin) = guard.get_mut(&request.plugin_id) else {
            return Err(HostError::new(PLUGIN_NOT_FOUND, "插件未安装"));
        };
        plugin.document = document.clone();
        plugin.commands = commands;
    }
    runtime::dispatch_all_by_plugin(
        app,
        &request.plugin_id,
        json!({
            "type": "settings-changed",
            "snapshot": { "revision": document.revision, "values": document.values }
        }),
    );
    let _ = app.emit("plugins:changed", ());
    let plugin = plugin_for(app, &request.plugin_id)?;
    Ok(settings_details(&plugin))
}

pub fn reset_settings(
    app: &AppHandle,
    request: &PluginSettingsResetRequest,
) -> HostResult<PluginSettingsDetails> {
    let plugin = plugin_for(app, &request.plugin_id)?;
    let document = settings::reset(
        &plugin.validated,
        request.expected_revision,
        &plugin.document,
    )?;
    let commands = resolve_commands(&plugin.validated, &document.values);
    {
        let registry = &app.state::<AppState>().plugins;
        let mut guard = registry
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(plugin) = guard.get_mut(&request.plugin_id) else {
            return Err(HostError::new(PLUGIN_NOT_FOUND, "插件未安装"));
        };
        plugin.document = document.clone();
        plugin.commands = commands;
    }
    let _ = app.emit("plugins:changed", ());
    let plugin = plugin_for(app, &request.plugin_id)?;
    Ok(settings_details(&plugin))
}

pub fn secret_has(app: &AppHandle, request: &PluginSecretRequest) -> HostResult<bool> {
    let plugin = plugin_for(app, &request.plugin_id)?;
    require_secret_field(&plugin, &request.field)?;
    Ok(secrets::has(&request.plugin_id, &request.field))
}

pub fn secret_set(app: &AppHandle, request: &PluginSecretRequest) -> HostResult<()> {
    let plugin = plugin_for(app, &request.plugin_id)?;
    require_secret_field(&plugin, &request.field)?;
    let value = request
        .value
        .as_deref()
        .ok_or_else(|| HostError::new(PLUGIN_INVALID, "凭据值不能为空"))?;
    secrets::set(&request.plugin_id, &request.field, value)
        .map_err(|error| HostError::new("credentials_unavailable", error))?;
    let mut document = plugin.document.clone();
    document
        .secret_refs
        .insert(request.field.clone(), request.field.clone());
    if let Err(error) = settings::persist(&document) {
        let _ = secrets::remove(&request.plugin_id, &request.field);
        return Err(error);
    }
    {
        let registry = &app.state::<AppState>().plugins;
        let mut guard = registry
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(plugin) = guard.get_mut(&request.plugin_id) {
            plugin.document.secret_refs = document.secret_refs;
        }
    }
    Ok(())
}

pub fn secret_get(app: &AppHandle, request: &PluginSecretRequest) -> HostResult<Option<String>> {
    let plugin = plugin_for(app, &request.plugin_id)?;
    require_secret_field(&plugin, &request.field)?;
    if !plugin.has_permission("secrets:read") {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "缺少 secrets:read 权限",
        ));
    }
    secrets::get(&request.plugin_id, &request.field)
        .map_err(|error| HostError::new("credentials_unavailable", error))
}

pub fn secret_remove(app: &AppHandle, request: &PluginSecretRequest) -> HostResult<()> {
    let plugin = plugin_for(app, &request.plugin_id)?;
    require_secret_field(&plugin, &request.field)?;
    secrets::remove(&request.plugin_id, &request.field)
        .map_err(|error| HostError::new("credentials_unavailable", error))?;
    let mut document = plugin.document.clone();
    document.secret_refs.remove(&request.field);
    let _ = settings::persist(&document);
    Ok(())
}

fn require_secret_field(plugin: &InstalledPlugin, field: &str) -> HostResult<()> {
    if plugin
        .validated
        .secret_fields
        .iter()
        .any(|declared| declared == field)
    {
        Ok(())
    } else {
        Err(HostError::new(
            PLUGIN_INVALID,
            "字段未在 settingsSchema 中声明为凭据",
        ))
    }
}

pub fn require_enabled_command(app: &AppHandle, command_id: &str) -> HostResult<ResolvedCommand> {
    let state = app.state::<AppState>();
    let registry = &state.plugins;
    let (plugin, command) = registry
        .find_command(command_id)
        .ok_or_else(|| HostError::new(PLUGIN_NOT_FOUND, "插件命令不存在或已删除"))?;
    if !plugin.enabled {
        return Err(HostError::new(PLUGIN_DISABLED, "插件已禁用"));
    }
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if !settings
        .value
        .command_preferences
        .get(command_id)
        .copied()
        .unwrap_or(true)
    {
        return Err(HostError::new(PLUGIN_DISABLED, "插件命令已禁用"));
    }
    Ok(command)
}

pub fn set_command_enabled(app: &AppHandle, command_id: &str, enabled: bool) -> HostResult<()> {
    let state = app.state::<AppState>();
    let mut settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let revision = settings.revision;
    let mut value = serde_json::to_value(settings.value.clone())
        .map_err(|error| HostError::io(PLUGIN_INVALID, "无法序列化设置", error))?;
    let preferences = value
        .get_mut("commandPreferences")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| HostError::new(PLUGIN_INVALID, "命令偏好无效"))?;
    preferences.insert(command_id.to_string(), Value::Bool(enabled));
    crate::settings::persist(&mut settings, &value, revision)?;
    drop(settings);
    let snapshot = crate::settings::snapshot(
        &state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
        state
            .hotkey
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone(),
    );
    crate::settings::emit_changed(app, &snapshot);
    let _ = app.emit("plugins:changed", ());
    Ok(())
}

pub fn set_preferred_text_search(app: &AppHandle, command_id: Option<String>) -> HostResult<()> {
    if let Some(command_id) = command_id.as_deref() {
        let (plugin, command) = app
            .state::<AppState>()
            .plugins
            .find_command(command_id)
            .ok_or_else(|| HostError::new(PLUGIN_NOT_FOUND, "插件命令不存在"))?;
        if !plugin.enabled || command.info.role.as_deref() != Some("text-search") {
            return Err(HostError::new(
                PLUGIN_INVALID,
                "只有启用的 text-search 命令可设为默认",
            ));
        }
    }
    let state = app.state::<AppState>();
    let mut settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let revision = settings.revision;
    let mut value = serde_json::to_value(settings.value.clone())
        .map_err(|error| HostError::io(PLUGIN_INVALID, "无法序列化设置", error))?;
    value["preferredTextSearchCommandId"] = match &command_id {
        Some(command_id) => Value::String(command_id.clone()),
        None => Value::Null,
    };
    crate::settings::persist(&mut settings, &value, revision)?;
    drop(settings);
    let snapshot = crate::settings::snapshot(
        &state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
        state
            .hotkey
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone(),
    );
    crate::settings::emit_changed(app, &snapshot);
    let _ = app.emit("plugins:changed", ());
    Ok(())
}

fn resolve_appearance(app: &AppHandle, theme: &str) -> &'static str {
    match theme {
        "light" => "light",
        "dark" => "dark",
        _ => match app
            .get_window(crate::window::MAIN_LABEL)
            .and_then(|window| window.theme().ok())
        {
            Some(tauri::Theme::Dark) => "dark",
            _ => "light",
        },
    }
}

pub(crate) fn current_appearance(app: &AppHandle) -> &'static str {
    let theme = {
        let state = app.state::<AppState>();
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        settings.value.theme.clone()
    };
    resolve_appearance(app, &theme)
}

pub fn dispatch_theme(app: &AppHandle) {
    let (theme, reduced_motion) = {
        let state = app.state::<AppState>();
        let settings = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        (
            settings.value.theme.clone(),
            !settings.value.animations_enabled,
        )
    };
    let appearance = resolve_appearance(app, &theme);
    runtime::dispatch_all(
        app,
        json!({
            "type": "theme",
            "theme": {
                "appearance": appearance,
                "reducedMotion": reduced_motion,
                "fontScale": 1.0
            }
        }),
    );
    runtime::sync_theme(app, appearance);
}

#[tauri::command]
pub fn plugins_list(app: AppHandle) -> Vec<InstalledPluginInfo> {
    list(&app)
}

#[tauri::command]
pub fn plugins_install(
    app: AppHandle,
    request: PluginInstallRequest,
) -> HostResult<InstalledPluginInfo> {
    install(&app, &request)
}

#[tauri::command]
pub fn plugins_set_enabled(app: AppHandle, request: PluginEnableRequest) -> HostResult<()> {
    set_enabled(&app, &request)
}

#[tauri::command]
pub fn plugins_uninstall(app: AppHandle, request: PluginUninstallRequest) -> HostResult<()> {
    uninstall(&app, &request)
}

#[tauri::command]
pub fn plugins_settings_get(
    app: AppHandle,
    plugin_id: String,
) -> HostResult<PluginSettingsDetails> {
    let plugin = plugin_for(&app, &plugin_id)?;
    Ok(settings_details(&plugin))
}

#[tauri::command]
pub fn plugins_settings_save(
    app: AppHandle,
    request: PluginSettingsSaveRequest,
) -> HostResult<PluginSettingsDetails> {
    save_settings(&app, &request)
}

#[tauri::command]
pub fn plugins_settings_reset(
    app: AppHandle,
    request: PluginSettingsResetRequest,
) -> HostResult<PluginSettingsDetails> {
    reset_settings(&app, &request)
}

#[tauri::command]
pub fn plugins_secret(app: AppHandle, request: PluginSecretRequest) -> HostResult<bool> {
    secret_has(&app, &request)
}

#[tauri::command]
pub fn plugins_set_secret(app: AppHandle, request: PluginSecretRequest) -> HostResult<()> {
    secret_set(&app, &request)
}

#[tauri::command]
pub fn plugins_remove_secret(app: AppHandle, request: PluginSecretRequest) -> HostResult<()> {
    secret_remove(&app, &request)
}

#[tauri::command]
pub fn plugins_match(app: AppHandle, request: PluginMatchRequest) -> Vec<PluginMatchHit> {
    match_commands(&app, &request)
}

#[tauri::command]
pub async fn plugins_run(app: AppHandle, request: PluginRunRequest) -> HostResult<PluginRunResult> {
    runtime::run_command(
        &app,
        &request,
        request.trigger.as_deref().unwrap_or("launcher"),
        0,
        &[],
    )
    .await
}

#[tauri::command]
pub async fn plugins_set_panel_bounds(
    app: AppHandle,
    request: PanelBoundsRequest,
    window: tauri::Window,
) -> HostResult<()> {
    runtime::validate_panel_owner(&app, &window, &request.session_id)?;
    runtime::set_panel_bounds(&app, &request)
}

#[tauri::command]
pub fn plugins_sub_input(app: AppHandle, request: SubInputRequest) -> HostResult<()> {
    runtime::sub_input(&app, &request)
}

#[tauri::command]
pub async fn plugins_show_menu(
    app: AppHandle,
    window: tauri::Window,
    session_id: String,
    x: f64,
    y: f64,
) -> HostResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        runtime::show_menu(&app, window, &session_id, x, y)
    })
    .await
    .map_err(|error| HostError::with_detail("plugin_menu_failed", "系统菜单任务失败", error))?
}

#[tauri::command]
pub async fn plugins_reload_view(app: AppHandle, session_id: String) -> HostResult<()> {
    runtime::reload_view(&app, &session_id)
}

#[tauri::command]
pub async fn plugins_close_view(app: AppHandle, session_id: String) -> HostResult<()> {
    runtime::close_view(&app, &session_id, "closed")
}

#[tauri::command]
pub async fn plugins_detach_view(app: AppHandle, session_id: String) -> HostResult<()> {
    runtime::detach_view(&app, &session_id)
}

#[tauri::command]
pub async fn plugins_attach_view(app: AppHandle, session_id: String) -> HostResult<()> {
    runtime::attach_view(&app, &session_id)
}

#[tauri::command]
pub fn plugins_session_info(app: AppHandle, session_id: String) -> HostResult<PluginSessionInfo> {
    runtime::session_info_by_id(&app, &session_id)
}

#[tauri::command]
pub fn plugins_set_command_enabled(
    app: AppHandle,
    command_id: String,
    enabled: bool,
) -> HostResult<()> {
    set_command_enabled(&app, &command_id, enabled)
}

#[tauri::command]
pub fn plugins_set_preferred_text_search(
    app: AppHandle,
    command_id: Option<String>,
) -> HostResult<()> {
    set_preferred_text_search(&app, command_id)
}

#[tauri::command]
pub async fn plugins_open_settings(app: AppHandle, plugin_id: String) -> HostResult<()> {
    crate::window::show_main(&app);
    app.emit_to(
        crate::window::MAIN_LABEL,
        "plugins:open-settings",
        plugin_id,
    )
    .map_err(|error| HostError::with_detail(PLUGIN_IO, "无法打开插件设置", error))?;
    Ok(())
}

#[tauri::command]
pub async fn plugin_shell_control(window: tauri::Window, action: String) -> HostResult<()> {
    match action.as_str() {
        "minimize" => window
            .minimize()
            .map_err(|error| HostError::with_detail(PLUGIN_IO, "无法最小化插件窗口", error)),
        "maximize" => {
            let maximized = window.is_maximized().unwrap_or(false);
            let result = if maximized {
                window.unmaximize()
            } else {
                window.maximize()
            };
            result.map_err(|error| HostError::with_detail(PLUGIN_IO, "无法调整插件窗口", error))
        }
        "hide" => window
            .hide()
            .map_err(|error| HostError::with_detail(PLUGIN_IO, "无法隐藏插件窗口", error)),
        _ => Err(HostError::new(PLUGIN_IO, "未知的插件窗口操作")),
    }
}

pub fn register_protocol<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder.register_uri_scheme_protocol("sol-plugin", |ctx, request| {
        let app = ctx.app_handle();
        serve_plugin_asset(app, &request)
    })
}

fn serve_plugin_asset<R: tauri::Runtime>(
    app: &AppHandle<R>,
    request: &tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    let raw_path = request.uri().path();
    let decode = |value: &str| -> Option<String> {
        let bytes = value.as_bytes();
        let mut output = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' && index + 2 < bytes.len() {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok()?;
                output.push(u8::from_str_radix(hex, 16).ok()?);
                index += 3;
            } else {
                output.push(bytes[index]);
                index += 1;
            }
        }
        String::from_utf8(output).ok()
    };
    let Some(decoded) = decode(raw_path.trim_start_matches('/')) else {
        return error_response(tauri::http::StatusCode::BAD_REQUEST, "路径编码无效");
    };
    let mut parts = decoded.splitn(2, '/');
    let Some(plugin_id) = parts.next().filter(|value| !value.is_empty()) else {
        return error_response(tauri::http::StatusCode::BAD_REQUEST, "缺少插件 ID");
    };
    let relative = parts.next().unwrap_or("index.html");
    if relative.contains("..")
        || relative.contains('\\')
        || relative.contains('\0')
        || plugin_id.contains('/')
    {
        return error_response(tauri::http::StatusCode::BAD_REQUEST, "路径越界");
    }
    if !request_allowed(plugin_id, request) {
        return error_response(tauri::http::StatusCode::FORBIDDEN, "跨插件资源访问被拒绝");
    }
    let Some(plugin) = app.state::<AppState>().plugins.plugin(plugin_id) else {
        return error_response(tauri::http::StatusCode::NOT_FOUND, "插件未安装");
    };
    let path = plugin.validated.dir.join(relative);
    let Ok(canonical) = std::fs::canonicalize(&path) else {
        return error_response(tauri::http::StatusCode::NOT_FOUND, "资源不存在");
    };
    if !canonical.starts_with(&plugin.validated.dir) || !canonical.is_file() {
        return error_response(tauri::http::StatusCode::FORBIDDEN, "资源越界");
    }
    match std::fs::read(&canonical) {
        Ok(bytes) => {
            let mime = mime_for(&canonical);
            let csp = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
                       img-src 'self' data: blob: asset: http://asset.localhost; \
                       media-src 'self' asset: http://asset.localhost; \
                       connect-src ipc: http://ipc.localhost; font-src 'self' data:; \
                       form-action 'none'; base-uri 'none'; frame-ancestors 'none'";
            tauri::http::Response::builder()
                .status(tauri::http::StatusCode::OK)
                .header(tauri::http::header::CONTENT_TYPE, mime)
                .header("Content-Security-Policy", csp)
                .header("X-Content-Type-Options", "nosniff")
                .header("Access-Control-Allow-Origin", "*")
                .body(bytes)
                .unwrap_or_else(|_| {
                    error_response(tauri::http::StatusCode::INTERNAL_SERVER_ERROR, "响应失败")
                })
        }
        Err(_) => error_response(tauri::http::StatusCode::NOT_FOUND, "资源不可读"),
    }
}

/// 同源协议下按页面包路径隔离：子资源请求必须来自同一插件或宿主页面。
fn request_allowed(plugin_id: &str, request: &tauri::http::Request<Vec<u8>>) -> bool {
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string()
    };
    let dest = header("sec-fetch-dest").to_ascii_lowercase();
    let referer = header("referer");
    if dest.is_empty() || dest == "document" {
        return referer.is_empty()
            || referer_plugin(&referer).as_deref() == Some(plugin_id)
            || is_host_origin(&referer);
    }
    if referer.is_empty() {
        return false;
    }
    match referer_plugin(&referer) {
        Some(requester) => requester == plugin_id,
        None => is_host_origin(&referer),
    }
}

fn referer_plugin(referer: &str) -> Option<String> {
    let url = tauri::Url::parse(referer).ok()?;
    let plugin_host = url.host_str() == Some("sol-plugin.localhost")
        || (url.scheme() == "sol-plugin" && url.host_str() == Some("localhost"));
    if !plugin_host {
        return None;
    }
    url.path_segments()?.next().map(str::to_string)
}

fn is_host_origin(referer: &str) -> bool {
    tauri::Url::parse(referer).ok().is_some_and(|url| {
        matches!(
            url.host_str(),
            Some("tauri.localhost") | Some("localhost") | Some("127.0.0.1")
        )
    })
}

fn error_response(
    status: tauri::http::StatusCode,
    message: &str,
) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(status)
        .header(
            tauri::http::header::CONTENT_TYPE,
            "text/plain; charset=utf-8",
        )
        .body(message.as_bytes().to_vec())
        .expect("静态错误响应有效")
}

fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "gif" => "image/gif",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

pub fn force_close_all<R: tauri::Runtime>(app: &AppHandle<R>) {
    let sessions = runtime::session_ids(app);
    for session in sessions {
        let _ = runtime::close_view(app, &session, "closed");
    }
}

pub fn plugin_by_id(app: &AppHandle, plugin_id: &str) -> Option<InstalledPlugin> {
    app.state::<AppState>().plugins.plugin(plugin_id)
}

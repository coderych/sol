mod activation;
pub mod assets;
mod audio;
pub mod bridge;
pub mod command_calls;
pub mod config;
pub mod config_watch;
pub mod confirm;
pub mod context_info;
pub mod developer;
pub mod display;
pub mod distribution;
pub mod dynamic_commands;
pub mod exec;
pub mod files;
pub mod http;
mod icons;
pub mod idle;
pub(crate) mod images;
mod input;
pub mod input_listen;
pub mod input_sim;
mod logging;
pub mod manifest;
pub mod market;
mod media_capabilities;
pub mod network;
pub(crate) mod ocr;
mod os_permissions;
mod overlay_keys;
pub mod plugin_files;
pub mod preferences;
pub mod process;
pub mod protocol;
pub mod record;
mod rounded;
pub mod schedule;
pub(crate) mod screen;
pub mod script;
pub(crate) mod scroll;
pub mod secrets;
pub mod sessions;
pub mod settings_form;
mod sse;
mod store;
mod system;
#[cfg(test)]
mod tests;
pub mod theme;
pub mod toast;
mod uninstall;
pub mod workspace;

use crate::error::{HostError, HostResult};
use crate::state::AppState;
use manifest::{Command, Package};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandInfo {
    pub id: String,
    pub plugin_id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matches: Option<Vec<Value>>,
    pub icon_url: String,
    pub variant_id: Option<String>,
    /// 开发预览插件的指令；宿主列表与搜索叠加 DEV 徽标。
    #[serde(default, skip_serializing_if = "is_false")]
    pub development: bool,
    /// 当前指令是否具有可最小化的独立窗口形态。
    pub minimizable: bool,
    #[serde(skip)]
    pub command: Command,
}

fn is_false(value: &bool) -> bool {
    !*value
}

pub fn command_minimizable(command: &Command) -> bool {
    command.kind == "ui"
        && match command.presentation.as_deref().unwrap_or("embedded") {
            "detached" => true,
            "embedded" => command.detachable == Some(true),
            _ => false,
        }
}

#[derive(Clone, Debug)]
pub struct Installed {
    pub package: Package,
    pub enabled: bool,
    pub permissions: Vec<String>,
    pub scopes: Value,
    pub source: Option<String>,
    pub document: config::Document,
    pub commands: Vec<CommandInfo>,
    pub development: Option<developer::Registration>,
    /// 清单可解析但 `engines.sol` 不匹配时为 false；运行时禁用且不投影指令。
    pub compatible: bool,
    pub incompatible: Option<Incompatible>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Incompatible {
    pub required: String,
    pub current: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct LoadFailure {
    pub code: String,
    pub message: String,
    pub name: String,
    pub version: String,
    pub directory: String,
}

#[derive(Default)]
pub struct Registry {
    pub installed: Mutex<HashMap<String, Installed>>,
    pub sessions: Mutex<sessions::Sessions>,
    pub(crate) preference_dialogs: Mutex<HashMap<String, bridge::DialogGuard>>,
    pub staging: Mutex<HashMap<String, distribution::Prepared>>,
    pub market: Mutex<market::State>,
    pub mutation: tokio::sync::Mutex<()>,
    pub processes: Mutex<HashMap<String, script::Process>>,
    pub files: Mutex<files::Grants>,
    pub calls: Mutex<bridge::PendingCalls>,
    pub assets: Mutex<assets::Grants>,
    pub screen: Mutex<screen::Grants>,
    pub(crate) scroll: Mutex<scroll::Tasks>,
    pub(crate) record: Mutex<record::Tasks>,
    pub schedules: Mutex<schedule::Store>,
    pub search: dynamic_commands::SearchCoordinator,
    pub toast: Mutex<toast::State>,
    pub confirm: confirm::ConfirmManager,
    logs: Mutex<logging::Quota>,
    os_permission_requests: Mutex<os_permissions::Requests>,
    pub config_errors: Mutex<HashMap<String, String>>,
    pub load_errors: Mutex<std::collections::BTreeMap<String, LoadFailure>>,
    pub uninstalling: Mutex<HashMap<String, uninstall::Pending>>,
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub fn id(prefix: &str) -> String {
    format!("{prefix}-{}", uuid::Uuid::new_v4())
}
pub fn package_url(plugin_id: &str, path: &str) -> String {
    if cfg!(windows) {
        format!("http://sol-plugin.localhost/{plugin_id}/{path}")
    } else {
        format!("sol-plugin://localhost/{plugin_id}/{path}")
    }
}

/// 当前宿主语言；插件投影、市场快照与 locale 事件共用同一来源。
///
/// 只短暂持有 `settings` 锁；调用方必须在取 `installed` / `sessions` 锁之前调用，
/// 保持 settings → installed/sessions 的单向加锁顺序，避免与设置应用流程互相等待。
pub fn active_locale(app: &AppHandle) -> String {
    app.state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .language
        .clone()
}

/// 设置表单下发时合并清单顶层 `languages`，供 `t:` 引用解析。
pub(super) fn plugin_settings_form(manifest: &manifest::Manifest) -> Value {
    let fields = manifest
        .settings_form
        .get("fields")
        .cloned()
        .unwrap_or_else(|| json!([]));
    json!({ "fields": fields, "languages": manifest.languages })
}

pub(crate) fn icon_data_url(root: &Path, icon: &str) -> Option<String> {
    icon_data_url_with_limit(root, icon, 512 * 1024)
}

pub(crate) fn icon_data_url_with_limit(
    root: &Path,
    icon: &str,
    max_bytes: usize,
) -> Option<String> {
    use base64::Engine;
    let path = manifest::resolve(root, icon).ok()?;
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > max_bytes {
        return None;
    }
    let extension = Path::new(icon)
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mime = match extension.as_str() {
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return None,
    };
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// 校验投影不展示文案；动态指令结构校验与语言无关，固定使用一种语言即可。
pub(super) const VALIDATION_LOCALE: &str = "zh-CN";

fn is_remote_icon(value: &str) -> bool {
    value.starts_with("https://")
        || value.starts_with("http://")
        || value.starts_with("data:image/")
}

/// 从网站地址推导同源 favicon；无效或非 http(s) 地址返回 None，由调用方回退默认图标。
fn favicon_url(raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.is_empty() || text.chars().any(char::is_whitespace) {
        return None;
    }
    let candidate = if text.contains("://") {
        text.to_owned()
    } else {
        format!("https://{text}")
    };
    let url = url::Url::parse(&candidate).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?;
    let port = url
        .port()
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    Some(format!("{}://{host}{port}/favicon.ico", url.scheme()))
}

pub fn project(package: &Package, values: &Value, locale: &str) -> HostResult<Vec<CommandInfo>> {
    let mut commands = project_manifest(&package.manifest, values, locale)?;
    for command in &mut commands {
        let relative = command
            .command
            .icon
            .as_deref()
            .unwrap_or(&package.manifest.icon);
        // 动态指令可以引用站点图标等远程图片；只接受图片协议，避免把任意 URL 注入图标位。
        command.icon_url = if is_remote_icon(relative) {
            relative.to_owned()
        } else {
            icon_data_url(&package.root, relative).unwrap_or_default()
        };
    }
    Ok(commands)
}

pub(super) fn project_manifest(
    manifest: &manifest::Manifest,
    values: &Value,
    locale: &str,
) -> HostResult<Vec<CommandInfo>> {
    let make = |command: &Command,
                variant: Option<&str>,
                name: &str,
                matches: Option<Vec<Value>>| CommandInfo {
        id: format!(
            "{}:{}{}",
            manifest.id,
            command.code,
            variant.map(|id| format!(":{id}")).unwrap_or_default()
        ),
        plugin_id: manifest.id.clone(),
        name: name.into(),
        kind: command.kind.clone(),
        matches,
        icon_url: String::new(),
        variant_id: variant.map(String::from),
        development: false,
        minimizable: command_minimizable(command),
        command: command.clone(),
    };
    let mut commands: Vec<_> = manifest
        .commands
        .iter()
        .map(|command| {
            let name = manifest::localize(&command.name, locale, &manifest.languages);
            make(command, None, &name, command.matches.clone())
        })
        .collect();
    for template in &manifest.command_templates {
        let setting = template
            .items_setting
            .as_deref()
            .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "模板缺少 itemsSetting"))?;
        let Some(items) = values
            .pointer(&format!("/{}", setting.replace('.', "/")))
            .and_then(Value::as_array)
        else {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "itemsSetting 必须指向配置数组",
            ));
        };
        if items.len() > 512 {
            return Err(HostError::new("QUOTA_EXCEEDED", "动态指令超过 512 项"));
        }
        let mut ids = std::collections::HashSet::new();
        for item in items {
            let variant = item["id"]
                .as_str()
                .filter(|id| {
                    !id.is_empty()
                        && id.len() <= 64
                        && *id != "dynamic"
                        && id
                            .chars()
                            .all(|char| char.is_ascii_alphanumeric() || matches!(char, '-' | '_'))
                })
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "动态指令 id 无效"))?;
            if !ids.insert(variant) {
                return Err(HostError::new("INVALID_ARGUMENT", "动态指令 id 重复"));
            }
            let name = item["name"]
                .as_str()
                .filter(|name| !name.trim().is_empty())
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "动态指令 name 无效"))?;
            let mut command = template.clone();
            if let Some(icon) = item["icon"].as_str().filter(|icon| !icon.is_empty()) {
                command.icon = Some(icon.to_owned());
            } else if command.icon.is_none() && template.icon_from.as_deref() == Some("url") {
                command.icon = item["url"].as_str().and_then(favicon_url);
            }
            let mut matches = template.matches.clone();
            let mut item_rules = Vec::new();
            if let Some(rules) = item.get("matches") {
                let rules = rules.as_array().ok_or_else(|| {
                    HostError::new("INVALID_ARGUMENT", "动态指令 matches 必须为数组")
                })?;
                for rule in rules {
                    manifest::validate_match(rule)?;
                    item_rules.push(rule.clone());
                }
            }
            let matches = match (matches.take(), item_rules.is_empty()) {
                // 未声明任何规则时沿用名称检索，配置项名称可直接命中。
                (None, true) => None,
                (base, _) => {
                    let mut rules = base.unwrap_or_default();
                    rules.extend(item_rules);
                    // 配置项名称由用户维护，投影时补一条模糊关键词，
                    // 避免模板声明内容规则后名称无法检索。
                    let named = rules.iter().any(|rule| {
                        rule["type"] == "keyword"
                            && rule["value"].as_str() == Some(name)
                            && rule["mode"] == "fuzzy"
                    });
                    if !named {
                        rules.push(json!({"type":"keyword","value":name,"mode":"fuzzy"}));
                    }
                    Some(rules)
                }
            };
            commands.push(make(&command, Some(variant), name, matches));
        }
    }
    Ok(commands)
}

pub fn installed(app: &AppHandle, plugin_id: &str) -> HostResult<Installed> {
    uninstall::ensure_ready(&crate::paths::root(), plugin_id)?;
    app.state::<AppState>()
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(plugin_id)
        .cloned()
        .ok_or_else(|| HostError::new("NOT_FOUND", "插件不存在"))
}

/// 清单可解析但宿主 SDK 不兼容：保留元数据供管理器展示，运行时不连接配置与指令。
pub fn incompatible_installed(package: Package, record: store::InstalledRecord) -> Installed {
    let document = config::Document {
        plugin_id: package.manifest.id.clone(),
        revision: 0,
        values: package.manifest.settings_defaults.clone(),
        secret_refs: Default::default(),
    };
    let required = package.manifest.engines.sol.clone();
    let message = manifest::check_engines(&package.manifest)
        .err()
        .map_or_else(
            || {
                format!(
                    "需要 Sol SDK {}，当前 {}",
                    required,
                    manifest::HOST_SDK_VERSION
                )
            },
            |error| error.message,
        );
    Installed {
        package,
        enabled: false,
        permissions: record.permissions,
        scopes: record.scopes,
        source: record.source,
        document,
        commands: Vec::new(),
        development: record.development,
        compatible: false,
        incompatible: Some(Incompatible {
            required,
            current: manifest::HOST_SDK_VERSION.into(),
            message,
        }),
    }
}

/// 无法加载的记录可能残留旧格式激活或配置写入日志；卸载与重装都要先清理，
/// 否则 `ensure_ready`/`ensure_clear` 会一直返回 CONFLICT。
pub(super) fn discard_stale_journals(root: &std::path::Path, plugin_id: &str) -> HostResult<()> {
    activation::discard_stale(root, plugin_id)?;
    crate::config_write::discard(root, crate::config_write::Item::Plugin(plugin_id))
}

pub fn ensure_compatible(plugin: &Installed) -> HostResult<()> {
    if plugin.compatible {
        return Ok(());
    }
    Err(HostError::new(
        "INCOMPATIBLE_SDK",
        plugin.incompatible.as_ref().map_or_else(
            || "插件与当前 Sol SDK 不兼容".into(),
            |incompatible| incompatible.message.clone(),
        ),
    ))
}

/// 读取安装目录中的清单名称；旧清单加载失败时仍用于 broken 行展示。
pub(crate) fn stored_name(root: &Path, plugin_id: &str, directory: &str) -> Option<String> {
    if manifest::relative_path(directory)
        .ok()?
        .components()
        .count()
        != 1
    {
        return None;
    }
    let raw = std::fs::read(
        root.join("plugins")
            .join(plugin_id)
            .join(directory)
            .join("sol.plugin.json"),
    )
    .ok()?;
    let value: Value = serde_json::from_slice(&raw).ok()?;
    let name = value.get("name")?.as_str()?.trim();
    if name.is_empty() {
        return None;
    }
    let Some(key) = name.strip_prefix("t:") else {
        return Some(name.into());
    };
    let languages = value.get("languages")?.as_object()?;
    for locale in ["zh-CN", "zh", "en-US", "en"] {
        if let Some(text) = languages
            .get(locale)
            .and_then(|entries| entries.get(key))
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
        {
            return Some(text.into());
        }
    }
    languages
        .values()
        .find_map(|entries| entries.get(key).and_then(Value::as_str))
        .filter(|text| !text.trim().is_empty())
        .map(String::from)
}

pub fn command(app: &AppHandle, command_id: &str) -> HostResult<(Installed, CommandInfo)> {
    let state = app.state::<AppState>();
    if state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .command_preferences
        .get(command_id)
        .is_some_and(|pref| !pref.enabled)
    {
        return Err(HostError::new("NOT_FOUND", "指令不存在或已禁用"));
    }
    let plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    for plugin in plugins.values().filter(|plugin| plugin.enabled) {
        if let Some(command) = plugin
            .commands
            .iter()
            .find(|command| command.id == command_id)
        {
            uninstall::ensure_ready(&crate::paths::root(), &plugin.package.manifest.id)?;
            return Ok((plugin.clone(), command.clone()));
        }
    }
    Err(HostError::new("NOT_FOUND", "指令不存在或已禁用"))
}

pub fn load_all(app: &AppHandle) {
    let state = app.state::<AppState>();
    let locale = active_locale(app);
    state
        .plugins
        .load_errors
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clear();
    let records = state
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .filter(|store| !store.in_memory)
        .ok_or_else(|| HostError::new("IO_ERROR", "插件数据库不可用"))
        .and_then(|store| store.plugin_records());
    let records = match records {
        Ok(records) => records,
        Err(error) => {
            log::warn!("插件安装记录读取失败，未执行激活恢复：{}", error.code);
            *state
                .plugins
                .uninstalling
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = uninstall::recover(
                &crate::paths::root(),
                None,
                &app.package_info().version.to_string(),
            )
            .into_iter()
            .map(|pending| (pending.id.clone(), pending))
            .collect();
            return;
        }
    };
    *state
        .plugins
        .uninstalling
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = uninstall::recover(
        &crate::paths::root(),
        Some(&records),
        &app.package_info().version.to_string(),
    )
    .into_iter()
    .map(|pending| (pending.id.clone(), pending))
    .collect();
    for error in activation::recover(
        &crate::paths::root(),
        &records,
        &app.package_info().version.to_string(),
    ) {
        log::warn!("插件激活恢复失败：{}", error.message);
    }
    let mut plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut load_errors = state
        .plugins
        .load_errors
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    for record in records {
        let id = record.id.clone();
        let version = record.version.clone();
        let directory = record
            .development
            .as_ref()
            .map_or(version.clone(), |registration| {
                registration.snapshot.clone()
            });
        let load = || -> HostResult<Installed> {
            if manifest::relative_path(&directory)?.components().count() != 1
                || (record.development.is_some() && !directory.starts_with("dev-"))
            {
                return Err(HostError::new("INVALID_ARGUMENT", "插件安装位置无效"));
            }
            let remote_ui = record
                .development
                .as_ref()
                .is_some_and(|registration| registration.origin.is_some());
            let package = manifest::load_dev(
                &crate::paths::root()
                    .join("plugins")
                    .join(&record.id)
                    .join(&directory),
                remote_ui,
            )?;
            if package.manifest.id != record.id || package.manifest.version != record.version {
                return Err(HostError::new("CONFLICT", "插件安装记录与构建快照不一致"));
            }
            if manifest::check_engines(&package.manifest).is_err() {
                let plugin = incompatible_installed(package, record);
                return Ok(plugin);
            }
            let document = config::load(&crate::paths::root(), &package.manifest)?;
            let commands = project(&package, &document.values, &locale)?;
            Ok(Installed {
                package,
                document,
                commands,
                permissions: record.permissions,
                scopes: record.scopes,
                enabled: record.enabled,
                source: record.source,
                development: record.development,
                compatible: true,
                incompatible: None,
            })
        };
        match load() {
            Ok(plugin) => {
                load_errors.remove(&id);
                plugins.insert(id, plugin);
            }
            Err(error) => {
                log::warn!("插件加载被拒绝：{}", error.code);
                load_errors.insert(
                    id.clone(),
                    LoadFailure {
                        code: error.code,
                        message: error.message,
                        name: stored_name(&crate::paths::root(), &id, &directory)
                            .unwrap_or_else(|| id.clone()),
                        version,
                        directory,
                    },
                );
            }
        }
    }
}

/// 语言切换后按当前语言重新投影已安装插件的指令缓存；保留动态指令，不重新加载插件包。
pub fn reproject_all(app: &AppHandle) -> HostResult<()> {
    let locale = active_locale(app);
    let state = app.state::<AppState>();
    let mut plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    for plugin in plugins.values_mut() {
        if !plugin.compatible {
            plugin.commands.clear();
            continue;
        }
        let dynamic: Vec<_> = plugin
            .commands
            .iter()
            .filter(|c| c.variant_id.as_deref() == Some("dynamic"))
            .cloned()
            .collect();
        let mut projected = project(&plugin.package, &plugin.document.values, &locale)?;
        projected.extend(dynamic);
        plugin.commands = projected;
    }
    Ok(())
}

pub fn host_only(webview: &tauri::Webview) -> HostResult<()> {
    if !matches!(webview.label(), "main" | "settings") {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "仅宿主页面可以管理插件",
        ));
    }
    Ok(())
}

fn development_json(registration: &developer::Registration) -> Value {
    json!({
        "root": crate::platform::plain_path(&registration.root).to_string_lossy(),
        "origin": registration.origin,
    })
}

#[tauri::command]
pub fn plugins_list(app: AppHandle, webview: tauri::Webview) -> HostResult<Value> {
    host_only(&webview)?;
    let (settings, recent) = preferences::availability_inputs(&app);
    // 先读语言（settings 锁）再取运行状态与 installed，避免嵌套锁。
    let locale = active_locale(&app);
    let running = sessions::running_plugins(&app);
    let state = app.state::<AppState>();
    let last_used = state
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .and_then(|store| store.last_used_by_plugin().ok())
        .unwrap_or_default();
    let plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let errors = state
        .plugins
        .config_errors
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let pending = state
        .plugins
        .uninstalling
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let failures = state
        .plugins
        .load_errors
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut rows: Vec<_> = plugins.values().filter(|plugin| !pending.contains_key(&plugin.package.manifest.id)).map(|plugin| {
        let manifest = &plugin.package.manifest;
        let name = manifest::localize(&manifest.name, &locale, &manifest.languages);
        let description = manifest.description.as_ref().map(|description| manifest::localize(description, &locale, &manifest.languages));
        let changelog = manifest.changelog.as_ref().map(|changelog| manifest::localize(changelog, &locale, &manifest.languages));
        let icon_url = icon_data_url(&plugin.package.root, &manifest.icon).unwrap_or_else(|| "/app-icon.png".into());
        if let Some(incompatible) = &plugin.incompatible {
            return json!({ "id": manifest.id, "name": name, "version": manifest.version, "description": description, "changelog": changelog, "enabled": plugin.enabled, "permissions": plugin.permissions, "source": plugin.source, "behaviorAvailability": preferences::Availability::default(), "iconUrl": icon_url, "commands": [], "settingsForm": {"fields": []}, "settings": { "revision": 0, "values": {} }, "settingsEntry": null, "http": null, "running": running.contains(&manifest.id), "lastUsedAt": last_used.get(&manifest.id).copied(), "development": plugin.development.as_ref().map(development_json), "incompatible": incompatible });
        }
        json!({ "id": manifest.id, "name": name, "version": manifest.version, "description": description, "changelog": changelog, "enabled": plugin.enabled, "permissions": plugin.permissions, "source": plugin.source, "behaviorAvailability":preferences::availability(&plugin.commands, &settings, &recent), "iconUrl": icon_url, "commands": plugin.commands, "http": http::summary(plugin), "settingsForm": plugin_settings_form(manifest), "settings": { "revision": plugin.document.revision, "values": plugin.document.values }, "settingsError": errors.get(&manifest.id), "settingsEntry": manifest.settings_entry, "running": running.contains(&manifest.id), "lastUsedAt": last_used.get(&manifest.id).copied(), "development": plugin.development.as_ref().map(development_json) })
    }).collect();
    rows.extend(pending.values().map(|pending| json!({"id":pending.id,"name":pending.name,"version":pending.version,"description":null,"enabled":false,"permissions":[],"behaviorAvailability":preferences::Availability::default(),"iconUrl":"/app-icon.png","commands":[],"settingsForm":{"fields":[]},"settings":{"revision":0,"values":{}},"settingsEntry":null,"running":false,"uninstallPending":{"removeData":pending.remove_data,"error":pending.error}})));
    rows.extend(failures.iter().filter(|(id, _)| !pending.contains_key(*id)).map(|(id, failure)| json!({"id":id,"name":failure.name,"version":failure.version,"description":null,"enabled":false,"permissions":[],"behaviorAvailability":preferences::Availability::default(),"iconUrl":"/app-icon.png","commands":[],"settingsForm":{"fields":[]},"settings":{"revision":0,"values":{}},"settingsEntry":null,"running":false,"broken":{"code":failure.code,"message":failure.message,"installedVersion":failure.version}})));
    Ok(json!(rows))
}

#[tauri::command]
pub async fn plugins_stop(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
) -> HostResult<()> {
    host_only(&webview)?;
    sessions::stop(&app, &plugin_id).await
}

#[tauri::command]
pub fn plugins_commands(app: AppHandle, webview: tauri::Webview) -> HostResult<Vec<CommandInfo>> {
    host_only(&webview)?;
    let state = app.state::<AppState>();
    let preferences = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .command_preferences
        .clone();
    let plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    Ok(plugins
        .values()
        .filter(|plugin| plugin.enabled)
        .flat_map(|plugin| {
            let development = plugin.development.is_some();
            plugin
                .commands
                .iter()
                .cloned()
                .map(move |mut command| {
                    command.development = development;
                    command
                })
                .collect::<Vec<_>>()
        })
        .filter(|command| preferences.get(&command.id).is_none_or(|pref| pref.enabled))
        .collect())
}

// 调用方持有插件 mutation；恢复、投影与发布共同完成后才能开始下一笔修改。
pub(crate) fn recover_settings(app: &AppHandle, plugin_id: &str) -> HostResult<()> {
    let root = crate::paths::root();
    let item = crate::config_write::Item::Plugin(plugin_id);
    let Some(pending) = crate::config_write::pending(&root, item)? else {
        return Ok(());
    };
    activation::ensure_ready(&root, plugin_id)?;
    let plugin = installed(app, plugin_id)?;
    let document = config::checked_document(&plugin.package.manifest, &pending)?;
    let commands = project(&plugin.package, &document.values, &active_locale(app))?;
    crate::config_write::recover(&root, item, |value| {
        config::checked_document(&plugin.package.manifest, value)?;
        if value != &pending {
            return Err(HostError::new("CONFLICT", "待恢复插件配置已改变"));
        }
        Ok(())
    })?
    .ok_or_else(|| HostError::new("CONFLICT", "待恢复插件配置已改变"))?;
    let state = app.state::<AppState>();
    let mut plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let current = plugins
        .get_mut(plugin_id)
        .ok_or_else(|| HostError::new("NOT_FOUND", "插件已移除"))?;
    let dynamic: Vec<_> = current
        .commands
        .iter()
        .filter(|c| c.variant_id.as_deref() == Some("dynamic"))
        .cloned()
        .collect();
    current.document = document.clone();
    current.commands = commands;
    current.commands.extend(dynamic);
    drop(plugins);
    crate::quick_actions::refresh_plugins(app);
    sessions::broadcast_plugin(
        app,
        plugin_id,
        "settings",
        &json!({"revision":document.revision,"values":document.values}),
    );
    let _ = app.emit("plugins:changed", ());
    Ok(())
}

pub fn save_settings(
    app: &AppHandle,
    plugin_id: &str,
    values: &Value,
    expected: u64,
) -> HostResult<Value> {
    let state = app.state::<AppState>();
    let _mutation = {
        let mut guard = None;
        for attempt in 0..50 {
            if let Ok(lock) = state.plugins.mutation.try_lock() {
                guard = Some(lock);
                break;
            }
            if attempt < 49 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        guard.ok_or_else(|| HostError::new("CONFLICT", "正在更改插件，请稍后保存"))?
    };
    recover_settings(app, plugin_id)?;
    // 先读语言（settings 锁）再锁 installed：加锁顺序固定为 settings → installed。
    let locale = active_locale(app);
    let mut plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let plugin = plugins
        .get_mut(plugin_id)
        .ok_or_else(|| HostError::new("NOT_FOUND", "插件不存在"))?;
    ensure_compatible(plugin)?;
    let values = http::normalize_origins(&plugin.package.manifest, values)?;
    let commands = project(&plugin.package, &values, &locale)?;
    http::resolve(&plugin.package.manifest, &values)?;
    let document = config::save(
        &crate::paths::root(),
        &plugin.package.manifest,
        &plugin.document,
        &values,
        expected,
    )?;
    let dynamic: Vec<_> = plugin
        .commands
        .iter()
        .filter(|c| c.variant_id.as_deref() == Some("dynamic"))
        .cloned()
        .collect();
    plugin.commands = commands;
    plugin.commands.extend(dynamic);
    plugin.document = document;
    let snapshot =
        json!({ "revision": plugin.document.revision, "values": plugin.document.values });
    drop(plugins);
    crate::quick_actions::refresh_plugins(app);
    sessions::broadcast_plugin(app, plugin_id, "settings", &snapshot);
    let _ = app.emit("plugins:changed", ());
    Ok(snapshot)
}

pub(crate) fn plugin_option_field_scopes(
    app: &AppHandle,
    plugin_id: &str,
) -> std::collections::HashMap<String, String> {
    let mut result = std::collections::HashMap::new();
    let state = app.state::<AppState>();
    let plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let Some(plugin) = plugins.get(plugin_id) else {
        return result;
    };
    if let Some(fields) = plugin
        .package
        .manifest
        .settings_form
        .get("fields")
        .and_then(Value::as_array)
    {
        for field in fields {
            let Some(key) = field.get("key").and_then(Value::as_str) else {
                continue;
            };
            if field.get("type").and_then(Value::as_str) == Some("password") {
                result.insert(key.to_string(), "local".to_string());
                continue;
            }
            let scope = field
                .get("syncScope")
                .and_then(Value::as_str)
                .unwrap_or("global");
            result.insert(key.to_string(), scope.to_string());
        }
    }
    result
}

pub(crate) fn plugin_option_defaults(
    app: &AppHandle,
    plugin_id: &str,
) -> serde_json::Map<String, Value> {
    let state = app.state::<AppState>();
    let plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    plugins
        .get(plugin_id)
        .and_then(|plugin| plugin.package.manifest.settings_defaults.as_object())
        .cloned()
        .unwrap_or_default()
}

pub(crate) fn apply_workspace_option_field(
    app: &AppHandle,
    plugin_id: &str,
    field_key: &str,
    next: Option<&Value>,
) -> HostResult<bool> {
    let current = {
        let state = app.state::<AppState>();
        let plugins = state
            .plugins
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        plugins
            .get(plugin_id)
            .filter(|plugin| plugin.compatible)
            .map(|plugin| {
                (
                    plugin.document.revision,
                    plugin.document.values.clone(),
                    plugin.package.manifest.settings_defaults.clone(),
                )
            })
    };
    let Some((revision, mut values, defaults)) = current else {
        return Ok(false);
    };
    let Some(obj) = values.as_object_mut() else {
        return Ok(false);
    };
    match next {
        Some(val) => {
            if obj.get(field_key) == Some(val) {
                return Ok(true);
            }
            obj.insert(field_key.to_string(), val.clone());
        }
        None => {
            if let Some(default_val) = defaults.get(field_key) {
                if obj.get(field_key) == Some(default_val) {
                    return Ok(true);
                }
                obj.insert(field_key.to_string(), default_val.clone());
            } else if obj.remove(field_key).is_none() {
                return Ok(true);
            }
        }
    }
    save_settings(app, plugin_id, &values, revision)?;
    Ok(true)
}

#[tauri::command]
pub async fn plugins_settings_save(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
    values: Value,
    expected_revision: u64,
) -> HostResult<Value> {
    host_only(&webview)?;
    let snapshot = save_settings(&app, &plugin_id, &values, expected_revision)?;
    crate::workspace::notify_local_change(&app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn plugins_pick(
    app: AppHandle,
    webview: tauri::Webview,
    directory: bool,
) -> HostResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    host_only(&webview)?;
    let _dialog_guard = bridge::DialogGuard::new(&app, webview.window().label());
    let owner = webview.window();
    let dialog = app
        .dialog()
        .file()
        .set_parent(&owner)
        .set_title(if directory {
            "选择插件构建目录"
        } else {
            "选择插件包"
        });
    let (sender, receiver) = tokio::sync::oneshot::channel();
    if directory {
        dialog.pick_folder(move |path| {
            let _ = sender.send(path);
        });
    } else {
        dialog
            .add_filter("Sol 插件", &["zip"])
            .pick_file(move |path| {
                let _ = sender.send(path);
            });
    }
    let path = receiver
        .await
        .map_err(|_| HostError::new("CANCELLED", "选择器已关闭"))?;
    Ok(path
        .and_then(|path| path.into_path().ok())
        .map(|path| path.to_string_lossy().into_owned()))
}

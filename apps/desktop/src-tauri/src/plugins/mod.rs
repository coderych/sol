mod activation;
pub mod assets;
mod audio;
pub mod bridge;
pub mod command_calls;
pub mod config;
pub mod config_watch;
pub mod developer;
pub mod distribution;
pub mod files;
pub mod http;
mod icons;
pub mod idle;
pub(crate) mod image_pin;
pub(crate) mod images;
mod input;
mod logging;
pub mod manifest;
pub mod market;
mod media_capabilities;
pub mod menus;
pub mod network;
mod notification;
pub(crate) mod ocr;
mod os_permissions;
pub mod preferences;
pub mod process;
pub mod protocol;
pub mod record;
mod rounded;
pub(crate) mod screen;
pub mod script;
pub(crate) mod scroll;
pub mod secrets;
pub mod sessions;
mod store;
mod system;
#[cfg(test)]
mod tests;
pub mod theme;
mod uninstall;

use crate::error::{HostError, HostResult};
use crate::state::AppState;
use manifest::{Command, Package};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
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
    pub role: Option<String>,
    pub variant_id: Option<String>,
    #[serde(skip)]
    pub command: Command,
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
    pub official: bool,
    pub development: Option<developer::Registration>,
}

#[derive(Default)]
pub struct Registry {
    pub installed: Mutex<HashMap<String, Installed>>,
    pub sessions: Mutex<sessions::Sessions>,
    preference_dialogs: Mutex<HashMap<String, bridge::DialogGuard>>,
    menu_dialogs: Mutex<HashMap<String, menus::OpenMenu>>,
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
    pub screen_picker: tokio::sync::Mutex<()>,
    pub(crate) pickers: Mutex<HashMap<String, screen::picker::Pending>>,
    pub notifications: Mutex<notification::Quota>,
    logs: Mutex<logging::Quota>,
    os_permission_requests: Mutex<os_permissions::Requests>,
    pub config_errors: Mutex<HashMap<String, String>>,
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

pub fn project(package: &Package, values: &Value) -> HostResult<Vec<CommandInfo>> {
    project_manifest(&package.manifest, values)
}

pub(super) fn project_manifest(
    manifest: &manifest::Manifest,
    values: &Value,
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
        icon_url: package_url(
            &manifest.id,
            command.icon.as_deref().unwrap_or(&manifest.icon),
        ),
        role: command.role.clone(),
        variant_id: variant.map(String::from),
        command: command.clone(),
    };
    let mut commands: Vec<_> = manifest
        .commands
        .iter()
        .map(|command| make(command, None, &command.name, command.matches.clone()))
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
            let mut matches = template.matches.clone().unwrap_or_default();
            if let Some(rules) = item.get("matches") {
                let rules = rules.as_array().ok_or_else(|| {
                    HostError::new("INVALID_ARGUMENT", "动态指令 matches 必须为数组")
                })?;
                for rule in rules {
                    manifest::validate_match(rule)?;
                    matches.push(rule.clone());
                }
            }
            commands.push(make(template, Some(variant), name, Some(matches)));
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
    for record in records {
        let load = || -> HostResult<Installed> {
            let directory = record
                .development
                .as_ref()
                .map_or(record.version.as_str(), |registration| {
                    registration.snapshot.as_str()
                });
            if manifest::relative_path(directory)?.components().count() != 1
                || (record.development.is_some() && !directory.starts_with("dev-"))
            {
                return Err(HostError::new("INVALID_ARGUMENT", "插件安装位置无效"));
            }
            let package = manifest::load(
                &crate::paths::root()
                    .join("plugins")
                    .join(&record.id)
                    .join(directory),
                &app.package_info().version.to_string(),
            )?;
            if package.manifest.id != record.id || package.manifest.version != record.version {
                return Err(HostError::new("CONFLICT", "插件安装记录与构建快照不一致"));
            }
            let document = config::load(&crate::paths::root(), &package.manifest)?;
            let commands = project(&package, &document.values)?;
            Ok(Installed {
                package,
                document,
                commands,
                permissions: record.permissions,
                scopes: record.scopes,
                enabled: record.enabled,
                source: record.source,
                official: false,
                development: record.development,
            })
        };
        match load() {
            Ok(plugin) => {
                plugins.insert(record.id, plugin);
            }
            Err(error) => log::warn!("插件加载被拒绝：{}", error.code),
        }
    }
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

#[tauri::command]
pub fn plugins_list(app: AppHandle, webview: tauri::Webview) -> HostResult<Value> {
    host_only(&webview)?;
    let (settings, recent) = preferences::availability_inputs(&app);
    let state = app.state::<AppState>();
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
    let mut rows: Vec<_> = plugins.values().filter(|plugin| !pending.contains_key(&plugin.package.manifest.id)).map(|plugin| json!({ "id": plugin.package.manifest.id, "name": plugin.package.manifest.name, "version": plugin.package.manifest.version, "description": plugin.package.manifest.description, "enabled": plugin.enabled, "permissions": plugin.permissions, "source": plugin.source, "official": plugin.official, "behaviorAvailability":preferences::availability(&plugin.commands, &settings, &recent), "iconUrl": package_url(&plugin.package.manifest.id, &plugin.package.manifest.icon), "commands": plugin.commands, "http": http::summary(plugin), "settingsSchema": plugin.package.manifest.settings_schema, "settings": { "revision": plugin.document.revision, "values": plugin.document.values }, "settingsError": errors.get(&plugin.package.manifest.id), "settingsEntry": plugin.package.manifest.settings_entry })).collect();
    rows.extend(pending.values().map(|pending| json!({"id":pending.id,"name":pending.name,"version":pending.version,"description":null,"enabled":false,"permissions":[],"official":false,"behaviorAvailability":preferences::Availability::default(),"iconUrl":"/app-icon.png","commands":[],"settingsSchema":{},"settings":{"revision":0,"values":{}},"settingsEntry":null,"uninstallPending":{"removeData":pending.remove_data,"error":pending.error}})));
    Ok(json!(rows))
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
        .flat_map(|plugin| plugin.commands.clone())
        .filter(|command| preferences.get(&command.id).is_none_or(|pref| pref.enabled))
        .collect())
}

// 调用方持有插件 mutation；恢复、投影与发布共同完成后才能开始下一笔修改。
pub(super) fn recover_settings(app: &AppHandle, plugin_id: &str) -> HostResult<()> {
    let root = crate::paths::root();
    let item = crate::config_write::Item::Plugin(plugin_id);
    let Some(pending) = crate::config_write::pending(&root, item)? else {
        return Ok(());
    };
    activation::ensure_ready(&root, plugin_id)?;
    let plugin = installed(app, plugin_id)?;
    let document = config::checked_document(&plugin.package.manifest, &pending)?;
    let commands = project(&plugin.package, &document.values)?;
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
    current.document = document.clone();
    current.commands = commands;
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
    let _mutation = state
        .plugins
        .mutation
        .try_lock()
        .map_err(|_| HostError::new("CONFLICT", "正在更改插件，请稍后保存"))?;
    recover_settings(app, plugin_id)?;
    let mut plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let plugin = plugins
        .get_mut(plugin_id)
        .ok_or_else(|| HostError::new("NOT_FOUND", "插件不存在"))?;
    let commands = project(&plugin.package, values)?;
    let document = config::save(
        &crate::paths::root(),
        &plugin.package.manifest,
        &plugin.document,
        values,
        expected,
    )?;
    plugin.commands = commands;
    plugin.document = document;
    let snapshot =
        json!({ "revision": plugin.document.revision, "values": plugin.document.values });
    drop(plugins);
    crate::quick_actions::refresh_plugins(app);
    sessions::broadcast_plugin(app, plugin_id, "settings", &snapshot);
    let _ = app.emit("plugins:changed", ());
    Ok(snapshot)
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
    save_settings(&app, &plugin_id, &values, expected_revision)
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

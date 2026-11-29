use super::{Area, Key, Snapshot, clipboard, digest, invalid};
use crate::{
    clipboard::history,
    error::{HostError, HostResult},
    plugins,
    settings::Settings,
    state::AppState,
};
use serde_json::{Value, json};
use std::sync::LazyLock;
use tauri::{AppHandle, Manager};

const FIELDS: &[(&str, &str)] = &[
    ("theme", "theme"),
    ("language", "language"),
    ("blur_policy", "blurPolicy"),
    ("blur_delay_ms", "blurDelayMs"),
    ("auto_paste_seconds", "autoPasteSeconds"),
    ("clear_query_after_launch", "clearQueryAfterLaunch"),
    ("space_to_open", "spaceToOpen"),
    ("clear_search_idle", "clearSearchIdle"),
    ("return_to_search", "returnToSearch"),
    (
        "return_to_search_after_execute",
        "returnToSearchAfterExecute",
    ),
    ("plugin_escape_behavior", "pluginEscapeBehavior"),
    ("plugin_session_idle_minutes", "pluginSessionIdleMinutes"),
    ("show_hotkey_hint", "showHotkeyHint"),
    ("show_result_path", "showResultPath"),
    ("show_host_commands", "showHostCommands"),
    ("show_recent", "showRecent"),
    ("display_mode", "displayMode"),
    ("max_results", "maxResults"),
    ("animations_enabled", "animationsEnabled"),
    ("placeholder", "placeholder"),
];
static DEFAULTS: LazyLock<Value> = LazyLock::new(|| json!(Settings::default()));

pub fn preference(name: &str) -> Option<&'static str> {
    FIELDS
        .iter()
        .find_map(|&(name_in_cloud, name_in_host)| (name == name_in_cloud).then_some(name_in_host))
}

fn preferences(values: &Value) -> Snapshot {
    let mut result = Snapshot::default();
    for &(key, field) in FIELDS {
        if values[field] != DEFAULTS[field] {
            result.add(vec![key.into()], values[field].clone());
        }
    }
    result
}

fn schema(plugin: &plugins::Installed) -> String {
    digest(
        plugins::config::ordinary_schema(&plugin.package.manifest.settings_schema)
            .to_string()
            .as_bytes(),
    )
}

fn options(plugin: &plugins::Installed) -> Option<Value> {
    (plugin.document.values != plugin.package.manifest.settings_defaults)
        .then(|| json!({"schema":schema(plugin), "values":plugin.document.values}))
}

pub fn read(app: &AppHandle, area: Area) -> HostResult<Snapshot> {
    let state = app.state::<AppState>();
    let mut result = Snapshot::default();
    match area {
        Area::Preferences => {
            let _mutation = state
                .settings_mutation
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            crate::settings_service::recover_pending(app, &state)?;
            crate::settings_service::reload_external_inner(app, &state)?;
            let settings = state
                .settings
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            return Ok(preferences(&json!(settings.value)));
        }
        Area::Installations | Area::Options | Area::Entries => {
            let _mutation = state.plugins.mutation.try_lock().map_err(|_| changed())?;
            if area == Area::Options {
                let ids: Vec<String> = state
                    .plugins
                    .installed
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .iter()
                    .filter(|(_, plugin)| is_portable(plugin))
                    .map(|(id, _)| id.clone())
                    .collect();
                for id in ids {
                    plugins::recover_settings(app, &id)?;
                }
            }
            {
                let installed = state
                    .plugins
                    .installed
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                for (id, plugin) in &*installed {
                    let key = vec![id.clone()];
                    if area == Area::Installations {
                        if !is_portable(plugin) {
                            // Development registrations and incompatible builds are local to this device.
                            result.unavailable.insert(key);
                            continue;
                        }
                        match plugins::distribution::sync_archive(&plugin.package.root) {
                            Ok((path, hash)) => {
                                result.files.insert(key.clone(), path);
                                result.add(key, json!({"version":plugin.package.manifest.version,"enabled":plugin.enabled,"sha256":hash}));
                            }
                            Err(_) => {
                                result.unavailable.insert(key);
                            }
                        }
                    } else if is_portable(plugin) {
                        result.plugins.insert(id.clone());
                        if area == Area::Options
                            && let Some(values) = options(plugin)
                        {
                            result.add(key, values);
                        }
                    }
                }
                // A failed package load is not a local uninstall.
                for id in state
                    .plugins
                    .load_errors
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .keys()
                {
                    result.ignored.insert(vec![id.clone()]);
                }
            }
            if area == Area::Entries {
                history::with_store(app, |store| {
                    let connection = store
                        .connection
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    for id in result.plugins.clone() {
                        let mut statement = connection
                            .prepare("SELECT key,value_json FROM plugin_storage WHERE plugin_id=?1")
                            .map_err(history::io)?;
                        for row in statement
                            .query_map([&id], |row| {
                                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                            })
                            .map_err(history::io)?
                        {
                            let (key, raw) = row.map_err(history::io)?;
                            let value: Value = serde_json::from_str(&raw).map_err(invalid)?;
                            result.add(vec![id.clone(), key], json!({"value":value}));
                        }
                    }
                    Ok(())
                })?;
            }
        }
        Area::Clipboard => {
            return history::with_store(app, |store| {
                clipboard::snapshot(
                    &store
                        .connection
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()),
                    &history::asset_root(),
                )
            });
        }
    }
    Ok(result)
}

fn is_portable(plugin: &plugins::Installed) -> bool {
    plugin.compatible && plugin.development.is_none()
}

fn changed() -> HostError {
    HostError::new("WORKSPACE_RETRY", "本机数据正在修改，下轮同步会重试")
}

#[derive(PartialEq)]
pub enum Applied {
    Yes,
    Retry,
    ReviewPlugin,
}

pub async fn write(
    app: &AppHandle,
    area: Area,
    key: &Key,
    before: (Option<&Value>, bool),
    body: Option<&Value>,
    staging: Option<&std::path::Path>,
) -> HostResult<Applied> {
    let (before, keep_cloud_clip) = before;
    let state = app.state::<AppState>();
    let id = &key[0];
    let applied = match area {
        Area::Preferences => {
            let field = preference(id).ok_or_else(|| invalid("preference key"))?;
            crate::settings_service::apply_workspace_field(
                app,
                &state,
                field,
                before.unwrap_or(&DEFAULTS[field]),
                body.unwrap_or(&DEFAULTS[field]),
            )?
        }
        Area::Installations => {
            let Some((previous, next)) = before.zip(body) else {
                return Ok(Applied::ReviewPlugin);
            };
            let version = next["version"]
                .as_str()
                .ok_or_else(|| invalid("plugin version"))?;
            let hash = next["sha256"]
                .as_str()
                .filter(|hash| super::is_digest(hash))
                .ok_or_else(|| invalid("package hash"))?;
            if previous["version"] != version || previous["sha256"] != hash {
                return Ok(Applied::ReviewPlugin);
            }
            let enabled = next["enabled"]
                .as_bool()
                .ok_or_else(|| invalid("plugin state"))?;
            let earlier = previous["enabled"]
                .as_bool()
                .ok_or_else(|| invalid("plugin state"))?;
            plugins::distribution::set_enabled(app, id, enabled, Some((version, earlier, hash)))
                .await?
        }
        Area::Options => {
            let Ok(plugin) = plugins::installed(app, id) else {
                return Ok(Applied::ReviewPlugin);
            };
            if !is_portable(&plugin) || body.is_some_and(|body| body["schema"] != schema(&plugin)) {
                return Ok(Applied::ReviewPlugin);
            }
            if options(&plugin).as_ref() != before {
                return Ok(Applied::Retry);
            }
            let manifest = &plugin.package.manifest;
            let next = body.map_or(&manifest.settings_defaults, |body| &body["values"]);
            if plugins::http::resolve(manifest, next)?
                != plugins::http::resolve(manifest, &plugin.document.values)?
            {
                return Ok(Applied::ReviewPlugin);
            }
            plugins::save_settings(app, id, next, plugin.document.revision)?;
            true
        }
        Area::Entries => {
            let _mutation = state.plugins.mutation.try_lock().map_err(|_| changed())?;
            if !plugins::installed(app, id).is_ok_and(|plugin| is_portable(&plugin)) {
                return Ok(Applied::ReviewPlugin);
            }
            let value = body
                .map(|body| body.get("value").ok_or_else(|| invalid("plugin entry")))
                .transpose()?;
            history::with_store(app, |store| {
                store.apply_workspace_entry(
                    id,
                    &key[1],
                    before.and_then(|body| body.get("value")),
                    value,
                )
            })?
        }
        Area::Clipboard => {
            let clip = body.map(clipboard::Clip::decode).transpose()?;
            let limits = state
                .settings
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .value
                .clipboard_history
                .clone();
            history::with_store(app, |store| {
                let mut db = store.connection.lock().unwrap_or_else(|e| e.into_inner());
                if staging.is_some()
                    && let Some(clip) = &clip
                    && !clip.fits_device(&db, id, &limits)?
                {
                    return Err(HostError::new("QUOTA_EXCEEDED", "本机剪贴板快照空间不足"));
                }
                clipboard::apply(
                    &mut db,
                    &history::asset_root(),
                    id,
                    before,
                    clip.as_ref(),
                    staging,
                    keep_cloud_clip,
                )
            })?
        }
    };
    Ok(if applied {
        Applied::Yes
    } else {
        Applied::Retry
    })
}

pub fn too_old(app: &AppHandle, clip: &clipboard::Clip) -> bool {
    let settings = &app.state::<AppState>();
    let days = settings
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .clipboard_history
        .retention_days;
    !clip.pinned && clip.copied_at < plugins::now().saturating_sub(days * 86_400_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_only_changed_portable_fields() {
        let mut values = DEFAULTS.clone();
        values["theme"] = json!("dark");
        values["fileSearchDirectories"] = json!(["C:/private"]);
        values["pluginSources"] = json!([{"url":"http://private"}]);
        values["hotkey"] = json!("Ctrl+T");
        let fields = preferences(&values);
        assert_eq!(fields.values.len(), 1);
        assert_eq!(fields.values[&vec!["theme".into()]], "dark");
    }
}

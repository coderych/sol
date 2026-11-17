use super::{archive, database, restore};
use crate::{
    error::{HostError, HostResult},
    plugins::{config, manifest},
    state::AppState,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Manager};

#[derive(Default)]
pub struct State {
    drafts: Mutex<HashMap<String, Prepared>>,
    restore: Mutex<()>,
}
pub(super) struct Prepared {
    pub root: PathBuf,
    pub manifest: archive::Manifest,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    token: String,
    app_version: String,
    created_at: u64,
    files: usize,
    plugins: usize,
    assets: usize,
}

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "备份读取或保存失败，原数据保持不变")
}
fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "备份配置、安装记录或资产引用无效")
}
pub(super) fn staging_root(root: &Path) -> HostResult<PathBuf> {
    let path = root.join(".backup");
    std::fs::create_dir_all(&path).map_err(io)?;
    let actual = crate::plugins::files::checked(&path)?;
    if actual.parent() != Some(root.canonicalize().map_err(io)?.as_path()) {
        return Err(invalid());
    }
    Ok(path)
}
fn temporary() -> HostResult<PathBuf> {
    let root = staging_root(&crate::paths::root())?.join(crate::plugins::id("stage"));
    std::fs::create_dir_all(&root).map_err(io)?;
    Ok(root)
}
pub(super) fn cleanup(path: &Path) {
    if let (Ok(parent), Ok(target)) = (
        staging_root(&crate::paths::root()).and_then(|path| path.canonicalize().map_err(io)),
        crate::plugins::files::checked(path),
    ) && target.starts_with(&parent)
        && target != parent
    {
        let _ = std::fs::remove_dir_all(target);
    }
}
pub(super) fn json(file: &Path) -> HostResult<Value> {
    if file.metadata().map_err(io)?.len() > 1024 * 1024 {
        return Err(invalid());
    }
    serde_json::from_slice(&std::fs::read(crate::plugins::files::checked(file)?).map_err(io)?)
        .map_err(|_| invalid())
}
fn fingerprint(file: &Path) -> HostResult<(u64, String)> {
    let mut input = std::fs::File::open(crate::plugins::files::checked(file)?).map_err(io)?;
    archive::copy(&mut input, &mut std::io::sink(), 1024 * 1024)
}
fn stored_manifest(mut value: Value) -> HostResult<manifest::Manifest> {
    // 安装表保存 Rust 结构，Option::None 序列化为 null；公开清单省略这些字段。
    for name in ["description", "minHostVersion", "settingsEntry", "scopes"] {
        if value.get(name).is_some_and(Value::is_null) {
            value.as_object_mut().ok_or_else(invalid)?.remove(name);
        }
    }
    for collection in ["commands", "commandTemplates"] {
        if let Some(commands) = value.get_mut(collection).and_then(Value::as_array_mut) {
            for command in commands {
                for name in [
                    "icon",
                    "runtime",
                    "handler",
                    "entry",
                    "presentation",
                    "instance",
                    "detachable",
                    "afterSuccess",
                    "role",
                    "matches",
                    "argsSchema",
                    "resultSchema",
                    "itemsSetting",
                ] {
                    if command.get(name).is_some_and(Value::is_null) {
                        command.as_object_mut().ok_or_else(invalid)?.remove(name);
                    }
                }
            }
        }
    }
    manifest::validate_schema(
        &serde_json::from_str(manifest::SCHEMA).expect("内置清单 schema"),
        &value,
    )?;
    let manifest: manifest::Manifest = serde_json::from_value(value).map_err(|_| invalid())?;
    config::validate_secrets(&manifest.settings_schema)?;
    Ok(manifest)
}
pub(super) fn validate(root: &Path, files: &[archive::File]) -> HostResult<(usize, usize)> {
    let settings = json(&root.join("settings.json"))?;
    crate::settings::checked_recovery_document(&settings)?;
    let connection = database::read(&root.join("sol.db"))?;
    database::check_exported(&connection)?;
    let mut manifests = HashMap::new();
    let mut query = connection
        .prepare("SELECT id,version,manifest_json FROM installed_plugin")
        .map_err(io)?;
    let rows = query
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(io)?;
    for row in rows {
        let (id, version, raw) = row.map_err(io)?;
        let manifest = stored_manifest(serde_json::from_str(&raw).map_err(|_| invalid())?)?;
        if manifest.id != id
            || manifest.version != version
            || semver::Version::parse(&version).is_err()
        {
            return Err(invalid());
        }
        manifests.insert(id, manifest);
    }
    for file in files
        .iter()
        .filter(|file| file.path.starts_with("plugin-settings/"))
    {
        let document = config::read(&root.join(&file.path))?;
        if file.path != format!("plugin-settings/{}.json", document.plugin_id)
            || document.settings_version == 0
            || !document.values.is_object()
            || !document.secret_refs.is_empty()
        {
            return Err(invalid());
        }
        if let Some(manifest) = manifests.get(&document.plugin_id) {
            if document.settings_version != manifest.settings_version {
                return Err(invalid());
            }
            manifest::validate_schema(
                &config::ordinary_schema(&manifest.settings_schema),
                &document.values,
            )?;
        }
    }
    if manifests.keys().any(|id| {
        !files
            .iter()
            .any(|file| file.path == format!("plugin-settings/{id}.json"))
    }) {
        return Err(invalid());
    }
    let mut assets = connection
        .prepare("SELECT id,relative_path,byte_size,content_hash FROM asset")
        .map_err(io)?;
    let rows = assets
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(io)?;
    let mut asset_count = 0;
    for row in rows {
        let (id, path, size, hash) = row.map_err(io)?;
        let file = files
            .iter()
            .find(|file| file.path == format!("assets/{path}"))
            .ok_or_else(invalid)?;
        if path != id
            || !(0..=128 * 1024 * 1024).contains(&size)
            || file.size != size as u64
            || !file.sha256.eq_ignore_ascii_case(&hash)
        {
            return Err(invalid());
        }
        asset_count += 1;
    }
    if files
        .iter()
        .filter(|file| file.path.starts_with("assets/"))
        .count()
        != asset_count
    {
        return Err(invalid());
    }
    Ok((manifests.len(), asset_count))
}

fn snapshot(app: &AppHandle, root: &Path) -> HostResult<()> {
    let state = app.state::<AppState>();
    let _settings_mutation = state
        .settings_mutation
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    crate::settings_service::recover_pending(app, &state)?;
    crate::settings_service::reload_external_inner(app, &state)?;
    let plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    for id in plugins.keys() {
        crate::plugins::recover_settings(app, id)?;
    }
    let mut originals = Vec::new();
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let value = json!({"schemaVersion":crate::settings::SETTINGS_VERSION,"revision":settings.revision,"values":settings.value});
    if settings.file.exists() {
        originals.push((settings.file.clone(), fingerprint(&settings.file)?));
    }
    crate::config_write::write_atomic(&root.join("settings.json"), &value)?;
    drop(settings);
    for directory in [
        crate::paths::root().join("config"),
        crate::paths::root().join("plugin-settings"),
    ] {
        if !directory.exists() {
            continue;
        }
        for entry in std::fs::read_dir(directory).map_err(io)? {
            let file = entry.map_err(io)?.path();
            if matches!(
                file.extension().and_then(|extension| extension.to_str()),
                Some("activation" | "uninstall")
            ) {
                return Err(HostError::new(
                    "CONFLICT",
                    "插件激活或卸载尚待恢复，本次备份已停止",
                ));
            }
            if file.extension().and_then(|extension| extension.to_str()) != Some("json") {
                continue;
            }
            let id = file
                .file_stem()
                .and_then(|id| id.to_str())
                .ok_or_else(invalid)?
                .to_string();
            if !crate::settings::is_plugin_command(&format!("{id}:check")) {
                return Err(invalid());
            }
            let raw = fingerprint(&file)?;
            let mut document = config::read(&file)?;
            if document.plugin_id.is_empty() {
                document.plugin_id = id.clone();
            }
            if document.plugin_id != id {
                return Err(invalid());
            }
            document.secret_refs.clear();
            crate::config_write::write_atomic(
                &config::path(root, &id),
                &serde_json::to_value(document).map_err(io)?,
            )?;
            originals.push((file, raw));
        }
    }
    // collect 的锁顺序为资产持有 -> 数据库；整个快照与文件复制期间保持同一顺序。
    let _assets = state
        .plugins
        .assets
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let store = state
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let store = store
        .as_ref()
        .filter(|store| !store.in_memory)
        .ok_or_else(|| io("database"))?;
    database::export(
        &store
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
        &root.join("snapshot.db"),
        &root.join("sol.db"),
    )?;
    let connection = database::read(&root.join("sol.db"))?;
    let mut query = connection
        .prepare("SELECT relative_path,byte_size,content_hash FROM asset")
        .map_err(io)?;
    let rows = query
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(io)?;
    for row in rows {
        let (path, size, expected) = row.map_err(io)?;
        if !path
            .strip_prefix("asset-")
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
            || !(0..=128 * 1024 * 1024).contains(&size)
        {
            return Err(invalid());
        }
        let target = root.join("assets").join(&path);
        std::fs::create_dir_all(target.parent().unwrap()).map_err(io)?;
        let mut input = std::fs::File::open(crate::plugins::files::checked(
            &crate::paths::root().join("assets").join(&path),
        )?)
        .map_err(io)?;
        let mut output = std::fs::File::create_new(&target).map_err(io)?;
        let (actual_size, hash) = archive::copy(&mut input, &mut output, size as u64)?;
        if actual_size != size as u64 || hash != expected {
            return Err(invalid());
        }
        output.sync_all().map_err(io)?;
    }
    for (path, raw) in originals {
        if fingerprint(&path)? != raw {
            return Err(HostError::new(
                "CONFLICT",
                "快照期间配置文件被修改，请重新备份",
            ));
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn backups_export(
    app: AppHandle,
    webview: tauri::Webview,
    path: String,
) -> HostResult<Value> {
    crate::plugins::host_only(&webview)?;
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = temporary()?;
        let destination = PathBuf::from(path);
        let temporary_file = destination.parent().ok_or_else(invalid)?.join(crate::plugins::id(".backup"));
        let result = (|| {
            if !destination.is_absolute() { return Err(invalid()); }
            snapshot(&app, &root)?;
            let manifest = archive::pack(&root, &temporary_file, &app.package_info().version.to_string())?;
            validate(&root, &manifest.files)?;
            std::fs::hard_link(&temporary_file, &destination).map_err(|error| if error.kind() == std::io::ErrorKind::AlreadyExists { HostError::new("CONFLICT", "备份目标已存在，请选择新文件名") } else { io(error) })?;
            Ok(json!({"path":destination,"files":manifest.files.len(),"bytes":destination.metadata().map_err(io)?.len()}))
        })();
        let _ = std::fs::remove_file(temporary_file);
        cleanup(&root);
        result
    }).await.map_err(io)?
}

#[tauri::command]
pub async fn backups_prepare(
    app: AppHandle,
    webview: tauri::Webview,
    path: String,
) -> HostResult<Preview> {
    crate::plugins::host_only(&webview)?;
    tauri::async_runtime::spawn_blocking(move || {
        let root = temporary()?;
        let result = (|| {
            let manifest = archive::unpack(Path::new(&path), &root)?;
            let (plugins, assets) = validate(&root, &manifest.files)?;
            let token = crate::plugins::id("restore");
            let preview = Preview {
                token: token.clone(),
                app_version: manifest.app_version.clone(),
                created_at: manifest.created_at,
                files: manifest.files.len(),
                plugins,
                assets,
            };
            app.state::<AppState>()
                .backup
                .drafts
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .insert(
                    token.clone(),
                    Prepared {
                        root: root.clone(),
                        manifest,
                    },
                );
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(600)).await;
                discard(&app, &token);
            });
            Ok(preview)
        })();
        if result.is_err() {
            cleanup(&root);
        }
        result
    })
    .await
    .map_err(io)?
}
fn discard(app: &AppHandle, token: &str) {
    if let Some(prepared) = app
        .state::<AppState>()
        .backup
        .drafts
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .remove(token)
    {
        cleanup(&prepared.root);
    }
}
#[tauri::command]
pub fn backups_discard(app: AppHandle, webview: tauri::Webview, token: String) -> HostResult<()> {
    crate::plugins::host_only(&webview)?;
    discard(&app, &token);
    Ok(())
}

#[tauri::command]
pub async fn backups_schedule(
    app: AppHandle,
    webview: tauri::Webview,
    token: String,
) -> HostResult<restore::Status> {
    crate::plugins::host_only(&webview)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let _restore = state
            .backup
            .restore
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let prepared = state
            .backup
            .drafts
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&token)
            .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "恢复预览已过期，请重新选择备份"))?;
        let result = restore::schedule(&crate::paths::root(), &prepared);
        cleanup(&prepared.root);
        result
    })
    .await
    .map_err(io)?
}

#[tauri::command]
pub async fn backups_status(
    app: AppHandle,
    webview: tauri::Webview,
    cancel: bool,
) -> HostResult<restore::Status> {
    crate::plugins::host_only(&webview)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let _restore = state
            .backup
            .restore
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if cancel {
            restore::cancel(&crate::paths::root())?;
        }
        restore::status(&crate::paths::root())
    })
    .await
    .map_err(io)?
}

#[tauri::command]
pub async fn backups_pick(
    app: AppHandle,
    webview: tauri::Webview,
    export: bool,
) -> HostResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    crate::plugins::host_only(&webview)?;
    let dialog = app
        .dialog()
        .file()
        .set_title(if export {
            "导出 Sol 备份"
        } else {
            "选择 Sol 备份"
        })
        .add_filter("Sol 备份", &["zip"]);
    let (sender, receiver) = tokio::sync::oneshot::channel();
    if export {
        dialog
            .set_file_name(format!("sol-backup-{}.zip", crate::plugins::now()))
            .save_file(move |path| {
                let _ = sender.send(path);
            });
    } else {
        dialog.pick_file(move |path| {
            let _ = sender.send(path);
        });
    }
    receiver
        .await
        .map_err(io)?
        .map(|path| {
            path.into_path()
                .map(|path| path.to_string_lossy().into_owned())
                .map_err(io)
        })
        .transpose()
}

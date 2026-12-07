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
    skipped_plugins: Vec<String>,
}

/// 校验结果：新格式插件按原规则校验；旧格式清单/配置只记入 `skipped`，
/// 由恢复流程删除对应行与文件，不影响宿主设置与数据库恢复。
pub(super) struct Validation {
    pub plugins: usize,
    pub assets: usize,
    pub skipped: Vec<String>,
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
                    "iconFrom",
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
    let mut manifest: manifest::Manifest = serde_json::from_value(value).map_err(|_| invalid())?;
    manifest.compile_settings().map_err(|_| invalid())?;
    // 与 manifest::load 一致：engines 必须是合法的 Node.js 范围；
    // 语法无效视为旧/损坏清单跳过，语义不兼容仍保留为禁用行。
    node_semver::Range::parse(&manifest.engines.sol).map_err(|_| invalid())?;
    config::validate_secrets(&manifest.settings_schema)?;
    config::validate_lists_schema(&manifest.settings_schema)?;
    config::validate_lists(&manifest.settings_schema, &manifest.settings_defaults)?;
    Ok(manifest)
}

// 跳过 ID 会进入恢复清理（含 LIKE 前缀匹配），必须符合插件 ID 规则；
// 无效 ID 视为损坏备份整体拒绝，不能继续插入清理列表。
fn skipped_id(id: &str) -> HostResult<String> {
    if !crate::settings::is_plugin_command(&format!("{id}:check")) {
        return Err(invalid());
    }
    Ok(id.to_string())
}
pub(super) fn validate(root: &Path, files: &[archive::File]) -> HostResult<Validation> {
    let settings = json(&root.join("settings.json"))?;
    crate::settings::checked_recovery_document(&settings)?;
    let connection = database::read(&root.join("sol.db"))?;
    database::check_exported(&connection)?;
    let mut manifests = HashMap::new();
    let mut skipped = std::collections::BTreeSet::new();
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
        // 旧格式（缺 engines 或带已删除版本字段）或无法解析的清单只跳过该插件。
        let manifest = match serde_json::from_str(&raw)
            .map_err(|_| invalid())
            .and_then(stored_manifest)
        {
            Ok(manifest) => manifest,
            Err(_) => {
                skipped.insert(skipped_id(&id)?);
                continue;
            }
        };
        if manifest.id != id
            || manifest.version != version
            || semver::Version::parse(&version).is_err()
        {
            return Err(invalid());
        }
        match manifest::check_engines(&manifest) {
            // 新格式但 engines 不匹配的插件保留记录，恢复后作为禁用的不兼容行展示。
            Ok(()) => {}
            Err(error) if error.code == "INCOMPATIBLE_SDK" => {}
            // 其他错误（如 engines 语法无效）按无效清单跳过，不再静默保留。
            Err(_) => {
                skipped.insert(skipped_id(&id)?);
                continue;
            }
        }
        manifests.insert(id, manifest);
    }
    for file in files
        .iter()
        .filter(|file| file.path.starts_with("plugin-settings/"))
    {
        let document = match config::read(&root.join(&file.path)) {
            Ok(document) => document,
            // 只有格式不兼容（旧 5 字段或无法解析）才跳过该插件配置；
            // IO 与配额错误和快照一致，必须让整个备份失败。
            Err(error) if skippable_config_error(&error) => {
                if let Some(id) = file
                    .path
                    .strip_prefix("plugin-settings/")
                    .and_then(|path| path.strip_suffix(".json"))
                {
                    skipped.insert(skipped_id(id)?);
                }
                continue;
            }
            Err(error) => return Err(error),
        };
        if file.path != format!("plugin-settings/{}.json", document.plugin_id)
            || !document.values.is_object()
            || !document.secret_refs.is_empty()
        {
            return Err(invalid());
        }
        if let Some(manifest) = manifests.get(&document.plugin_id) {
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
    Ok(Validation {
        plugins: manifests.len(),
        assets: asset_count,
        skipped: skipped.into_iter().collect(),
    })
}

// 只有格式不兼容才允许跳过插件配置；IO_ERROR/QUOTA_EXCEEDED 等瞬时或容量问题
// 仍需让备份整体失败，避免静默把插件从备份中移除。
fn skippable_config_error(error: &HostError) -> bool {
    matches!(error.code.as_str(), "INVALID_ARGUMENT" | "CONFLICT")
}

fn snapshot(app: &AppHandle, root: &Path) -> HostResult<Vec<String>> {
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
    let directory = crate::paths::root().join("plugin-settings");
    let mut skipped = Vec::new();
    if directory.exists() {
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
            // 旧 5 字段或不兼容的配置只跳过该插件文件，宿主设置与数据库快照继续；
            // 瞬时 IO/配额失败必须中止备份，避免静默丢失插件数据。
            let mut document = match config::read(&file) {
                Ok(document) => document,
                Err(error) if skippable_config_error(&error) => {
                    log::warn!(
                        "备份跳过旧版或无效插件配置：{id}（{}：{}）",
                        error.code,
                        error.message
                    );
                    skipped.push(id);
                    continue;
                }
                Err(error) => return Err(error),
            };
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
    // 旧插件不进入新备份：删除其数据库行，避免恢复时再产生需跳过的残留。
    if !skipped.is_empty() {
        let mut connection = crate::usage::try_open(&root.join("sol.db")).map_err(io)?;
        database::purge(&mut connection, &skipped)?;
        connection
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode=DELETE;")
            .map_err(io)?;
    }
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
    Ok(skipped)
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
            let mut skipped = snapshot(&app, &root)?;
            let manifest = archive::pack(&root, &temporary_file, &app.package_info().version.to_string())?;
            let validation = validate(&root, &manifest.files)?;
            skipped.extend(validation.skipped);
            skipped.sort();
            skipped.dedup();
            std::fs::hard_link(&temporary_file, &destination).map_err(|error| if error.kind() == std::io::ErrorKind::AlreadyExists { HostError::new("CONFLICT", "备份目标已存在，请选择新文件名") } else { io(error) })?;
            Ok(json!({"path":destination,"files":manifest.files.len(),"bytes":destination.metadata().map_err(io)?.len(),"skippedPlugins":skipped}))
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
            let validation = validate(&root, &manifest.files)?;
            let token = crate::plugins::id("restore");
            let preview = Preview {
                token: token.clone(),
                app_version: manifest.app_version.clone(),
                created_at: manifest.created_at,
                files: manifest.files.len(),
                plugins: validation.plugins,
                assets: validation.assets,
                skipped_plugins: validation.skipped,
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

#[cfg(test)]
mod tests {
    use super::*;

    struct Directory(PathBuf);
    impl Directory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(crate::plugins::id("sol-backup-validate"));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn fixture(directory: &Directory) -> PathBuf {
        let root = directory.0.join("root");
        std::fs::create_dir(&root).unwrap();
        crate::config_write::write_atomic(
            &root.join("settings.json"),
            &json!({"schemaVersion":crate::settings::SETTINGS_VERSION,"revision":0,"values":crate::settings::Settings::default()}),
        )
        .unwrap();
        drop(crate::usage::try_open(&root.join("sol.db")).unwrap());
        root
    }
    #[test]
    fn validate_skips_old_manifest_and_keeps_new_incompatible_plugin() {
        let directory = Directory::new();
        let root = fixture(&directory);
        let old = json!({
            "schemaVersion": 1,
            "apiVersion": 1,
            "settingsVersion": 1,
            "minHostVersion": "0.1.0",
            "id": "com.sol.legacy",
            "name": "旧插件",
            "version": "0.2.0",
            "icon": "public/icon.png",
            "permissions": [],
            "commands": []
        });
        let mut raw: Value = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/test-toolbox/sol.plugin.json"
        ))
        .unwrap();
        raw["id"] = json!("com.sol.future");
        raw["engines"] = json!({"sol": ">=99.0.0"});
        let mut future: manifest::Manifest = serde_json::from_value(raw).unwrap();
        future.compile_settings().unwrap();
        let stored = future.stored();
        let database = crate::usage::try_open(&root.join("sol.db")).unwrap();
        database
            .execute(
                "INSERT INTO installed_plugin VALUES('com.sol.legacy','0.2.0',1,1,NULL,?1)",
                [serde_json::to_string(&old).unwrap()],
            )
            .unwrap();
        database
            .execute(
                "INSERT INTO installed_plugin VALUES('com.sol.future','0.1.0',1,1,NULL,?1)",
                [serde_json::to_string(&stored).unwrap()],
            )
            .unwrap();
        drop(database);
        crate::config_write::write_atomic(
            &config::path(&root, "com.sol.future"),
            &json!({"pluginId":"com.sol.future","revision":2,"values":future.settings_defaults,"secretRefs":{}}),
        )
        .unwrap();
        let files = vec![archive::File {
            path: "plugin-settings/com.sol.future.json".into(),
            size: 0,
            sha256: "0".repeat(64),
        }];
        let validation = validate(&root, &files).unwrap();
        assert_eq!(validation.plugins, 1);
        assert_eq!(validation.skipped, vec!["com.sol.legacy".to_string()]);
    }
    #[test]
    fn validate_skips_old_config_files_without_failing_the_backup() {
        let directory = Directory::new();
        let root = fixture(&directory);
        crate::config_write::write_atomic(
            &config::path(&root, "com.sol.legacy"),
            &json!({"schemaVersion":1,"pluginId":"com.sol.legacy","revision":3,"values":{},"secretRefs":{}}),
        )
        .unwrap();
        let files = vec![archive::File {
            path: "plugin-settings/com.sol.legacy.json".into(),
            size: 0,
            sha256: "0".repeat(64),
        }];
        let validation = validate(&root, &files).unwrap();
        assert_eq!(validation.plugins, 0);
        assert_eq!(validation.skipped, vec!["com.sol.legacy".to_string()]);
    }
    #[test]
    fn validate_skips_manifest_with_invalid_engines_syntax() {
        let directory = Directory::new();
        let root = fixture(&directory);
        let mut raw: Value = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/test-toolbox/sol.plugin.json"
        ))
        .unwrap();
        raw["id"] = json!("com.sol.badengines");
        raw["engines"] = json!({"sol": "not a semver range"});
        let mut manifest: manifest::Manifest = serde_json::from_value(raw).unwrap();
        manifest.compile_settings().unwrap();
        let database = crate::usage::try_open(&root.join("sol.db")).unwrap();
        database
            .execute(
                "INSERT INTO installed_plugin VALUES('com.sol.badengines','0.1.0',1,1,NULL,?1)",
                [serde_json::to_string(&manifest.stored()).unwrap()],
            )
            .unwrap();
        drop(database);
        let validation = validate(&root, &[]).unwrap();
        assert_eq!(validation.plugins, 0);
        assert_eq!(validation.skipped, vec!["com.sol.badengines".to_string()]);
    }
    #[test]
    fn validate_rejects_skipped_ids_that_break_the_plugin_id_rule() {
        let directory = Directory::new();
        let root = fixture(&directory);
        let old = json!({
            "schemaVersion": 1,
            "apiVersion": 1,
            "settingsVersion": 1,
            "minHostVersion": "0.1.0",
            "id": "com.sol.%",
            "name": "旧插件",
            "version": "0.2.0",
            "icon": "public/icon.png",
            "permissions": [],
            "commands": []
        });
        let database = crate::usage::try_open(&root.join("sol.db")).unwrap();
        database
            .execute(
                "INSERT INTO installed_plugin VALUES('com.sol.%','0.2.0',1,1,NULL,?1)",
                [serde_json::to_string(&old).unwrap()],
            )
            .unwrap();
        drop(database);
        let error = validate(&root, &[]).err().unwrap();
        assert_eq!(error.code, "INVALID_ARGUMENT");
    }
    #[test]
    fn validate_propagates_unreadable_plugin_config_instead_of_skipping() {
        let directory = Directory::new();
        let root = fixture(&directory);
        let files = vec![archive::File {
            path: "plugin-settings/com.sol.missing.json".into(),
            size: 0,
            sha256: "0".repeat(64),
        }];
        // 读不到配置属于瞬时错误，不能像旧格式那样静默跳过插件。
        let error = validate(&root, &files).err().unwrap();
        assert_eq!(error.code, "IO_ERROR");
    }
    #[test]
    fn only_format_conflicts_skip_plugin_configs_during_snapshot() {
        for code in ["INVALID_ARGUMENT", "CONFLICT"] {
            let error = HostError::new(code, "format");
            assert!(skippable_config_error(&error), "{code} 应跳过");
        }
        for code in ["IO_ERROR", "QUOTA_EXCEEDED"] {
            let error = HostError::new(code, "transient");
            assert!(!skippable_config_error(&error), "{code} 应中止备份");
        }
    }
}

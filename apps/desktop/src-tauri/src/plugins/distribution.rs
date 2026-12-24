use super::{Installed, config, manifest};
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager};

pub struct Prepared {
    pub package: manifest::Package,
    pub digest: String,
    tree_digest: String,
    pub created_at: u64,
    pub scopes: Value,
    pub configuration: config::Upgrade,
    pub offer: Option<super::market::Offer>,
    restored_enabled: Option<bool>,
    restored_source: Option<String>,
}

const SIZE_LIMIT: u64 = 128 * 1024 * 1024;
const ENTRY_LIMIT: usize = 5000;
pub(super) const ARCHIVE_FILE: &str = ".sol-package.zip";
pub(super) const HASH_FILE: &str = ".sol-package.sha256";
const DRAFT_TTL: std::time::Duration = std::time::Duration::from_secs(600);

pub(super) fn build_entries(source: &Path) -> HostResult<Vec<(String, PathBuf, u64)>> {
    let mut files = Vec::new();
    let mut total = 0u64;
    let mut names = HashSet::new();
    for entry in walkdir::WalkDir::new(source)
        .min_depth(1)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() != 1
                || matches!(
                    entry.file_name().to_str(),
                    Some("dist" | "assets" | "public" | "sol.plugin.json")
                )
        })
    {
        let entry = entry.map_err(io)?;
        let path = entry
            .path()
            .strip_prefix(source)
            .map_err(io)?
            .to_str()
            .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "插件路径不是 UTF-8"))?
            .replace(std::path::MAIN_SEPARATOR, "/");
        manifest::relative_path(&path)?;
        if !names.insert(path.to_lowercase()) || super::files::checked(entry.path()).is_err() {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "构建产物包含重复路径或链接",
            ));
        }
        if names.len() > ENTRY_LIMIT {
            return Err(HostError::new("QUOTA_EXCEEDED", "插件包文件过多"));
        }
        if entry.file_type().is_dir() {
            continue;
        }
        if !entry.file_type().is_file() {
            return Err(HostError::new("INVALID_ARGUMENT", "构建产物必须是普通文件"));
        }
        let size = entry.metadata().map_err(io)?.len();
        total = total.saturating_add(size);
        if total > SIZE_LIMIT {
            return Err(HostError::new("QUOTA_EXCEEDED", "插件包超过 128 MiB"));
        }
        files.push((path, entry.into_path(), size));
    }
    Ok(files)
}

// 把相对路径、长度和内容一起绑定到用户看到的草稿，移动文件或修改清单都会失效。
pub(super) fn tree_digest(root: &Path) -> HostResult<String> {
    let mut hash = Sha256::new();
    let mut files = build_entries(root)?;
    for entry in std::fs::read_dir(root).map_err(io)? {
        let entry = entry.map_err(io)?;
        match entry.file_name().to_str() {
            Some("sol.plugin.json" | "dist" | "assets" | "public") => (),
            Some(name @ (ARCHIVE_FILE | HASH_FILE)) if entry.file_type().map_err(io)?.is_file() => {
                let path = super::files::checked(&entry.path())?;
                let size = path.metadata().map_err(io)?.len();
                if size > SIZE_LIMIT || (name == HASH_FILE && size != 64) {
                    return Err(io("invalid cached archive"));
                }
                files.push((name.to_owned(), path, size));
            }
            _ => {
                return Err(HostError::new(
                    "INVALID_ARGUMENT",
                    "暂存包包含未声明的构建产物",
                ));
            }
        }
    }
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    for (name, file, size) in files {
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        hash.update(size.to_le_bytes());
        let mut reader = std::fs::File::open(file).map_err(io)?.take(size + 1);
        let mut buffer = [0; 16384];
        let mut read = 0;
        loop {
            let n = reader.read(&mut buffer).map_err(io)?;
            if n == 0 {
                break;
            }
            read += n as u64;
            hash.update(&buffer[..n]);
        }
        if read != size {
            return Err(HostError::new("CONFLICT", "构建产物已变化"));
        }
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "插件包操作失败，现有安装保持不变")
}
pub(super) fn staging_root() -> PathBuf {
    crate::paths::root().join("plugins").join(".staging")
}

pub(super) fn cleanup(path: &Path) {
    if let (Ok(root), Ok(target)) = (staging_root().canonicalize(), path.canonicalize())
        && target.starts_with(&root)
        && target != root
    {
        let _ = std::fs::remove_dir_all(target);
    }
}

pub fn copy_build(source: &Path, target: &Path) -> HostResult<()> {
    for (relative, file, size) in build_entries(source)? {
        let destination = target.join(relative);
        std::fs::create_dir_all(destination.parent().unwrap()).map_err(io)?;
        let mut output = std::fs::File::create_new(destination).map_err(io)?;
        copy_file(&file, size, &mut output)?;
    }
    Ok(())
}

fn copy_file(path: &Path, size: u64, output: &mut impl Write) -> HostResult<()> {
    let mut source = std::fs::File::open(path).map_err(io)?.take(size + 1);
    if std::io::copy(&mut source, output).map_err(io)? != size {
        return Err(HostError::new("CONFLICT", "构建产物在复制时发生变化"));
    }
    Ok(())
}

pub fn extract(source: &Path, target: &Path) -> HostResult<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(source)
        .map_err(io)?
        .take(SIZE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() as u64 > SIZE_LIMIT {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件压缩包超过 128 MiB"));
    }
    let digest = sha2::Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(io)?;
    if archive.len() > ENTRY_LIMIT {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件包文件过多"));
    }
    let mut names = HashSet::new();
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(io)?;
        let name = entry
            .name()
            .map_err(io)?
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string();
        let relative = manifest::relative_path(&name)?;
        if name != "sol.plugin.json"
            && !matches!(name.split('/').next(), Some("assets" | "public" | "dist"))
        {
            return Err(HostError::new("INVALID_ARGUMENT", "压缩包含有非构建产物"));
        }
        if !names.insert(name.to_ascii_lowercase()) {
            return Err(HostError::new("INVALID_ARGUMENT", "压缩包包含重复路径"));
        }
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(HostError::new("INVALID_ARGUMENT", "压缩包不允许符号链接"));
        }
        total = total
            .checked_add(entry.size())
            .ok_or_else(|| HostError::new("QUOTA_EXCEEDED", "压缩包大小无效"))?;
        if total > 128 * 1024 * 1024 {
            return Err(HostError::new("QUOTA_EXCEEDED", "解压后插件包超过 128 MiB"));
        }
        let destination = target.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(destination).map_err(io)?;
            continue;
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destination)
            .map_err(io)?;
        let size = entry.size();
        if std::io::copy(&mut entry.by_ref().take(size + 1), &mut file).map_err(io)? != size {
            return Err(HostError::new("INVALID_ARGUMENT", "压缩包文件长度不一致"));
        }
    }
    Ok(digest)
}

#[tauri::command]
pub async fn plugins_prepare(
    app: AppHandle,
    webview: tauri::Webview,
    path: String,
) -> HostResult<Value> {
    super::host_only(&webview)?;
    prepare_local(app, PathBuf::from(path)).await
}

/// 本机安装与宿主安装共用同一草稿校验、来源检查和配置升级逻辑。
pub(super) async fn prepare_local(app: AppHandle, path: PathBuf) -> HostResult<Value> {
    tauri::async_runtime::spawn_blocking(move || prepare(&app, &path, None))
        .await
        .map_err(io)?
}

pub(super) fn prepare(
    app: &AppHandle,
    path: &Path,
    offer: Option<super::market::Offer>,
) -> HostResult<Value> {
    prepare_with_source(app, path, offer, None)
}

fn prepare_with_source(
    app: &AppHandle,
    path: &Path,
    offer: Option<super::market::Offer>,
    restored_source: Option<String>,
) -> HostResult<Value> {
    let token = super::id("install");
    let target = staging_root().join(&token);
    std::fs::create_dir_all(&target).map_err(io)?;
    let prepared = (|| -> HostResult<Prepared> {
        let source = super::files::checked(path)?;
        let digest = if source.is_dir() {
            copy_build(&source, &target)?;
            String::new()
        } else {
            // Keep exactly the bytes that were validated, not a later re-compression of the tree.
            let archive = target.join(ARCHIVE_FILE);
            let size = source.metadata().map_err(io)?.len();
            if size > SIZE_LIMIT {
                return Err(HostError::new("QUOTA_EXCEEDED", "插件压缩包超过 128 MiB"));
            }
            copy_file(
                &source,
                size,
                &mut std::fs::File::create_new(&archive).map_err(io)?,
            )?;
            let digest = extract(&archive, &target)?;
            std::fs::write(target.join(HASH_FILE), &digest).map_err(io)?;
            digest
        };
        let package = manifest::load(&target)?;
        manifest::check_engines(&package.manifest)?;
        if let Some(offer) = &offer {
            super::market::ensure_source(app, &offer.source)?;
            if package.manifest.id != offer.entry.id
                || package.manifest.version != offer.version
                || digest != offer.sha256
            {
                return Err(HostError::new(
                    "CONFLICT",
                    "市场包身份、版本或摘要与索引不符",
                ));
            }
        }
        let effective_source = offer
            .as_ref()
            .map(|offer| offer.source_id.as_str())
            .or(restored_source.as_deref());
        ensure_update_source(app, &package.manifest.id, effective_source)?;
        let tree_digest = tree_digest(&target)?;
        let configuration = prepare_configuration(app, &package)?;
        Ok(Prepared {
            scopes: super::http::resolve(&package.manifest, &configuration.document.values)?,
            configuration,
            package,
            digest: if digest.is_empty() {
                tree_digest.clone()
            } else {
                digest
            },
            tree_digest,
            created_at: super::now(),
            restored_enabled: None,
            restored_source,
            offer,
        })
    })();
    let prepared = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            cleanup(&target);
            return Err(error);
        }
    };
    let locale = super::active_locale(app);
    let mut command_names: std::collections::BTreeMap<String, String> = prepared
        .package
        .manifest
        .commands
        .iter()
        .map(|command| {
            let name =
                manifest::localize(&command.name, &locale, &prepared.package.manifest.languages);
            (
                format!("{}:{}", prepared.package.manifest.id, command.code),
                if name.is_empty() {
                    command.code.clone()
                } else {
                    name
                },
            )
        })
        .collect();
    for plugin in app
        .state::<AppState>()
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .values()
    {
        for command in &plugin.commands {
            command_names
                .entry(command.id.clone())
                .or_insert_with(|| command.name.clone());
        }
    }
    let commands: Vec<Value> = prepared
        .scopes
        .get("commands")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|id| {
                    json!({
                        "id": id,
                        "name": command_names.get(id).filter(|name| !name.is_empty()).cloned().unwrap_or_else(|| id.to_string())
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let icon = icon_data_url(&prepared.package.root, &prepared.package.manifest.icon)?;
    let name = manifest::localize(
        &prepared.package.manifest.name,
        &locale,
        &prepared.package.manifest.languages,
    );
    let result = json!({"token":token,"id":prepared.package.manifest.id,"name":name,"version":prepared.package.manifest.version,"icon":icon,"permissions":prepared.package.manifest.permissions,"scopes":prepared.scopes,"commands":commands,"digest":prepared.digest,"source":prepared.offer.as_ref().map(|offer| &offer.source)});
    app.state::<AppState>()
        .plugins
        .staging
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(token.clone(), prepared);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(DRAFT_TTL).await;
        discard(&app, &token);
    });
    Ok(result)
}

fn icon_data_url(root: &Path, icon: &str) -> HostResult<Option<String>> {
    let _ = manifest::resolve(root, icon)?;
    Ok(super::icon_data_url_with_limit(root, icon, 4 * 1024 * 1024))
}

/// 失败记录可能残留旧格式激活/配置写入日志；重装预览与提交都要先清理，
/// 否则“重装”会一直被 `ensure_ready`/`ensure_clear` 的 CONFLICT 阻塞。
fn prepare_configuration(
    app: &AppHandle,
    package: &manifest::Package,
) -> HostResult<config::Upgrade> {
    let broken = app
        .state::<AppState>()
        .plugins
        .load_errors
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .contains_key(&package.manifest.id);
    prepare_configuration_at(&crate::paths::root(), package, broken)
}

pub(super) fn prepare_configuration_at(
    root: &Path,
    package: &manifest::Package,
    broken: bool,
) -> HostResult<config::Upgrade> {
    if broken {
        super::discard_stale_journals(root, &package.manifest.id)?;
    }
    config::prepare_for_install(root, &package.manifest)
}

fn ensure_update_source(app: &AppHandle, plugin_id: &str, source: Option<&str>) -> HostResult<()> {
    let state = app.state::<AppState>();
    // 加载失败或不兼容的记录允许从任意来源重装兼容版本。
    let broken = {
        state
            .plugins
            .load_errors
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains_key(plugin_id)
    };
    let incompatible = {
        state
            .plugins
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(plugin_id)
            .is_some_and(|plugin| !plugin.compatible)
    };
    if broken || incompatible {
        return Ok(());
    }
    let records = state
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .filter(|store| !store.in_memory)
        .ok_or_else(|| HostError::new("IO_ERROR", "安装数据库不可用"))?
        .plugin_records()?;
    if records
        .iter()
        .any(|record| record.id == plugin_id && record.source.as_deref() != source)
    {
        return Err(HostError::new(
            "CONFLICT",
            "插件已绑定其他来源，请继续使用原来源或先卸载",
        ));
    }
    Ok(())
}

pub(super) fn discard(app: &AppHandle, token: &str) {
    let prepared = app
        .state::<AppState>()
        .plugins
        .staging
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .remove(token);
    if let Some(prepared) = prepared {
        cleanup(&prepared.package.root);
    }
}

#[tauri::command]
pub async fn plugins_discard(
    app: AppHandle,
    webview: tauri::Webview,
    token: String,
) -> HostResult<()> {
    super::host_only(&webview)?;
    discard(&app, &token);
    Ok(())
}

#[tauri::command]
pub async fn plugins_install(
    app: AppHandle,
    webview: tauri::Webview,
    token: String,
    permissions: Vec<String>,
) -> HostResult<()> {
    super::host_only(&webview)?;
    install_prepared(app.clone(), token, permissions, || Ok(())).await?;
    crate::workspace::notify_local_change(&app);
    Ok(())
}

/// 提交安装草稿；bridge 调用可在取得安装互斥锁后再次验证调用身份。
pub(super) async fn install_prepared(
    app: AppHandle,
    token: String,
    permissions: Vec<String>,
    validate: impl FnOnce() -> HostResult<()>,
) -> HostResult<()> {
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    validate()?;
    let prepared = state
        .plugins
        .staging
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .remove(&token)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "安装草稿已失效"))?;
    let staged = prepared.package.root.clone();
    let activate: HostResult<()> = async {
        let source_id = prepared
            .offer
            .as_ref()
            .map(|offer| offer.source_id.as_str())
            .or(prepared.restored_source.as_deref());
        if let Some(offer) = &prepared.offer {
            super::market::ensure_source(&app, &offer.source)?;
        }
        ensure_update_source(&app, &prepared.package.manifest.id, source_id)?;
        if super::now().saturating_sub(prepared.created_at) >= DRAFT_TTL.as_millis() as u64
            || permissions
                .iter()
                .any(|permission| !prepared.package.manifest.permissions.contains(permission))
        {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "安装授权无效或草稿已过期",
            ));
        }
        if tree_digest(&staged)? != prepared.tree_digest {
            return Err(HostError::new("CONFLICT", "暂存包已改变，请重新检查并授权"));
        }
        let package = manifest::load(&staged)?;
        manifest::check_engines(&package.manifest)?;
        let configuration = prepare_configuration(&app, &package)?;
        if configuration != prepared.configuration {
            return Err(HostError::new(
                "CONFLICT",
                "安装预览后的配置已改变，请重新检查并授权",
            ));
        }
        let document = configuration.document.clone();
        if super::http::resolve(&package.manifest, &document.values)? != prepared.scopes {
            return Err(HostError::new(
                "CONFLICT",
                "待授权的网络地址已改变，请重新检查安装",
            ));
        }
        let commands = super::project(&package, &document.values, &super::active_locale(&app))?;
        let target = crate::paths::root()
            .join("plugins")
            .join(&package.manifest.id)
            .join(&package.manifest.version);
        let previous = super::installed(&app, &package.manifest.id).ok();
        std::fs::create_dir_all(target.parent().unwrap()).map_err(io)?;
        // Windows 的 canonicalize 使用扩展路径前缀，激活后的根目录也必须保持同一表示。
        let target = target
            .parent()
            .unwrap()
            .canonicalize()
            .map_err(io)?
            .join(&package.manifest.version);
        super::sessions::remove_plugin(&app, &package.manifest.id).await?;
        let _settings_mutation = state
            .settings_mutation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(offer) = &prepared.offer {
            super::market::ensure_source(&app, &offer.source)?;
        }
        super::activation::commit(
            &crate::paths::root(),
            &package.manifest,
            &configuration,
            &package.manifest.version,
            || {
                // 已保留的旧版本目录可被同版本包替换；数据目录不在包内。
                if target.exists() {
                    std::fs::remove_dir_all(&target).map_err(io)?;
                }
                std::fs::rename(&staged, &target).map_err(io)?;
                state
                    .usage
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .as_ref()
                    .ok_or_else(|| HostError::new("IO_ERROR", "安装数据库不可用"))?
                    .plugin_activate(
                        &package.manifest,
                        &permissions,
                        &prepared.scopes,
                        source_id,
                        None,
                        prepared.restored_enabled,
                    )
            },
        )?;
        let package = manifest::Package {
            root: target,
            manifest: package.manifest,
        };
        // 不兼容/加载失败记录的运行时 enabled 不是 DB 意图，重装后按安装记录恢复。
        let enabled = prepared
            .restored_enabled
            .unwrap_or_else(|| match &previous {
                Some(plugin) if !plugin.compatible => {
                    stored_enabled(&app, &package.manifest.id).unwrap_or(plugin.enabled)
                }
                Some(plugin) => plugin.enabled,
                None => stored_enabled(&app, &package.manifest.id).unwrap_or(true),
            });
        let plugin = Installed {
            scopes: prepared.scopes.clone(),
            package,
            enabled,
            permissions,
            source: source_id.map(str::to_owned),
            document,
            commands,
            development: None,
            compatible: true,
            incompatible: None,
        };
        let plugin_id = plugin.package.manifest.id.clone();
        state
            .plugins
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(plugin_id.clone(), plugin);
        state
            .plugins
            .load_errors
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&plugin_id);
        if let Some(previous) = previous.filter(|plugin| plugin.development.is_some()) {
            let retired = staging_root().join(super::id("retired"));
            if std::fs::rename(previous.package.root, &retired).is_ok() {
                cleanup(&retired);
            }
        }
        Ok(())
    }
    .await;
    cleanup(&staged);
    activate?;
    crate::quick_actions::refresh_plugins(&app);
    let _ = app.emit("plugins:changed", ());
    Ok(())
}

fn stored_enabled(app: &AppHandle, plugin_id: &str) -> Option<bool> {
    app.state::<AppState>()
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()?
        .plugin_records()
        .ok()?
        .into_iter()
        .find(|record| record.id == plugin_id)
        .map(|record| record.enabled)
}

#[tauri::command]
pub async fn plugins_enable(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
    enabled: bool,
) -> HostResult<()> {
    super::host_only(&webview)?;
    set_enabled(&app, &plugin_id, enabled, None).await?;
    crate::workspace::notify_local_change(&app);
    Ok(())
}

pub(crate) async fn set_enabled(
    app: &AppHandle,
    plugin_id: &str,
    enabled: bool,
    expected: Option<(&str, bool, &str)>,
) -> HostResult<bool> {
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    let plugin = super::installed(app, plugin_id)?;
    if let Some((version, current, hash)) = expected
        && (!plugin.compatible
            || plugin.package.manifest.version != version
            || plugin.enabled != current
            || sync_archive(&plugin.package.root)?.1 != hash)
    {
        return Ok(false);
    }
    if enabled {
        super::ensure_compatible(&plugin)?;
    }
    if !enabled {
        super::sessions::remove_plugin(app, plugin_id).await?;
    }
    state
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .ok_or_else(|| HostError::new("IO_ERROR", "安装数据库不可用"))?
        .plugin_enable(plugin_id, enabled)?;
    if let Some(plugin) = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get_mut(plugin_id)
    {
        plugin.enabled = enabled;
    }
    crate::quick_actions::refresh_plugins(app);
    let _ = app.emit("plugins:changed", ());
    Ok(true)
}

#[tauri::command]
pub async fn plugins_uninstall(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
    remove_data: bool,
) -> HostResult<()> {
    super::host_only(&webview)?;
    uninstall_plugin(&app, &plugin_id, remove_data).await?;
    crate::workspace::notify_local_change(&app);
    Ok(())
}

pub(crate) async fn uninstall_plugin(
    app: &AppHandle,
    plugin_id: &str,
    remove_data: bool,
) -> HostResult<()> {
    uninstall_plugin_with(app, plugin_id, remove_data, false).await
}

pub(crate) async fn uninstall_plugin_with(
    app: &AppHandle,
    plugin_id: &str,
    remove_data: bool,
    force: bool,
) -> HostResult<()> {
    let plugin_id = plugin_id.to_owned();
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    let root = crate::paths::root();
    if super::uninstall::path(&root, &plugin_id)
        .try_exists()
        .map_err(io)?
    {
        let journal = super::uninstall::read(&root, &plugin_id)?;
        if journal.remove_data != remove_data {
            return Err(HostError::new(
                "CONFLICT",
                "重试必须保留原卸载的清除数据选项",
            ));
        }
        let records = state
            .usage
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .filter(|store| !store.in_memory)
            .ok_or_else(|| HostError::new("IO_ERROR", "安装数据库不可用"))?
            .plugin_records()?;
        let settings_mutation = remove_data.then(|| {
            state
                .settings_mutation
                .lock()
                .unwrap_or_else(|e| e.into_inner())
        });
        if remove_data {
            crate::settings_service::recover_pending(app, &state)?;
        }
        let recovery = super::uninstall::recover_one(
            &root,
            &journal,
            &records,
            &app.package_info().version.to_string(),
        );
        if remove_data {
            crate::settings_service::adopt_plugin_preferences(app, &state);
        }
        drop(settings_mutation);
        recovery?;
        state
            .plugins
            .uninstalling
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&plugin_id);
        if !records.iter().any(|record| record.id == plugin_id) {
            let _ = app.emit("plugins:changed", ());
            return Ok(());
        }
        super::load_all(app);
    }
    let loaded = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&plugin_id)
        .cloned();
    let broken = loaded.is_none();
    let locale = super::active_locale(app);
    let (target, remove_data) = match loaded {
        Some(plugin) if plugin.compatible => {
            super::activation::ensure_ready(&root, &plugin_id)?;
            crate::config_write::ensure_clear(
                &root,
                crate::config_write::Item::Plugin(&plugin_id),
            )?;
            let file = super::config::path(&root, &plugin_id);
            if file.exists() && super::config::read(&file)? != plugin.document {
                return Err(HostError::new(
                    "CONFLICT",
                    "插件配置已改变，请重新读取后卸载",
                ));
            }
            (
                super::uninstall::Target::from_installed(&plugin, &locale)?,
                remove_data,
            )
        }
        Some(plugin) => {
            // 不兼容插件不解析配置；旧恢复日志不能永久阻塞卸载。
            super::discard_stale_journals(&root, &plugin_id)?;
            let mut target = super::uninstall::Target::from_installed(&plugin, &locale)?;
            // 不兼容记录中断后恢复时不再重解析清单。
            target.manifestless = true;
            (target, remove_data)
        }
        None => {
            let records = state
                .usage
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_ref()
                .filter(|store| !store.in_memory)
                .ok_or_else(|| HostError::new("IO_ERROR", "安装数据库不可用"))?
                .plugin_records()?;
            let record = records
                .iter()
                .find(|record| record.id == plugin_id)
                .ok_or_else(|| HostError::new("NOT_FOUND", "插件不存在"))?;
            super::discard_stale_journals(&root, &plugin_id)?;
            // 旧清单无法解析：删除目录、配置、凭据与关联数据，不读取旧配置。
            (super::uninstall::Target::from_record(&root, record)?, true)
        }
    };
    if force {
        super::sessions::force_remove_plugin(app, &plugin_id).await?;
    } else {
        super::sessions::remove_plugin(app, &plugin_id).await?;
    }
    let settings_mutation = remove_data.then(|| {
        state
            .settings_mutation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    });
    if remove_data {
        crate::settings_service::recover_pending(app, &state)?;
    }
    let mut purged_assets = Vec::new();
    let result = super::uninstall::run(&root, &target, remove_data, || {
        let store = state
            .usage
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let store = store
            .as_ref()
            .filter(|store| !store.in_memory)
            .ok_or_else(|| HostError::new("IO_ERROR", "安装数据库不可用"))?;
        if broken {
            purged_assets = store.plugin_purge(&plugin_id)?;
            return Ok(());
        }
        store.plugin_remove(&plugin_id, remove_data)
    });
    if result.is_ok() {
        for asset in purged_assets {
            let _ = std::fs::remove_file(super::assets::directory().join(asset));
        }
        if remove_data || force {
            super::record::remove_data(app, &plugin_id);
        }
        if remove_data {
            // 仅在清除插件数据时一并清除授权记忆；保留数据时（如重装/更新）沿用已授权文件夹。
            super::files::forget(&plugin_id);
            super::schedule::remove_plugin(app, &plugin_id);
        }
    }
    state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .remove(&plugin_id);
    state
        .plugins
        .config_errors
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .remove(&plugin_id);
    if result.is_ok() {
        state
            .plugins
            .load_errors
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&plugin_id);
    } else {
        // 只根据真实安装记录决定回滚或继续；数据库不可读时保留文件日志。
        super::load_all(app);
    }
    if remove_data {
        crate::settings_service::adopt_plugin_preferences(app, &state);
    }
    drop(settings_mutation);
    crate::quick_actions::refresh_plugins(app);
    let _ = app.emit("plugins:changed", ());
    result
}

pub fn package(root: &Path, destination: &Path, _host_version: &str) -> HostResult<()> {
    manifest::load(root)?;
    let files = build_entries(root)?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(io)?;
    let result = (|| {
        let mut archive = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        for (name, path, size) in files {
            archive.start_file(name, options).map_err(io)?;
            copy_file(&path, size, &mut archive)?;
        }
        archive.finish().map_err(io)?.sync_all().map_err(io)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(destination);
    }
    result
}

/// Directory installs sync only their release files, never settings, grants or a source checkout.
pub(crate) fn sync_archive(root: &Path) -> HostResult<(PathBuf, String)> {
    let path = root.join(ARCHIVE_FILE);
    let marker = root.join(HASH_FILE);
    let original_exists = path.try_exists().map_err(io)?;
    if !original_exists {
        let tmp =
            tempfile::tempdir_in(root.parent().ok_or_else(|| io("package root"))?).map_err(io)?;
        let new = tmp.path().join("release.zip");
        package(root, &new, "")?;
        std::fs::rename(&new, &path).map_err(io)?;
    }
    let path = super::files::checked(&path)?;
    if original_exists && marker.try_exists().map_err(io)? {
        let marker = super::files::checked(&marker)?;
        if marker.metadata().map_err(io)?.len() == 64 {
            let hash = std::fs::read_to_string(marker).map_err(io)?;
            if crate::workspace::is_digest(&hash) {
                return Ok((path, hash));
            }
        }
    }
    let hash = crate::workspace::digest(&archive_bytes(&path)?);
    let mut file = tempfile::NamedTempFile::new_in(root).map_err(io)?;
    file.write_all(hash.as_bytes()).map_err(io)?;
    file.persist(marker).map_err(io)?;
    Ok((path, hash))
}

pub(crate) fn archive_bytes(path: &Path) -> HostResult<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(super::files::checked(path)?)
        .map_err(io)?
        .take(SIZE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.is_empty() || bytes.len() as u64 > SIZE_LIMIT {
        return Err(io("invalid archive size"));
    }
    Ok(bytes)
}

fn existing_source_id(app: &AppHandle, plugin_id: &str) -> Option<String> {
    app.state::<AppState>()
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()?
        .plugin_records()
        .ok()?
        .into_iter()
        .find(|record| record.id == plugin_id)
        .and_then(|record| record.source)
}

pub(crate) fn prepare_synced(
    app: &AppHandle,
    bytes: &[u8],
    id: &str,
    version: &str,
    hash: &str,
    enabled: bool,
    remote_source: Option<String>,
) -> HostResult<Value> {
    let mut file = tempfile::NamedTempFile::new().map_err(io)?;
    file.write_all(bytes).map_err(io)?;
    let restored_source = existing_source_id(app, id).or(remote_source);
    let draft = prepare_with_source(app, file.path(), None, restored_source)?;
    let token = draft["token"].as_str().ok_or_else(|| io("install draft"))?;
    if draft["id"] != id || draft["version"] != version || draft["digest"] != hash {
        discard(app, token);
        return Err(HostError::new("CONFLICT", "云端安装包与同步记录不符"));
    }
    app.state::<AppState>()
        .plugins
        .staging
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(token)
        .ok_or_else(|| io("expired draft"))?
        .restored_enabled = Some(enabled);
    Ok(draft)
}

/// 同步拉取到市场插件后自动校验并安装（跳过高危权限静默授权）。
pub(crate) async fn install_draft_for_sync(
    app: &AppHandle,
    draft: Value,
    enabled: bool,
) -> HostResult<()> {
    let token = draft["token"]
        .as_str()
        .ok_or_else(|| io("install draft"))?
        .to_string();
    app.state::<AppState>()
        .plugins
        .staging
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(&token)
        .ok_or_else(|| io("expired draft"))?
        .restored_enabled = Some(enabled);

    // 同步来的插件不静默授予高危权限，高危权限需用户在插件管理页手动确认后授予。
    const DANGEROUS_PERMISSIONS: &[&str] = &[
        "process:exec",
        "developer:manage",
        "files:write",
        "input:simulate",
        "input:listen",
        "secrets:read",
        "http",
    ];
    let permissions: Vec<String> = draft["permissions"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter(|perm| !DANGEROUS_PERMISSIONS.contains(perm))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    install_prepared(app.clone(), token, permissions, || Ok(())).await
}

/// 同步拉取到云端插件安装包后自动校验并安装。
#[allow(dead_code)]
pub(crate) async fn install_synced(
    app: &AppHandle,
    bytes: Vec<u8>,
    id: String,
    version: String,
    hash: String,
    enabled: bool,
    remote_source: Option<String>,
) -> HostResult<()> {
    let app_clone = app.clone();
    let draft = tauri::async_runtime::spawn_blocking(move || {
        prepare_synced(
            &app_clone,
            &bytes,
            &id,
            &version,
            &hash,
            enabled,
            remote_source,
        )
    })
    .await
    .map_err(io)??;
    install_draft_for_sync(app, draft, enabled).await
}

#[cfg(test)]
mod sync_tests {
    use super::*;
    use crate::plugins::tests::Fixture;

    #[test]
    fn retained_zip_round_trips_and_directory_packaging_excludes_private_files() {
        let release = Fixture::new();
        release.load_compatible();
        std::fs::write(release.0.join(".env"), "local only").unwrap();
        let (first, hash) = sync_archive(&release.0).unwrap();
        let bytes = archive_bytes(&first).unwrap();
        assert_eq!(hash, crate::workspace::digest(&bytes));
        let restored = tempfile::tempdir().unwrap();
        assert_eq!(extract(&first, restored.path()).unwrap(), hash);
        assert!(!restored.path().join(".env").exists());
        assert!(!restored.path().join(".sol-package.zip").exists());
        std::fs::copy(first, restored.path().join(".sol-package.zip")).unwrap();
        let (original, original_hash) = sync_archive(restored.path()).unwrap();
        assert_eq!(archive_bytes(&original).unwrap(), bytes);
        assert_eq!(original_hash, hash);
        let preview = tree_digest(restored.path()).unwrap();
        std::fs::write(&original, b"changed after preview").unwrap();
        assert_ne!(tree_digest(restored.path()).unwrap(), preview);
        std::fs::remove_file(original).unwrap();
        std::fs::write(
            restored.path().join("dist/actions.js"),
            "// other build of the same version",
        )
        .unwrap();
        let (rebuilt, new_hash) = sync_archive(restored.path()).unwrap();
        assert_ne!(new_hash, hash);
        assert_eq!(
            new_hash,
            crate::workspace::digest(&archive_bytes(&rebuilt).unwrap())
        );
    }

    #[test]
    fn archive_cache_does_not_count_against_the_unpacked_quota() {
        let fixture = Fixture::new();
        fixture.load_compatible();
        let path = fixture.0.join(".sol-package.zip");
        std::fs::File::create(&path)
            .unwrap()
            .set_len(SIZE_LIMIT)
            .unwrap();
        assert!(fixture.load().is_ok());
        std::fs::rename(path, fixture.0.join("dist/oversize.bin")).unwrap();
        assert!(fixture.load().is_err());
    }
}

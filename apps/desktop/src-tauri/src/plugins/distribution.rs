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
}

const SIZE_LIMIT: u64 = 128 * 1024 * 1024;
const ENTRY_LIMIT: usize = 5000;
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
                    Some("dist" | "assets" | "sol.plugin.json")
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
    for entry in std::fs::read_dir(root).map_err(io)? {
        if !matches!(
            entry.map_err(io)?.file_name().to_str(),
            Some("sol.plugin.json" | "dist" | "assets")
        ) {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "暂存包包含未声明的构建产物",
            ));
        }
    }
    for (name, file, size) in build_entries(root)? {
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
        let name = entry.name().map_err(io)?.trim_end_matches('/').to_string();
        let relative = manifest::relative_path(&name)?;
        if name != "sol.plugin.json" && !matches!(name.split('/').next(), Some("assets" | "dist")) {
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
    tauri::async_runtime::spawn_blocking(move || prepare(&app, Path::new(&path), None))
        .await
        .map_err(io)?
}

pub(super) fn prepare(
    app: &AppHandle,
    path: &Path,
    offer: Option<super::market::Offer>,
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
            extract(&source, &target)?
        };
        let package = manifest::load(&target, &app.package_info().version.to_string())?;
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
        ensure_update_source(
            app,
            &package.manifest.id,
            offer.as_ref().map(|offer| offer.source_id.as_str()),
        )?;
        let tree_digest = tree_digest(&target)?;
        let configuration = config::prepare(&crate::paths::root(), &package.manifest)?;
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
    let result = json!({"token":token,"id":prepared.package.manifest.id,"name":prepared.package.manifest.name,"version":prepared.package.manifest.version,"permissions":prepared.package.manifest.permissions,"scopes":prepared.scopes,"digest":prepared.digest,"source":prepared.offer.as_ref().map(|offer| &offer.source)});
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

fn ensure_update_source(app: &AppHandle, plugin_id: &str, source: Option<&str>) -> HostResult<()> {
    if super::developer::is_official_id(plugin_id) {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "官方插件不可由第三方包替换",
        ));
    }
    let previous = match super::installed(app, plugin_id) {
        Ok(previous) => Some(previous),
        Err(error) if error.code == "NOT_FOUND" => None,
        Err(error) => return Err(error),
    };
    if previous.is_some_and(|previous| previous.official) {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "官方插件不可由第三方包替换",
        ));
    }
    let records = app
        .state::<AppState>()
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

fn discard(app: &AppHandle, token: &str) {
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
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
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
            .map(|offer| offer.source_id.as_str());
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
        let package = manifest::load(&staged, &app.package_info().version.to_string())?;
        let configuration = config::prepare(&crate::paths::root(), &package.manifest)?;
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
        let commands = super::project(&package, &document.values)?;
        let target = crate::paths::root()
            .join("plugins")
            .join(&package.manifest.id)
            .join(&package.manifest.version);
        if target.exists() {
            return Err(HostError::new("CONFLICT", "此版本已安装，请递增版本号"));
        }
        let previous = super::installed(&app, &package.manifest.id).ok();
        if let Some(old) = &previous {
            if old.development.is_none()
                && semver::Version::parse(&package.manifest.version)
                    .map_err(io)?
                    .cmp_precedence(
                        &semver::Version::parse(&old.package.manifest.version).map_err(io)?,
                    )
                    != std::cmp::Ordering::Greater
            {
                return Err(HostError::new("CONFLICT", "更新必须使用更高版本"));
            }
            if old.official {
                return Err(HostError::new(
                    "PERMISSION_DENIED",
                    "官方插件不可由第三方包替换",
                ));
            }
        }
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
                    )
            },
        )?;
        let package = manifest::Package {
            root: target,
            manifest: package.manifest,
        };
        let plugin = Installed {
            scopes: prepared.scopes.clone(),
            package,
            enabled: previous.as_ref().is_none_or(|plugin| plugin.enabled),
            permissions,
            source: source_id.map(str::to_owned),
            document,
            commands,
            official: false,
            development: None,
        };
        state
            .plugins
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(plugin.package.manifest.id.clone(), plugin);
        Ok(())
    }
    .await;
    cleanup(&staged);
    activate?;
    crate::quick_actions::refresh_plugins(&app);
    let _ = app.emit("plugins:changed", ());
    Ok(())
}

#[tauri::command]
pub async fn plugins_enable(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
    enabled: bool,
) -> HostResult<()> {
    super::host_only(&webview)?;
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    super::installed(&app, &plugin_id)?;
    if !enabled {
        super::sessions::remove_plugin(&app, &plugin_id).await?;
    }
    state
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .ok_or_else(|| HostError::new("IO_ERROR", "安装数据库不可用"))?
        .plugin_enable(&plugin_id, enabled)?;
    if let Some(plugin) = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get_mut(&plugin_id)
    {
        plugin.enabled = enabled;
    }
    crate::quick_actions::refresh_plugins(&app);
    let _ = app.emit("plugins:changed", ());
    Ok(())
}

#[tauri::command]
pub async fn plugins_uninstall(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
    remove_data: bool,
) -> HostResult<()> {
    super::host_only(&webview)?;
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
            crate::settings_service::recover_pending(&app, &state)?;
        }
        let recovery = super::uninstall::recover_one(
            &root,
            &journal,
            &records,
            &app.package_info().version.to_string(),
        );
        if remove_data {
            crate::settings_service::adopt_plugin_preferences(&app, &state);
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
        super::load_all(&app);
    }
    let plugin = super::installed(&app, &plugin_id)?;
    super::activation::ensure_ready(&root, &plugin_id)?;
    crate::config_write::ensure_clear(
        &crate::paths::root(),
        crate::config_write::Item::Plugin(&plugin_id),
    )?;
    if plugin.official {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "随应用分发的官方插件不可卸载",
        ));
    }
    super::sessions::remove_plugin(&app, &plugin_id).await?;
    let settings_mutation = remove_data.then(|| {
        state
            .settings_mutation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    });
    if remove_data {
        crate::settings_service::recover_pending(&app, &state)?;
    }
    let result = super::uninstall::run(&root, &plugin, remove_data, || {
        state
            .usage
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .filter(|store| !store.in_memory)
            .ok_or_else(|| HostError::new("IO_ERROR", "安装数据库不可用"))
            .and_then(|store| store.plugin_remove(&plugin_id, remove_data))
    });
    if result.is_ok() && remove_data {
        super::record::remove_data(&app, &plugin_id);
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
    if result.is_err() {
        // 只根据真实安装记录决定回滚或继续；数据库不可读时保留文件日志。
        super::load_all(&app);
    }
    if remove_data {
        crate::settings_service::adopt_plugin_preferences(&app, &state);
    }
    drop(settings_mutation);
    crate::quick_actions::refresh_plugins(&app);
    let _ = app.emit("plugins:changed", ());
    result
}

pub fn package(root: &Path, destination: &Path, host_version: &str) -> HostResult<()> {
    manifest::load(root, host_version)?;
    let files = build_entries(root)?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(io)?;
    let result = (|| {
        let mut archive = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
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

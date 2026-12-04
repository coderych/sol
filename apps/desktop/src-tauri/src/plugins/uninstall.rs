use super::{Installed, config, manifest, store::InstalledRecord};
use crate::error::{HostError, HostResult};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

const MARKER: &str = ".sol-uninstall.json";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Journal {
    pub plugin_id: String,
    pub name: String,
    pub version: String,
    directory: String,
    token: String,
    pub remove_data: bool,
    /// 无清单卸载（损坏记录）不能重解析旧清单；旧日志缺省按需解析清单处理。
    #[serde(default)]
    pub manifestless: bool,
    configuration_hash: Option<String>,
}

#[derive(Clone)]
pub struct Pending {
    pub id: String,
    pub name: String,
    pub version: String,
    pub remove_data: bool,
    pub error: String,
}

/// 卸载只依赖安装元数据；不兼容/加载失败的记录无法提供完整 `Installed`。
#[derive(Clone, Debug)]
pub struct Target {
    pub plugin_id: String,
    pub name: String,
    pub version: String,
    pub directory: String,
    /// 由数据库记录构造、未解析清单时置 true；恢复日志据此跳过清单校验。
    pub manifestless: bool,
}

impl Target {
    pub fn from_installed(plugin: &Installed, locale: &str) -> HostResult<Self> {
        let manifest = &plugin.package.manifest;
        let name = super::manifest::localize(&manifest.name, locale, &manifest.languages);
        Ok(Self {
            plugin_id: manifest.id.clone(),
            name: bounded_name(if name.is_empty() {
                manifest.id.clone()
            } else {
                name
            }),
            version: manifest.version.clone(),
            directory: plugin
                .package
                .root
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| io("安装目录无效"))?
                .into(),
            manifestless: false,
        })
    }

    pub fn from_record(root: &Path, record: &InstalledRecord) -> HostResult<Self> {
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
        Ok(Self {
            plugin_id: record.id.clone(),
            name: bounded_name(
                super::stored_name(root, &record.id, directory)
                    .unwrap_or_else(|| record.id.clone()),
            ),
            version: record.version.clone(),
            directory: directory.into(),
            manifestless: true,
        })
    }
}

fn bounded_name(name: String) -> String {
    name.chars().take(200).collect()
}

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new(
        "IO_ERROR",
        "插件卸载尚未完成，保留恢复记录；可重试或重启继续",
    )
}

pub fn path(root: &Path, id: &str) -> PathBuf {
    root.join("plugin-settings")
        .join(format!(".{id}.uninstall"))
}

pub fn ensure_ready(root: &Path, id: &str) -> HostResult<()> {
    if !crate::settings::is_plugin_command(&format!("{id}:check")) {
        return Err(HostError::new("INVALID_ARGUMENT", "插件卸载身份无效"));
    }
    if path(root, id).try_exists().map_err(io)? {
        return Err(HostError::new(
            "CONFLICT",
            "插件卸载尚待恢复，请在插件管理中重试",
        ));
    }
    Ok(())
}

fn hash(file: &Path) -> HostResult<Option<String>> {
    let file = match std::fs::File::open(file) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io(error)),
    };
    let mut bytes = Vec::new();
    file.take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() > 1024 * 1024 {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            "卸载配置文件超过 1 MiB，保留文件",
        ));
    }
    Ok(Some(
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    ))
}

fn trash(root: &Path, journal: &Journal) -> PathBuf {
    root.join("plugins/.staging")
        .join(format!("uninstall-{}", journal.token))
}

fn checked(root: &Path, journal: &Journal) -> HostResult<()> {
    if !crate::settings::is_plugin_command(&format!("{}:check", journal.plugin_id))
        || journal.name.is_empty()
        || journal.name.chars().count() > 200
        || !config::valid_reference(&journal.token)
        || manifest::relative_path(&journal.directory)?
            .components()
            .count()
            != 1
        || (journal.directory.starts_with("dev-")
            && !journal
                .directory
                .strip_prefix("dev-")
                .is_some_and(config::valid_reference))
        || journal.configuration_hash.as_ref().is_some_and(|hash| {
            hash.len() != 64
                || !hash
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        })
    {
        return Err(HostError::new("INVALID_ARGUMENT", "插件卸载恢复记录无效"));
    }
    let root_path = super::files::checked(root)?;
    for target in [
        root.join("plugins"),
        root.join("plugins/.staging"),
        root.join("plugin-settings"),
        root.join("plugins").join(&journal.plugin_id),
        trash(root, journal),
        path(root, &journal.plugin_id),
    ]
    .into_iter()
    .chain(std::iter::once(config::path(root, &journal.plugin_id)))
    {
        match std::fs::symlink_metadata(&target) {
            Ok(_) if !super::files::checked(&target)?.starts_with(&root_path) => {
                return Err(HostError::new(
                    "PERMISSION_DENIED",
                    "卸载路径不属于宿主数据目录",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(io(error)),
        }
    }
    Ok(())
}

pub(super) fn read(root: &Path, id: &str) -> HostResult<Journal> {
    if !crate::settings::is_plugin_command(&format!("{id}:check")) {
        return Err(HostError::new("INVALID_ARGUMENT", "插件卸载身份无效"));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path(root, id))
        .and_then(|file| file.take(4097).read_to_end(&mut bytes))
        .map_err(io)?;
    if bytes.len() > 4096 {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件卸载恢复记录过大"));
    }
    let journal: Journal = serde_json::from_slice(&bytes)
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "插件卸载恢复记录无效"))?;
    if journal.plugin_id != id {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "插件卸载恢复记录身份不符",
        ));
    }
    checked(root, &journal)?;
    Ok(journal)
}

fn marker(root: &Path, journal: &Journal, required: bool) -> HostResult<()> {
    let directory = trash(root, journal);
    let file = directory.join(MARKER);
    if !file.try_exists().map_err(io)? {
        if !required || std::fs::read_dir(directory).map_err(io)?.next().is_none() {
            return Ok(());
        }
        return Err(HostError::new(
            "CONFLICT",
            "待删除目录缺少卸载身份标记，保留文件",
        ));
    }
    super::files::checked(&file)?;
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .and_then(|file| file.take(1025).read_to_end(&mut bytes))
        .map_err(io)?;
    let actual: serde_json::Value = serde_json::from_slice(&bytes).map_err(io)?;
    if actual != json!({"pluginId":journal.plugin_id,"token":journal.token}) {
        return Err(HostError::new("CONFLICT", "待删除目录的卸载身份不符"));
    }
    Ok(())
}

/// 常规日志重新解析清单校验身份；无清单日志只能校验记录与目录本身。
fn identified(directory: &Path, journal: &Journal) -> HostResult<()> {
    if journal.manifestless {
        return if directory.try_exists().map_err(io)? {
            Ok(())
        } else {
            Err(HostError::new("CONFLICT", "卸载包与安装记录不符"))
        };
    }
    let package = super::manifest::load_dev(directory, journal.directory.starts_with("dev-"))?;
    if package.manifest.id != journal.plugin_id || package.manifest.version != journal.version {
        return Err(HostError::new("CONFLICT", "卸载包与安装记录不符"));
    }
    Ok(())
}

fn rollback(
    root: &Path,
    journal: &Journal,
    record: &InstalledRecord,
    _host_version: &str,
) -> HostResult<()> {
    if record.version != journal.version
        || record
            .development
            .as_ref()
            .map_or(record.version.as_str(), |registration| {
                registration.snapshot.as_str()
            })
            != journal.directory
    {
        return Err(HostError::new("CONFLICT", "安装已改变，保留卸载恢复记录"));
    }
    let source = root.join("plugins").join(&journal.plugin_id);
    let removed = trash(root, journal);
    match (
        source.try_exists().map_err(io)?,
        removed.try_exists().map_err(io)?,
    ) {
        (true, false) => identified(&source.join(&journal.directory), journal)?,
        (false, true) => {
            let directory = removed.join(&journal.directory);
            let mark = removed.join(MARKER);
            let marked = mark.try_exists().map_err(io)?;
            if marked {
                marker(root, journal, true)?;
            } else if !directory.try_exists().map_err(io)? {
                // 标记缺失时，回收站目录里必须有预期的版本目录，否则无法证明身份。
                return Err(HostError::new(
                    "CONFLICT",
                    "待删除目录缺少卸载身份标记，保留文件",
                ));
            }
            // 常规日志由清单解析校验 id/version；无清单日志只能校验目录存在性。
            identified(&directory, journal)?;
            if marked {
                std::fs::remove_file(mark).map_err(io)?;
            }
            std::fs::rename(removed, source).map_err(io)?;
        }
        _ => {
            return Err(HostError::new(
                "CONFLICT",
                "卸载目录状态不明确，保留恢复记录",
            ));
        }
    }
    std::fs::remove_file(path(root, &journal.plugin_id)).map_err(io)
}

fn finish(root: &Path, journal: &Journal) -> HostResult<()> {
    if root
        .join("plugins")
        .join(&journal.plugin_id)
        .try_exists()
        .map_err(io)?
    {
        return Err(HostError::new(
            "CONFLICT",
            "插件目录已重新出现，保留卸载恢复记录",
        ));
    }
    crate::config_write::ensure_clear(root, crate::config_write::Item::Plugin(&journal.plugin_id))?;
    let removed = trash(root, journal);
    if removed.try_exists().map_err(io)? {
        marker(root, journal, true)?;
    }
    if journal.remove_data {
        let file = config::path(root, &journal.plugin_id);
        if hash(&file)?.is_some_and(|actual| Some(&actual) != journal.configuration_hash.as_ref()) {
            return Err(HostError::new(
                "CONFLICT",
                "卸载期间配置已被外部修改，保留数据与恢复记录",
            ));
        }
        crate::settings::clear_plugin_preferences(root, &journal.plugin_id)?;
        super::secrets::cleanup(
            root,
            &config::Document {
                plugin_id: journal.plugin_id.clone(),
                revision: 0,
                values: json!({}),
                secret_refs: Default::default(),
            },
        )?;
        if file.try_exists().map_err(io)? {
            std::fs::remove_file(file).map_err(io)?;
        }
    }
    if removed.try_exists().map_err(io)? {
        // 先完整检查目录树，身份标记最后移除；部分删除失败仍可继续清理。
        let base = super::files::checked(&removed)?;
        for entry in walkdir::WalkDir::new(&removed) {
            if !super::files::checked(entry.map_err(io)?.path())?.starts_with(&base) {
                return Err(HostError::new(
                    "PERMISSION_DENIED",
                    "待删除目录包含越界路径",
                ));
            }
        }
        for entry in std::fs::read_dir(&removed).map_err(io)? {
            let entry = entry.map_err(io)?;
            if entry.file_name() == MARKER {
                continue;
            }
            if entry.file_type().map_err(io)?.is_dir() {
                std::fs::remove_dir_all(entry.path()).map_err(io)?;
            } else {
                std::fs::remove_file(entry.path()).map_err(io)?;
            }
        }
        let mark = removed.join(MARKER);
        if mark.try_exists().map_err(io)? {
            std::fs::remove_file(mark).map_err(io)?;
        }
        std::fs::remove_dir(removed).map_err(io)?;
    }
    std::fs::remove_file(path(root, &journal.plugin_id)).map_err(io)
}

pub(super) fn run(
    root: &Path,
    target: &Target,
    remove_data: bool,
    commit: impl FnOnce() -> HostResult<()>,
) -> HostResult<()> {
    let id = &target.plugin_id;
    super::activation::ensure_ready(root, id)?;
    crate::config_write::ensure_clear(root, crate::config_write::Item::Plugin(id))?;
    let journal = Journal {
        plugin_id: id.clone(),
        name: target.name.clone(),
        version: target.version.clone(),
        directory: target.directory.clone(),
        token: uuid::Uuid::new_v4().to_string(),
        remove_data,
        manifestless: target.manifestless,
        configuration_hash: hash(&config::path(root, id))?,
    };
    checked(root, &journal)?;
    config::write_atomic(
        &path(root, id),
        &serde_json::to_value(&journal).map_err(io)?,
    )?;
    let source = root.join("plugins").join(id);
    // 目录可能已被上一次中断的卸载移入回收站或手动清理；仍可完成记录删除。
    if source.try_exists().map_err(io)? {
        std::fs::create_dir_all(root.join("plugins/.staging")).map_err(io)?;
        std::fs::rename(&source, trash(root, &journal)).map_err(io)?;
        config::write_atomic(
            &trash(root, &journal).join(MARKER),
            &json!({"pluginId":id,"token":journal.token}),
        )?;
    }
    commit()?;
    finish(root, &journal)
}

pub(super) fn recover_one(
    root: &Path,
    journal: &Journal,
    records: &[InstalledRecord],
    host_version: &str,
) -> HostResult<()> {
    checked(root, journal)?;
    if root
        .join("plugin-settings")
        .join(format!(".{}.activation", journal.plugin_id))
        .try_exists()
        .map_err(io)?
    {
        return Err(HostError::new(
            "CONFLICT",
            "卸载与激活记录同时存在，保留恢复记录",
        ));
    }
    match records.iter().find(|record| record.id == journal.plugin_id) {
        Some(record) => rollback(root, journal, record, host_version),
        None => finish(root, journal),
    }
}

pub fn recover(
    root: &Path,
    records: Option<&[InstalledRecord]>,
    host_version: &str,
) -> Vec<Pending> {
    let Ok(entries) = std::fs::read_dir(root.join("plugin-settings")) else {
        return Vec::new();
    };
    let mut pending = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|name| name.strip_prefix('.'))
            .and_then(|name| name.strip_suffix(".uninstall"))
        else {
            continue;
        };
        if !crate::settings::is_plugin_command(&format!("{id}:check")) {
            continue;
        }
        let journal = read(root, id);
        let result = journal
            .as_ref()
            .map_err(|error| error.clone())
            .and_then(|journal| {
                records
                    .ok_or_else(|| io("安装数据库不可用"))
                    .and_then(|records| recover_one(root, journal, records, host_version))
            });
        if let Err(error) = result {
            pending.push(Pending {
                id: id.into(),
                name: journal
                    .as_ref()
                    .map_or(id, |journal| journal.name.as_str())
                    .into(),
                version: journal
                    .as_ref()
                    .map_or("", |journal| journal.version.as_str())
                    .into(),
                remove_data: journal.as_ref().is_ok_and(|journal| journal.remove_data),
                error: error.message,
            });
        }
    }
    pending
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::tests::{Fixture, mixed};

    fn fixture() -> (Fixture, Installed, InstalledRecord) {
        let fixture = Fixture::new();
        fixture.manifest(&mixed());
        let manifest = fixture.load().unwrap().manifest;
        let target = fixture
            .0
            .join("plugins")
            .join(&manifest.id)
            .join(&manifest.version);
        std::fs::create_dir_all(&target).unwrap();
        crate::plugins::distribution::copy_build(&fixture.0, &target).unwrap();
        let package = crate::plugins::manifest::load(&target).unwrap();
        let defaults = config::load(&fixture.0, &manifest).unwrap();
        let document = config::save(
            &fixture.0,
            &manifest,
            &defaults,
            &json!({"prefix":"saved"}),
            defaults.revision,
        )
        .unwrap();
        let record = InstalledRecord {
            id: manifest.id.clone(),
            version: manifest.version.clone(),
            enabled: true,
            source: None,
            permissions: vec![],
            scopes: json!({}),
            development: None,
        };
        let plugin = Installed {
            package,
            enabled: true,
            permissions: vec![],
            scopes: json!({}),
            source: None,
            commands: vec![],
            document,
            development: None,
            compatible: true,
            incompatible: None,
        };
        (fixture, plugin, record)
    }

    fn interrupt(root: &Path, plugin: &Installed, remove_data: bool) -> Journal {
        let target = Target::from_installed(plugin, "zh-CN").unwrap();
        assert!(run(root, &target, remove_data, || Err(io("interruption"))).is_err());
        read(root, &plugin.package.manifest.id).unwrap()
    }

    #[test]
    fn interruption_before_database_commit_restores_code_and_keeps_user_values() {
        let (fixture, plugin, record) = fixture();
        let file = config::path(&fixture.0, &record.id);
        let bytes = std::fs::read(&file).unwrap();
        let journal = interrupt(&fixture.0, &plugin, true);
        assert!(!plugin.package.root.exists());
        assert!(ensure_ready(&fixture.0, &record.id).is_err());
        assert!(recover(&fixture.0, Some(&[record]), "0.1.0").is_empty());
        assert!(plugin.package.root.exists());
        assert_eq!(std::fs::read(file).unwrap(), bytes);
        assert!(!trash(&fixture.0, &journal).exists());
        assert!(!path(&fixture.0, &journal.plugin_id).exists());
        assert!(recover(&fixture.0, Some(&[]), "0.1.0").is_empty());
    }

    #[test]
    fn journal_without_manifestless_field_defaults_to_manifest_validation() {
        let (fixture, plugin, record) = fixture();
        let journal = interrupt(&fixture.0, &plugin, true);
        let log = path(&fixture.0, &journal.plugin_id);
        let mut legacy = serde_json::to_value(&journal).unwrap();
        legacy.as_object_mut().unwrap().remove("manifestless");
        std::fs::write(&log, legacy.to_string()).unwrap();
        assert!(!read(&fixture.0, &journal.plugin_id).unwrap().manifestless);
        assert!(recover(&fixture.0, Some(&[record]), "0.1.0").is_empty());
        assert!(plugin.package.root.exists());
        assert!(!log.exists());
    }

    #[test]
    fn committed_uninstall_recovers_partial_code_cleanup_and_preserves_or_clears_values() {
        for remove_data in [false, true] {
            let (fixture, plugin, _) = fixture();
            let file = config::path(&fixture.0, &plugin.package.manifest.id);
            let bytes = std::fs::read(&file).unwrap();
            let journal = interrupt(&fixture.0, &plugin, remove_data);
            let log = std::fs::read_to_string(path(&fixture.0, &journal.plugin_id)).unwrap();
            assert!(!log.contains("saved"));
            std::fs::remove_dir_all(
                trash(&fixture.0, &journal)
                    .join(&journal.directory)
                    .join("dist"),
            )
            .unwrap();
            assert!(recover(&fixture.0, Some(&[]), "0.1.0").is_empty());
            assert!(!trash(&fixture.0, &journal).exists());
            assert_eq!(file.exists(), !remove_data);
            if !remove_data {
                assert_eq!(std::fs::read(file).unwrap(), bytes);
            }
        }
    }

    #[test]
    fn changed_configuration_or_wrong_marker_blocks_committed_cleanup() {
        let (fixture, plugin, _) = fixture();
        let journal = interrupt(&fixture.0, &plugin, true);
        let file = config::path(&fixture.0, &journal.plugin_id);
        let original = std::fs::read(&file).unwrap();
        std::fs::write(&file, "external edit").unwrap();
        assert_eq!(recover(&fixture.0, Some(&[]), "0.1.0").len(), 1);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "external edit");
        assert!(trash(&fixture.0, &journal).exists());
        std::fs::write(&file, original).unwrap();
        let mark = trash(&fixture.0, &journal).join(MARKER);
        std::fs::write(
            &mark,
            json!({"pluginId":"com.other.plugin","token":journal.token}).to_string(),
        )
        .unwrap();
        assert_eq!(recover(&fixture.0, Some(&[]), "0.1.0").len(), 1);
        assert!(file.exists());
        assert!(path(&fixture.0, &journal.plugin_id).exists());
    }

    #[test]
    fn invalid_recovery_documents_and_unreadable_database_preserve_all_files() {
        let (fixture, plugin, _) = fixture();
        let journal = interrupt(&fixture.0, &plugin, true);
        let log = path(&fixture.0, &journal.plugin_id);
        let original = serde_json::to_value(&journal).unwrap();
        let bytes = std::fs::read(config::path(&fixture.0, &journal.plugin_id)).unwrap();
        assert_eq!(recover(&fixture.0, None, "0.1.0").len(), 1);
        for (field, value) in [
            ("pluginId", json!("com.other.plugin")),
            ("token", json!("../elsewhere")),
            ("directory", json!("../elsewhere")),
            ("configurationHash", json!("bad")),
            ("removeData", json!("true")),
            ("manifestless", json!("true")),
        ] {
            let mut invalid = original.clone();
            invalid[field] = value;
            std::fs::write(&log, invalid.to_string()).unwrap();
            assert_eq!(recover(&fixture.0, Some(&[]), "0.1.0").len(), 1);
            assert_eq!(
                std::fs::read(config::path(&fixture.0, &journal.plugin_id)).unwrap(),
                bytes
            );
            assert!(trash(&fixture.0, &journal).exists());
        }
        std::fs::write(&log, vec![b' '; 4097]).unwrap();
        assert_eq!(recover(&fixture.0, Some(&[]), "0.1.0").len(), 1);
        assert!(log.exists());
    }
}

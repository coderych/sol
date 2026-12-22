use super::{config, manifest, store::InstalledRecord};
use crate::error::{HostError, HostResult};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    directory: String,
    upgrade: config::Upgrade,
}

fn path(root: &Path, plugin_id: &str) -> PathBuf {
    crate::paths::plugin_settings_dir(root).join(format!(".{plugin_id}.activation"))
}

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "插件激活恢复失败，保留恢复记录")
}

pub fn ensure_ready(root: &Path, plugin_id: &str) -> HostResult<()> {
    super::uninstall::ensure_ready(root, plugin_id)?;
    if path(root, plugin_id).try_exists().map_err(io)? {
        return Err(HostError::new("CONFLICT", "插件激活尚待恢复，请重启后重试"));
    }
    Ok(())
}

/// 无清单卸载不依赖配置回滚；旧格式或无法恢复的激活日志直接清理，避免永久阻塞卸载。
pub(super) fn discard_stale(root: &Path, plugin_id: &str) -> HostResult<()> {
    let file = path(root, plugin_id);
    if !file.try_exists().map_err(io)? {
        return Ok(());
    }
    if let Ok(value) =
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&file).map_err(io)?)
        && let Some(id) = value
            .pointer("/upgrade/document/pluginId")
            .and_then(serde_json::Value::as_str)
        && id != plugin_id
    {
        return Err(HostError::new("CONFLICT", "插件激活恢复记录身份不符"));
    }
    std::fs::remove_file(file).map_err(io)
}

fn checked(journal: &Journal) -> HostResult<()> {
    let id = &journal.upgrade.document.plugin_id;
    if !crate::settings::is_plugin_command(&format!("{id}:check"))
        || manifest::relative_path(&journal.directory)?
            .components()
            .count()
            != 1
        || (journal.directory.starts_with("dev-")
            && !journal
                .directory
                .strip_prefix("dev-")
                .is_some_and(config::valid_reference))
        || journal
            .upgrade
            .previous
            .as_ref()
            .is_some_and(|previous| previous.plugin_id != *id)
    {
        return Err(HostError::new("INVALID_ARGUMENT", "插件激活恢复记录无效"));
    }
    for document in
        std::iter::once(&journal.upgrade.document).chain(journal.upgrade.previous.iter())
    {
        if !document.values.is_object()
            || document.secret_refs.len() > 128
            || document
                .secret_refs
                .values()
                .any(|reference| !config::valid_reference(reference))
        {
            return Err(HostError::new("INVALID_ARGUMENT", "插件激活恢复文档无效"));
        }
        if serde_json::to_vec_pretty(document).map_or(true, |bytes| bytes.len() > 1024 * 1024) {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "插件激活恢复文档超过 1 MiB",
            ));
        }
    }
    if let Some(previous) = &journal.upgrade.previous {
        let document = &journal.upgrade.document;
        let changed =
            previous.values != document.values || previous.secret_refs != document.secret_refs;
        let revision = if changed {
            previous.revision.checked_add(1)
        } else {
            Some(previous.revision)
        };
        if revision != Some(document.revision) {
            return Err(HostError::new("INVALID_ARGUMENT", "插件激活恢复快照不一致"));
        }
    } else if journal.upgrade.document.revision != 0
        || !journal.upgrade.document.secret_refs.is_empty()
    {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "插件首次激活恢复快照无效",
        ));
    }
    Ok(())
}

fn rollback(root: &Path, journal: &Journal) -> HostResult<()> {
    config::rollback(root, &journal.upgrade)?;
    let target = root
        .join("plugins")
        .join(&journal.upgrade.document.plugin_id)
        .join(&journal.directory);
    if target.try_exists().map_err(io)? {
        super::files::checked(&target)?;
        std::fs::remove_dir_all(target).map_err(io)?;
    }
    std::fs::remove_file(path(root, &journal.upgrade.document.plugin_id)).map_err(io)
}

/// JSON 与安装数据库之间使用可恢复日志；数据库激活是提交点。
pub fn commit(
    root: &Path,
    manifest: &manifest::Manifest,
    upgrade: &config::Upgrade,
    directory: &str,
    operation: impl FnOnce() -> HostResult<()>,
) -> HostResult<()> {
    if config::prepare_for_install(root, manifest)? != *upgrade {
        return Err(HostError::new(
            "CONFLICT",
            "安装预览后的配置已变更，请重新检查",
        ));
    }
    let journal = Journal {
        directory: directory.into(),
        upgrade: upgrade.clone(),
    };
    checked(&journal)?;
    let file = path(root, &manifest.id);
    let value = serde_json::json!(journal);
    if serde_json::to_vec_pretty(&value).map_or(true, |bytes| bytes.len() > 3 * 1024 * 1024) {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件激活恢复记录过大"));
    }
    config::write_atomic(&file, &value)?;
    let result = config::write_atomic(
        &config::path(root, &manifest.id),
        &serde_json::json!(upgrade.document),
    )
    .and_then(|_| operation());
    if let Err(error) = result {
        rollback(root, &journal)?;
        return Err(error);
    }
    // 提交已完成；清理失败不能把成功激活误报成回滚。后续配置写入由日志阻止。
    if std::fs::remove_file(file).is_err() {
        log::warn!("插件已激活，恢复记录将在重启时清理");
    }
    if upgrade
        .previous
        .as_ref()
        .is_none_or(|previous| previous.secret_refs != upgrade.document.secret_refs)
        && let Err(error) = super::secrets::cleanup(root, &upgrade.document)
    {
        log::warn!("插件配置已重置，旧凭据清理失败：{}", error.code);
    }
    Ok(())
}

pub fn recover(root: &Path, records: &[InstalledRecord], _host_version: &str) -> Vec<HostError> {
    let directory = crate::paths::plugin_settings_dir(root);
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => return vec![io(error)],
    };
    let mut errors = Vec::new();
    for entry in entries {
        let result = (|| -> HostResult<()> {
            let entry = entry.map_err(io)?;
            if entry
                .path()
                .extension()
                .is_none_or(|extension| extension != "activation")
            {
                return Ok(());
            }
            let mut bytes = Vec::new();
            std::fs::File::open(entry.path())
                .and_then(|file| file.take(3 * 1024 * 1024 + 1).read_to_end(&mut bytes))
                .map_err(io)?;
            if bytes.len() > 3 * 1024 * 1024 {
                return Err(HostError::new("QUOTA_EXCEEDED", "插件激活恢复记录过大"));
            }
            let journal: Journal = serde_json::from_slice(&bytes).map_err(io)?;
            checked(&journal)?;
            let id = &journal.upgrade.document.plugin_id;
            if entry.path() != path(root, id) {
                return Err(HostError::new(
                    "INVALID_ARGUMENT",
                    "插件激活恢复记录身份不符",
                ));
            }
            super::uninstall::ensure_ready(root, id)?;
            let installed = records.iter().find(|record| record.id == *id);
            let active_directory = installed.map(|record| {
                record
                    .development
                    .as_ref()
                    .map_or(record.version.as_str(), |registration| {
                        registration.snapshot.as_str()
                    })
            });
            if let Some(record) = installed
                && active_directory == Some(journal.directory.as_str())
            {
                let package = manifest::load_dev(
                    &root.join("plugins").join(id).join(&journal.directory),
                    journal.directory.starts_with("dev-"),
                )?;
                if package.manifest.id != *id || package.manifest.version != record.version {
                    return Err(HostError::new("CONFLICT", "激活包与恢复记录不符"));
                }
                config::validate_document(&package.manifest, &journal.upgrade.document)?;
                if config::read(&config::path(root, id))? != journal.upgrade.document {
                    return Err(HostError::new(
                        "CONFLICT",
                        "激活配置已被外部修改，保留恢复记录",
                    ));
                }
                std::fs::remove_file(entry.path()).map_err(io)
            } else {
                rollback(root, &journal)
            }
        })();
        if let Err(error) = result {
            errors.push(error);
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::tests::{Fixture, mixed};
    use serde_json::{Value, json};

    fn fixture() -> (
        Fixture,
        manifest::Manifest,
        manifest::Manifest,
        config::Upgrade,
    ) {
        let fixture = Fixture::new();
        fixture.manifest(&mixed());
        let old = fixture.load().unwrap().manifest;
        let initial = config::load(&fixture.0, &old).unwrap();
        config::save(&fixture.0, &old, &initial, &json!({"prefix":"saved"}), 0).unwrap();
        let mut next = mixed();
        next["version"] = json!("0.2.0");
        next["settingsSchema"]["fields"]
            .as_array_mut()
            .unwrap()
            .push(json!({"key":"timeout","type":"number","value":10}));
        fixture.manifest(&next);
        let new = fixture.load().unwrap().manifest;
        let upgrade = config::prepare(&fixture.0, &new).unwrap();
        (fixture, old, new, upgrade)
    }

    #[test]
    fn restoring_disabled_does_not_enable_or_grant_the_plugin() {
        let fixture = Fixture::new();
        let manifest = fixture.load_compatible().manifest;
        let store = crate::usage::test_store(&fixture.0.join("sol.db"));
        store
            .plugin_activate(&manifest, &[], &Value::Null, None, None, Some(false))
            .unwrap();
        let record = store.plugin_records().unwrap().pop().unwrap();
        assert!(!record.enabled && record.permissions.is_empty());
        store
            .plugin_activate(&manifest, &[], &Value::Null, None, None, None)
            .unwrap();
        assert!(!store.plugin_records().unwrap()[0].enabled);
    }

    #[test]
    fn old_shape_configuration_activates_with_a_clean_reset() {
        let fixture = Fixture::new();
        fixture.manifest(&mixed());
        let manifest = fixture.load().unwrap().manifest;
        let file = config::path(&fixture.0, &manifest.id);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            json!({"pluginId":manifest.id.clone(),"schemaVersion":1,"revision":5,"values":{"prefix":"saved"},"secretRefs":{}})
                .to_string(),
        )
        .unwrap();
        let upgrade = config::prepare(&fixture.0, &manifest).unwrap();
        assert!(upgrade.previous.is_none());
        assert_eq!(upgrade.document.revision, 0);
        commit(
            &fixture.0,
            &manifest,
            &upgrade,
            &manifest.version,
            || Ok(()),
        )
        .unwrap();
        let loaded = config::load(&fixture.0, &manifest).unwrap();
        assert_eq!(loaded.values, json!({"prefix":""}));
        assert!(loaded.secret_refs.is_empty());
    }

    fn copy_package(root: &Path, manifest: &manifest::Manifest) -> PathBuf {
        let target = root
            .join("plugins")
            .join(&manifest.id)
            .join(&manifest.version);
        std::fs::create_dir_all(&target).unwrap();
        crate::plugins::distribution::copy_build(root, &target).unwrap();
        target
    }

    #[test]
    fn concurrent_uninstall_record_blocks_activation_recovery_without_changing_files() {
        let (fixture, _, new, upgrade) = fixture();
        let target = copy_package(&fixture.0, &new);
        let file = config::path(&fixture.0, &new.id);
        let original = std::fs::read(&file).unwrap();
        let journal = Journal {
            directory: new.version.clone(),
            upgrade,
        };
        let activation = path(&fixture.0, &new.id);
        config::write_atomic(&activation, &serde_json::to_value(&journal).unwrap()).unwrap();
        let removal = crate::plugins::uninstall::path(&fixture.0, &new.id);
        std::fs::write(&removal, "{}").unwrap();
        let bytes = std::fs::read(&activation).unwrap();
        assert_eq!(recover(&fixture.0, &[], "0.1.0")[0].code, "CONFLICT");
        assert!(target.exists());
        assert_eq!(std::fs::read(&file).unwrap(), original);
        assert_eq!(std::fs::read(&activation).unwrap(), bytes);
        assert_eq!(std::fs::read_to_string(removal).unwrap(), "{}");
    }

    #[test]
    fn failed_activation_restores_configuration_and_removes_only_the_new_package() {
        let (fixture, old, new, upgrade) = fixture();
        let store = crate::usage::test_store(&fixture.0.join("sol.db"));
        store
            .plugin_activate(&old, &[], &Value::Null, None, None, None)
            .unwrap();
        let failure = commit(&fixture.0, &new, &upgrade, &new.version, || {
            copy_package(&fixture.0, &new);
            Err(HostError::new("IO_ERROR", "测试数据库拒绝提交"))
        })
        .unwrap_err();
        assert_eq!(failure.code, "IO_ERROR");
        assert_eq!(
            config::load(&fixture.0, &old).unwrap(),
            upgrade.previous.unwrap()
        );
        assert_eq!(store.plugin_records().unwrap()[0].version, old.version);
        assert!(
            !fixture
                .0
                .join("plugins")
                .join(&new.id)
                .join(&new.version)
                .exists()
        );
        assert!(!path(&fixture.0, &new.id).exists());
    }

    #[test]
    fn failed_first_activation_preserves_the_original_source() {
        let fixture = Fixture::new();
        fixture.manifest(&mixed());
        let manifest = fixture.load().unwrap().manifest;
        let upgrade = config::prepare(&fixture.0, &manifest).unwrap();
        assert_eq!(
            commit(&fixture.0, &manifest, &upgrade, &manifest.version, || {
                copy_package(&fixture.0, &manifest);
                Err(HostError::new("IO_ERROR", "测试拒绝首次激活"))
            })
            .unwrap_err()
            .code,
            "IO_ERROR"
        );
        assert!(!config::path(&fixture.0, &manifest.id).exists());
        assert!(!path(&fixture.0, &manifest.id).exists());
    }

    #[test]
    fn interruptions_before_database_commit_roll_back_each_file_phase_idempotently() {
        for phase in 0..3 {
            let (fixture, old, new, upgrade) = fixture();
            let store = crate::usage::test_store(&fixture.0.join("sol.db"));
            store
                .plugin_activate(&old, &[], &Value::Null, None, None, None)
                .unwrap();
            let journal = Journal {
                directory: new.version.clone(),
                upgrade: upgrade.clone(),
            };
            config::write_atomic(&path(&fixture.0, &new.id), &json!(journal)).unwrap();
            if phase >= 1 {
                config::write_atomic(&config::path(&fixture.0, &new.id), &json!(upgrade.document))
                    .unwrap();
            }
            if phase >= 2 {
                copy_package(&fixture.0, &new);
            }
            assert_eq!(config::load(&fixture.0, &old).unwrap_err().code, "CONFLICT");
            assert!(recover(&fixture.0, &store.plugin_records().unwrap(), "0.1.0").is_empty());
            assert_eq!(
                config::load(&fixture.0, &old).unwrap(),
                upgrade.previous.unwrap()
            );
            assert!(recover(&fixture.0, &store.plugin_records().unwrap(), "0.1.0").is_empty());
        }
    }

    #[test]
    fn interruption_after_real_database_commit_keeps_new_package_and_revision() {
        let (fixture, old, new, upgrade) = fixture();
        let store = crate::usage::test_store(&fixture.0.join("sol.db"));
        store
            .plugin_activate(&old, &[], &Value::Null, None, None, None)
            .unwrap();
        let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = commit(&fixture.0, &new, &upgrade, &new.version, || {
                copy_package(&fixture.0, &new);
                store
                    .plugin_activate(&new, &[], &Value::Null, None, None, None)
                    .unwrap();
                panic!("测试在数据库提交后中断");
            });
        }));
        assert!(interrupted.is_err());
        assert!(path(&fixture.0, &new.id).exists());
        drop(store);
        let reopened = crate::usage::test_store(&fixture.0.join("sol.db"));
        assert!(recover(&fixture.0, &reopened.plugin_records().unwrap(), "0.1.0").is_empty());
        assert_eq!(config::load(&fixture.0, &new).unwrap(), upgrade.document);
        assert!(
            fixture
                .0
                .join("plugins")
                .join(&new.id)
                .join(&new.version)
                .is_dir()
        );
    }

    #[test]
    fn recovery_preserves_external_edits_and_rejects_path_or_identity_forgery() {
        let (fixture, old, new, upgrade) = fixture();
        let store = crate::usage::test_store(&fixture.0.join("sol.db"));
        store
            .plugin_activate(&old, &[], &Value::Null, None, None, None)
            .unwrap();
        let mut journal = Journal {
            directory: "../../dist".into(),
            upgrade: upgrade.clone(),
        };
        let file = path(&fixture.0, &new.id);
        config::write_atomic(&file, &json!(journal)).unwrap();
        assert_eq!(
            recover(&fixture.0, &store.plugin_records().unwrap(), "0.1.0").len(),
            1
        );
        assert!(fixture.0.join("dist/actions.js").exists());
        journal.directory = new.version.clone();
        journal.upgrade.previous.as_mut().unwrap().plugin_id.clear();
        config::write_atomic(&file, &json!(journal)).unwrap();
        assert_eq!(
            recover(&fixture.0, &store.plugin_records().unwrap(), "0.1.0").len(),
            1
        );
        assert!(file.exists());
        journal.upgrade.previous = upgrade.previous.clone();
        journal
            .upgrade
            .previous
            .as_mut()
            .unwrap()
            .secret_refs
            .insert("key".into(), "invalid".into());
        config::write_atomic(&file, &json!(journal)).unwrap();
        assert_eq!(
            recover(&fixture.0, &store.plugin_records().unwrap(), "0.1.0").len(),
            1
        );
        assert!(file.exists());
        journal.upgrade.previous = upgrade.previous.clone();
        config::write_atomic(&file, &json!(journal)).unwrap();
        let mut external = upgrade.document.clone();
        journal.upgrade.document.revision += 1;
        config::write_atomic(&file, &json!(journal)).unwrap();
        assert_eq!(
            recover(&fixture.0, &store.plugin_records().unwrap(), "0.1.0").len(),
            1
        );
        assert!(file.exists());
        journal.upgrade.document.revision -= 1;
        config::write_atomic(&file, &json!(journal)).unwrap();
        external.values["prefix"] = json!("edited during recovery");
        config::write_atomic(&config::path(&fixture.0, &new.id), &json!(external)).unwrap();
        assert_eq!(
            recover(&fixture.0, &store.plugin_records().unwrap(), "0.1.0").len(),
            1
        );
        assert_eq!(
            config::read(&config::path(&fixture.0, &new.id)).unwrap(),
            external
        );
        assert!(file.exists());
        assert_eq!(
            config::prepare(&fixture.0, &new).unwrap_err().code,
            "CONFLICT"
        );
    }

    #[test]
    fn oversized_recovery_document_is_not_written_over_the_existing_configuration() {
        let (fixture, old, new, upgrade) = fixture();
        let mut journal = Journal {
            directory: new.version.clone(),
            upgrade,
        };
        let before = std::fs::read(config::path(&fixture.0, &old.id)).unwrap();
        journal.upgrade.previous.as_mut().unwrap().values =
            json!({"prefix":"x".repeat(1024 * 1024)});
        config::write_atomic(&path(&fixture.0, &new.id), &json!(journal)).unwrap();
        let errors = recover(&fixture.0, &[], "0.1.0");
        assert_eq!(errors[0].code, "QUOTA_EXCEEDED");
        assert_eq!(
            std::fs::read(config::path(&fixture.0, &old.id)).unwrap(),
            before
        );
        assert!(path(&fixture.0, &new.id).exists());
    }
}

use super::{archive, database, service};
use crate::{
    error::{HostError, HostResult},
    plugins::{config, manifest},
};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

// 固定域，不从恢复日志或归档接受任意目标路径。DB 及 sidecar 先退出原位，再发布新库。
const DOMAINS: &[&str] = &[
    "settings.json",
    "sol.db-wal",
    "sol.db-shm",
    "sol.db",
    "plugin-settings",
    "assets",
];

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Ready,
    Switching,
    Committed,
    RolledBack,
    Failed,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Journal {
    phase: Phase,
    present: Vec<String>,
    #[serde(default)]
    skipped: Vec<String>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Status {
    pub queued: bool,
    pub outcome: Option<String>,
    pub message: Option<String>,
    pub snapshot_path: Option<PathBuf>,
    #[serde(default)]
    pub skipped_plugins: Vec<String>,
}

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new(
        "IO_ERROR",
        "恢复失败；请保留 .restore 目录并关闭占用数据文件的程序后重启",
    )
}
fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "恢复暂存数据或日志无效，未切换原数据")
}
fn workspace(root: &Path) -> HostResult<PathBuf> {
    let path = root.join(".restore");
    if path.exists() {
        let actual = crate::plugins::files::checked(&path)?;
        if actual.parent() != Some(root.canonicalize().map_err(io)?.as_path()) {
            return Err(invalid());
        }
    }
    Ok(path)
}
fn journal(stage: &Path) -> HostResult<Journal> {
    let value = service::json(&stage.join("journal.json"))?;
    let journal: Journal = serde_json::from_value(value).map_err(|_| invalid())?;
    let mut names = std::collections::HashSet::new();
    if journal
        .present
        .iter()
        .any(|name| !DOMAINS.contains(&name.as_str()) || !names.insert(name))
    {
        return Err(invalid());
    }
    Ok(journal)
}
fn save(stage: &Path, journal: &Journal) -> HostResult<()> {
    crate::config_write::write_atomic(&stage.join("journal.json"), &json!(journal))
}
fn remove(path: &Path, boundary: &Path) -> HostResult<()> {
    if !path.try_exists().map_err(io)? {
        return Ok(());
    }
    let actual = crate::plugins::files::checked(path)?;
    let boundary = boundary.canonicalize().map_err(io)?;
    if !actual.starts_with(&boundary) || actual == boundary {
        return Err(invalid());
    }
    if actual.is_dir() {
        std::fs::remove_dir_all(actual).map_err(io)
    } else {
        std::fs::remove_file(actual).map_err(io)
    }
}
fn check_tree(path: &Path, root: &Path) -> HostResult<()> {
    if !path.try_exists().map_err(io)? {
        return Ok(());
    }
    let boundary = root.canonicalize().map_err(io)?;
    for entry in walkdir::WalkDir::new(path) {
        let entry = entry.map_err(io)?;
        let actual = crate::plugins::files::checked(entry.path())?;
        if !actual.starts_with(&boundary) {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(super) fn schedule(root: &Path, prepared: &service::Prepared) -> HostResult<Status> {
    let stage = workspace(root)?;
    if stage.exists() {
        return Err(HostError::new(
            "CONFLICT",
            "已有恢复任务，请先取消或重启完成它",
        ));
    }
    archive::verify(&prepared.root, &prepared.manifest)?;
    service::validate(&prepared.root, &prepared.manifest.files)?;
    let queued = service::staging_root(root)?.join(crate::plugins::id("queue"));
    std::fs::create_dir_all(&queued).map_err(io)?;
    let result = (|| {
        crate::config_write::write_atomic(
            &queued.join("manifest.json"),
            &json!(prepared.manifest),
        )?;
        std::fs::rename(&prepared.root, queued.join("incoming")).map_err(io)?;
        save(
            &queued,
            &Journal {
                phase: Phase::Ready,
                present: Vec::new(),
                skipped: Vec::new(),
            },
        )?;
        // 只发布含完整日志的任务；排队中断不会留下妨碍正常启动的 .restore。
        std::fs::rename(&queued, &stage).map_err(io)?;
        status(root)
    })();
    if result.is_err() {
        remove(&queued, root)?;
    }
    result
}

pub(super) fn status(root: &Path) -> HostResult<Status> {
    let stage = workspace(root)?;
    if stage.exists() {
        let journal = journal(&stage)?;
        return Ok(Status {
            queued: journal.phase == Phase::Ready,
            outcome: Some("pending".into()),
            message: Some("恢复将于下次启动执行；请先保存当前草稿".into()),
            snapshot_path: None,
            skipped_plugins: journal.skipped,
        });
    }
    let report = root.join(".backup/restore-result.json");
    if report.exists() {
        serde_json::from_value(service::json(&report)?).map_err(|_| invalid())
    } else {
        Ok(Status::default())
    }
}
pub(super) fn cancel(root: &Path) -> HostResult<()> {
    let stage = workspace(root)?;
    if !stage.exists() {
        return Ok(());
    }
    if journal(&stage)?.phase != Phase::Ready {
        return Err(HostError::new(
            "CONFLICT",
            "恢复已经开始，请重启完成恢复或回滚",
        ));
    }
    let discarded = service::staging_root(root)?.join(crate::plugins::id("discard"));
    std::fs::rename(&stage, &discarded).map_err(io)?;
    remove(&discarded, root)
}

fn next_revision(restored: u64, local: u64) -> HostResult<u64> {
    restored
        .max(local)
        .checked_add(1)
        .ok_or_else(|| HostError::new("CONFLICT", "恢复配置 revision 超出范围"))
}

fn prepare(root: &Path, stage: &Path) -> HostResult<Vec<String>> {
    let raw = std::fs::read(crate::plugins::files::checked(
        &stage.join("manifest.json"),
    )?)
    .map_err(io)?;
    if raw.len() > 8 * 1024 * 1024 {
        return Err(invalid());
    }
    let manifest: archive::Manifest = serde_json::from_slice(&raw).map_err(|_| invalid())?;
    let incoming = stage.join("incoming");
    archive::verify(&incoming, &manifest)?;
    let validation = service::validate(&incoming, &manifest.files)?;
    for name in DOMAINS {
        check_tree(&root.join(name), root)?;
    }
    // 不覆盖未完成激活/卸载，也不丢弃含同步副作用的待提交日志。
    if root.join("plugin-settings").exists() {
        for entry in std::fs::read_dir(root.join("plugin-settings")).map_err(io)? {
            if matches!(
                entry
                    .map_err(io)?
                    .path()
                    .extension()
                    .and_then(|extension| extension.to_str()),
                Some("activation" | "uninstall")
            ) {
                return Err(HostError::new(
                    "CONFLICT",
                    "先完成插件激活或卸载恢复，再恢复备份",
                ));
            }
        }
    }
    let next = stage.join("next");
    remove(&next, root)?;
    std::fs::create_dir(&next).map_err(io)?;
    for file in &manifest.files {
        let destination = next.join(&file.path);
        std::fs::create_dir_all(destination.parent().ok_or_else(invalid)?).map_err(io)?;
        std::fs::copy(incoming.join(&file.path), &destination).map_err(io)?;
        std::fs::OpenOptions::new()
            .write(true)
            .open(destination)
            .map_err(io)?
            .sync_all()
            .map_err(io)?;
    }
    // 用户选择“恢复宿主设置、跳过旧插件数据”：删除旧格式插件的配置、
    // 数据库行与未被剪贴板引用的资产，其余宿主数据照常恢复。
    if !validation.skipped.is_empty() {
        for file in manifest
            .files
            .iter()
            .filter(|file| file.path.starts_with("plugin-settings/"))
        {
            let id = file
                .path
                .strip_prefix("plugin-settings/")
                .and_then(|path| path.strip_suffix(".json"))
                .unwrap_or_default();
            if validation.skipped.iter().any(|skipped| skipped == id) {
                remove(&next.join(&file.path), root)?;
            }
        }
        let assets = {
            let mut connection = crate::usage::try_open(&next.join("sol.db")).map_err(io)?;
            let assets = database::purge(&mut connection, &validation.skipped)?;
            connection
                .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode=DELETE;")
                .map_err(io)?;
            assets
        };
        for asset in assets {
            remove(&next.join("assets").join(&asset), root)?;
        }
    }
    let restored = service::json(&next.join("settings.json"))?;
    let (settings, revision) = crate::settings::checked_recovery_document(&restored)?;
    let local_revision = if root.join("settings.json").exists() {
        // 本机设置仍可能使用 load 支持的旧版 envelope；只读取原 revision。
        service::json(&root.join("settings.json"))?["revision"]
            .as_u64()
            .unwrap_or(0)
    } else {
        0
    };
    crate::config_write::write_atomic(
        &next.join("settings.json"),
        &json!({"schemaVersion":crate::settings::SETTINGS_VERSION,"revision":next_revision(revision, local_revision)?,"values":settings}),
    )?;
    let target = database::read(&next.join("sol.db"))?;
    let mut query = target
        .prepare("SELECT manifest_json FROM installed_plugin")
        .map_err(io)?;
    let manifests: Vec<manifest::Manifest> = query
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(io)?
        .map(|raw| -> HostResult<manifest::Manifest> {
            let mut manifest: manifest::Manifest =
                serde_json::from_str(&raw.map_err(io)?).map_err(|_| invalid())?;
            manifest.compile_settings().map_err(|_| invalid())?;
            Ok(manifest)
        })
        .collect::<HostResult<_>>()?;
    for file in manifest
        .files
        .iter()
        .filter(|file| file.path.starts_with("plugin-settings/"))
    {
        let id = file
            .path
            .strip_prefix("plugin-settings/")
            .and_then(|path| path.strip_suffix(".json"))
            .unwrap_or_default();
        // 已按旧插件删除的配置文件不再合并 revision 或凭据。
        if validation.skipped.iter().any(|skipped| skipped == id) {
            continue;
        }
        let destination = next.join(&file.path);
        let mut document = config::read(&destination)?;
        let current = config::path(root, &document.plugin_id);
        // 本机仍可能是硬切前的 5 字段配置：格式无效时视为“没有本地配置”，
        // 只跳过 revision/凭据合并；IO 与配额错误仍必须让恢复失败。
        let local = match current.exists().then_some(current) {
            Some(path) => match config::read(&path) {
                Ok(local) => Some(local),
                Err(error) if matches!(error.code.as_str(), "INVALID_ARGUMENT" | "CONFLICT") => {
                    log::warn!(
                        "本地插件配置格式已过时，恢复时跳过 revision 与凭据合并：{}",
                        error.code
                    );
                    None
                }
                Err(error) => return Err(error),
            },
            None => None,
        };
        if let Some(local) = local {
            if !local.plugin_id.is_empty() && local.plugin_id != document.plugin_id {
                return Err(invalid());
            }
            document.revision = next_revision(document.revision, local.revision)?;
            if let Some(target) = manifests
                .iter()
                .find(|manifest| manifest.id == document.plugin_id)
            {
                document.secret_refs = local
                    .secret_refs
                    .into_iter()
                    .filter(|(field, _)| {
                        config::secret_schema(&target.settings_schema, field).is_some()
                    })
                    .collect();
            }
        } else {
            document.revision = next_revision(document.revision, 0)?;
        }
        crate::config_write::write_atomic(&destination, &json!(document))?;
    }
    // Online Backup 包含尚未 checkpoint 的 WAL；失败或中断仍保留完整原库快照。
    if root.join("sol.db").exists() {
        let source =
            Connection::open_with_flags(root.join("sol.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(io)?;
        database::check(&source)?;
        if source
            .prepare("SELECT 1 FROM config_write_journal LIMIT 1")
            .map_err(io)?
            .exists([])
            .map_err(io)?
        {
            return Err(HostError::new(
                "CONFLICT",
                "原数据库有未确认配置日志，请先正常启动恢复日志",
            ));
        }
        source
            .backup("main", stage.join("database-before.db"), None)
            .map_err(io)?;
    }
    Ok(validation.skipped)
}

fn copy_domain(source: &Path, target: &Path, root: &Path, stage: &Path) -> HostResult<()> {
    check_tree(source, root)?;
    let temporary = stage.join("rollback-copy");
    remove(&temporary, root)?;
    for entry in walkdir::WalkDir::new(source) {
        let entry = entry.map_err(io)?;
        let relative = entry.path().strip_prefix(source).map_err(io)?;
        let output = if relative.as_os_str().is_empty() {
            temporary.clone()
        } else {
            temporary.join(relative)
        };
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(output).map_err(io)?;
        } else {
            std::fs::copy(entry.path(), &output).map_err(io)?;
            std::fs::OpenOptions::new()
                .write(true)
                .open(output)
                .map_err(io)?
                .sync_all()
                .map_err(io)?;
        }
    }
    remove(target, root)?;
    std::fs::rename(temporary, target).map_err(io)
}

fn rollback(root: &Path, stage: &Path, journal: &Journal) -> HostResult<()> {
    let before = stage.join("before");
    let next = stage.join("next");
    for name in DOMAINS {
        let original = before.join(name);
        let target = root.join(name);
        if original.exists() {
            copy_domain(&original, &target, root, stage)?;
        } else if journal.present.iter().any(|present| present == name) {
            // 尚未切换的域仍在原位；补齐恢复前副本，回滚后也保留完整快照。
            if !target.exists() {
                return Err(io("missing original"));
            }
            copy_domain(&target, &original, root, stage)?;
        } else if !next.join(name).exists() {
            remove(&target, root)?;
        }
    }
    Ok(())
}

fn finish(
    root: &Path,
    stage: &Path,
    outcome: &str,
    message: &str,
    skipped: &[String],
) -> HostResult<()> {
    if outcome == "restored" {
        crate::workspace::pause_after_restore(root)?;
    }
    let destination = service::staging_root(root)?.join(crate::plugins::id("previous"));
    std::fs::create_dir_all(destination.parent().ok_or_else(invalid)?).map_err(io)?;
    remove(&stage.join("incoming"), root)?;
    remove(&stage.join("next"), root)?;
    let report = Status {
        queued: false,
        outcome: Some(outcome.into()),
        message: Some(message.into()),
        snapshot_path: if stage.join("database-before.db").exists() || stage.join("before").exists()
        {
            Some(destination.clone())
        } else {
            None
        },
        skipped_plugins: skipped.to_vec(),
    };
    // 先保存结果；若移动暂存目录失败，启动仍根据持久阶段恢复。
    crate::config_write::write_atomic(&root.join(".backup/restore-result.json"), &json!(report))?;
    std::fs::rename(stage, destination).map_err(io)
}

// 必须在设置、SQLite 长连接、插件 WebView 和孤立凭据清理之前调用。
pub fn startup(root: &Path) -> HostResult<()> {
    let stage = workspace(root)?;
    if !stage.exists() {
        return Ok(());
    }
    let mut journal = journal(&stage)?;
    match journal.phase {
        Phase::Committed => {
            return finish(
                root,
                &stage,
                "restored",
                "备份已恢复，原数据快照已保留",
                &journal.skipped,
            );
        }
        Phase::RolledBack => {
            return finish(
                root,
                &stage,
                "rolledBack",
                "恢复已回滚，原数据保持不变",
                &journal.skipped,
            );
        }
        Phase::Failed => {
            return finish(
                root,
                &stage,
                "failed",
                "备份未恢复，原数据保持不变",
                &journal.skipped,
            );
        }
        _ => {}
    }
    if journal.phase == Phase::Switching {
        rollback(root, &stage, &journal)?;
        journal.phase = Phase::RolledBack;
        save(&stage, &journal)?;
        return finish(
            root,
            &stage,
            "rolledBack",
            "上次恢复中断，已还原恢复前数据",
            &journal.skipped,
        );
    }
    match prepare(root, &stage) {
        Ok(skipped) => journal.skipped = skipped,
        Err(error) => {
            journal.phase = Phase::Failed;
            save(&stage, &journal)?;
            return finish(
                root,
                &stage,
                "failed",
                &format!("备份未恢复，原数据保持不变：{}", error.message),
                &[],
            );
        }
    }
    remove(&stage.join("before"), root)?;
    std::fs::create_dir(stage.join("before")).map_err(io)?;
    journal.present = DOMAINS
        .iter()
        .filter(|name| root.join(name).exists())
        .map(|name| (*name).into())
        .collect();
    journal.phase = Phase::Switching;
    save(&stage, &journal)?;
    let result = (|| {
        for name in DOMAINS {
            let current = root.join(name);
            if current.exists() {
                std::fs::rename(&current, stage.join("before").join(name)).map_err(io)?;
            }
            let next = stage.join("next").join(name);
            if next.exists() {
                std::fs::rename(next, current).map_err(io)?;
            }
        }
        journal.phase = Phase::Committed;
        save(&stage, &journal)
    })();
    if result.is_err() {
        rollback(root, &stage, &journal)?;
        journal.phase = Phase::RolledBack;
        // 用结果记录区分回滚；清理阶段失败不应再次执行切换。
        save(&stage, &journal)?;
        return finish(
            root,
            &stage,
            "rolledBack",
            "恢复切换失败，已还原恢复前数据",
            &journal.skipped,
        );
    }
    finish(
        root,
        &stage,
        "restored",
        "备份已恢复，原数据快照已保留",
        &journal.skipped,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    struct Fixture {
        directory: PathBuf,
        root: PathBuf,
        prepared: service::Prepared,
    }
    impl Fixture {
        fn new() -> Self {
            Self::build("dark", "light", |_, _| {})
        }
        fn build(live: &str, incoming_theme: &str, setup: impl FnOnce(&Path, &Path)) -> Self {
            let directory = std::env::temp_dir().join(crate::plugins::id("sol-restore"));
            let root = directory.join("live");
            let incoming = directory.join("incoming");
            std::fs::create_dir_all(&root).unwrap();
            std::fs::create_dir(&incoming).unwrap();
            for (path, revision, theme) in [(&root, 20, live), (&incoming, 3, incoming_theme)] {
                crate::config_write::write_atomic(&path.join("settings.json"), &json!({"schemaVersion":crate::settings::SETTINGS_VERSION,"revision":revision,"values":crate::settings::Settings { theme: theme.into(), ..Default::default() }})).unwrap();
                let db = crate::usage::try_open(&path.join("sol.db")).unwrap();
                db.execute(
                    "INSERT INTO usage_records VALUES('test','command',?1,'sol:settings',1,1)",
                    [theme],
                )
                .unwrap();
            }
            setup(&root, &incoming);
            let archive = directory.join("backup.zip");
            let manifest = archive::pack(&incoming, &archive, "0.1.0").unwrap();
            Self {
                directory,
                root,
                prepared: service::Prepared {
                    root: incoming,
                    manifest,
                },
            }
        }
        fn theme(&self) -> Value {
            service::json(&self.root.join("settings.json")).unwrap()["values"]["theme"].clone()
        }
    }
    fn install_plugin(
        root: &Path,
        id: &str,
        version: &str,
        manifest: &Value,
        config: Option<Value>,
    ) {
        let db = crate::usage::try_open(&root.join("sol.db")).unwrap();
        db.execute(
            "INSERT INTO installed_plugin VALUES(?1,?2,1,1,'market',?3)",
            rusqlite::params![id, version, serde_json::to_string(manifest).unwrap()],
        )
        .unwrap();
        drop(db);
        if let Some(config) = config {
            crate::config_write::write_atomic(&config::path(root, id), &config).unwrap();
        }
    }
    fn old_manifest(id: &str, version: &str) -> Value {
        json!({
            "schemaVersion": 1,
            "apiVersion": 1,
            "settingsVersion": 1,
            "minHostVersion": "0.1.0",
            "id": id,
            "name": "旧插件",
            "version": version,
            "icon": "assets/icon.png",
            "permissions": [],
            "commands": []
        })
    }
    fn old_config(id: &str) -> Value {
        json!({"schemaVersion": 1, "pluginId": id, "revision": 3, "values": {}, "secretRefs": {}})
    }
    fn future_manifest(id: &str) -> (manifest::Manifest, Value) {
        let mut raw: Value = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/test-toolbox/sol.plugin.json"
        ))
        .unwrap();
        raw["id"] = json!(id);
        raw["version"] = json!("0.1.0");
        raw["engines"] = json!({"sol": ">=99.0.0"});
        let mut parsed: manifest::Manifest = serde_json::from_value(raw).unwrap();
        parsed.compile_settings().unwrap();
        let stored = parsed.stored();
        (parsed, stored)
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.directory).unwrap();
        }
    }
    #[test]
    fn restore_is_queued_then_replaces_data_on_startup_and_keeps_previous_snapshot() {
        let fixture = Fixture::new();
        assert!(schedule(&fixture.root, &fixture.prepared).unwrap().queued);
        assert_eq!(fixture.theme(), "dark");
        assert!(schedule(&fixture.root, &fixture.prepared).is_err());
        startup(&fixture.root).unwrap();
        assert_eq!(fixture.theme(), "light");
        assert_eq!(
            service::json(&fixture.root.join("settings.json")).unwrap()["revision"],
            21
        );
        let report = status(&fixture.root).unwrap();
        assert_eq!(report.outcome.as_deref(), Some("restored"));
        assert!(report.skipped_plugins.is_empty());
        let snapshot = report.snapshot_path.unwrap();
        let before = Connection::open(snapshot.join("database-before.db")).unwrap();
        assert_eq!(
            before
                .query_row(
                    "SELECT title FROM usage_records WHERE key='test'",
                    [],
                    |row| row.get::<_, String>(0)
                )
                .unwrap(),
            "dark"
        );
        assert_eq!(
            service::json(&snapshot.join("before/settings.json")).unwrap()["values"]["theme"],
            "dark"
        );
        startup(&fixture.root).unwrap();
        assert_eq!(fixture.theme(), "light");
    }
    // 归档里的跳过 ID 不可信：含 LIKE 通配符的伪造 ID 必须整体拒绝，
    // 不能进入按前缀清理命令历史的阶段。
    #[test]
    fn restore_rejects_archive_with_wildcard_skipped_plugin_id() {
        let crafted = "com.sol.%";
        let fixture = Fixture::build("light", "dark", |_, incoming| {
            install_plugin(
                incoming,
                crafted,
                "0.2.0",
                &old_manifest(crafted, "0.2.0"),
                None,
            );
            let db = crate::usage::try_open(&incoming.join("sol.db")).unwrap();
            db.execute(
                "INSERT INTO usage_records VALUES('command:com.sol.other:run','command','其他插件','com.sol.other:run',1,2)",
                [],
            )
            .unwrap();
            db.execute(
                "INSERT INTO pinned_records VALUES('command:sol:plugins','command','宿主','sol:plugins','{}',0)",
                [],
            )
            .unwrap();
            drop(db);
        });
        assert_eq!(fixture.theme(), "light");
        let error = schedule(&fixture.root, &fixture.prepared).err().unwrap();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(!fixture.root.join(".restore").exists());
        assert_eq!(fixture.theme(), "light");
        let db = Connection::open(fixture.root.join("sol.db")).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM usage_records", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            db.query_row("SELECT count(*) FROM pinned_records", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
    #[test]
    fn restore_skips_old_plugin_rows_and_keeps_host_settings() {
        let legacy = "com.sol.legacy";
        let asset = "asset-3ea0dd9a-3c1e-4c62-8d7a-6b1f6a3d2c11";
        let fixture = Fixture::build("light", "dark", |_, incoming| {
            install_plugin(
                incoming,
                legacy,
                "0.2.0",
                &old_manifest(legacy, "0.2.0"),
                Some(old_config(legacy)),
            );
            std::fs::create_dir_all(incoming.join("assets")).unwrap();
            std::fs::write(incoming.join("assets").join(asset), b"legacy").unwrap();
            let (size, hash) =
                archive::copy(&mut &b"legacy"[..], &mut std::io::sink(), 1024).unwrap();
            let db = crate::usage::try_open(&incoming.join("sol.db")).unwrap();
            db.execute(
                "INSERT INTO plugin_storage VALUES(?1,'key','{\"value\":1}')",
                [legacy],
            )
            .unwrap();
            db.execute(
                "INSERT INTO asset(id,owner_plugin_id,relative_path,mime_type,byte_size,content_hash,created_at) VALUES(?1,?2,?1,'application/octet-stream',?3,?4,1)",
                rusqlite::params![asset, legacy, size as i64, hash],
            )
            .unwrap();
            drop(db);
        });
        assert_eq!(fixture.theme(), "light");
        assert!(schedule(&fixture.root, &fixture.prepared).unwrap().queued);
        startup(&fixture.root).unwrap();
        assert_eq!(fixture.theme(), "dark");
        let report = status(&fixture.root).unwrap();
        assert_eq!(report.outcome.as_deref(), Some("restored"));
        assert_eq!(report.skipped_plugins, vec![legacy.to_string()]);
        let db = Connection::open(fixture.root.join("sol.db")).unwrap();
        for (table, column) in [
            ("installed_plugin", "id"),
            ("plugin_storage", "plugin_id"),
            ("asset", "owner_plugin_id"),
        ] {
            assert_eq!(
                db.query_row(
                    &format!("SELECT count(*) FROM {table} WHERE {column}=?1"),
                    [legacy],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
                0,
                "{table} 旧插件行未清理"
            );
        }
        assert_eq!(
            db.query_row(
                "SELECT title FROM usage_records WHERE key='test'",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
            "dark"
        );
        drop(db);
        assert!(!config::path(&fixture.root, legacy).exists());
        assert!(!fixture.root.join("assets").join(asset).exists());
        assert_eq!(
            service::json(&fixture.root.join("settings.json")).unwrap()["values"]["theme"],
            "dark"
        );
    }
    #[test]
    fn restore_keeps_new_incompatible_plugin_rows() {
        let id = "com.sol.future";
        let fixture = Fixture::build("dark", "light", |_, incoming| {
            let (manifest, stored) = future_manifest(id);
            let document = config::Document {
                plugin_id: id.into(),
                revision: 2,
                values: manifest.settings_defaults.clone(),
                secret_refs: Default::default(),
            };
            install_plugin(incoming, id, "0.1.0", &stored, Some(json!(document)));
        });
        schedule(&fixture.root, &fixture.prepared).unwrap();
        startup(&fixture.root).unwrap();
        let report = status(&fixture.root).unwrap();
        assert_eq!(report.outcome.as_deref(), Some("restored"));
        assert!(report.skipped_plugins.is_empty());
        let db = Connection::open(fixture.root.join("sol.db")).unwrap();
        let stored: String = db
            .query_row(
                "SELECT manifest_json FROM installed_plugin WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        let manifest: manifest::Manifest = serde_json::from_str(&stored).unwrap();
        assert!(manifest::check_engines(&manifest).is_err());
        drop(db);
        assert!(config::path(&fixture.root, id).exists());
    }
    #[test]
    fn tampering_after_preview_or_queue_never_replaces_live_data_and_cancel_is_idempotent() {
        let fixture = Fixture::new();
        schedule(&fixture.root, &fixture.prepared).unwrap();
        cancel(&fixture.root).unwrap();
        cancel(&fixture.root).unwrap();
        assert_eq!(fixture.theme(), "dark");
        let fixture = Fixture::new();
        std::fs::write(fixture.prepared.root.join("settings.json"), b"{}").unwrap();
        assert!(schedule(&fixture.root, &fixture.prepared).is_err());
        assert!(!fixture.root.join(".restore").exists());
        let fixture = Fixture::new();
        schedule(&fixture.root, &fixture.prepared).unwrap();
        std::fs::write(fixture.root.join(".restore/incoming/settings.json"), b"{}").unwrap();
        startup(&fixture.root).unwrap();
        assert_eq!(fixture.theme(), "dark");
        assert_eq!(
            status(&fixture.root).unwrap().outcome.as_deref(),
            Some("failed")
        );
        startup(&fixture.root).unwrap();
        assert_eq!(fixture.theme(), "dark");
    }
    #[test]
    fn interrupted_switch_rolls_back_every_partial_domain_before_startup() {
        for completed in 0..=DOMAINS.len() {
            let fixture = Fixture::new();
            std::fs::create_dir(fixture.root.join("assets")).unwrap();
            std::fs::write(fixture.root.join("assets/old"), b"old asset").unwrap();
            schedule(&fixture.root, &fixture.prepared).unwrap();
            let stage = fixture.root.join(".restore");
            prepare(&fixture.root, &stage).unwrap();
            std::fs::create_dir(stage.join("before")).unwrap();
            let journal = Journal {
                phase: Phase::Switching,
                present: DOMAINS
                    .iter()
                    .filter(|name| fixture.root.join(name).exists())
                    .map(|name| (*name).into())
                    .collect(),
                skipped: Vec::new(),
            };
            save(&stage, &journal).unwrap();
            for name in &DOMAINS[..completed] {
                if fixture.root.join(name).exists() {
                    std::fs::rename(fixture.root.join(name), stage.join("before").join(name))
                        .unwrap();
                }
                if stage.join("next").join(name).exists() {
                    std::fs::rename(stage.join("next").join(name), fixture.root.join(name))
                        .unwrap();
                }
            }
            startup(&fixture.root).unwrap();
            assert_eq!(fixture.theme(), "dark", "interrupted after {completed}");
            assert_eq!(
                std::fs::read(fixture.root.join("assets/old")).unwrap(),
                b"old asset"
            );
            assert_eq!(
                status(&fixture.root).unwrap().outcome.as_deref(),
                Some("rolledBack")
            );
            let snapshot = status(&fixture.root).unwrap().snapshot_path.unwrap();
            assert_eq!(
                std::fs::read(snapshot.join("before/assets/old")).unwrap(),
                b"old asset"
            );
            assert_eq!(
                service::json(&snapshot.join("before/settings.json")).unwrap()["values"]["theme"],
                "dark"
            );
            let db = Connection::open(fixture.root.join("sol.db")).unwrap();
            assert_eq!(
                db.query_row(
                    "SELECT title FROM usage_records WHERE key='test'",
                    [],
                    |row| row.get::<_, String>(0)
                )
                .unwrap(),
                "dark"
            );
        }
    }
    #[test]
    fn restore_ignores_legacy_local_config_and_keeps_host_settings() {
        let fixture = Fixture::new();
        let mut raw: Value = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/test-toolbox/sol.plugin.json"
        ))
        .unwrap();
        raw["engines"] = json!({"sol": "^0.1.0"});
        let mut manifest: manifest::Manifest = serde_json::from_value(raw).unwrap();
        manifest.compile_settings().unwrap();
        // 硬切前的 5 字段本机配置：不能让宿主设置与插件恢复整体失败。
        crate::config_write::write_atomic(
            &config::path(&fixture.root, &manifest.id),
            &json!({"pluginId":manifest.id,"schemaVersion":1,"revision":7,"values":{"prefix":"legacy"},"secretRefs":{}}),
        )
        .unwrap();
        let document = config::Document {
            plugin_id: manifest.id.clone(),
            revision: 2,
            values: manifest.settings_defaults.clone(),
            secret_refs: Default::default(),
        };
        crate::config_write::write_atomic(
            &config::path(&fixture.prepared.root, &manifest.id),
            &json!(document),
        )
        .unwrap();
        let db = crate::usage::try_open(&fixture.prepared.root.join("sol.db")).unwrap();
        db.execute(
            "INSERT INTO installed_plugin VALUES(?1,?2,1,1,NULL,?3)",
            rusqlite::params![
                manifest.id,
                manifest.version,
                serde_json::to_string(&manifest.stored()).unwrap()
            ],
        )
        .unwrap();
        drop(db);
        let archive = fixture.directory.join("legacy-local.zip");
        let manifest = archive::pack(&fixture.prepared.root, &archive, "0.1.0").unwrap();
        let prepared = service::Prepared {
            root: fixture.prepared.root.clone(),
            manifest,
        };
        assert!(schedule(&fixture.root, &prepared).unwrap().queued);
        startup(&fixture.root).unwrap();
        assert_eq!(fixture.theme(), "light");
        let report = status(&fixture.root).unwrap();
        assert_eq!(report.outcome.as_deref(), Some("restored"));
        assert!(report.skipped_plugins.is_empty());
        // 旧本机配置被忽略：恢复保留备份内容并按 revision + 1 提交。
        let restored = config::read(&config::path(&fixture.root, &document.plugin_id)).unwrap();
        assert_eq!(restored.revision, 3);
        assert_eq!(restored.values, document.values);
    }
    #[test]
    fn restored_config_keeps_only_local_secret_references_declared_in_target_schema() {
        let fixture = Fixture::new();
        let mut raw: Value = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/test-toolbox/sol.plugin.json"
        ))
        .unwrap();
        raw["settingsSchema"] = json!({"fields":[{"key":"prefix","type":"input","value":""},{"key":"token","type":"password"}]});
        raw["engines"] = json!({"sol":"^0.1.0"});
        let mut manifest: manifest::Manifest = serde_json::from_value(raw.clone()).unwrap();
        let compiled = crate::plugins::settings_form::compile(&manifest.settings_schema).unwrap();
        manifest.settings_schema = compiled.schema;
        manifest.settings_form = compiled.form;
        manifest.settings_defaults = compiled.defaults;
        let reference = uuid::Uuid::new_v4().to_string();
        let mut local = config::Document {
            plugin_id: manifest.id.clone(),
            revision: 25,
            values: json!({"prefix":"local"}),
            secret_refs: Default::default(),
        };
        local.secret_refs.insert("token".into(), reference.clone());
        local
            .secret_refs
            .insert("removed".into(), uuid::Uuid::new_v4().to_string());
        crate::config_write::write_atomic(
            &config::path(&fixture.root, &manifest.id),
            &json!(local),
        )
        .unwrap();
        let ordinary = config::Document {
            revision: 2,
            values: json!({"prefix":"backup"}),
            secret_refs: Default::default(),
            ..local
        };
        crate::config_write::write_atomic(
            &config::path(&fixture.prepared.root, &manifest.id),
            &json!(ordinary),
        )
        .unwrap();
        let db = crate::usage::try_open(&fixture.prepared.root.join("sol.db")).unwrap();
        db.execute(
            "INSERT INTO installed_plugin VALUES(?1,?2,1,1,NULL,?3)",
            rusqlite::params![
                manifest.id,
                manifest.version,
                serde_json::to_string(&manifest.stored()).unwrap()
            ],
        )
        .unwrap();
        drop(db);
        let archive = fixture.directory.join("with-config.zip");
        let manifest = archive::pack(&fixture.prepared.root, &archive, "0.1.0").unwrap();
        let prepared = service::Prepared {
            root: fixture.prepared.root.clone(),
            manifest,
        };
        schedule(&fixture.root, &prepared).unwrap();
        startup(&fixture.root).unwrap();
        let restored = config::read(&config::path(&fixture.root, &ordinary.plugin_id)).unwrap();
        assert_eq!(restored.values, json!({"prefix":"backup"}));
        assert_eq!(restored.revision, 26);
        assert_eq!(
            restored.secret_refs,
            std::collections::BTreeMap::from([("token".into(), reference)])
        );
    }
}

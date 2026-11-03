use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::{HostError, HostResult};

pub const USAGE_IO: &str = "usage_io";

fn record_is_valid(
    record: &UsageRecord,
    apps: Option<&[crate::apps::AppEntry]>,
    file_roots: &[String],
) -> bool {
    match record.kind.as_str() {
        "app" => apps.is_none_or(|apps| {
            apps.iter()
                .any(|app| app.target.eq_ignore_ascii_case(&record.target))
        }),
        "file" | "directory" => {
            crate::files::within_roots(file_roots, Path::new(&record.target))
                && Path::new(&record.target).try_exists().unwrap_or(true)
        }
        // 插件命令 ID 带插件前缀；停用插件的命令由执行入口再次校验。
        "command" => {
            record.target.starts_with("sol:")
                && crate::settings::HOST_COMMANDS.contains(&record.target.as_str())
                || (!record.target.starts_with("sol:") && record.target.contains(':'))
        }
        _ => true,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UsageRecord {
    pub key: String,
    pub kind: String,
    pub title: String,
    pub target: String,
    pub use_count: i64,
    pub last_used_at: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRecordRequest {
    pub key: String,
    pub kind: String,
    pub title: String,
    pub target: String,
}

pub struct UsageStore {
    connection: Mutex<Connection>,
    pub path: PathBuf,
    pub in_memory: bool,
}

pub struct UsageOpen {
    pub store: UsageStore,
    pub diagnostics: Vec<String>,
    pub elapsed_ms: u64,
}

const MIGRATIONS: &[(i64, &str)] = &[
    (
        1,
        "CREATE TABLE usage_records (
            key TEXT PRIMARY KEY NOT NULL,
            kind TEXT NOT NULL,
            title TEXT NOT NULL,
            target TEXT NOT NULL,
            use_count INTEGER NOT NULL DEFAULT 1,
            last_used_at INTEGER NOT NULL
        );
        CREATE INDEX usage_recent ON usage_records(last_used_at DESC);",
    ),
    (
        2,
        "CREATE TABLE installed_plugin (
            id TEXT PRIMARY KEY NOT NULL,
            version TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
            installed_at INTEGER NOT NULL,
            source_id TEXT,
            manifest_json TEXT NOT NULL CHECK (json_valid(manifest_json))
        );
        CREATE TABLE plugin_grant (
            plugin_id TEXT NOT NULL REFERENCES installed_plugin(id) ON DELETE CASCADE,
            permission TEXT NOT NULL,
            scope_json TEXT NOT NULL CHECK (json_valid(scope_json)),
            granted_at INTEGER NOT NULL,
            PRIMARY KEY (plugin_id, permission)
        );
        CREATE TABLE plugin_storage (
            plugin_id TEXT NOT NULL,
            key TEXT NOT NULL,
            value_json TEXT NOT NULL CHECK (json_valid(value_json)),
            PRIMARY KEY (plugin_id, key)
        );",
    ),
];

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn apply_migrations(
    connection: &mut Connection,
    migrations: &[(i64, &str)],
) -> rusqlite::Result<()> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY NOT NULL,
            applied_at INTEGER NOT NULL
        );",
    )?;
    let current: i64 = connection.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?;

    for (version, sql) in migrations {
        if *version <= current {
            continue;
        }
        let tx = connection.transaction()?;
        // 任一条迁移失败即整体回滚，不保留半迁移结构。
        tx.execute_batch(sql)?;
        tx.execute(
            "INSERT INTO schema_migrations(version, applied_at) VALUES (?1, ?2)",
            params![version, now_millis() as i64],
        )?;
        tx.commit()?;
    }
    Ok(())
}

fn configure(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 2000;")?;
    let _ = connection.pragma_update(None, "journal_mode", "WAL");
    Ok(())
}

fn try_open(path: &Path) -> rusqlite::Result<Connection> {
    let mut connection = Connection::open(path)?;
    configure(&connection)?;
    apply_migrations(&mut connection, MIGRATIONS)?;
    Ok(connection)
}

fn quarantine(path: &Path, stamp: u64) {
    for suffix in ["", "-wal", "-shm"] {
        let source = PathBuf::from(format!("{}{suffix}", path.display()));
        if source.exists() {
            let target = PathBuf::from(format!("{}.corrupt-{stamp}{suffix}", path.display()));
            let _ = std::fs::rename(&source, target);
        }
    }
}

/// 打开使用记录库；损坏时隔离旧文件并重建，失败再退回内存库。
pub fn open() -> UsageOpen {
    let started = Instant::now();
    let dir = crate::paths::config_dir();
    let _ = crate::paths::ensure(&dir);
    let path = dir.join("sol.db");
    let mut diagnostics = Vec::new();

    match try_open(&path) {
        Ok(connection) => UsageOpen {
            store: UsageStore {
                connection: Mutex::new(connection),
                path,
                in_memory: false,
            },
            diagnostics,
            elapsed_ms: started.elapsed().as_millis() as u64,
        },
        Err(error) => {
            diagnostics.push(format!("使用记录库打开失败，已隔离旧文件：{error}"));
            log::warn!("使用记录库打开失败：{error}");
            quarantine(&path, now_millis());
            match try_open(&path) {
                Ok(connection) => UsageOpen {
                    store: UsageStore {
                        connection: Mutex::new(connection),
                        path,
                        in_memory: false,
                    },
                    diagnostics,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                },
                Err(retry_error) => {
                    diagnostics.push(format!(
                        "重建使用记录库失败，本次会话使用内存记录：{retry_error}"
                    ));
                    log::error!("重建使用记录库失败：{retry_error}");
                    let mut connection = Connection::open_in_memory().expect("内存 SQLite 不可用");
                    let _ = configure(&connection);
                    let _ = apply_migrations(&mut connection, MIGRATIONS);
                    UsageOpen {
                        store: UsageStore {
                            connection: Mutex::new(connection),
                            path,
                            in_memory: true,
                        },
                        diagnostics,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                    }
                }
            }
        }
    }
}

impl UsageStore {
    pub fn remove(&self, key: &str) -> HostResult<()> {
        self.connection
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .execute("DELETE FROM usage_records WHERE key = ?1", params![key])
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法删除使用记录", error))?;
        Ok(())
    }

    pub fn prune_invalid(
        &self,
        apps: Option<&[crate::apps::AppEntry]>,
        file_roots: &[String],
    ) -> HostResult<()> {
        for record in self.list(i64::MAX as usize)? {
            if !record_is_valid(&record, apps, file_roots) {
                self.remove(&record.key)?;
            }
        }
        Ok(())
    }

    pub fn list(&self, limit: usize) -> HostResult<Vec<UsageRecord>> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut statement = connection
            .prepare(
                "SELECT key, kind, title, target, use_count, last_used_at
                 FROM usage_records ORDER BY last_used_at DESC LIMIT ?1",
            )
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取使用记录", error))?;
        let rows = statement
            .query_map(params![limit as i64], |row| {
                Ok(UsageRecord {
                    key: row.get(0)?,
                    kind: row.get(1)?,
                    title: row.get(2)?,
                    target: row.get(3)?,
                    use_count: row.get(4)?,
                    last_used_at: row.get::<_, i64>(5)? as u64,
                })
            })
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取使用记录", error))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| HostError::with_detail(USAGE_IO, "使用记录格式异常", error))
    }

    /// 只在执行成功后调用；失败不会计数。
    pub fn record(&self, entry: &UsageRecordRequest) -> HostResult<UsageRecord> {
        let now = now_millis();
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        connection
            .execute(
                "INSERT INTO usage_records(key, kind, title, target, use_count, last_used_at)
                 VALUES (?1, ?2, ?3, ?4, 1, ?5)
                 ON CONFLICT(key) DO UPDATE SET
                    kind = excluded.kind,
                    title = excluded.title,
                    target = excluded.target,
                    use_count = usage_records.use_count + 1,
                    last_used_at = excluded.last_used_at",
                params![entry.key, entry.kind, entry.title, entry.target, now as i64],
            )
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法写入使用记录", error))?;
        let record = connection
            .query_row(
                "SELECT key, kind, title, target, use_count, last_used_at
                 FROM usage_records WHERE key = ?1",
                params![entry.key],
                |row| {
                    Ok(UsageRecord {
                        key: row.get(0)?,
                        kind: row.get(1)?,
                        title: row.get(2)?,
                        target: row.get(3)?,
                        use_count: row.get(4)?,
                        last_used_at: row.get::<_, i64>(5)? as u64,
                    })
                },
            )
            .optional()
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取使用记录", error))?;
        record.ok_or_else(|| HostError::new(USAGE_IO, "使用记录写入后不可见"))
    }

    pub fn count(&self) -> HostResult<u64> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM usage_records", [], |row| row.get(0))
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法统计使用记录", error))?;
        Ok(count as u64)
    }

    pub fn plugins(&self) -> HostResult<Vec<StoredPlugin>> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut statement = connection
            .prepare(
                "SELECT id, version, enabled, installed_at, source_id, manifest_json
                 FROM installed_plugin ORDER BY installed_at ASC",
            )
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取插件注册", error))?;
        let rows = statement
            .query_map([], |row| {
                Ok(StoredPlugin {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    enabled: row.get::<_, i64>(2)? != 0,
                    installed_at: row.get::<_, i64>(3)? as u64,
                    source_id: row.get(4)?,
                    manifest_json: row.get(5)?,
                })
            })
            .map_err(|error| HostError::with_detail(USAGE_IO, "插件注册格式异常", error))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| HostError::with_detail(USAGE_IO, "插件注册读取失败", error))
    }

    pub fn plugin_upsert(
        &self,
        id: &str,
        version: &str,
        enabled: bool,
        source_id: Option<&str>,
        manifest_json: &str,
    ) -> HostResult<()> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        connection
            .execute(
                "INSERT INTO installed_plugin(id, version, enabled, installed_at, source_id, manifest_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET
                    version = excluded.version,
                    enabled = excluded.enabled,
                    source_id = excluded.source_id,
                    manifest_json = excluded.manifest_json",
                params![
                    id,
                    version,
                    if enabled { 1 } else { 0 },
                    now_millis() as i64,
                    source_id,
                    manifest_json
                ],
            )
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法保存插件注册", error))?;
        Ok(())
    }

    pub fn plugin_remove(&self, id: &str) -> HostResult<()> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        connection
            .execute("DELETE FROM installed_plugin WHERE id = ?1", params![id])
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法删除插件注册", error))?;
        Ok(())
    }

    pub fn plugin_set_enabled(&self, id: &str, enabled: bool) -> HostResult<()> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let changed = connection
            .execute(
                "UPDATE installed_plugin SET enabled = ?2 WHERE id = ?1",
                params![id, if enabled { 1 } else { 0 }],
            )
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法更新插件状态", error))?;
        if changed == 0 {
            return Err(HostError::new(USAGE_IO, "插件未安装"));
        }
        Ok(())
    }

    pub fn storage_get(&self, plugin_id: &str, key: &str) -> HostResult<Option<serde_json::Value>> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let raw: Option<String> = connection
            .query_row(
                "SELECT value_json FROM plugin_storage WHERE plugin_id = ?1 AND key = ?2",
                params![plugin_id, key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取插件 KV", error))?;
        match raw {
            Some(raw) => serde_json::from_str(&raw)
                .map(Some)
                .map_err(|error| HostError::io(USAGE_IO, "插件 KV 格式异常", error)),
            None => Ok(None),
        }
    }

    pub fn storage_set(
        &self,
        plugin_id: &str,
        key: &str,
        value: &serde_json::Value,
    ) -> HostResult<()> {
        let raw = serde_json::to_string(value)
            .map_err(|error| HostError::io(USAGE_IO, "无法序列化插件 KV", error))?;
        if raw.len() > 64 * 1024 {
            return Err(HostError::new(USAGE_IO, "插件 KV 单项不能超过 64KB"));
        }
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM plugin_storage WHERE plugin_id = ?1",
                params![plugin_id],
                |row| row.get(0),
            )
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法统计插件 KV", error))?;
        let existing: Option<String> = connection
            .query_row(
                "SELECT value_json FROM plugin_storage WHERE plugin_id = ?1 AND key = ?2",
                params![plugin_id, key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取插件 KV", error))?;
        if count >= 256 && existing.is_none() {
            return Err(HostError::new(USAGE_IO, "插件 KV 最多 256 项"));
        }
        connection
            .execute(
                "INSERT INTO plugin_storage(plugin_id, key, value_json) VALUES (?1, ?2, ?3)
                 ON CONFLICT(plugin_id, key) DO UPDATE SET value_json = excluded.value_json",
                params![plugin_id, key, raw],
            )
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法写入插件 KV", error))?;
        Ok(())
    }

    pub fn storage_remove(&self, plugin_id: &str, key: &str) -> HostResult<()> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        connection
            .execute(
                "DELETE FROM plugin_storage WHERE plugin_id = ?1 AND key = ?2",
                params![plugin_id, key],
            )
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法删除插件 KV", error))?;
        Ok(())
    }

    pub fn storage_keys(&self, plugin_id: &str, prefix: &str) -> HostResult<Vec<String>> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut statement = connection
            .prepare(
                "SELECT key FROM plugin_storage WHERE plugin_id = ?1 AND key LIKE ?2
                 ORDER BY key ASC LIMIT 256",
            )
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取插件 KV 键", error))?;
        let pattern = format!("{prefix}%");
        let rows = statement
            .query_map(params![plugin_id, pattern], |row| row.get::<_, String>(0))
            .map_err(|error| HostError::with_detail(USAGE_IO, "插件 KV 键格式异常", error))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| HostError::with_detail(USAGE_IO, "插件 KV 键读取失败", error))
    }

    pub fn storage_clear(&self, plugin_id: &str) -> HostResult<()> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        connection
            .execute(
                "DELETE FROM plugin_storage WHERE plugin_id = ?1",
                params![plugin_id],
            )
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法清除插件 KV", error))?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredPlugin {
    pub id: String,
    pub version: String,
    pub enabled: bool,
    pub installed_at: u64,
    pub source_id: Option<String>,
    pub manifest_json: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sol-usage-{}-{}-{label}",
            std::process::id(),
            now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("sol.db")
    }

    fn store_at(path: &Path) -> UsageStore {
        UsageStore {
            connection: Mutex::new(try_open(path).unwrap()),
            path: path.to_path_buf(),
            in_memory: false,
        }
    }

    fn request(key: &str) -> UsageRecordRequest {
        UsageRecordRequest {
            key: key.into(),
            kind: "app".into(),
            title: "Editor".into(),
            target: "C:\\Editor.exe".into(),
        }
    }

    #[test]
    fn migrations_are_idempotent_and_records_accumulate() {
        let path = temp_path("record");
        let store = store_at(&path);
        assert_eq!(store.count().unwrap(), 0);
        assert_eq!(store.record(&request("app:editor")).unwrap().use_count, 1);
        assert_eq!(store.record(&request("app:editor")).unwrap().use_count, 2);
        let reopened = store_at(&path);
        assert_eq!(reopened.list(10).unwrap().len(), 1);
        assert_eq!(reopened.list(10).unwrap()[0].use_count, 2);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn deleting_usage_is_persistent_and_does_not_remove_other_records() {
        let path = temp_path("delete");
        let store = store_at(&path);
        store.record(&request("app:one")).unwrap();
        store.record(&request("app:two")).unwrap();
        store.remove("app:one").unwrap();
        store.remove("app:one").unwrap();
        let records = store_at(&path).list(20).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].key, "app:two");
        drop(store);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn pruning_waits_for_app_index_and_removes_only_confirmed_invalid_records() {
        let path = temp_path("prune");
        let store = store_at(&path);
        let app = request("app:editor");
        store.record(&app).unwrap();
        let existing = UsageRecordRequest {
            key: "file:existing".into(),
            kind: "file".into(),
            target: path.to_string_lossy().into_owned(),
            ..app.clone()
        };
        store.record(&existing).unwrap();
        let missing = UsageRecordRequest {
            key: "file:missing".into(),
            target: path
                .with_file_name("missing.txt")
                .to_string_lossy()
                .into_owned(),
            ..existing.clone()
        };
        store.record(&missing).unwrap();
        let command = UsageRecordRequest {
            key: "command:sol:settings".into(),
            kind: "command".into(),
            target: "sol:settings".into(),
            ..app.clone()
        };
        store.record(&command).unwrap();
        store
            .record(&UsageRecordRequest {
                key: "command:removed".into(),
                target: "removed".into(),
                ..command
            })
            .unwrap();
        store
            .prune_invalid(
                None,
                &[path.parent().unwrap().to_string_lossy().into_owned()],
            )
            .unwrap();
        let remaining = store.list(20).unwrap();
        assert_eq!(remaining.len(), 3);
        assert!(remaining.iter().any(|record| record.key == app.key));
        store
            .prune_invalid(
                Some(&[]),
                &[path.parent().unwrap().to_string_lossy().into_owned()],
            )
            .unwrap();
        let remaining = store_at(&path).list(20).unwrap();
        assert_eq!(remaining.len(), 2);
        assert!(!remaining.iter().any(|record| record.key == app.key));
        assert!(Path::new(&existing.target).exists());
        drop(store);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn incomplete_or_failed_app_scans_do_not_delete_usage() {
        let path = temp_path("index-ready");
        let state = crate::state::AppState::new(
            crate::settings::SettingsState {
                value: Default::default(),
                revision: 0,
                diagnostics: Vec::new(),
                file: Default::default(),
            },
            Default::default(),
        );
        state.attach_usage(UsageOpen {
            store: store_at(&path),
            diagnostics: Vec::new(),
            elapsed_ms: 0,
        });
        state.record_usage(&request("app:editor")).unwrap();
        assert_eq!(state.usage_records(20).unwrap().len(), 1);
        {
            let mut index = state.apps.write().unwrap();
            index.scanned_at = Some(1);
            index.indexing = true;
        }
        assert_eq!(state.usage_records(20).unwrap().len(), 1);
        {
            let mut index = state.apps.write().unwrap();
            index.indexing = false;
            index.error = Some("scan failed".into());
        }
        assert_eq!(state.usage_records(20).unwrap().len(), 1);
        state.apps.write().unwrap().error = None;
        assert!(state.usage_records(20).unwrap().is_empty());
        assert_eq!(state.usage_count(), 0);
        drop(state);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn existing_files_outside_current_sources_are_removed_even_with_a_stale_index() {
        let path = temp_path("file-scope");
        let source = path.parent().unwrap().join("source");
        std::fs::create_dir(&source).unwrap();
        let inside = source.join("inside.txt");
        std::fs::write(&inside, "x").unwrap();
        let mut settings = crate::settings::SettingsState {
            value: Default::default(),
            revision: 0,
            diagnostics: Vec::new(),
            file: Default::default(),
        };
        settings.value.file_search_roots = vec![source.to_string_lossy().into_owned()];
        let state = crate::state::AppState::new(settings, Default::default());
        state.attach_usage(UsageOpen {
            store: store_at(&path),
            diagnostics: Vec::new(),
            elapsed_ms: 0,
        });
        for (key, target) in [("file:inside", &inside), ("file:outside", &path)] {
            state
                .record_usage(&UsageRecordRequest {
                    key: key.into(),
                    kind: "file".into(),
                    title: key.into(),
                    target: target.to_string_lossy().into_owned(),
                })
                .unwrap();
        }
        assert_eq!(state.usage_records(20).unwrap().len(), 1);
        assert!(crate::files::require_known(&state, inside.to_str().unwrap()).is_ok());
        assert!(crate::files::require_known(&state, path.to_str().unwrap()).is_err());
        // 模拟移除数据源时旧索引仍驻留；以当前设置而非旧索引为准。
        state.files.write().unwrap().roots = vec![source.to_string_lossy().into_owned()];
        state
            .settings
            .lock()
            .unwrap()
            .value
            .file_search_roots
            .clear();
        assert!(crate::files::require_known(&state, inside.to_str().unwrap()).is_err());
        assert!(state.usage_records(20).unwrap().is_empty());
        assert!(inside.exists());
        drop(state);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn failed_migration_rolls_back_whole_transaction() {
        let path = temp_path("rollback");
        let mut connection = Connection::open(&path).unwrap();
        configure(&connection).unwrap();
        let migrations: &[(i64, &str)] = &[(
            1,
            "CREATE TABLE partial (id INTEGER);
             CREATE TABLE broken (;",
        )];
        assert!(apply_migrations(&mut connection, migrations).is_err());
        let table: Option<String> = connection
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'partial'",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        assert!(table.is_none());
        let version: i64 = connection
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, 0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn corrupt_database_is_quarantined() {
        let dir = std::env::temp_dir().join(format!(
            "sol-usage-{}-{}-corrupt",
            std::process::id(),
            now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sol.db");
        std::fs::write(&path, b"not-a-database").unwrap();
        assert!(try_open(&path).is_err());
        quarantine(&path, now_millis());
        assert!(!path.exists());
        assert!(try_open(&path).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

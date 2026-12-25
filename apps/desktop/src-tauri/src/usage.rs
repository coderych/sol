use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::{HostError, HostResult};

pub const USAGE_IO: &str = "usage_io";

fn record_is_valid(
    record: &UsageRecord,
    apps: Option<&crate::search_index::IndexStore>,
    file_roots: &[String],
    plugin_commands: &std::collections::HashSet<String>,
) -> bool {
    match record.kind.as_str() {
        "app" => apps.is_none_or(|apps| apps.contains_target(&record.target).unwrap_or(true)),
        "file" | "directory" => {
            crate::files::within_roots(file_roots, Path::new(&record.target))
                && Path::new(&record.target).try_exists().unwrap_or(true)
        }
        "command" => {
            crate::settings::is_host_command(&record.target)
                || plugin_commands.contains(&record.target)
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PinnedEntry {
    pub key: String,
    pub kind: String,
    pub title: String,
    pub target: String,
    pub args: String,
}

pub struct UsageStore {
    pub(crate) connection: Mutex<Connection>,
    pub path: PathBuf,
    pub in_memory: bool,
}

pub struct UsageOpen {
    pub store: UsageStore,
    pub diagnostics: Vec<String>,
    pub elapsed_ms: u64,
}

const INITIAL_SCHEMA_VERSION: i64 = 1;
const INITIAL_SCHEMA_SQL: &str = include_str!("../migrations/0001_initial.sql");

fn now_millis() -> u64 {
    crate::util::now_millis()
}

fn schema_entries(
    connection: &Connection,
) -> rusqlite::Result<Vec<(String, String, Option<String>)>> {
    let mut stmt = connection.prepare(
        "SELECT type, name, sql FROM sqlite_schema WHERE type IN ('table', 'index') AND name NOT LIKE 'sqlite_%' ORDER BY type, name",
    )?;
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}

fn ensure_schema(connection: &mut Connection, sql: &str) -> rusqlite::Result<()> {
    let has_meta: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='schema_migrations')",
        [],
        |row| row.get(0),
    )?;
    if has_meta {
        let versions: Vec<i64> = {
            let mut stmt =
                connection.prepare("SELECT version FROM schema_migrations ORDER BY version")?;
            stmt.query_map([], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        if versions == [INITIAL_SCHEMA_VERSION] {
            let mut expected = Connection::open_in_memory()?;
            configure(&expected)?;
            ensure_schema(&mut expected, sql)?;
            if schema_entries(connection)? == schema_entries(&expected)? {
                return Ok(());
            }
            return Err(rusqlite::Error::InvalidParameterName(
                "schema definition does not match current v1 baseline".into(),
            ));
        }
        return Err(rusqlite::Error::InvalidParameterName(format!(
            "unsupported schema versions: {versions:?}"
        )));
    }
    let tx = connection.transaction()?;
    tx.execute_batch(
        "CREATE TABLE schema_migrations (
            version INTEGER PRIMARY KEY NOT NULL,
            applied_at INTEGER NOT NULL
        );",
    )?;
    tx.execute_batch(sql)?;
    tx.execute(
        "INSERT INTO schema_migrations(version, applied_at) VALUES (?1, ?2)",
        params![INITIAL_SCHEMA_VERSION, now_millis() as i64],
    )?;
    tx.commit()?;
    Ok(())
}

fn configure(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 2000;
         PRAGMA synchronous = NORMAL;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -4000;",
    )?;
    let _ = connection.pragma_update(None, "journal_mode", "WAL");
    Ok(())
}

pub(crate) fn try_open(path: &Path) -> rusqlite::Result<Connection> {
    let mut connection = Connection::open(path)?;
    configure(&connection)?;
    ensure_schema(&mut connection, INITIAL_SCHEMA_SQL)?;
    Ok(connection)
}

fn backup_corrupt_db(path: &Path) -> Option<PathBuf> {
    if !path.exists() {
        return None;
    }
    let stamp = now_millis();
    let backup = path.with_file_name(format!("sol.db.bak-{stamp}"));
    if std::fs::rename(path, &backup).is_ok() {
        for suffix in ["-wal", "-shm"] {
            let sidecar = PathBuf::from(format!("{}{suffix}", path.display()));
            let _ = std::fs::remove_file(sidecar);
        }
        return Some(backup);
    }
    None
}

#[cfg(test)]
pub(crate) fn test_store(path: &Path) -> UsageStore {
    UsageStore {
        connection: Mutex::new(try_open(path).unwrap()),
        path: path.into(),
        in_memory: false,
    }
}

/// 打开数据库；不可读时保留数据库/WAL 与未确认配置，本次只使用内存历史。
pub fn open() -> UsageOpen {
    open_at(&crate::paths::config_dir())
}

fn open_at(dir: &Path) -> UsageOpen {
    let started = Instant::now();
    let _ = crate::paths::ensure(dir);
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
            log::warn!("使用记录库打开失败，将备份旧库并重建：{error}");
            let backed_up = backup_corrupt_db(&path);
            if let Ok(connection) = try_open(&path) {
                if let Some(backup) = backed_up {
                    diagnostics.push(format!(
                        "旧数据库异常，已备份至 {} 并重建：{error}",
                        backup.display()
                    ));
                } else {
                    diagnostics.push(format!("旧数据库异常，已重建：{error}"));
                }
                return UsageOpen {
                    store: UsageStore {
                        connection: Mutex::new(connection),
                        path,
                        in_memory: false,
                    },
                    diagnostics,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                };
            }
            diagnostics.push(format!("数据库重建失败，本次降级使用内存库：{error}"));
            let mut connection = Connection::open_in_memory().expect("内存 SQLite 不可用");
            let _ = configure(&connection);
            let _ = ensure_schema(&mut connection, INITIAL_SCHEMA_SQL);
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

impl UsageStore {
    pub fn pinned(&self) -> HostResult<Vec<PinnedEntry>> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut statement = connection
            .prepare_cached(
                "SELECT key, kind, title, target, args FROM pinned_records ORDER BY position, key",
            )
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取固定项", error))?;
        let records = statement
            .query_map([], |row| {
                Ok(PinnedEntry {
                    key: row.get(0)?,
                    kind: row.get(1)?,
                    title: row.get(2)?,
                    target: row.get(3)?,
                    args: row.get(4)?,
                })
            })
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取固定项", error))?;
        records
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取固定项", error))
    }

    pub fn set_pinned(&self, entry: &PinnedEntry, pinned: bool) -> HostResult<()> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let result = if pinned {
            connection.execute("INSERT OR IGNORE INTO pinned_records(key, kind, title, target, args, position) VALUES (?1, ?2, ?3, ?4, ?5, (SELECT COALESCE(MAX(position), -1) + 1 FROM pinned_records))", params![entry.key, entry.kind, entry.title, entry.target, entry.args])
        } else {
            connection.execute("DELETE FROM pinned_records WHERE key = ?1", [&entry.key])
        };
        result.map_err(|error| HostError::with_detail(USAGE_IO, "无法保存固定项", error))?;
        Ok(())
    }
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
        apps: Option<&crate::search_index::IndexStore>,
        file_roots: &[String],
        plugin_commands: &std::collections::HashSet<String>,
    ) -> HostResult<()> {
        let invalid_keys: Vec<String> = self
            .list(i64::MAX as usize)?
            .into_iter()
            .filter(|record| !record_is_valid(record, apps, file_roots, plugin_commands))
            .map(|record| record.key)
            .collect();
        if invalid_keys.is_empty() {
            return Ok(());
        }
        let mut connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let tx = connection
            .transaction()
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法删除使用记录", error))?;
        {
            let mut stmt = tx
                .prepare_cached("DELETE FROM usage_records WHERE key = ?1")
                .map_err(|error| HostError::with_detail(USAGE_IO, "无法删除使用记录", error))?;
            for key in &invalid_keys {
                stmt.execute(params![key])
                    .map_err(|error| HostError::with_detail(USAGE_IO, "无法删除使用记录", error))?;
            }
        }
        tx.commit()
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法删除使用记录", error))?;
        Ok(())
    }

    pub fn list(&self, limit: usize) -> HostResult<Vec<UsageRecord>> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut statement = connection
            .prepare_cached(
                "SELECT key, kind, title, target, use_count, last_used_at
                 FROM usage_records ORDER BY last_used_at DESC, use_count DESC, key LIMIT ?1",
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

    pub fn recent_commands(&self) -> HostResult<Vec<String>> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut statement = connection.prepare_cached("SELECT target FROM usage_records WHERE kind='command' ORDER BY last_used_at DESC, use_count DESC, key").map_err(|error| HostError::with_detail(USAGE_IO, "无法读取指令使用记录", error))?;
        statement
            .query_map([], |row| row.get(0))
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取指令使用记录", error))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| HostError::with_detail(USAGE_IO, "指令使用记录格式异常", error))
    }

    /// 各插件最近一次运行时间（毫秒），取该插件所有指令使用记录的最大值。
    pub fn last_used_by_plugin(&self) -> HostResult<std::collections::BTreeMap<String, u64>> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut statement = connection
            .prepare_cached(
                "SELECT target, MAX(last_used_at) FROM usage_records
                 WHERE kind='command' GROUP BY target",
            )
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取指令使用记录", error))?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|error| HostError::with_detail(USAGE_IO, "无法读取指令使用记录", error))?;
        let mut plugins = std::collections::BTreeMap::new();
        for row in rows {
            let (target, last_used_at) = row
                .map_err(|error| HostError::with_detail(USAGE_IO, "指令使用记录格式异常", error))?;
            if let Some((plugin_id, _)) = target.split_once(':') {
                let entry = plugins.entry(plugin_id.to_owned()).or_insert(0u64);
                *entry = (*entry).max(last_used_at as u64);
            }
        }
        Ok(plugins)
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
    fn pinned_order_and_launch_arguments_persist_independently_of_usage() {
        let path = temp_path("pins");
        let store = store_at(&path);
        let entry = PinnedEntry {
            key: "app:editor\0--profile work".into(),
            kind: "app".into(),
            title: "Editor".into(),
            target: "editor".into(),
            args: "--profile work".into(),
        };
        let other = PinnedEntry {
            key: "command:sol:settings".into(),
            kind: "command".into(),
            title: "设置".into(),
            target: "sol:settings".into(),
            args: "".into(),
        };
        store.set_pinned(&entry, true).unwrap();
        store.set_pinned(&other, true).unwrap();
        store.set_pinned(&entry, true).unwrap();
        store.record(&request(&entry.key)).unwrap();
        store.remove(&entry.key).unwrap();
        let reopened = store_at(&path);
        assert_eq!(
            reopened.pinned().unwrap(),
            vec![entry.clone(), other.clone()]
        );
        reopened.set_pinned(&entry, false).unwrap();
        assert_eq!(store.pinned().unwrap(), vec![other]);
        assert_eq!(store.count().unwrap(), 0);
        drop(reopened);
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
                &Default::default(),
            )
            .unwrap();
        let remaining = store.list(20).unwrap();
        assert_eq!(remaining.len(), 3);
        assert!(remaining.iter().any(|record| record.key == app.key));
        store
            .prune_invalid(
                Some(&crate::search_index::IndexStore::default()),
                &[path.parent().unwrap().to_string_lossy().into_owned()],
                &Default::default(),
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
        settings.value.file_search_directories = vec![source.to_string_lossy().into_owned()];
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
            .file_search_directories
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
        let bad_sql = "CREATE TABLE partial (id INTEGER);
             CREATE TABLE broken (;";
        assert!(ensure_schema(&mut connection, bad_sql).is_err());
        let table: Option<String> = connection
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'partial'",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        assert!(table.is_none());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn fresh_database_has_one_baseline() {
        let db = try_open(Path::new(":memory:")).unwrap();
        let count: i64 = db
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 1);
        assert!(
            db.prepare("SELECT clip_id FROM workspace_clipboard_removal")
                .is_ok()
        );
    }

    #[test]
    fn unreadable_database_is_backed_up_and_rebuilt() {
        let dir = std::env::temp_dir().join(format!(
            "sol-usage-{}-{}-corrupt",
            std::process::id(),
            now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sol.db");
        std::fs::write(&path, b"not-a-database").unwrap();
        assert!(try_open(&path).is_err());
        let opened = open_at(&dir);
        assert!(!opened.store.in_memory);
        assert!(!opened.diagnostics.is_empty());
        let has_backup = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("sol.db.bak-"));
        assert!(has_backup);
        drop(opened);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn outdated_schema_is_backed_up_and_rebuilt() {
        let dir = std::env::temp_dir().join(format!(
            "sol-usage-{}-{}-outdated",
            std::process::id(),
            now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sol.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY NOT NULL, applied_at INTEGER NOT NULL);
                 INSERT INTO schema_migrations(version, applied_at) VALUES (1, 0);
                 CREATE TABLE plugin_storage (plugin_id TEXT NOT NULL, key TEXT NOT NULL, value_json TEXT NOT NULL, PRIMARY KEY (plugin_id, key));",
            )
            .unwrap();
        }
        assert!(try_open(&path).is_err());
        let opened = open_at(&dir);
        assert!(!opened.store.in_memory);
        assert!(!opened.diagnostics.is_empty());
        let conn = opened.store.connection.lock().unwrap();
        assert!(
            conn.prepare(
                "SELECT plugin_id, key, scope, value_json, updated_at FROM plugin_storage"
            )
            .is_ok()
        );
        drop(conn);
        drop(opened);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn last_used_by_plugin_uses_the_latest_command_record() {
        let store = crate::usage::test_store(Path::new(":memory:"));
        {
            let connection = store.connection.lock().unwrap();
            for (key, target, time) in [
                ("command:alpha:run", "com.sol.alpha:run", 100i64),
                ("command:alpha:other", "com.sol.alpha:other", 300),
                ("command:beta:run", "com.sol.beta:run", 200),
            ] {
                connection
                    .execute(
                        "INSERT INTO usage_records(key,kind,title,target,use_count,last_used_at)
                         VALUES(?1,'command','t',?2,1,?3)",
                        params![key, target, time],
                    )
                    .unwrap();
            }
            connection
                .execute(
                    "INSERT INTO usage_records(key,kind,title,target,use_count,last_used_at)
                     VALUES('app','app','t','C:/x.exe',1,999)",
                    [],
                )
                .unwrap();
        }
        let used = store.last_used_by_plugin().unwrap();
        assert_eq!(used.get("com.sol.alpha"), Some(&300));
        assert_eq!(used.get("com.sol.beta"), Some(&200));
        assert_eq!(used.len(), 2);
    }
}

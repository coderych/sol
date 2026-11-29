use crate::error::{HostError, HostResult};
use rusqlite::{Connection, OpenFlags, params};
use std::path::Path;

const TABLES: &[(&str, &str)] = &[
    (
        "usage_records",
        "key,kind,title,target,use_count,last_used_at",
    ),
    ("pinned_records", "key,kind,title,target,args,position"),
    (
        "installed_plugin",
        "id,version,enabled,installed_at,source_id,manifest_json",
    ),
    ("plugin_storage", "plugin_id,key,value_json"),
    (
        "asset",
        "id,owner_plugin_id,relative_path,mime_type,byte_size,content_hash,created_at,width,height",
    ),
    (
        "clipboard_item",
        "id,primary_kind,payload_json,preview,content_hash,snapshot_state,snapshot_error,created_at,last_used_at,pinned",
    ),
    ("clipboard_asset", "item_id,asset_id,role"),
    (
        "recording_task",
        "id,owner_plugin_id,state,saved,asset_id,snapshot_json,created_at",
    ),
];

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "备份数据库快照失败，原数据保持不变")
}

// 归档库是独立快照，不读取旁边的 WAL，也不在只读验证时创建 sidecar。
pub(super) fn read(path: &Path) -> HostResult<Connection> {
    let mut uri =
        tauri::Url::from_file_path(path.canonicalize().map_err(io)?).map_err(|_| io("path"))?;
    uri.set_query(Some("immutable=1"));
    Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(io)
}

pub(super) fn check(connection: &Connection) -> HostResult<()> {
    let integrity: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(io)?;
    if integrity != "ok"
        || connection
            .prepare("PRAGMA foreign_key_check")
            .map_err(io)?
            .exists([])
            .map_err(io)?
    {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "备份数据库完整性或引用校验失败",
        ));
    }
    Ok(())
}

pub(super) fn check_exported(connection: &Connection) -> HostResult<()> {
    check(connection)?;
    crate::clipboard::history::validate(connection)?;
    crate::plugins::record::validate(connection)?;
    let version: i64 = connection
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .map_err(io)?;
    if !(8..=11).contains(&version) {
        return Err(HostError::new("INVALID_ARGUMENT", "备份数据库迁移版本无效"));
    }
    let expected = crate::usage::backup_schema(version).map_err(io)?;
    let schema = |connection: &Connection| -> HostResult<Vec<(String, String, Option<String>)>> {
        let mut query = connection.prepare("SELECT type,name,sql FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY type,name").map_err(io)?;
        query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(io)?
            .collect::<Result<_, _>>()
            .map_err(io)
    };
    if schema(connection)? != schema(&expected)? {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "备份数据库 schema 与当前版本不符",
        ));
    }
    let versions = |connection: &Connection| -> HostResult<Vec<i64>> {
        let mut query = connection
            .prepare("SELECT version FROM schema_migrations ORDER BY version")
            .map_err(io)?;
        query
            .query_map([], |row| row.get(0))
            .map_err(io)?
            .collect::<Result<_, _>>()
            .map_err(io)
    };
    if versions(connection)? != versions(&expected)? {
        return Err(HostError::new("INVALID_ARGUMENT", "备份数据库迁移版本无效"));
    }
    let mut private_tables = vec!["plugin_grant", "development_plugin", "config_write_journal"];
    if version == 11 {
        private_tables.push("workspace_clipboard_removal");
    } else if version >= 9 {
        private_tables.extend([
            "sync_state",
            "sync_baseline",
            "sync_outbox",
            "sync_conflict",
            "sync_asset_upload",
            "sync_pending",
        ]);
    }
    for table in private_tables {
        if connection
            .prepare(&format!("SELECT 1 FROM {table} LIMIT 1"))
            .map_err(io)?
            .exists([])
            .map_err(io)?
        {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "备份不得包含授权、开发登记或未确认日志",
            ));
        }
    }
    Ok(())
}

// 待清理 ID 可能来自不可信归档：只接受符合插件 ID 规则的 ID，并转义 LIKE 通配符，
// 避免 `sol`、`com.sol.%` 之类伪造 ID 误删宿主或其他插件的命令历史。
fn escape_like(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        if matches!(character, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

// 恢复与快照共用：删除旧插件的安装记录、授权、开发登记、存储、录制与自有资产，
// 并清理其命令历史与固定记录。仍被剪贴板引用的资产保留，返回可删除文件的资产相对路径。
pub(super) fn purge(connection: &mut Connection, ids: &[String]) -> HostResult<Vec<String>> {
    if ids
        .iter()
        .any(|id| !crate::settings::is_plugin_command(&format!("{id}:check")))
    {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "备份包含无效插件 ID，未清理任何数据",
        ));
    }
    connection
        .pragma_update(None, "synchronous", "FULL")
        .map_err(io)?;
    let transaction = connection.transaction().map_err(io)?;
    let mut assets = Vec::new();
    for id in ids {
        let pattern = format!("command:{}:%", escape_like(id));
        let owned: Vec<String> = {
            let mut statement = transaction
                .prepare(
                    "SELECT relative_path FROM asset WHERE owner_plugin_id=?1 AND NOT EXISTS(SELECT 1 FROM clipboard_asset c WHERE c.asset_id=asset.id)",
                )
                .map_err(io)?;
            statement
                .query_map([id], |row| row.get(0))
                .map_err(io)?
                .collect::<Result<_, _>>()
                .map_err(io)?
        };
        transaction
            .execute("DELETE FROM recording_task WHERE owner_plugin_id=?1", [id])
            .map_err(io)?;
        transaction
            .execute(
                "DELETE FROM asset WHERE owner_plugin_id=?1 AND NOT EXISTS(SELECT 1 FROM clipboard_asset c WHERE c.asset_id=asset.id)",
                [id],
            )
            .map_err(io)?;
        transaction
            .execute("DELETE FROM plugin_storage WHERE plugin_id=?1", [id])
            .map_err(io)?;
        transaction
            .execute("DELETE FROM plugin_grant WHERE plugin_id=?1", [id])
            .map_err(io)?;
        transaction
            .execute("DELETE FROM development_plugin WHERE plugin_id=?1", [id])
            .map_err(io)?;
        transaction
            .execute(
                "DELETE FROM usage_records WHERE key LIKE ?1 ESCAPE '\\'",
                [&pattern],
            )
            .map_err(io)?;
        transaction
            .execute(
                "DELETE FROM pinned_records WHERE key LIKE ?1 ESCAPE '\\'",
                [&pattern],
            )
            .map_err(io)?;
        transaction
            .execute("DELETE FROM installed_plugin WHERE id=?1", [id])
            .map_err(io)?;
        assets.extend(owned);
    }
    transaction.commit().map_err(io)?;
    check(connection)?;
    Ok(assets)
}

// 先用 SQLite Online Backup 固定 WAL 快照，再只复制允许导出的逻辑表。
// 不删除后直接导出快照，避免已删除的授权或同步内容残留在空闲页面里。
pub(super) fn export(source: &Connection, snapshot: &Path, target: &Path) -> HostResult<()> {
    source.backup("main", snapshot, None).map_err(io)?;
    let result = (|| {
        let snapshot_connection = read(snapshot)?;
        check(&snapshot_connection)?;
        let pending: bool = snapshot_connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM config_write_journal)",
                [],
                |row| row.get(0),
            )
            .map_err(io)?;
        if pending {
            return Err(HostError::new(
                "CONFLICT",
                "配置日志尚未恢复，本次备份已停止",
            ));
        }
        let mut destination = crate::usage::try_open(target).map_err(io)?;
        destination
            .execute(
                "ATTACH DATABASE ?1 AS snapshot",
                params![snapshot.to_str().ok_or_else(|| io("path"))?],
            )
            .map_err(io)?;
        let transaction = destination.transaction().map_err(io)?;
        for (table, columns) in TABLES {
            transaction
                .execute(
                    &format!(
                        "INSERT INTO main.{table}({columns}) SELECT {columns} FROM snapshot.{table}"
                    ),
                    [],
                )
                .map_err(io)?;
        }
        transaction.commit().map_err(io)?;
        destination.execute_batch("DETACH DATABASE snapshot; PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode=DELETE;").map_err(io)?;
        check(&destination)
    })();
    std::fs::remove_file(snapshot).map_err(io)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::test_store;

    struct Directory(std::path::PathBuf);
    impl Directory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("sol-backup-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn exported_recording_keeps_the_pending_result_and_its_asset_hold() {
        let directory = Directory::new();
        let source = test_store(&directory.0.join("live.db"));
        let asset = crate::plugins::id("asset");
        let task = crate::plugins::id("record-task");
        let connection = source.connection.lock().unwrap();
        connection.execute("INSERT INTO asset(id,owner_plugin_id,relative_path,mime_type,byte_size,content_hash,created_at,width,height) VALUES(?1,'org.sol.test',?1,'video/mp4',5,'digest',1,32,24)",[&asset]).unwrap();
        let snapshot = serde_json::json!({"taskId":task,"state":"completed","elapsedMs":100,"byteSize":5,"format":"mp4","systemAudio":{"enabled":false},"microphone":{"enabled":false},"resultAssetId":asset});
        connection
            .execute(
                "INSERT INTO recording_task VALUES(?1,'org.sol.test','completed',0,?2,?3,1)",
                params![task, asset, snapshot.to_string()],
            )
            .unwrap();
        let target = directory.0.join("export.db");
        export(&connection, &directory.0.join("snapshot.db"), &target).unwrap();
        drop(connection);
        let restored = test_store(&target);
        check_exported(&restored.connection.lock().unwrap()).unwrap();
        let root = directory.0.join("assets");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join(&asset), "bytes").unwrap();
        crate::plugins::assets::recover(&restored, &root).unwrap();
        assert_eq!(std::fs::read(root.join(&asset)).unwrap(), b"bytes");
        let connection = restored.connection.lock().unwrap();
        assert_eq!(
            connection
                .query_row(
                    "SELECT snapshot_json FROM recording_task WHERE id=?1",
                    [&task],
                    |row| row.get::<_, String>(0)
                )
                .unwrap(),
            snapshot.to_string()
        );
        connection
            .execute(
                "UPDATE asset SET owner_plugin_id='org.sol.other' WHERE id=?1",
                [&asset],
            )
            .unwrap();
        assert_eq!(
            check_exported(&connection).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
    }

    #[test]
    fn exported_history_keeps_exact_asset_references_and_survives_startup_collection() {
        let directory = Directory::new();
        let source = test_store(&directory.0.join("live.db"));
        let asset = crate::plugins::id("asset");
        let item = crate::plugins::id("clipboard");
        let content = crate::clipboard::history::Content {
            paths: vec![crate::clipboard::history::StoredPath {
                path: "C:\\removed.txt".into(),
                name: "removed.txt".into(),
                kind: "file".into(),
                availability: "available".into(),
                snapshot_asset_id: Some(asset.clone()),
                error: None,
                byte_size: None,
                modified_at: None,
            }],
            ..Default::default()
        };
        let connection = source.connection.lock().unwrap();
        connection.execute("INSERT INTO asset(id,relative_path,mime_type,byte_size,content_hash,created_at) VALUES(?1,?1,'application/octet-stream',5,'digest',1)",[&asset]).unwrap();
        connection.execute("INSERT INTO clipboard_item(id,primary_kind,payload_json,preview,content_hash,snapshot_state,created_at,pinned) VALUES(?1,'paths',?2,'removed.txt','digest','ready',1,1)",params![item,serde_json::to_string(&content).unwrap()]).unwrap();
        connection
            .execute(
                "INSERT INTO clipboard_asset VALUES(?1,?2,'file-snapshot')",
                params![item, asset],
            )
            .unwrap();
        let target = directory.0.join("export.db");
        export(&connection, &directory.0.join("snapshot.db"), &target).unwrap();
        drop(connection);
        let restored = test_store(&target);
        check_exported(&restored.connection.lock().unwrap()).unwrap();
        let root = directory.0.join("assets");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join(&asset), "bytes").unwrap();
        crate::plugins::assets::recover(&restored, &root).unwrap();
        assert_eq!(std::fs::read(root.join(asset)).unwrap(), b"bytes");
        assert!(
            crate::clipboard::history::get(&restored.connection.lock().unwrap(), &item)
                .unwrap()
                .unwrap()
                .pinned
        );
    }

    #[test]
    fn online_snapshot_keeps_committed_wal_data_but_excludes_grants_and_private_tables() {
        let directory = Directory::new();
        let source = test_store(&directory.0.join("live.db"));
        let connection = source.connection.lock().unwrap();
        connection.execute_batch("PRAGMA wal_autocheckpoint=0;
            INSERT INTO usage_records VALUES('command:sol:plugins','command','插件','sol:plugins',3,42);
            INSERT INTO plugin_storage VALUES('org.sol.test','data','{\"value\":7}');
            INSERT INTO installed_plugin VALUES('org.sol.test','1.0.0',1,1,'market','{}');
            INSERT INTO plugin_grant VALUES('org.sol.test','secrets:read','{\"private\":true}',1);
            INSERT INTO workspace_clipboard_removal VALUES('must-not-enter-archive');
            CREATE TABLE unknown_private_data(secret TEXT);
            INSERT INTO unknown_private_data VALUES('another-private-value');").unwrap();
        assert!(directory.0.join("live.db-wal").metadata().unwrap().len() > 0);
        let target = directory.0.join("backup.db");
        export(&connection, &directory.0.join("snapshot.db"), &target).unwrap();
        let backed_up = Connection::open(&target).unwrap();
        assert_eq!(
            backed_up
                .query_row("SELECT use_count FROM usage_records", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            3
        );
        assert_eq!(
            backed_up
                .query_row("SELECT value_json FROM plugin_storage", [], |row| row
                    .get::<_, String>(0))
                .unwrap(),
            "{\"value\":7}"
        );
        assert_eq!(
            backed_up
                .query_row("SELECT source_id FROM installed_plugin", [], |row| row
                    .get::<_, String>(
                    0
                ))
                .unwrap(),
            "market"
        );
        assert_eq!(
            backed_up
                .query_row("SELECT count(*) FROM plugin_grant", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            backed_up
                .query_row("SELECT count(*) FROM config_write_journal", [], |row| row
                    .get::<_, i64>(
                    0
                ))
                .unwrap(),
            0
        );
        assert_eq!(
            backed_up
                .query_row(
                    "SELECT count(*) FROM workspace_clipboard_removal",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            0
        );
        assert!(
            backed_up
                .prepare("SELECT * FROM unknown_private_data")
                .is_err()
        );
        let bytes = std::fs::read(&target).unwrap();
        for secret in ["must-not-enter-archive", "another-private-value", "private"] {
            assert!(
                !bytes
                    .windows(secret.len())
                    .any(|window| window == secret.as_bytes())
            );
        }
        assert!(!directory.0.join("snapshot.db").exists());
        assert!(!directory.0.join("snapshot.db-wal").exists());
        assert!(!directory.0.join("snapshot.db-shm").exists());
    }

    #[test]
    fn pending_configuration_log_aborts_export_without_changing_live_data() {
        let directory = Directory::new();
        let source = test_store(&directory.0.join("live.db"));
        let connection = source.connection.lock().unwrap();
        connection
            .execute(
                "INSERT INTO config_write_journal(item_key,config_json) VALUES('settings','{}')",
                [],
            )
            .unwrap();
        let target = directory.0.join("backup.db");
        assert_eq!(
            export(&connection, &directory.0.join("snapshot.db"), &target)
                .unwrap_err()
                .code,
            "CONFLICT"
        );
        assert!(!target.exists());
        assert!(!directory.0.join("snapshot.db").exists());
        assert_eq!(
            connection
                .query_row("SELECT count(*) FROM config_write_journal", [], |row| row
                    .get::<_, i64>(
                    0
                ))
                .unwrap(),
            1
        );
    }

    #[test]
    fn recognizes_old_archives_without_importing_old_sync_state() {
        for version in 8..=11 {
            check_exported(&crate::usage::backup_schema(version).unwrap()).unwrap();
        }
        let archived = crate::usage::backup_schema(10).unwrap();
        archived
            .execute(
                "INSERT INTO sync_state VALUES('account','must-not-restore')",
                [],
            )
            .unwrap();
        assert!(check_exported(&archived).is_err());
    }

    fn keys(connection: &Connection, table: &str) -> Vec<String> {
        let mut query = connection
            .prepare(&format!("SELECT key FROM {table} ORDER BY key"))
            .unwrap();
        query
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    // 伪造的跳过 ID 不得放大为 LIKE 通配符：`_` 只能匹配自身，
    // 含 `%` 等不符合插件 ID 规则的值在清理前直接被拒绝。
    #[test]
    fn purge_escapes_like_wildcards_and_rejects_invalid_ids() {
        let directory = Directory::new();
        let source = test_store(&directory.0.join("live.db"));
        let mut connection = source.connection.lock().unwrap();
        connection
            .execute_batch(
                "INSERT INTO usage_records VALUES('command:com.sol.foo:bar_baz:run','command','自有','x',1,1);
                 INSERT INTO usage_records VALUES('command:com.sol.foo:barXbaz:run','command','其他','x',1,2);
                 INSERT INTO usage_records VALUES('command:sol:plugins','command','宿主','sol:plugins',1,3);
                 INSERT INTO pinned_records VALUES('command:com.sol.foo:bar_baz:run','command','自有','x','{}',0);
                 INSERT INTO pinned_records VALUES('command:com.sol.foo:barXbaz:run','command','其他','x','{}',1);
                 INSERT INTO pinned_records VALUES('command:sol:plugins','command','宿主','sol:plugins','{}',2);",
            )
            .unwrap();
        let error = purge(&mut connection, &["com.sol.%".to_string()]).unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        let error = purge(&mut connection, &["sol".to_string()]).unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        purge(&mut connection, &["com.sol.foo:bar_baz".to_string()]).unwrap();
        let expected = vec![
            "command:com.sol.foo:barXbaz:run".to_string(),
            "command:sol:plugins".to_string(),
        ];
        assert_eq!(keys(&connection, "usage_records"), expected);
        assert_eq!(keys(&connection, "pinned_records"), expected);
    }

    #[test]
    fn restore_validation_rejects_unknown_schema_grants_and_future_migrations() {
        let directory = Directory::new();
        let store = test_store(&directory.0.join("archive.db"));
        let connection = store.connection.lock().unwrap();
        check_exported(&connection).unwrap();
        connection
            .execute_batch("CREATE TABLE private_data(value TEXT);")
            .unwrap();
        assert!(check_exported(&connection).is_err());
        connection.execute_batch("DROP TABLE private_data; INSERT INTO installed_plugin VALUES('org.sol.test','1.0.0',1,0,NULL,'{}'); INSERT INTO plugin_grant VALUES('org.sol.test','files:write','{}',0);").unwrap();
        assert!(check_exported(&connection).is_err());
        connection
            .execute_batch("DELETE FROM plugin_grant; INSERT INTO schema_migrations VALUES(999,0);")
            .unwrap();
        assert!(check_exported(&connection).is_err());
    }
}

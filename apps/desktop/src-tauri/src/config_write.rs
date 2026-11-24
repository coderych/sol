use crate::error::{HostError, HostResult};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

// 覆盖恢复与保存的整个文件/数据库序列，防止旧恢复覆盖下一笔写入。
static MUTATION: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy)]
pub enum Item<'a> {
    Settings,
    Plugin(&'a str),
}

impl Item<'_> {
    fn key(self) -> HostResult<String> {
        match self {
            Self::Settings => Ok("settings".into()),
            Self::Plugin(id) if crate::settings::is_plugin_command(&format!("{id}:check")) => {
                Ok(format!("plugin:{id}:settings"))
            }
            Self::Plugin(_) => Err(HostError::new("INVALID_ARGUMENT", "配置日志条目无效")),
        }
    }

    fn path(self, root: &Path) -> PathBuf {
        match self {
            Self::Settings => root.join("settings.json"),
            Self::Plugin(id) => root.join("plugin-settings").join(format!("{id}.json")),
        }
    }
}

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "配置保存尚未确认，请恢复待提交记录后重试")
}

fn existing(root: &Path) -> HostResult<Option<Connection>> {
    let path = root.join("sol.db");
    if !path.try_exists().map_err(io)? {
        return Ok(None);
    }
    let connection =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(io)?;
    connection
        .busy_timeout(std::time::Duration::from_secs(2))
        .map_err(io)?;
    let present: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='config_write_journal')",
        [], |row| row.get(0),
    ).map_err(io)?;
    Ok(present.then_some(connection))
}

fn writer(root: &Path) -> HostResult<Connection> {
    std::fs::create_dir_all(root).map_err(io)?;
    let connection = crate::usage::try_open(&root.join("sol.db")).map_err(io)?;
    connection
        .pragma_update(None, "synchronous", "FULL")
        .map_err(io)?;
    Ok(connection)
}

fn entry(root: &Path, item: Item<'_>) -> HostResult<Option<(String, Value)>> {
    let key = item.key()?;
    let Some(connection) = existing(root)? else {
        return Ok(None);
    };
    let row: Option<(String, String)> = connection
        .query_row(
            "SELECT config_json,sync_effect_json FROM config_write_journal WHERE item_key=?1",
            [key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(io)?;
    let Some((raw, effect)) = row else {
        return Ok(None);
    };
    // M2 没有账号同步；未知副作用必须保留，不能当作空操作确认掉。
    if serde_json::from_str::<Value>(&effect).map_err(io)? != Value::Null {
        return Err(HostError::new(
            "CONFLICT",
            "配置日志包含尚未支持的同步副作用",
        ));
    }
    if matches!(item, Item::Plugin(_)) && raw.len() > 1024 * 1024 {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件配置日志超过 1 MiB"));
    }
    let value = serde_json::from_str(&raw).map_err(io)?;
    Ok(Some((raw, value)))
}

pub fn pending(root: &Path, item: Item<'_>) -> HostResult<Option<Value>> {
    Ok(entry(root, item)?.map(|(_, value)| value))
}

pub fn ensure_clear(root: &Path, item: Item<'_>) -> HostResult<()> {
    if pending(root, item)?.is_some() {
        return Err(HostError::new("CONFLICT", "配置尚待恢复，请重新读取后重试"));
    }
    Ok(())
}

/// 卸载再也无法加载的插件时丢弃待恢复配置；目标配置本身会被删除。
pub fn discard(root: &Path, item: Item<'_>) -> HostResult<()> {
    let _mutation = MUTATION.lock().unwrap_or_else(|error| error.into_inner());
    let connection = writer(root)?;
    connection
        .execute(
            "DELETE FROM config_write_journal WHERE item_key=?1",
            [item.key()?],
        )
        .map_err(io)?;
    Ok(())
}

fn confirm(connection: &mut Connection, key: &str, raw: &str) -> HostResult<()> {
    let transaction = connection.transaction().map_err(io)?;
    let removed = transaction.execute(
        "DELETE FROM config_write_journal WHERE item_key=?1 AND config_json=?2 AND json(sync_effect_json)='null'",
        params![key, raw],
    ).map_err(io)?;
    if removed != 1 {
        return Err(HostError::new("CONFLICT", "待提交配置已改变，保留恢复记录"));
    }
    transaction.commit().map_err(io)
}

pub fn recover(
    root: &Path,
    item: Item<'_>,
    validate: impl FnOnce(&Value) -> HostResult<()>,
) -> HostResult<Option<Value>> {
    let _mutation = MUTATION.lock().unwrap_or_else(|error| error.into_inner());
    let Some((raw, value)) = entry(root, item)? else {
        return Ok(None);
    };
    validate(&value)?;
    let mut connection = writer(root)?;
    write_atomic(&item.path(root), &value)?;
    confirm(&mut connection, &item.key()?, &raw)?;
    Ok(Some(value))
}

pub fn persist(root: &Path, item: Item<'_>, value: &Value) -> HostResult<()> {
    let _mutation = MUTATION.lock().unwrap_or_else(|error| error.into_inner());
    persist_locked(root, item, value)
}

pub fn update_settings(
    root: &Path,
    update: impl FnOnce(Option<Value>) -> HostResult<Option<Value>>,
) -> HostResult<()> {
    let _mutation = MUTATION.lock().unwrap_or_else(|error| error.into_inner());
    ensure_clear(root, Item::Settings)?;
    if let Some(value) = update(crate::settings::read_external(&Item::Settings.path(root))?)? {
        persist_locked(root, Item::Settings, &value)?;
    }
    Ok(())
}

fn persist_locked(root: &Path, item: Item<'_>, value: &Value) -> HostResult<()> {
    let key = item.key()?;
    ensure_clear(root, item)?;
    let raw = serde_json::to_string_pretty(value).map_err(io)?;
    if matches!(item, Item::Plugin(_)) && raw.len() > 1024 * 1024 {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件配置超过 1 MiB"));
    }
    let mut connection = writer(root)?;
    let transaction = connection.transaction().map_err(io)?;
    transaction.execute(
        "INSERT INTO config_write_journal(item_key,config_json,sync_effect_json) VALUES(?1,?2,'null')",
        params![key, raw],
    ).map_err(io)?;
    transaction.commit().map_err(io)?;
    write_atomic(&item.path(root), value)?;
    confirm(&mut connection, &key, &raw)
}

pub fn write_atomic(file: &Path, value: &Value) -> HostResult<()> {
    let parent = file.parent().ok_or_else(|| io("保存目录无效"))?;
    std::fs::create_dir_all(parent).map_err(io)?;
    let temporary = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> std::io::Result<()> {
        let mut handle = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        handle.write_all(&serde_json::to_vec_pretty(value)?)?;
        handle.sync_all()?;
        drop(handle);
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Storage::FileSystem::{
                MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
            };
            let from: Vec<u16> = temporary.as_os_str().encode_wide().chain(Some(0)).collect();
            let to: Vec<u16> = file.as_os_str().encode_wide().chain(Some(0)).collect();
            // 路径在同步调用期间有效；替换完成后等待磁盘写入完成。
            if unsafe {
                MoveFileExW(
                    from.as_ptr(),
                    to.as_ptr(),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            } == 0
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            std::fs::rename(&temporary, file)?;
            std::fs::File::open(parent)?.sync_all()
        }
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("sol-config-journal-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }
        fn stage(&self, item: Item<'_>, value: &Value) {
            let mut connection = writer(&self.0).unwrap();
            let transaction = connection.transaction().unwrap();
            transaction
                .execute(
                    "INSERT INTO config_write_journal VALUES(?1,?2,'null')",
                    params![item.key().unwrap(), serde_json::to_string(value).unwrap()],
                )
                .unwrap();
            transaction.commit().unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn settings(revision: u64) -> Value {
        json!({"schemaVersion":crate::settings::SETTINGS_VERSION,"revision":revision,"values":crate::settings::Settings::default()})
    }
    fn validate(value: &Value) -> HostResult<()> {
        crate::settings::checked_document(value).map(|_| ())
    }

    #[test]
    fn committed_journal_reopens_and_recovers_both_file_phases_without_incrementing_revision() {
        for replaced in [false, true] {
            let fixture = Fixture::new();
            let target = settings(8);
            write_atomic(&Item::Settings.path(&fixture.0), &settings(7)).unwrap();
            fixture.stage(Item::Settings, &target);
            if replaced {
                write_atomic(&Item::Settings.path(&fixture.0), &target).unwrap();
            }
            assert_eq!(
                recover(&fixture.0, Item::Settings, validate).unwrap(),
                Some(target.clone())
            );
            assert_eq!(
                serde_json::from_slice::<Value>(
                    &std::fs::read(Item::Settings.path(&fixture.0)).unwrap()
                )
                .unwrap(),
                target
            );
            assert!(pending(&fixture.0, Item::Settings).unwrap().is_none());
            assert!(
                recover(&fixture.0, Item::Settings, validate)
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn file_replacement_failure_retains_journal_and_blocks_another_target_until_recovery() {
        let fixture = Fixture::new();
        let path = Item::Settings.path(&fixture.0);
        std::fs::create_dir(&path).unwrap();
        let target = settings(1);
        assert_eq!(
            persist(&fixture.0, Item::Settings, &target)
                .unwrap_err()
                .code,
            "IO_ERROR"
        );
        assert_eq!(
            pending(&fixture.0, Item::Settings).unwrap(),
            Some(target.clone())
        );
        assert_eq!(
            persist(&fixture.0, Item::Settings, &settings(2))
                .unwrap_err()
                .code,
            "CONFLICT"
        );
        assert!(recover(&fixture.0, Item::Settings, validate).is_err());
        std::fs::remove_dir(path).unwrap();
        assert_eq!(
            recover(&fixture.0, Item::Settings, validate).unwrap(),
            Some(target)
        );
    }

    #[test]
    fn confirmation_failure_retains_the_exact_target_and_retries_idempotently() {
        let fixture = Fixture::new();
        let connection = writer(&fixture.0).unwrap();
        assert_eq!(
            connection
                .pragma_query_value(None, "synchronous", |row| row.get::<_, i64>(0))
                .unwrap(),
            2
        );
        connection.execute_batch("CREATE TRIGGER reject_confirm BEFORE DELETE ON config_write_journal BEGIN SELECT RAISE(ABORT,'test'); END").unwrap();
        let target = settings(11);
        assert_eq!(
            persist(&fixture.0, Item::Settings, &target)
                .unwrap_err()
                .code,
            "IO_ERROR"
        );
        assert_eq!(
            serde_json::from_slice::<Value>(
                &std::fs::read(Item::Settings.path(&fixture.0)).unwrap()
            )
            .unwrap(),
            target
        );
        assert!(recover(&fixture.0, Item::Settings, validate).is_err());
        assert_eq!(
            pending(&fixture.0, Item::Settings).unwrap(),
            Some(target.clone())
        );
        connection
            .execute_batch("DROP TRIGGER reject_confirm")
            .unwrap();
        assert_eq!(
            recover(&fixture.0, Item::Settings, validate).unwrap(),
            Some(target)
        );
    }

    #[test]
    fn journal_insert_failure_keeps_the_old_file_and_does_not_leave_a_pending_write() {
        let fixture = Fixture::new();
        let connection = writer(&fixture.0).unwrap();
        connection.execute_batch("CREATE TRIGGER reject_insert BEFORE INSERT ON config_write_journal BEGIN SELECT RAISE(ABORT,'test'); END").unwrap();
        let before = settings(4);
        write_atomic(&Item::Settings.path(&fixture.0), &before).unwrap();
        assert!(persist(&fixture.0, Item::Settings, &settings(5)).is_err());
        assert_eq!(
            serde_json::from_slice::<Value>(
                &std::fs::read(Item::Settings.path(&fixture.0)).unwrap()
            )
            .unwrap(),
            before
        );
        assert!(pending(&fixture.0, Item::Settings).unwrap().is_none());
    }

    #[test]
    fn invalid_document_or_sync_effect_is_preserved_and_does_not_rewrite_the_file() {
        let fixture = Fixture::new();
        let before = settings(2);
        write_atomic(&Item::Settings.path(&fixture.0), &before).unwrap();
        let mut invalid = settings(3);
        invalid["values"]["theme"] = json!("invalid");
        fixture.stage(Item::Settings, &invalid);
        assert!(recover(&fixture.0, Item::Settings, validate).is_err());
        assert_eq!(
            serde_json::from_slice::<Value>(
                &std::fs::read(Item::Settings.path(&fixture.0)).unwrap()
            )
            .unwrap(),
            before
        );
        assert!(pending(&fixture.0, Item::Settings).unwrap().is_some());
        let connection = writer(&fixture.0).unwrap();
        connection
            .execute(
                "UPDATE config_write_journal SET sync_effect_json=?1",
                ["{\"accountId\":\"unknown\"}"],
            )
            .unwrap();
        assert_eq!(
            recover(&fixture.0, Item::Settings, validate)
                .unwrap_err()
                .code,
            "CONFLICT"
        );
        assert!(pending(&fixture.0, Item::Settings).is_err());
        assert_eq!(
            serde_json::from_slice::<Value>(
                &std::fs::read(Item::Settings.path(&fixture.0)).unwrap()
            )
            .unwrap(),
            before
        );
        assert!(Item::Plugin("../outside").key().is_err());
    }

    #[test]
    fn preference_cleanup_blocks_stale_saves_and_preserves_other_settings() {
        let fixture = Fixture::new();
        let file = Item::Settings.path(&fixture.0);
        let mut before = settings(4);
        before["values"]["theme"] = json!("dark");
        before["values"]["pluginPreferences"] = json!({"org.sol.first": crate::settings::PluginPreference::default(), "org.sol.second": crate::settings::PluginPreference::default()});
        write_atomic(&file, &before).unwrap();
        let stale = before["values"].clone();
        crate::settings::clear_plugin_preferences(&fixture.0, "org.sol.first").unwrap();
        let mut state = crate::settings::SettingsState {
            file: file.clone(),
            revision: 4,
            value: crate::settings::validated(&stale).unwrap(),
            diagnostics: vec![],
        };
        assert_eq!(
            crate::settings::persist(&mut state, &stale, 4)
                .unwrap_err()
                .code,
            crate::error::SETTINGS_CONFLICT
        );
        let after: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(after["revision"], 5);
        assert_eq!(after["values"]["theme"], "dark");
        assert!(
            after["values"]["pluginPreferences"]
                .get("org.sol.first")
                .is_none()
        );
        assert!(
            after["values"]["pluginPreferences"]
                .get("org.sol.second")
                .is_some()
        );
        crate::settings::clear_plugin_preferences(&fixture.0, "org.sol.first").unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap(),
            after
        );
    }

    #[test]
    fn concurrent_preference_cleanup_reads_the_latest_document_under_the_file_lock() {
        let fixture = Fixture::new();
        let mut before = settings(4);
        before["values"]["pluginPreferences"] = json!({"org.sol.first": crate::settings::PluginPreference::default(), "org.sol.second": crate::settings::PluginPreference::default()});
        write_atomic(&Item::Settings.path(&fixture.0), &before).unwrap();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        std::thread::scope(|scope| {
            for id in ["org.sol.first", "org.sol.second"] {
                let barrier = barrier.clone();
                let root = &fixture.0;
                scope.spawn(move || {
                    barrier.wait();
                    crate::settings::clear_plugin_preferences(root, id).unwrap();
                });
            }
        });
        let after: Value =
            serde_json::from_slice(&std::fs::read(Item::Settings.path(&fixture.0)).unwrap())
                .unwrap();
        assert_eq!(after["revision"], 6);
        assert_eq!(after["values"]["pluginPreferences"], json!({}));
    }

    #[test]
    fn failed_preference_confirmation_recovers_once_without_an_extra_revision() {
        let fixture = Fixture::new();
        let file = Item::Settings.path(&fixture.0);
        let mut before = settings(4);
        before["values"]["pluginPreferences"] =
            json!({"org.sol.first": crate::settings::PluginPreference::default()});
        write_atomic(&file, &before).unwrap();
        let connection = writer(&fixture.0).unwrap();
        connection.execute_batch("CREATE TRIGGER reject_preference_confirm BEFORE DELETE ON config_write_journal BEGIN SELECT RAISE(ABORT,'test'); END").unwrap();
        assert!(crate::settings::clear_plugin_preferences(&fixture.0, "org.sol.first").is_err());
        let pending = pending(&fixture.0, Item::Settings).unwrap().unwrap();
        assert_eq!(pending["revision"], 5);
        connection
            .execute_batch("DROP TRIGGER reject_preference_confirm")
            .unwrap();
        crate::settings::clear_plugin_preferences(&fixture.0, "org.sol.first").unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&std::fs::read(file).unwrap()).unwrap(),
            pending
        );
        assert!(
            super::pending(&fixture.0, Item::Settings)
                .unwrap()
                .is_none()
        );
    }
}

use super::{io, runtime::Snapshot};
use crate::{
    error::{HostError, HostResult},
    plugins::assets,
};
use rusqlite::{Connection, params};
use tauri::AppHandle;

pub(crate) fn validate(connection: &Connection) -> HostResult<()> {
    let mut query = connection.prepare("SELECT r.id,r.owner_plugin_id,r.state,r.saved,r.asset_id,r.snapshot_json,a.owner_plugin_id,a.mime_type,a.width,a.height,a.byte_size FROM recording_task r LEFT JOIN asset a ON a.id=r.asset_id").map_err(io)?;
    let mut rows = query.query([]).map_err(io)?;
    while let Some(row) = rows.next().map_err(io)? {
        let id: String = row.get(0).map_err(io)?;
        let owner: String = row.get(1).map_err(io)?;
        let state: String = row.get(2).map_err(io)?;
        let saved: i64 = row.get(3).map_err(io)?;
        let asset: Option<String> = row.get(4).map_err(io)?;
        let raw: String = row.get(5).map_err(io)?;
        let snapshot: Snapshot = serde_json::from_str(&raw).map_err(|_| invalid())?;
        snapshot.tracks().validate(snapshot.format)?;
        if raw.len() > 4096
            || !id
                .strip_prefix("record-task-")
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
            || !crate::settings::is_plugin_command(&format!("{owner}:check"))
            || snapshot.task_id != id
            || snapshot.state != state
            || !matches!(
                state.as_str(),
                "starting"
                    | "recording"
                    | "paused"
                    | "finalizing"
                    | "completed"
                    | "failed"
                    | "cancelled"
            )
            || !matches!(saved, 0 | 1)
            || (saved == 1 && state != "completed")
            || asset != snapshot.result_asset_id
            || (state == "completed") != asset.is_some()
        {
            return Err(invalid());
        }
        if asset.is_some() {
            let asset_owner: Option<String> = row.get(6).map_err(io)?;
            let mime: Option<String> = row.get(7).map_err(io)?;
            let width: Option<u32> = row.get(8).map_err(io)?;
            let height: Option<u32> = row.get(9).map_err(io)?;
            let bytes: Option<i64> = row.get(10).map_err(io)?;
            if asset_owner.as_deref() != Some(owner.as_str())
                || mime.as_deref() != Some(snapshot.mime())
                || width.is_none_or(|value| value < 2)
                || height.is_none_or(|value| value < 2)
                || u64::from(width.unwrap_or(0)) * u64::from(height.unwrap_or(0)) > 32 * 1024 * 1024
                || bytes.and_then(|bytes| u64::try_from(bytes).ok()) != Some(snapshot.byte_size)
            {
                return Err(invalid());
            }
        }
    }
    Ok(())
}
fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "录制恢复记录或结果资产引用无效")
}

pub(super) fn insert(app: &AppHandle, owner: &str, snapshot: &Snapshot) -> HostResult<()> {
    assets::with_store(app, |store| {
        let mut connection = store
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let transaction = connection.transaction().map_err(io)?;
        insert_row(&transaction, owner, snapshot)?;
        transaction.commit().map_err(io)
    })
}
fn insert_row(connection: &Connection, owner: &str, snapshot: &Snapshot) -> HostResult<()> {
    let count: u32 = connection
        .query_row(
            "SELECT COUNT(*) FROM recording_task WHERE owner_plugin_id=?1",
            [owner],
            |row| row.get(0),
        )
        .map_err(io)?;
    if count >= 32 {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            "录制结果超过 32 项，请先取消不再需要的任务",
        ));
    }
    let occupied: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM recording_task WHERE owner_plugin_id=?1 AND saved=0 AND state IN ('starting','recording','paused','finalizing','completed'))", [owner], |row| row.get(0)).map_err(io)?;
    if occupied {
        return Err(HostError::new("CONFLICT", "请先保存或放弃当前录制结果"));
    }
    assets::check_quota(connection, owner, assets::ASSET_LIMIT)?;
    connection.execute("INSERT INTO recording_task(id,owner_plugin_id,state,snapshot_json,created_at) VALUES(?1,?2,?3,?4,?5)",params![snapshot.task_id,owner,snapshot.state,serde_json::to_string(snapshot).map_err(io)?,crate::plugins::now() as i64]).map_err(io)?;
    Ok(())
}
pub(super) fn write(
    connection: &Connection,
    owner: &str,
    snapshot: &Snapshot,
    saved: bool,
) -> HostResult<()> {
    let changed = connection.execute("UPDATE recording_task SET state=?3,saved=?4,asset_id=?5,snapshot_json=?6 WHERE id=?1 AND owner_plugin_id=?2", params![snapshot.task_id,owner,snapshot.state,saved,snapshot.result_asset_id,serde_json::to_string(snapshot).map_err(io)?]).map_err(io)?;
    if changed != 1 {
        return Err(HostError::new("NOT_FOUND", "录制恢复记录已移除"));
    }
    Ok(())
}
pub(super) fn save(
    app: &AppHandle,
    owner: &str,
    snapshot: &Snapshot,
    saved: bool,
) -> HostResult<()> {
    assets::with_store(app, |store| {
        write(
            &store
                .connection
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
            owner,
            snapshot,
            saved,
        )
    })
}
pub(super) fn remove(app: &AppHandle, owner: &str, id: &str) -> HostResult<()> {
    assets::with_store(app, |store| {
        store
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .execute(
                "DELETE FROM recording_task WHERE id=?1 AND owner_plugin_id=?2",
                params![id, owner],
            )
            .map_err(io)?;
        Ok(())
    })
}
pub(super) fn remove_owner(app: &AppHandle, owner: &str) {
    let _ = assets::with_store(app, |store| {
        store
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .execute(
                "DELETE FROM recording_task WHERE owner_plugin_id=?1",
                [owner],
            )
            .map_err(io)?;
        Ok(())
    });
}
pub(super) fn history_timestamps(
    app: &AppHandle,
    owner: &str,
) -> std::collections::HashMap<String, i64> {
    assets::with_store(app, |store| {
        let connection = store
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut query = connection
            .prepare("SELECT id,created_at FROM recording_task WHERE owner_plugin_id=?1")
            .map_err(io)?;
        let rows = query
            .query_map([owner], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(io)?;
        let mut map = std::collections::HashMap::new();
        for row in rows {
            let (id, created_at) = row.map_err(io)?;
            map.insert(id, created_at);
        }
        Ok(map)
    })
    .unwrap_or_default()
}
pub(super) fn recover(app: &AppHandle) -> HostResult<Vec<(String, Snapshot, bool)>> {
    assets::with_store(app, |store| {
        let connection = store
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        recover_rows(&connection)
    })
}
fn recover_rows(connection: &Connection) -> HostResult<Vec<(String, Snapshot, bool)>> {
    validate(connection)?;
    connection.execute("UPDATE recording_task SET state='failed',snapshot_json=json_set(snapshot_json,'$.state','failed','$.error',json(?1)) WHERE state IN ('starting','recording','paused','finalizing')",[r#"{"code":"IO_ERROR","message":"上次录制异常中断，未生成完整结果，请重新录制"}"#]).map_err(io)?;
    let mut query = connection
        .prepare(
            "SELECT owner_plugin_id,snapshot_json,saved FROM recording_task ORDER BY created_at,id",
        )
        .map_err(io)?;
    query
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, bool>(2)?,
            ))
        })
        .map_err(io)?
        .map(|row| {
            let (owner, raw, saved) = row.map_err(io)?;
            Ok((owner, serde_json::from_str(&raw).map_err(io)?, saved))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::record::{Encoder, Format};
    struct Directory(std::path::PathBuf);
    impl Directory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(crate::plugins::id("sol-record-test"));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn initial(state: &str) -> Snapshot {
        serde_json::from_value(serde_json::json!({"taskId":crate::plugins::id("record-task"),"state":state,"elapsedMs":100,"byteSize":0,"format":"gif","systemAudio":{"enabled":false},"microphone":{"enabled":false}})).unwrap()
    }
    fn insert(connection: &Connection, snapshot: &Snapshot) {
        connection.execute("INSERT INTO recording_task(id,owner_plugin_id,state,snapshot_json,created_at) VALUES(?1,'org.sol.test',?2,?3,1)", params![snapshot.task_id,snapshot.state,serde_json::to_string(snapshot).unwrap()]).unwrap();
    }
    fn gif(path: &std::path::Path) {
        let mut encoder = Encoder::new(path, Format::Gif, (32, 24), 30, false).unwrap();
        encoder
            .video(
                std::borrow::Cow::Owned(image::RgbaImage::from_pixel(
                    32,
                    24,
                    image::Rgba([255, 0, 0, 255]),
                )),
                0,
                1_000_000,
            )
            .unwrap();
        encoder.finish(path, &|| Ok(())).unwrap();
    }
    fn seed_asset(connection: &Connection, bytes: u64) {
        connection.execute("INSERT INTO asset(id,owner_plugin_id,relative_path,mime_type,byte_size,content_hash,created_at) VALUES('existing','org.sol.test','existing','application/octet-stream',?1,'digest',1)", [bytes as i64]).unwrap();
    }
    #[test]
    fn recording_reserves_capacity_before_start_and_isolates_owners() {
        let directory = Directory::new();
        let store = crate::usage::test_store(&directory.0.join("live.db"));
        let connection = store.connection.lock().unwrap();
        let snapshot = initial("starting");
        seed_asset(&connection, 3 * assets::ASSET_LIMIT + 1);
        assert_eq!(
            insert_row(&connection, "org.sol.test", &snapshot)
                .unwrap_err()
                .code,
            "QUOTA_EXCEEDED"
        );
        assert_eq!(
            connection
                .query_row("SELECT COUNT(*) FROM recording_task", [], |row| row
                    .get::<_, u32>(0))
                .unwrap(),
            0
        );
        connection
            .execute("UPDATE asset SET byte_size=byte_size-1", [])
            .unwrap();
        insert_row(&connection, "org.sol.test", &snapshot).unwrap();
        for state in ["starting", "recording", "paused", "finalizing"] {
            let mut next = snapshot.clone();
            next.state = state.into();
            write(&connection, "org.sol.test", &next, false).unwrap();
            assert_eq!(
                assets::check_quota(&connection, "org.sol.test", 1)
                    .unwrap_err()
                    .code,
                "QUOTA_EXCEEDED"
            );
            assets::check_quota(&connection, "org.sol.other", assets::ASSET_LIMIT).unwrap();
        }
        connection
            .execute(
                "DELETE FROM recording_task WHERE id=?1",
                [&snapshot.task_id],
            )
            .unwrap();
        assets::check_quota(&connection, "org.sol.test", assets::ASSET_LIMIT).unwrap();
    }
    #[test]
    fn concurrent_imports_leave_reserved_capacity_for_the_sealed_result() {
        let directory = Directory::new();
        let store = crate::usage::test_store(&directory.0.join("live.db"));
        let mut snapshot = initial("starting");
        {
            let connection = store.connection.lock().unwrap();
            seed_asset(&connection, 3 * assets::ASSET_LIMIT - 1);
            insert_row(&connection, "org.sol.test", &snapshot).unwrap();
        }
        let root = directory.0.join("assets");
        let source = directory.0.join("byte");
        std::fs::write(&source, [1]).unwrap();
        std::thread::scope(|scope| {
            let import = || {
                assets::import_file(
                    &store,
                    &root,
                    "org.sol.test",
                    &source,
                    "application/octet-stream",
                    None,
                )
            };
            let first = scope.spawn(import);
            let second = scope.spawn(import);
            let results = [first.join().unwrap(), second.join().unwrap()];
            assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
            assert_eq!(
                results.into_iter().find_map(Result::err).unwrap().code,
                "QUOTA_EXCEEDED"
            );
        });
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        let temp = directory.0.join("ready.gif");
        gif(&temp);
        let info = assets::import_file_with(
            &store,
            &root,
            "org.sol.test",
            &temp,
            "image/gif",
            Some((32, 24)),
            |connection, info| {
                snapshot.state = "completed".into();
                snapshot.result_asset_id = Some(info.id.clone());
                snapshot.byte_size = info.byte_size;
                write(connection, "org.sol.test", &snapshot, false)
            },
        )
        .unwrap();
        assert!(root.join(&info.id).exists());
        let connection = store.connection.lock().unwrap();
        validate(&connection).unwrap();
        assets::check_quota(
            &connection,
            "org.sol.test",
            assets::ASSET_LIMIT - info.byte_size,
        )
        .unwrap();
    }
    #[test]
    fn failed_result_commit_retains_reservation_until_interruption_recovery() {
        let directory = Directory::new();
        let path = directory.0.join("live.db");
        let store = crate::usage::test_store(&path);
        let mut snapshot = initial("finalizing");
        {
            let connection = store.connection.lock().unwrap();
            seed_asset(&connection, 3 * assets::ASSET_LIMIT);
            insert_row(&connection, "org.sol.test", &snapshot).unwrap();
        }
        let root = directory.0.join("assets");
        let temp = directory.0.join("ready.gif");
        gif(&temp);
        assert!(
            assets::import_file_with(
                &store,
                &root,
                "org.sol.test",
                &temp,
                "image/gif",
                Some((32, 24)),
                |connection, info| {
                    snapshot.state = "completed".into();
                    snapshot.result_asset_id = Some(info.id.clone());
                    snapshot.byte_size = info.byte_size;
                    write(connection, "org.sol.test", &snapshot, false)?;
                    Err(io("simulated commit failure"))
                }
            )
            .is_err()
        );
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        assert!(temp.exists());
        assert_eq!(
            assets::check_quota(&store.connection.lock().unwrap(), "org.sol.test", 1)
                .unwrap_err()
                .code,
            "QUOTA_EXCEEDED"
        );
        drop(store);
        let store = crate::usage::test_store(&path);
        let connection = store.connection.lock().unwrap();
        assert_eq!(recover_rows(&connection).unwrap()[0].1.state, "failed");
        assets::check_quota(&connection, "org.sol.test", assets::ASSET_LIMIT).unwrap();
    }
    #[test]
    fn sealed_result_survives_collection_reopen_and_uninstall_that_preserves_data() {
        let directory = Directory::new();
        let path = directory.0.join("live.db");
        let store = crate::usage::test_store(&path);
        let mut snapshot = initial("finalizing");
        insert(&store.connection.lock().unwrap(), &snapshot);
        let root = directory.0.join("assets");
        let temp = directory.0.join("ready.gif");
        gif(&temp);
        let info = assets::import_file_with(
            &store,
            &root,
            "org.sol.test",
            &temp,
            "image/gif",
            Some((32, 24)),
            |connection, info| {
                snapshot.state = "completed".into();
                snapshot.result_asset_id = Some(info.id.clone());
                snapshot.byte_size = info.byte_size;
                write(connection, "org.sol.test", &snapshot, false)
            },
        )
        .unwrap();
        validate(&store.connection.lock().unwrap()).unwrap();
        assets::recover(&store, &root).unwrap();
        assert!(root.join(&info.id).exists());
        drop(store);
        let store = crate::usage::test_store(&path);
        let rows = recover_rows(&store.connection.lock().unwrap()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1.state, "completed");
        assert!(!rows[0].2);
        assert_eq!(rows[0].1.result_asset_id.as_deref(), Some(info.id.as_str()));
        store.plugin_remove("org.sol.test", false).unwrap();
        assets::recover(&store, &root).unwrap();
        assert!(root.join(&info.id).exists());
        store.plugin_remove("org.sol.test", true).unwrap();
        assets::recover(&store, &root).unwrap();
        assert!(!root.join(&info.id).exists());
        assert!(
            recover_rows(&store.connection.lock().unwrap())
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn failed_durable_hold_rolls_back_asset_and_keeps_the_unsealed_task() {
        let directory = Directory::new();
        let store = crate::usage::test_store(&directory.0.join("live.db"));
        let snapshot = initial("finalizing");
        insert(&store.connection.lock().unwrap(), &snapshot);
        let root = directory.0.join("assets");
        let temp = directory.0.join("ready.gif");
        gif(&temp);
        assert!(
            assets::import_file_with(
                &store,
                &root,
                "org.sol.test",
                &temp,
                "image/gif",
                Some((32, 24)),
                |_, _| Err(io("simulated hold failure"))
            )
            .is_err()
        );
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        let connection = store.connection.lock().unwrap();
        assert_eq!(
            connection
                .query_row("SELECT COUNT(*) FROM asset", [], |row| row.get::<_, u32>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            connection
                .query_row("SELECT state FROM recording_task", [], |row| row
                    .get::<_, String>(0))
                .unwrap(),
            "finalizing"
        );
        assert_eq!(recover_rows(&connection).unwrap()[0].1.state, "failed");
        assert!(
            recover_rows(&connection).unwrap()[0]
                .1
                .result_asset_id
                .is_none()
        );
        assert!(temp.exists());
    }
    #[test]
    fn interrupted_tasks_and_owned_temps_are_cleaned_without_claiming_a_result() {
        let directory = Directory::new();
        let store = crate::usage::test_store(&directory.0.join("live.db"));
        let snapshot = initial("recording");
        insert(&store.connection.lock().unwrap(), &snapshot);
        let root = directory.0.join("assets");
        std::fs::create_dir(&root).unwrap();
        let owned = root
            .join(crate::plugins::id(".record"))
            .with_extension("mp4");
        let other = root.join(".record-user.mp4");
        std::fs::write(&owned, b"incomplete").unwrap();
        std::fs::write(&other, b"keep").unwrap();
        assets::recover(&store, &root).unwrap();
        assert!(!owned.exists());
        assert!(other.exists());
        let connection = store.connection.lock().unwrap();
        let rows = recover_rows(&connection).unwrap();
        assert_eq!(rows[0].1.state, "failed");
        assert!(rows[0].1.result_asset_id.is_none());
        connection.execute("UPDATE recording_task SET snapshot_json=json_set(snapshot_json,'$.unexpected',true)",[]).unwrap();
        assert_eq!(validate(&connection).unwrap_err().code, "INVALID_ARGUMENT");
    }
}

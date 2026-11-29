use super::{Area, Key, Row, invalid};
use crate::error::{HostError, HostResult};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Mutex, MutexGuard},
};

pub const FILE_NAME: &str = "workspace.sqlite3";

const SCOPES_COLUMN: &str =
    r#"scopes TEXT NOT NULL DEFAULT '["preferences","installations","options","entries"]'"#;

#[derive(Default, Clone)]
pub struct Home {
    pub enabled: bool,
    pub auto: bool,
    pub clipboard_files: bool,
    pub scopes: BTreeSet<Area>,
}

pub struct Tracked {
    pub revision: i64,
    pub cloud: Option<Value>,
    pub base: Option<(i64, String)>,
}

// Separate from sol.db so neither a cloud cursor nor a clipboard cache enters a local backup.
pub struct Checkpoint {
    db: Mutex<Connection>,
    account: i64,
}

fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let mut db = Connection::open(path)?;
    db.execute_batch("PRAGMA busy_timeout=2000; PRAGMA foreign_keys=ON;")?;
    if !db.column_exists(None, "accounts", "scopes")? {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.table_exists(None, "accounts")? && !tx.column_exists(None, "accounts", "scopes")? {
            tx.execute_batch(&format!(
                "ALTER TABLE accounts ADD COLUMN {SCOPES_COLUMN};
                UPDATE accounts SET scopes=json_insert(scopes,'$[#]','clipboard') WHERE clipboard=1;
                ALTER TABLE accounts DROP COLUMN clipboard;
                ALTER TABLE accounts DROP COLUMN display_name;
                DELETE FROM account_cursors WHERE area='profile';
                DELETE FROM account_replica WHERE area='profile';"
            ))?;
        }
        tx.execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS accounts (
                id INTEGER PRIMARY KEY, project TEXT NOT NULL, member TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 0, {SCOPES_COLUMN}, UNIQUE(project,member)
            );
            CREATE TABLE IF NOT EXISTS account_cursors (
                account INTEGER NOT NULL REFERENCES accounts(id), area TEXT NOT NULL,
                revision INTEGER NOT NULL, PRIMARY KEY(account,area)
            );
            CREATE TABLE IF NOT EXISTS account_replica (
                account INTEGER NOT NULL REFERENCES accounts(id),
                area TEXT NOT NULL, entry_key TEXT NOT NULL, revision INTEGER NOT NULL, cloud_json TEXT,
                settled_revision INTEGER, device_stamp TEXT, PRIMARY KEY(account,area,entry_key)
            );",
        ))?;
        if tx.table_exists(None, "home")? {
            // Attribute existing records to their recorded identity, not the first session to open this file.
            tx.execute_batch(
                "INSERT INTO accounts(project,member,enabled)
                    SELECT project,member,enabled FROM home
                    WHERE project IS NOT NULL AND member IS NOT NULL;
                 UPDATE accounts SET scopes=json_insert(scopes,'$[#]','clipboard')
                    WHERE (project,member) IN (SELECT project,member FROM home WHERE clipboard=1);
                 INSERT INTO account_cursors SELECT accounts.id, cursors.*
                    FROM accounts JOIN home USING(project,member) CROSS JOIN cursors WHERE area<>'profile';
                 INSERT INTO account_replica SELECT accounts.id, replica.*
                    FROM accounts JOIN home USING(project,member) CROSS JOIN replica WHERE area<>'profile';
                 DROP TABLE cursors; DROP TABLE replica; DROP TABLE home;",
            )?;
        }
        tx.commit()?;
    }
    if !db.column_exists(None, "accounts", "auto")? {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !tx.column_exists(None, "accounts", "auto")? {
            tx.execute_batch(
                "ALTER TABLE accounts ADD COLUMN auto INTEGER NOT NULL DEFAULT 1;
                ALTER TABLE accounts ADD COLUMN device_id TEXT;",
            )?;
        }
        tx.commit()?;
    }
    if !db.column_exists(None, "accounts", "clipboard_files")? {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !tx.column_exists(None, "accounts", "clipboard_files")? {
            tx.execute_batch(
                "ALTER TABLE accounts ADD COLUMN clipboard_files INTEGER NOT NULL DEFAULT 0",
            )?;
        }
        tx.commit()?;
    }
    Ok(db)
}

impl Checkpoint {
    pub fn open(path: &Path, project: &str, member: &str) -> HostResult<Self> {
        let db = connect(path).map_err(io)?;
        db.execute(
            "INSERT INTO accounts(project,member) VALUES(?1,?2) ON CONFLICT(project,member) DO NOTHING",
            [project, member],
        ).map_err(io)?;
        let account = db
            .query_row(
                "SELECT id FROM accounts WHERE project=?1 AND member=?2",
                [project, member],
                |row| row.get(0),
            )
            .map_err(io)?;
        Ok(Self {
            db: Mutex::new(db),
            account,
        })
    }

    fn connection(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn device_id(&self) -> HostResult<String> {
        let db = self.connection();
        db.execute(
            "UPDATE accounts SET device_id=?2 WHERE id=?1 AND device_id IS NULL",
            params![self.account, uuid::Uuid::new_v4().to_string()],
        )
        .map_err(io)?;
        db.query_row(
            "SELECT device_id FROM accounts WHERE id=?1",
            [self.account],
            |row| row.get(0),
        )
        .map_err(io)
    }

    pub fn home(&self) -> HostResult<Home> {
        let (enabled, auto, scopes, clipboard_files) = self
            .connection()
            .query_row(
                "SELECT enabled,auto,scopes,clipboard_files FROM accounts WHERE id=?1",
                [self.account],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get::<_, String>(2)?,
                        row.get(3)?,
                    ))
                },
            )
            .map_err(io)?;
        Ok(Home {
            enabled,
            auto,
            clipboard_files,
            scopes: serde_json::from_str(&scopes).map_err(invalid)?,
        })
    }

    pub fn save_home(&self, home: &Home) -> HostResult<()> {
        self.connection()
            .execute(
                "UPDATE accounts SET enabled=?2,auto=?3,scopes=?4,clipboard_files=?5 WHERE id=?1",
                params![
                    self.account,
                    home.enabled,
                    home.auto,
                    serde_json::to_string(&home.scopes).map_err(invalid)?,
                    home.clipboard_files
                ],
            )
            .map_err(io)?;
        Ok(())
    }

    pub fn reset_after_restore(path: &Path) -> HostResult<()> {
        // A restored snapshot must not be compared to a newer device baseline.
        let mut connection = connect(path).map_err(io)?;
        let tx = connection.transaction().map_err(io)?;
        tx.execute_batch("DELETE FROM account_cursors; DELETE FROM account_replica; UPDATE accounts SET enabled=0;")
            .map_err(io)?;
        tx.commit().map_err(io)
    }

    pub fn cursor(&self, area: Area) -> HostResult<i64> {
        self.connection()
            .query_row(
                "SELECT revision FROM account_cursors WHERE account=?1 AND area=?2",
                params![self.account, area.name()],
                |row| row.get(0),
            )
            .optional()
            .map(|value| value.unwrap_or(0))
            .map_err(io)
    }

    pub fn ingest(&self, area: Area, previous: i64, rows: &[Row]) -> HostResult<i64> {
        if rows.is_empty() {
            return Ok(previous);
        }
        let mut connection = self.connection();
        let tx = connection.transaction().map_err(io)?;
        let mut cursor = previous;
        for row in rows {
            if row.revision <= cursor || !area.valid_key(&row.key) {
                return Err(invalid("workspace page"));
            }
            cursor = row.revision;
            cache(&tx, self.account, area, row)?;
        }
        tx.execute("INSERT INTO account_cursors VALUES(?1,?2,?3) ON CONFLICT(account,area) DO UPDATE SET revision=excluded.revision",
            params![self.account, area.name(), cursor]).map_err(io)?;
        tx.commit().map_err(io)?;
        Ok(cursor)
    }

    pub fn rows(&self, area: Area) -> HostResult<BTreeMap<Key, Tracked>> {
        let connection = self.connection();
        let mut statement = connection.prepare("SELECT entry_key,revision,cloud_json,settled_revision,device_stamp FROM account_replica WHERE account=?1 AND area=?2").map_err(io)?;
        let records = statement
            .query_map(params![self.account, area.name()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })
            .map_err(io)?;
        records
            .map(|record| {
                let (key, revision, body, settled, stamp) = record.map_err(io)?;
                Ok((
                    serde_json::from_str(&key).map_err(invalid)?,
                    Tracked {
                        revision,
                        cloud: body
                            .as_deref()
                            .map(serde_json::from_str)
                            .transpose()
                            .map_err(invalid)?,
                        base: settled.zip(stamp),
                    },
                ))
            })
            .collect()
    }

    pub fn settle(&self, area: Area, key: &Key, revision: i64, stamp: &str) -> HostResult<()> {
        settle(&self.connection(), self.account, area, key, revision, stamp)
    }

    pub fn acknowledge(&self, area: Area, rows: &[(Row, String)]) -> HostResult<()> {
        let mut connection = self.connection();
        let tx = connection.transaction().map_err(io)?;
        for (row, stamp) in rows {
            cache(&tx, self.account, area, row)?;
            settle(&tx, self.account, area, &row.key, row.revision, stamp)?;
        }
        tx.commit().map_err(io)
    }
}

fn cache(connection: &Connection, account: i64, area: Area, row: &Row) -> HostResult<()> {
    connection.execute("INSERT INTO account_replica(account,area,entry_key,revision,cloud_json) VALUES(?1,?2,?3,?4,?5)
        ON CONFLICT(account,area,entry_key) DO UPDATE SET revision=excluded.revision, cloud_json=excluded.cloud_json
        WHERE excluded.revision > account_replica.revision", params![account, area.name(), serde_json::to_string(&row.key).map_err(invalid)?,
        row.revision, row.body.as_ref().map(Value::to_string)]).map_err(io)?;
    Ok(())
}

fn settle(
    connection: &Connection,
    account: i64,
    area: Area,
    key: &Key,
    revision: i64,
    stamp: &str,
) -> HostResult<()> {
    connection.execute("UPDATE account_replica SET settled_revision=?4, device_stamp=?5 WHERE account=?1 AND area=?2 AND entry_key=?3 AND revision=?4",
        params![account, area.name(), serde_json::to_string(key).map_err(invalid)?, revision, stamp]).map_err(io)?;
    Ok(())
}

fn io(_: rusqlite::Error) -> HostError {
    HostError::new(
        "WORKSPACE_DISK",
        "无法访问本机同步记录，未跳过任何未确认的变更",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn default_scopes() -> BTreeSet<Area> {
        BTreeSet::from([
            Area::Preferences,
            Area::Installations,
            Area::Options,
            Area::Entries,
        ])
    }

    #[test]
    fn accounts_and_projects_do_not_share_consent_cursors_or_baselines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let area = Area::Preferences;
        let key = vec!["theme".into()];
        let row = |revision, value| Row {
            key: key.clone(),
            revision,
            body: Some(json!(value)),
        };
        let first = Checkpoint::open(&path, "project", "first").unwrap();
        let device = uuid::Uuid::parse_str(&first.device_id().unwrap()).unwrap();
        first
            .save_home(&Home {
                enabled: true,
                auto: false,
                clipboard_files: true,
                scopes: BTreeSet::from([Area::Clipboard]),
            })
            .unwrap();
        first.ingest(area, 0, &[row(4, "dark")]).unwrap();
        first.settle(area, &key, 4, "first stamp").unwrap();

        for (project, member) in [("project", "second"), ("other", "first")] {
            let db = Checkpoint::open(&path, project, member).unwrap();
            let home = db.home().unwrap();
            assert!(!home.enabled && home.auto);
            assert_ne!(db.device_id().unwrap(), device.to_string());
            assert_eq!(home.scopes, default_scopes());
            assert_eq!(db.cursor(area).unwrap(), 0);
            assert!(db.rows(area).unwrap().is_empty());
            db.save_home(&Home::default()).unwrap();
            db.acknowledge(area, &[(row(4, "light"), "other stamp".into())])
                .unwrap();
            db.ingest(area, 0, &[row(5, "system")]).unwrap();
        }
        let first = Checkpoint::open(&path, "project", "first").unwrap();
        let home = first.home().unwrap();
        assert!(home.enabled && !home.auto);
        assert_eq!(first.device_id().unwrap(), device.to_string());
        assert_eq!(home.scopes, BTreeSet::from([Area::Clipboard]));
        assert_eq!(first.cursor(area).unwrap(), 4);
        let rows = first.rows(area).unwrap();
        assert_eq!(rows[&key].cloud, Some(json!("dark")));
        assert_eq!(rows[&key].base, Some((4, "first stamp".into())));
    }

    #[test]
    fn a_receipt_does_not_skip_earlier_remote_changes_or_regress_on_replay() {
        let db = Checkpoint::open(Path::new(":memory:"), "project", "member").unwrap();
        let row = |name: &str, revision, value: &str| Row {
            key: vec![name.into()],
            revision,
            body: Some(json!(value)),
        };
        let area = Area::Preferences;
        db.acknowledge(area, &[(row("theme", 12, "dark"), "hash".into())])
            .unwrap();
        assert_eq!(db.cursor(area).unwrap(), 0);
        db.ingest(
            area,
            0,
            &[row("theme", 9, "light"), row("language", 10, "en-US")],
        )
        .unwrap();
        assert_eq!(db.cursor(area).unwrap(), 10);
        let cached = db.rows(area).unwrap();
        assert_eq!(cached[&vec!["theme".into()]].revision, 12);
        assert_eq!(
            cached[&vec!["theme".into()]].base,
            Some((12, "hash".into()))
        );
        assert!(cached.contains_key(&vec!["language".into()]));
    }

    #[test]
    fn existing_checkpoint_is_only_imported_for_its_recorded_account() {
        let area = Area::Preferences;
        for previous in [Some("first"), None] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(FILE_NAME);
            let old = Connection::open(&path).unwrap();
            old.execute_batch(r#"CREATE TABLE home(singleton,member,project,enabled,clipboard,display_name);
                CREATE TABLE cursors(area,revision);
                CREATE TABLE replica(area,entry_key,revision,cloud_json,settled_revision,device_stamp);
                INSERT INTO cursors VALUES('preferences',11);
                INSERT INTO replica VALUES('preferences','["theme"]',11,'"dark"',9,'previous');"#).unwrap();
            old.execute(
                "INSERT INTO home VALUES(1,?1,?2,1,1,'First')",
                params![previous, previous.map(|_| "project")],
            )
            .unwrap();
            drop(old);

            let current = Checkpoint::open(&path, "project", "second").unwrap();
            let home = current.home().unwrap();
            assert!(!home.enabled);
            assert_eq!(home.scopes, default_scopes());
            assert_eq!(current.cursor(area).unwrap(), 0);
            assert!(current.rows(area).unwrap().is_empty());
            let first = Checkpoint::open(&path, "project", "first").unwrap();
            let home = first.home().unwrap();
            let rows = first.rows(area).unwrap();
            if previous.is_some() {
                assert!(home.enabled && home.scopes.contains(&Area::Clipboard));
                assert_eq!(first.cursor(area).unwrap(), 11);
                let theme = &rows[&vec!["theme".into()]];
                assert_eq!(theme.cloud, Some(json!("dark")));
                assert_eq!(theme.base, Some((9, "previous".into())));
            } else {
                assert!(!home.enabled);
                assert_eq!(home.scopes, default_scopes());
                assert_eq!(first.cursor(area).unwrap(), 0);
                assert!(rows.is_empty());
            }
        }
    }

    #[test]
    fn upgrading_accounts_preserves_consent_and_removes_only_profile_records() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let old = Connection::open(&path).unwrap();
        old.execute_batch("CREATE TABLE accounts(id INTEGER PRIMARY KEY, project TEXT, member TEXT, enabled INTEGER, clipboard INTEGER, display_name TEXT, UNIQUE(project,member));
            INSERT INTO accounts VALUES(1,'project','a',1,1,'Name'),(2,'project','b',0,0,NULL);
            CREATE TABLE account_cursors(account,area,revision,PRIMARY KEY(account,area));
            INSERT INTO account_cursors VALUES(1,'profile',7),(1,'preferences',9);
            CREATE TABLE account_replica(account,area,entry_key,revision,cloud_json,settled_revision,device_stamp,PRIMARY KEY(account,area,entry_key));
            INSERT INTO account_replica VALUES(1,'profile','name',7,'old',7,'stamp');").unwrap();
        drop(old);
        let a = Checkpoint::open(&path, "project", "a").unwrap();
        let mut expected = default_scopes();
        expected.insert(Area::Clipboard);
        assert_eq!(a.home().unwrap().scopes, expected);
        assert!(a.home().unwrap().enabled);
        assert_eq!(a.cursor(Area::Preferences).unwrap(), 9);
        let b = Checkpoint::open(&path, "project", "b").unwrap();
        assert!(!b.home().unwrap().enabled);
        assert_eq!(b.home().unwrap().scopes, default_scopes());
        let db = a.connection();
        assert!(!db.column_exists(None, "accounts", "display_name").unwrap());
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM account_replica WHERE area='profile'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
    }

    #[test]
    fn completed_restore_pauses_every_account_and_discards_all_baselines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let area = Area::Preferences;
        let row = Row {
            key: vec!["theme".into()],
            revision: 3,
            body: Some(json!("dark")),
        };
        for name in ["first", "second"] {
            let db = Checkpoint::open(&path, "project", name).unwrap();
            db.save_home(&Home {
                enabled: true,
                auto: true,
                clipboard_files: false,
                scopes: if name == "first" {
                    BTreeSet::from([Area::Clipboard])
                } else {
                    default_scopes()
                },
            })
            .unwrap();
            db.ingest(area, 0, std::slice::from_ref(&row)).unwrap();
        }
        Checkpoint::reset_after_restore(&path).unwrap();
        for name in ["first", "second"] {
            let db = Checkpoint::open(&path, "project", name).unwrap();
            let home = db.home().unwrap();
            assert!(!home.enabled);
            assert_eq!(home.scopes.contains(&Area::Clipboard), name == "first");
            assert_eq!(db.cursor(area).unwrap(), 0);
            assert!(db.rows(area).unwrap().is_empty());
        }
    }
}

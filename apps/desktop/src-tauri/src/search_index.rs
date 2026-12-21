use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::error::{HostError, HostResult};

fn db_error(error: impl std::fmt::Display) -> HostError {
    HostError::with_detail("index_io", "搜索索引读写失败", error.to_string())
}

/// SQLite owns the index. Only scan buffers and the current query's candidates are materialized.
pub struct IndexStore {
    connection: Mutex<Connection>,
    kind: String,
}

impl Default for IndexStore {
    fn default() -> Self {
        Self::from_connection(
            Connection::open_in_memory().expect("in-memory index"),
            "index",
        )
        .expect("initialize in-memory index")
    }
}

impl IndexStore {
    pub fn open(path: &Path, kind: &str) -> HostResult<Self> {
        Self::from_connection(Connection::open(path).map_err(db_error)?, kind)
    }

    fn from_connection(connection: Connection, kind: &str) -> HostResult<Self> {
        connection
            .busy_timeout(std::time::Duration::from_secs(2))
            .map_err(db_error)?;
        connection.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA temp_store=MEMORY;
             PRAGMA cache_size=-4000;
             CREATE TABLE IF NOT EXISTS search_entries (
                 kind TEXT NOT NULL, position INTEGER NOT NULL, id TEXT NOT NULL,
                 name TEXT NOT NULL, target TEXT NOT NULL, search_path TEXT NOT NULL, unicode INTEGER NOT NULL,
                 payload TEXT NOT NULL, PRIMARY KEY(kind, position));
             CREATE INDEX IF NOT EXISTS search_entry_id ON search_entries(kind, id);
             CREATE INDEX IF NOT EXISTS search_entry_target ON search_entries(kind, target);
             CREATE TABLE IF NOT EXISTS search_metadata (kind TEXT PRIMARY KEY, payload TEXT NOT NULL);"
        ).map_err(db_error)?;
        Ok(Self {
            connection: Mutex::new(connection),
            kind: kind.into(),
        })
    }

    pub fn metadata(&self) -> HostResult<Option<Value>> {
        let connection = self.connection.lock().unwrap_or_else(|e| e.into_inner());
        let raw: Option<String> = connection
            .query_row(
                "SELECT payload FROM search_metadata WHERE kind=?1",
                [&self.kind],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_error)?;
        raw.map(|raw| serde_json::from_str(&raw).map_err(db_error))
            .transpose()
    }

    pub fn len(&self) -> usize {
        self.connection
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .query_row(
                "SELECT count(*) FROM search_entries WHERE kind=?1",
                [&self.kind],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0) as usize
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Replace rows and metadata together; an interrupted scan keeps the previous generation.
    pub fn replace<T: Serialize>(&self, entries: &[T], metadata: &Value) -> HostResult<bool> {
        let mut payloads = Vec::with_capacity(entries.len());
        for entry in entries {
            payloads.push(serde_json::to_string(entry).map_err(db_error)?);
        }

        let mut connection = self.connection.lock().unwrap_or_else(|e| e.into_inner());
        // Reserve the writer before reading; a deferred WAL snapshot cannot upgrade
        // while the application and file scanners are writing through separate connections.
        let tx = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_error)?;
        let mut changed = false;
        {
            let mut previous = tx
                .prepare_cached(
                    "SELECT payload FROM search_entries WHERE kind=?1 ORDER BY position",
                )
                .map_err(db_error)?;
            let mut rows = previous.query([&self.kind]).map_err(db_error)?;
            for payload in &payloads {
                let existing = rows
                    .next()
                    .map_err(db_error)?
                    .map(|row| row.get::<_, String>(0))
                    .transpose()
                    .map_err(db_error)?;
                if existing.as_deref() != Some(payload.as_str()) {
                    changed = true;
                    break;
                }
            }
            if !changed {
                changed = rows.next().map_err(db_error)?.is_some();
            }
        }
        if changed {
            tx.execute("DELETE FROM search_entries WHERE kind=?1", [&self.kind])
                .map_err(db_error)?;
            let mut insert = tx
                .prepare_cached("INSERT INTO search_entries VALUES (?1,?2,?3,?4,?5,?6,?7,?8)")
                .map_err(db_error)?;
            for (position, (entry, payload)) in entries.iter().zip(payloads.iter()).enumerate() {
                let value = serde_json::to_value(entry).map_err(db_error)?;
                let name = value["name"].as_str().unwrap_or_default();
                let target = value["target"]
                    .as_str()
                    .or_else(|| value["path"].as_str())
                    .unwrap_or_default();
                let id = value["id"].as_str().unwrap_or(target);
                insert
                    .execute(params![
                        self.kind,
                        position as i64,
                        id,
                        name.to_lowercase(),
                        target.to_lowercase(),
                        target
                            .split([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
                            .filter(|part| !part.is_empty())
                            .collect::<Vec<_>>()
                            .join(" ")
                            .to_lowercase(),
                        !name.is_ascii() || !target.is_ascii(),
                        payload
                    ])
                    .map_err(db_error)?;
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO search_metadata VALUES (?1,?2)",
            params![self.kind, metadata.to_string()],
        )
        .map_err(db_error)?;
        tx.commit().map_err(db_error)?;
        Ok(changed)
    }

    #[cfg(test)]
    pub fn all<T: DeserializeOwned>(&self) -> HostResult<Vec<T>> {
        self.select(
            "SELECT payload FROM search_entries WHERE kind=?1 ORDER BY position",
            params![self.kind],
        )
    }

    pub fn contains_target(&self, target: &str) -> HostResult<bool> {
        let connection = self.connection.lock().unwrap_or_else(|e| e.into_inner());
        connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM search_entries WHERE kind=?1 AND target=?2)",
                params![self.kind, target.to_lowercase()],
                |row| row.get(0),
            )
            .map_err(db_error)
    }

    pub fn get<T: DeserializeOwned>(&self, id: &str) -> HostResult<Option<T>> {
        Ok(self
            .select(
                "SELECT payload FROM search_entries WHERE kind=?1 AND id=?2 LIMIT 1",
                params![self.kind, id],
            )?
            .pop())
    }

    pub fn candidates<T: DeserializeOwned>(
        &self,
        text: &str,
        compact: &str,
        targets: &[String],
    ) -> HostResult<Vec<T>> {
        // LIKE subsequences are a superset of exact/compact/fuzzy matching. Non-ASCII
        // rows are retained for ASCII queries so JS normalization & pinyin matching work,
        // while capped to avoid full-table JSON deserialization on huge file indexes.
        const MAX_CANDIDATES: i64 = 2000;
        let escaped = |value: &str| {
            value
                .replace('!', "!!")
                .replace('%', "!%")
                .replace('_', "!_")
        };
        let pattern = if compact.is_empty() {
            "%".into()
        } else {
            format!(
                "%{}%",
                compact
                    .chars()
                    .map(|c| escaped(&c.to_string()))
                    .collect::<Vec<_>>()
                    .join("%")
            )
        };
        let include_unicode_for_ascii = text.is_ascii();
        self.select(
            "SELECT payload FROM search_entries WHERE kind=?1 AND (
                (?2 != '' AND ((?6 = 1 AND unicode=1) OR name LIKE ?3 ESCAPE '!' OR search_path LIKE ?4 ESCAPE '!'))
                OR target IN (SELECT value FROM json_each(?5))
                OR (?2 = '' AND position < 10))
             ORDER BY (target IN (SELECT value FROM json_each(?5))) DESC, position
             LIMIT ?7",
            params![
                self.kind,
                text,
                pattern,
                format!("%{}%", escaped(text)),
                serde_json::to_string(targets).map_err(db_error)?,
                i64::from(include_unicode_for_ascii),
                MAX_CANDIDATES
            ],
        )
    }

    fn select<T: DeserializeOwned>(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> HostResult<Vec<T>> {
        let connection = self.connection.lock().unwrap_or_else(|e| e.into_inner());
        let mut statement = connection.prepare_cached(sql).map_err(db_error)?;
        let rows = statement
            .query_map(params, |row| row.get::<_, String>(0))
            .map_err(db_error)?;
        rows.map(|row| serde_json::from_str(&row.map_err(db_error)?).map_err(db_error))
            .collect()
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchCandidates {
    apps: Vec<crate::apps::AppEntry>,
    files: Vec<crate::files::FileSearchHit>,
}

#[tauri::command]
pub async fn search_candidates(
    app: tauri::AppHandle,
    text: String,
    compact: String,
    targets: Vec<String>,
) -> HostResult<SearchCandidates> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<crate::state::AppState>();
        let apps = state
            .apps
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .apps
            .candidates(&text, &compact, &targets)?;
        let settings = state.settings.lock().unwrap_or_else(|e| e.into_inner());
        let files = if settings.value.file_search_enabled {
            let index = state.files.read().unwrap_or_else(|e| e.into_inner());
            // A changed scope must never expose rows from the previous scan.
            if index.roots
                == crate::files::resolve_roots(&settings.value.file_search_directories)
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
            {
                index.entries.candidates(&text, &compact, &[])?
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        Ok(SearchCandidates { apps, files })
    })
    .await
    .map_err(db_error)?
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn search_command_is_granted_to_both_host_windows() {
        let manifest: Value =
            serde_json::from_str(include_str!("../gen/schemas/acl-manifests.json")).unwrap();
        assert_eq!(
            manifest["__app-acl__"]["permissions"]["allow-search-candidates"]["commands"]["allow"],
            json!(["search_candidates"]),
            "the search command must be declared in build.rs"
        );
        let capability: Value =
            serde_json::from_str(include_str!("../capabilities/host.json")).unwrap();
        assert!(
            capability["permissions"]
                .as_array()
                .unwrap()
                .contains(&json!("allow-search-candidates"))
        );
        for label in ["main", "settings"] {
            assert!(
                capability["webviews"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(label))
            );
        }
        // 窗口级授权会同时放行宿主窗口内的第三方插件子 WebView。
        assert!(capability.get("windows").is_none());
        assert_eq!(capability["webviews"], json!(["main", "settings"]));
    }

    fn entry(id: &str, name: &str, target: &str) -> Value {
        json!({"id": id, "name": name, "target": target})
    }

    #[test]
    fn candidates_keep_fuzzy_pinyin_unicode_and_path_matches_without_a_limit() {
        let store = IndexStore::default();
        let mut entries: Vec<_> = (0..120)
            .map(|i| entry(&i.to_string(), "Visual Studio Code", "C:/code.exe"))
            .collect();
        entries.extend([
            entry("han", "微信", "C:/wechat.exe"),
            entry("accent", "Café", "C:/cafe.exe"),
            entry("width", "Ｃｏｄｅ", "C:/wide.exe"),
            entry("path", "Other", "C:/Visual\t Studio/tool.exe"),
            entry("unrelated", "Calculator", "C:/calc.exe"),
        ]);
        store.replace(&entries, &json!({})).unwrap();
        let hits = store.candidates::<Value>("vsc", "vsc", &[]).unwrap();
        assert_eq!(hits.len(), 123); // 120 fuzzy names + three conservative Unicode candidates
        for query in ["weixin", "wx", "cafe", "code"] {
            let hits = store.candidates::<Value>(query, query, &[]).unwrap();
            assert!(hits.iter().any(|hit| hit["id"] == "han"));
            assert!(hits.iter().any(|hit| hit["id"] == "accent"));
            assert!(hits.iter().any(|hit| hit["id"] == "width"));
        }
        let hits = store
            .candidates::<Value>("visual studio/tool", "visualstudiotool", &[])
            .unwrap();
        assert!(hits.iter().any(|hit| hit["id"] == "path"));
        assert!(!hits.iter().any(|hit| hit["id"] == "unrelated"));
    }

    #[test]
    fn wildcard_characters_are_literal_and_empty_queries_resolve_recent_targets() {
        let store = IndexStore::default();
        let mut entries: Vec<_> = (0..15)
            .map(|i| entry(&i.to_string(), "Plain", &format!("C:/{i}.exe")))
            .collect();
        entries.push(entry("literal", "100%! Done", "C:/percent.exe"));
        store.replace(&entries, &json!({})).unwrap();
        let hits = store.candidates::<Value>("%!", "%!", &[]).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["id"], "literal");
        let hits = store
            .candidates::<Value>("", "", &["c:/14.exe".into()])
            .unwrap();
        assert_eq!(hits.len(), 11);
        assert!(hits.iter().any(|hit| hit["id"] == "14"));
        assert!(store.contains_target("C:/14.EXE").unwrap());
        assert_eq!(
            store.get::<Value>("14").unwrap().unwrap()["target"],
            "C:/14.exe"
        );
    }

    #[test]
    fn failed_replacements_roll_back_rows_and_metadata() {
        let store = IndexStore::default();
        let old = [entry("old", "Old", "old.exe")];
        assert!(store.replace(&old, &json!({"revision": 1})).unwrap());
        assert!(!store.replace(&old, &json!({"revision": 1})).unwrap());
        store
            .connection
            .lock()
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER reject_new BEFORE INSERT ON search_entries WHEN NEW.id='new'
             BEGIN SELECT RAISE(ABORT, 'simulated write failure'); END;",
            )
            .unwrap();
        assert!(
            store
                .replace(&[entry("new", "New", "new.exe")], &json!({"revision": 2}))
                .is_err()
        );
        assert_eq!(store.all::<Value>().unwrap(), old);
        assert_eq!(store.metadata().unwrap().unwrap()["revision"], 1);
    }

    #[test]
    fn reopening_recovers_rows_and_metadata_and_isolates_sources() {
        let path = std::env::temp_dir().join(format!(
            "sol-search-index-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        {
            let apps = IndexStore::open(&path, "apps").unwrap();
            let files = IndexStore::open(&path, "files").unwrap();
            apps.replace(&[entry("app", "App", "app.exe")], &json!({"scannedAt": 42}))
                .unwrap();
            files
                .replace(
                    &[entry("file", "File", "file.txt")],
                    &json!({"roots": ["C:/docs"]}),
                )
                .unwrap();
            assert_eq!(apps.len(), 1);
            assert_eq!(files.len(), 1);
        }
        {
            let apps = IndexStore::open(&path, "apps").unwrap();
            let files = IndexStore::open(&path, "files").unwrap();
            assert_eq!(
                apps.get::<Value>("app").unwrap().unwrap()["target"],
                "app.exe"
            );
            assert_eq!(apps.metadata().unwrap().unwrap()["scannedAt"], 42);
            assert_eq!(
                files.metadata().unwrap().unwrap()["roots"],
                json!(["C:/docs"])
            );
            files.replace::<Value>(&[], &json!({})).unwrap();
            assert!(files.is_empty());
            assert_eq!(apps.len(), 1);
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn concurrent_replacements_wait_for_the_active_writer() {
        let path = std::env::temp_dir().join(format!(
            "sol-search-concurrent-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let apps = IndexStore::open(&path, "apps").unwrap();
        let files = IndexStore::open(&path, "files").unwrap();
        let mut connection = files.connection.lock().unwrap();
        let tx = connection.transaction().unwrap();
        tx.execute("INSERT INTO search_metadata VALUES ('files', '{}')", [])
            .unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let result = apps.replace(&[entry("app", "App", "app.exe")], &json!({"scannedAt": 42}));
            sender.send(result).unwrap();
        });
        let early = receiver.recv_timeout(std::time::Duration::from_millis(200));
        tx.commit().unwrap();
        let result = early.unwrap_or_else(|_| {
            receiver
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap()
        });
        worker.join().unwrap();
        drop(connection);
        drop(files);
        std::fs::remove_file(path).unwrap();
        assert!(result.is_ok(), "concurrent indexing failed: {result:?}");
    }
}

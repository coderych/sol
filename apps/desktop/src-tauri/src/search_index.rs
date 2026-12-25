use std::path::Path;
use std::sync::Mutex;

use rusqlite::{
    Connection, OptionalExtension, TransactionBehavior, params, types::Value as SqlValue,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::error::{HostError, HostResult};

fn db_error(error: impl std::fmt::Display) -> HostError {
    HostError::with_detail("index_io", "搜索索引读写失败", error.to_string())
}

fn collapse_ws_lower(input: &str) -> String {
    input
        .split([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn escape_like(value: &str) -> String {
    value
        .replace('!', "!!")
        .replace('%', "!%")
        .replace('_', "!_")
}

fn subsequence_pattern(value: &str) -> String {
    if value.is_empty() {
        "%".into()
    } else {
        format!(
            "%{}%",
            value
                .chars()
                .map(|c| escape_like(&c.to_string()))
                .collect::<Vec<_>>()
                .join("%")
        )
    }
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
        connection
            .execute_batch(
                "PRAGMA journal_mode=WAL;
                 PRAGMA synchronous=NORMAL;
                 PRAGMA temp_store=MEMORY;
                 PRAGMA cache_size=-4000;",
            )
            .map_err(db_error)?;

        // 缓存索引表结构变更时直接清理重建，不维护旧表迁移分支。
        let columns: Vec<String> = {
            let mut stmt = connection
                .prepare("PRAGMA table_info(search_entries)")
                .map_err(db_error)?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(1))
                .map_err(db_error)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(db_error)?
        };
        if !columns.is_empty()
            && (!columns.iter().any(|c| c == "keywords")
                || !columns.iter().any(|c| c == "name_unicode"))
        {
            connection
                .execute_batch(
                    "DROP TABLE IF EXISTS search_entries;
                     DROP TABLE IF EXISTS search_metadata;",
                )
                .map_err(db_error)?;
        }

        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS search_entries (
                     kind TEXT NOT NULL, position INTEGER NOT NULL, id TEXT NOT NULL,
                     name TEXT NOT NULL, keywords TEXT NOT NULL, target TEXT NOT NULL,
                     search_path TEXT NOT NULL, name_unicode INTEGER NOT NULL,
                     payload TEXT NOT NULL, PRIMARY KEY(kind, position));
                 CREATE INDEX IF NOT EXISTS search_entry_id ON search_entries(kind, id);
                 CREATE INDEX IF NOT EXISTS search_entry_target ON search_entries(kind, target);
                 CREATE TABLE IF NOT EXISTS search_metadata (kind TEXT PRIMARY KEY, payload TEXT NOT NULL);",
            )
            .map_err(db_error)?;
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
                .prepare_cached("INSERT INTO search_entries VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)")
                .map_err(db_error)?;
            for (position, (entry, payload)) in entries.iter().zip(payloads.iter()).enumerate() {
                let value = serde_json::to_value(entry).map_err(db_error)?;
                let name = value["name"].as_str().unwrap_or_default();
                let target = value["target"]
                    .as_str()
                    .or_else(|| value["path"].as_str())
                    .unwrap_or_default();
                let id = value["id"].as_str().unwrap_or(target);
                let keywords = value["keywords"]
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(collapse_ws_lower)
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                let normalized_name = collapse_ws_lower(name);
                // 仅按名称/关键词判断非 ASCII，避免中文父目录把所有英文文件都标成 unicode 候选。
                let name_unicode = !name.is_ascii() || !keywords.is_ascii();
                insert
                    .execute(params![
                        self.kind,
                        position as i64,
                        id,
                        normalized_name,
                        keywords,
                        target.to_lowercase(),
                        collapse_ws_lower(target),
                        name_unicode,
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
        // 精确/前缀/子串/子序列/路径命中始终排在宽泛 name_unicode 兜底之前，
        // 防止大量中文文件在 LIMIT 2000 处挤掉高相关度条目。
        const MAX_CANDIDATES: i64 = 2000;
        let targets_json = serde_json::to_string(targets).map_err(db_error)?;
        let text_norm = collapse_ws_lower(text);
        if text_norm.is_empty() {
            return self.select(
                "SELECT payload FROM search_entries WHERE kind=?1 AND (
                    target IN (SELECT value FROM json_each(?2))
                    OR position < 10)
                 ORDER BY (target IN (SELECT value FROM json_each(?2))) DESC, position
                 LIMIT ?3",
                params![self.kind, targets_json, MAX_CANDIDATES],
            );
        }

        let compact_norm = if compact.is_empty() {
            text_norm.clone()
        } else {
            compact.to_lowercase()
        };
        let escaped_text = escape_like(&text_norm);
        let prefix_pat = format!("{escaped_text}%");
        let kw_prefix_pat = format!("%\n{escaped_text}%");
        let substr_pat = format!("%{escaped_text}%");
        let compact_subseq = subsequence_pattern(&compact_norm);
        let is_ascii = text_norm.is_ascii();
        let non_ascii_chars: String = text_norm.chars().filter(|c| !c.is_ascii()).collect();
        let tokens: Vec<&str> = text_norm.split_whitespace().take(6).collect();

        let mut sql = String::from(
            "SELECT payload FROM search_entries WHERE kind = ? AND (\
                name LIKE ? ESCAPE '!' OR keywords LIKE ? ESCAPE '!' OR search_path LIKE ? ESCAPE '!'",
        );
        let mut bound: Vec<SqlValue> = vec![
            SqlValue::Text(self.kind.clone()),
            SqlValue::Text(compact_subseq.clone()),
            SqlValue::Text(compact_subseq.clone()),
            SqlValue::Text(substr_pat.clone()),
        ];

        if is_ascii {
            sql.push_str(" OR name_unicode = 1");
        } else if !non_ascii_chars.is_empty() {
            // 中拼/中英混输（如 wx开发、微信kfz、微信cafe）保留含相同非 ASCII 字符的条目交由前端精细匹配。
            let non_ascii_subseq = subsequence_pattern(&non_ascii_chars);
            sql.push_str(
                " OR (name_unicode = 1 AND (name LIKE ? ESCAPE '!' OR keywords LIKE ? ESCAPE '!'))",
            );
            bound.push(SqlValue::Text(non_ascii_subseq.clone()));
            bound.push(SqlValue::Text(non_ascii_subseq));
        }

        if tokens.len() >= 2 {
            sql.push_str(" OR (");
            for (index, token) in tokens.iter().enumerate() {
                if index > 0 {
                    sql.push_str(" AND ");
                }
                let token_subseq = subsequence_pattern(token);
                if token.is_ascii() {
                    sql.push_str(
                        "(name LIKE ? ESCAPE '!' OR keywords LIKE ? ESCAPE '!' OR name_unicode = 1)",
                    );
                } else {
                    sql.push_str("(name LIKE ? ESCAPE '!' OR keywords LIKE ? ESCAPE '!')");
                }
                bound.push(SqlValue::Text(token_subseq.clone()));
                bound.push(SqlValue::Text(token_subseq));
            }
            sql.push(')');
        }

        sql.push_str(" OR target IN (SELECT value FROM json_each(?)))");
        bound.push(SqlValue::Text(targets_json.clone()));

        sql.push_str(
            " ORDER BY CASE \
                WHEN name = ? THEN 0 \
                WHEN name LIKE ? ESCAPE '!' OR keywords LIKE ? ESCAPE '!' OR keywords LIKE ? ESCAPE '!' THEN 1 \
                WHEN name LIKE ? ESCAPE '!' OR keywords LIKE ? ESCAPE '!' THEN 2 \
                WHEN name LIKE ? ESCAPE '!' OR keywords LIKE ? ESCAPE '!' THEN 3 \
                WHEN search_path LIKE ? ESCAPE '!' THEN 4 \
                ELSE 5 \
              END, \
              (target IN (SELECT value FROM json_each(?))) DESC, \
              position \
              LIMIT ?",
        );
        bound.extend([
            SqlValue::Text(text_norm),
            SqlValue::Text(prefix_pat.clone()),
            SqlValue::Text(prefix_pat),
            SqlValue::Text(kw_prefix_pat),
            SqlValue::Text(substr_pat.clone()),
            SqlValue::Text(substr_pat.clone()),
            SqlValue::Text(compact_subseq.clone()),
            SqlValue::Text(compact_subseq),
            SqlValue::Text(substr_pat),
            SqlValue::Text(targets_json),
            SqlValue::Integer(MAX_CANDIDATES),
        ]);

        self.select(&sql, rusqlite::params_from_iter(bound))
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
    fn unicode_parent_dirs_and_many_unicode_names_never_evict_exact_matches() {
        let store = IndexStore::default();
        let mut entries: Vec<_> = (0..2200)
            .map(|i| {
                entry(
                    &format!("zh-{i}"),
                    &format!("文档-{i:04}.txt"),
                    &format!("/Users/测试/文档/文档-{i:04}.txt"),
                )
            })
            .collect();
        entries.push(entry("readme", "README.md", "/Users/测试/文档/README.md"));
        store.replace(&entries, &json!({})).unwrap();
        let hits = store.candidates::<Value>("readme", "readme", &[]).unwrap();
        assert!(hits.iter().any(|hit| hit["id"] == "readme"));
    }

    #[test]
    fn candidates_match_keywords_mixed_pinyin_and_reordered_multi_terms() {
        let store = IndexStore::default();
        let entries = vec![
            json!({
                "id": "devtools",
                "name": "微信开发者工具",
                "keywords": ["wechatwebdevtools", "Wechat Devtools"],
                "target": "/Applications/wechatwebdevtools.app"
            }),
            json!({
                "id": "vscode",
                "name": "Visual Studio Code",
                "keywords": [],
                "target": "/Applications/Visual Studio Code.app"
            }),
        ];
        store.replace(&entries, &json!({})).unwrap();
        for (text, compact, expected) in [
            ("wechatwebdevtools", "wechatwebdevtools", "devtools"),
            ("wx开发", "wx开发", "devtools"),
            ("微信kfz", "微信kfz", "devtools"),
            ("工具 微信", "工具微信", "devtools"),
            ("code studio", "codestudio", "vscode"),
        ] {
            let hits = store.candidates::<Value>(text, compact, &[]).unwrap();
            assert!(
                hits.iter().any(|hit| hit["id"] == expected),
                "query {text:?} should return {expected}"
            );
        }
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
    fn legacy_schema_cache_is_rebuilt_cleanly() {
        let path = std::env::temp_dir().join(format!(
            "sol-search-legacy-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE search_entries (
                     kind TEXT NOT NULL, position INTEGER NOT NULL, id TEXT NOT NULL,
                     name TEXT NOT NULL, target TEXT NOT NULL, search_path TEXT NOT NULL, unicode INTEGER NOT NULL,
                     payload TEXT NOT NULL, PRIMARY KEY(kind, position));",
            )
            .unwrap();
        }
        let store = IndexStore::open(&path, "apps").unwrap();
        assert!(store.is_empty());
        store
            .replace(
                &[entry("app", "微信", "/Applications/WeChat.app")],
                &json!({}),
            )
            .unwrap();
        assert_eq!(store.len(), 1);
        let _ = std::fs::remove_file(path);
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

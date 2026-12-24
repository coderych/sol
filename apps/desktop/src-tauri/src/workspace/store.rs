use super::types::{Area, AuthSession, WorkspaceIssue};
use crate::error::{HostError, HostResult};
use crate::plugins::secrets;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const LOCAL_STORE_SCHEMA_VERSION: i64 = 3;

fn session_vault_key(root: &Path) -> String {
    let canonical = root
        .canonicalize()
        .unwrap_or_else(|_| root.to_path_buf())
        .to_string_lossy()
        .into_owned();
    #[cfg(windows)]
    let canonical = canonical.to_lowercase();
    let hash = crate::util::sha256_hex(canonical.as_bytes());
    format!("Sol/supabase-sync/{hash}/session")
}

pub fn load_session(root: &Path) -> HostResult<Option<AuthSession>> {
    read_session(root, true)
}

pub(super) fn read_session(root: &Path, interactive: bool) -> HostResult<Option<AuthSession>> {
    let key = session_vault_key(root);
    match secrets::vault_read(&key, interactive)? {
        Some(raw) => serde_json::from_str(&raw)
            .map(Some)
            .map_err(|e| HostError::with_detail("SYNC_AUTH", "解析登录会话失败", e)),
        None => Ok(None),
    }
}

pub fn save_session(root: &Path, session: &AuthSession) -> HostResult<()> {
    write_session(root, session, true)
}

pub(super) fn write_session(
    root: &Path,
    session: &AuthSession,
    interactive: bool,
) -> HostResult<()> {
    let key = session_vault_key(root);
    let raw = serde_json::to_string(session)
        .map_err(|e| HostError::with_detail("SYNC_AUTH", "序列化登录会话失败", e))?;
    secrets::vault_write(&key, &raw, interactive)
}

pub fn clear_session(root: &Path) -> HostResult<()> {
    let key = session_vault_key(root);
    secrets::vault_remove(&key)
}

#[derive(Clone, Debug)]
pub struct AccountPrefs {
    pub account_id: String,
    pub device_id: String,
    pub enabled: bool,
    pub auto: bool,
    pub clipboard_files: bool,
    pub scopes: Vec<Area>,
    pub last_seq: i64,
    pub last_sync_at: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct BaselineEntry {
    pub scope: String,
    pub key: String,
    pub seq: i64,
    pub deleted: bool,
    pub value_json: Option<String>,
}

type PrefsRow = (i64, i64, i64, String, i64, Option<i64>);

#[derive(Clone, Debug)]
pub struct StoredIssue {
    pub scope: String,
    pub area: Area,
    pub key: String,
    pub revision: i64,
    pub device_stamp: String,
    pub kind: String,
    pub device_summary: String,
    pub cloud_summary: String,
    pub has_package: bool,
    pub remote_value_json: Option<String>,
}

pub struct LocalStore {
    root: PathBuf,
    conn: Mutex<Connection>,
}

impl LocalStore {
    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn open(root: &Path) -> HostResult<Self> {
        let path = db_path(root);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| HostError::io("SYNC_IO", "创建同步状态目录失败", e))?;
        }
        let conn = Connection::open(&path)
            .map_err(|e| HostError::io("SYNC_DB", "打开同步状态数据库失败", e))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -2000;
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|e| HostError::io("SYNC_DB", "配置同步状态数据库失败", e))?;

        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap_or(0);
        if version != LOCAL_STORE_SCHEMA_VERSION {
            conn.execute_batch(
                "DROP TABLE IF EXISTS account_prefs;
                 DROP TABLE IF EXISTS baseline;
                 DROP TABLE IF EXISTS sync_issues;
                 CREATE TABLE account_prefs (
                   account_id TEXT PRIMARY KEY,
                   enabled INTEGER NOT NULL DEFAULT 0,
                   auto INTEGER NOT NULL DEFAULT 0,
                   clipboard_files INTEGER NOT NULL DEFAULT 0,
                   scopes_json TEXT NOT NULL,
                   last_seq INTEGER NOT NULL DEFAULT 0,
                   last_sync_at INTEGER
                 );
                 CREATE TABLE baseline (
                   account_id TEXT NOT NULL,
                   scope TEXT NOT NULL,
                   area TEXT NOT NULL,
                   key TEXT NOT NULL,
                   seq INTEGER NOT NULL,
                   deleted INTEGER NOT NULL DEFAULT 0,
                   value_json TEXT,
                   updated_at INTEGER NOT NULL DEFAULT 0,
                   PRIMARY KEY (account_id, scope, area, key)
                 );
                 CREATE TABLE sync_issues (
                   account_id TEXT NOT NULL,
                   scope TEXT NOT NULL,
                   area TEXT NOT NULL,
                   key TEXT NOT NULL,
                   revision INTEGER NOT NULL,
                   device_stamp TEXT NOT NULL,
                   kind TEXT NOT NULL,
                   device_summary TEXT NOT NULL,
                   cloud_summary TEXT NOT NULL,
                   has_package INTEGER NOT NULL DEFAULT 0,
                   remote_value_json TEXT,
                   PRIMARY KEY (account_id, scope, area, key)
                 );
                 PRAGMA user_version = 3;",
            )
            .map_err(|e| HostError::io("SYNC_DB", "初始化同步状态表失败", e))?;
        }

        Ok(Self {
            root: root.to_path_buf(),
            conn: Mutex::new(conn),
        })
    }

    pub fn get_or_create_prefs(&self, account_id: &str) -> HostResult<AccountPrefs> {
        let conn = self.lock();
        let device_id = stable_device_id(&self.root);
        let existing: Option<PrefsRow> = conn
            .query_row(
                "SELECT enabled, auto, clipboard_files, scopes_json, last_seq, last_sync_at
                 FROM account_prefs WHERE account_id = ?1",
                params![account_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| HostError::io("SYNC_DB", "读取同步偏好失败", e))?;

        if let Some((enabled, auto, clipboard_files, scopes_json, last_seq, last_sync_at)) =
            existing
        {
            let scope_strs: Vec<String> = serde_json::from_str(&scopes_json)
                .map_err(|e| HostError::with_detail("SYNC_DB", "解析同步范围失败", e))?;
            let scopes = scope_strs
                .iter()
                .map(|s| {
                    Area::from_str(s)
                        .ok_or_else(|| HostError::new("SYNC_DB", format!("未知同步区域：{s}")))
                })
                .collect::<HostResult<Vec<_>>>()?;
            return Ok(AccountPrefs {
                account_id: account_id.to_string(),
                device_id,
                enabled: enabled != 0,
                auto: auto != 0,
                clipboard_files: clipboard_files != 0,
                scopes,
                last_seq,
                last_sync_at,
            });
        }

        let default_scopes: Vec<&str> = Area::DEFAULT_SCOPES.iter().map(|a| a.as_str()).collect();
        let scopes_json = serde_json::to_string(&default_scopes).unwrap_or_else(|_| "[]".into());
        conn.execute(
            "INSERT INTO account_prefs (account_id, enabled, auto, clipboard_files, scopes_json, last_seq)
             VALUES (?1, 0, 0, 0, ?2, 0)",
            params![account_id, scopes_json],
        )
        .map_err(|e| HostError::io("SYNC_DB", "创建默认同步偏好失败", e))?;

        Ok(AccountPrefs {
            account_id: account_id.to_string(),
            device_id,
            enabled: false,
            auto: false,
            clipboard_files: false,
            scopes: Area::DEFAULT_SCOPES.to_vec(),
            last_seq: 0,
            last_sync_at: None,
        })
    }

    pub fn save_prefs(&self, prefs: &AccountPrefs) -> HostResult<()> {
        let scope_strs: Vec<&str> = prefs.scopes.iter().map(|a| a.as_str()).collect();
        let scopes_json = serde_json::to_string(&scope_strs).unwrap_or_else(|_| "[]".into());
        self.lock()
            .execute(
                "UPDATE account_prefs
                 SET enabled = ?2, auto = ?3, clipboard_files = ?4, scopes_json = ?5, last_seq = ?6, last_sync_at = ?7
                 WHERE account_id = ?1",
                params![
                    prefs.account_id,
                    i64::from(prefs.enabled),
                    i64::from(prefs.auto),
                    i64::from(prefs.clipboard_files),
                    scopes_json,
                    prefs.last_seq,
                    prefs.last_sync_at,
                ],
            )
            .map_err(|e| HostError::io("SYNC_DB", "保存同步偏好失败", e))?;
        Ok(())
    }

    pub fn load_baseline(&self, account_id: &str, area: Area) -> HostResult<Vec<BaselineEntry>> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare(
                "SELECT scope, key, seq, deleted, value_json
                 FROM baseline WHERE account_id = ?1 AND area = ?2",
            )
            .map_err(|e| HostError::io("SYNC_DB", "查询基线失败", e))?;
        let rows = stmt
            .query_map(params![account_id, area.as_str()], |row| {
                Ok(BaselineEntry {
                    scope: row.get(0)?,
                    key: row.get(1)?,
                    seq: row.get(2)?,
                    deleted: row.get::<_, i64>(3)? != 0,
                    value_json: row.get(4)?,
                })
            })
            .map_err(|e| HostError::io("SYNC_DB", "读取基线失败", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| HostError::io("SYNC_DB", "解析基线失败", e))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_baseline(
        &self,
        account_id: &str,
        scope: &str,
        area: Area,
        key: &str,
        seq: i64,
        deleted: bool,
        value: Option<&Value>,
        updated_at: i64,
    ) -> HostResult<()> {
        let value_json = value.map(|v| serde_json::to_string(v).unwrap_or_default());
        self.lock()
            .execute(
                "INSERT INTO baseline (account_id, scope, area, key, seq, deleted, value_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(account_id, scope, area, key) DO UPDATE SET
                   seq = excluded.seq,
                   deleted = excluded.deleted,
                   value_json = excluded.value_json,
                   updated_at = excluded.updated_at",
                params![
                    account_id,
                    scope,
                    area.as_str(),
                    key,
                    seq,
                    i64::from(deleted),
                    value_json,
                    updated_at,
                ],
            )
            .map_err(|e| HostError::io("SYNC_DB", "更新同步基线失败", e))?;
        Ok(())
    }

    pub fn clear_scope_baseline(&self, account_id: &str, scope: &str) -> HostResult<()> {
        let conn = self.lock();
        conn.execute(
            "DELETE FROM baseline WHERE account_id = ?1 AND scope = ?2",
            params![account_id, scope],
        )
        .map_err(|e| HostError::io("SYNC_DB", "清理设备基线失败", e))?;
        conn.execute(
            "DELETE FROM sync_issues WHERE account_id = ?1 AND scope = ?2",
            params![account_id, scope],
        )
        .map_err(|e| HostError::io("SYNC_DB", "清理设备待处理项失败", e))?;
        Ok(())
    }

    pub fn clear_all_baselines(&self, account_id: &str) -> HostResult<()> {
        let conn = self.lock();
        conn.execute(
            "DELETE FROM baseline WHERE account_id = ?1",
            params![account_id],
        )
        .map_err(|e| HostError::io("SYNC_DB", "清理全部基线失败", e))?;
        Ok(())
    }

    pub fn list_issues(&self, account_id: &str) -> HostResult<Vec<StoredIssue>> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare(
                "SELECT scope, area, key, revision, device_stamp, kind, device_summary, cloud_summary, has_package, remote_value_json
                 FROM sync_issues WHERE account_id = ?1",
            )
            .map_err(|e| HostError::io("SYNC_DB", "查询同步待处理项失败", e))?;
        let rows = stmt
            .query_map(params![account_id], |row| {
                let area_str: String = row.get(1)?;
                let area = Area::from_str(&area_str).ok_or_else(|| {
                    rusqlite::Error::FromSqlConversionFailure(
                        1,
                        rusqlite::types::Type::Text,
                        format!("unknown sync area: {area_str}").into(),
                    )
                })?;
                Ok(StoredIssue {
                    scope: row.get(0)?,
                    area,
                    key: row.get(2)?,
                    revision: row.get(3)?,
                    device_stamp: row.get(4)?,
                    kind: row.get(5)?,
                    device_summary: row.get(6)?,
                    cloud_summary: row.get(7)?,
                    has_package: row.get::<_, i64>(8)? != 0,
                    remote_value_json: row.get(9)?,
                })
            })
            .map_err(|e| HostError::io("SYNC_DB", "读取同步待处理项失败", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| HostError::io("SYNC_DB", "解析同步待处理项失败", e))
    }

    pub fn get_issue(
        &self,
        account_id: &str,
        scope: &str,
        area: Area,
        key: &str,
    ) -> HostResult<Option<StoredIssue>> {
        let conn = self.lock();
        conn.query_row(
            "SELECT scope, area, key, revision, device_stamp, kind, device_summary, cloud_summary, has_package, remote_value_json
             FROM sync_issues WHERE account_id = ?1 AND scope = ?2 AND area = ?3 AND key = ?4",
            params![account_id, scope, area.as_str(), key],
            |row| {
                let area_str: String = row.get(1)?;
                let area = Area::from_str(&area_str).ok_or_else(|| {
                    rusqlite::Error::FromSqlConversionFailure(
                        1,
                        rusqlite::types::Type::Text,
                        format!("unknown sync area: {area_str}").into(),
                    )
                })?;
                Ok(StoredIssue {
                    scope: row.get(0)?,
                    area,
                    key: row.get(2)?,
                    revision: row.get(3)?,
                    device_stamp: row.get(4)?,
                    kind: row.get(5)?,
                    device_summary: row.get(6)?,
                    cloud_summary: row.get(7)?,
                    has_package: row.get::<_, i64>(8)? != 0,
                    remote_value_json: row.get(9)?,
                })
            },
        )
        .optional()
        .map_err(|e| HostError::io("SYNC_DB", "查询同步待处理项失败", e))
    }

    pub fn upsert_issue(&self, account_id: &str, issue: &StoredIssue) -> HostResult<()> {
        self.lock()
            .execute(
                "INSERT INTO sync_issues (account_id, scope, area, key, revision, device_stamp, kind, device_summary, cloud_summary, has_package, remote_value_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(account_id, scope, area, key) DO UPDATE SET
                   revision = excluded.revision,
                   device_stamp = excluded.device_stamp,
                   kind = excluded.kind,
                   device_summary = excluded.device_summary,
                   cloud_summary = excluded.cloud_summary,
                   has_package = excluded.has_package,
                   remote_value_json = excluded.remote_value_json",
                params![
                    account_id,
                    issue.scope,
                    issue.area.as_str(),
                    issue.key,
                    issue.revision,
                    issue.device_stamp,
                    issue.kind,
                    issue.device_summary,
                    issue.cloud_summary,
                    i64::from(issue.has_package),
                    issue.remote_value_json,
                ],
            )
            .map_err(|e| HostError::io("SYNC_DB", "保存同步待处理项失败", e))?;
        Ok(())
    }

    pub fn remove_issue(
        &self,
        account_id: &str,
        scope: &str,
        area: Area,
        key: &str,
    ) -> HostResult<()> {
        self.lock()
            .execute(
                "DELETE FROM sync_issues WHERE account_id = ?1 AND scope = ?2 AND area = ?3 AND key = ?4",
                params![account_id, scope, area.as_str(), key],
            )
            .map_err(|e| HostError::io("SYNC_DB", "删除同步待处理项失败", e))?;
        Ok(())
    }

    pub fn issues_for_ui(&self, account_id: &str) -> HostResult<Vec<WorkspaceIssue>> {
        let items = self.list_issues(account_id)?;
        Ok(items
            .into_iter()
            .map(|i| WorkspaceIssue {
                scope: i.scope,
                area: i.area,
                key: split_record_key(i.area, &i.key),
                revision: i.revision,
                device_stamp: i.device_stamp,
                kind: i.kind,
                device_summary: i.device_summary,
                cloud_summary: i.cloud_summary,
                has_package: i.has_package,
            })
            .collect())
    }

    pub fn reset_after_restore(&self) -> HostResult<()> {
        self.lock()
            .execute_batch(
                "UPDATE account_prefs SET enabled = 0, auto = 0, last_seq = 0;
                 DELETE FROM baseline;
                 DELETE FROM sync_issues;",
            )
            .map_err(|e| HostError::io("SYNC_DB", "重置同步状态失败", e))?;
        Ok(())
    }
}

pub fn split_record_key(area: Area, key: &str) -> Vec<String> {
    if area == Area::Entries {
        if let Some(rest) = key.strip_prefix("kv/")
            && let Some((plugin_id, entry_key)) = rest.split_once('/')
        {
            return vec![plugin_id.to_string(), entry_key.to_string()];
        }
        if let Some(rest) = key.strip_prefix("file/")
            && let Some((plugin_id, rel_path)) = rest.split_once('/')
        {
            return vec![plugin_id.to_string(), format!("file:{rel_path}")];
        }
    }
    if area == Area::Options
        && let Some((plugin_id, field_key)) = key.split_once('/')
    {
        return vec![plugin_id.to_string(), field_key.to_string()];
    }
    vec![key.to_string()]
}

pub fn join_record_key(area: Area, parts: &[String]) -> String {
    if area == Area::Entries && parts.len() >= 2 {
        if let Some(rel_path) = parts[1].strip_prefix("file:") {
            return format!("file/{}/{}", parts[0], rel_path);
        }
        return format!("kv/{}/{}", parts[0], parts[1]);
    }
    if area == Area::Options && parts.len() >= 2 {
        return format!("{}/{}", parts[0], parts[1]);
    }
    parts.first().cloned().unwrap_or_default()
}

fn db_path(root: &Path) -> PathBuf {
    root.join("workspace.sqlite3")
}

/// 生成与本机硬件及数据目录绑定的稳定设备 ID，避免清空缓存或重装应用后重复注册设备。
pub fn stable_device_id(root: &Path) -> String {
    let machine_id = read_machine_id().unwrap_or_else(|| {
        let host = crate::util::hostname_or("sol-host");
        let user = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "user".into());
        format!("{host}:{user}")
    });
    let canonical = root
        .canonicalize()
        .unwrap_or_else(|_| root.to_path_buf())
        .to_string_lossy()
        .into_owned();
    #[cfg(windows)]
    let canonical = canonical.to_lowercase();

    let digest = Sha256::digest(format!("sol-device:v1:{machine_id}:{canonical}").as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    b[6] = (b[6] & 0x0f) | 0x50;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

#[cfg(windows)]
fn read_machine_id() -> Option<String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey("SOFTWARE\\Microsoft\\Cryptography")
        .ok()?;
    let guid: String = key.get_value("MachineGuid").ok()?;
    let trimmed = guid.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_ascii_lowercase())
    }
}

#[cfg(target_os = "linux")]
fn read_machine_id() -> Option<String> {
    for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
        if let Ok(raw) = std::fs::read_to_string(path) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_ascii_lowercase());
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn read_machine_id() -> Option<String> {
    let output = std::process::Command::new("/usr/sbin/ioreg")
        .args(["-rd1", "-c", "IOPlatformExpertDevice"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_macos_platform_uuid(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(any(target_os = "macos", test))]
fn parse_macos_platform_uuid(output: &str) -> Option<String> {
    for line in output.lines() {
        if let Some((_, rest)) = line.split_once("\"IOPlatformUUID\"")
            && let Some((_, after_eq)) = rest.split_once('=')
        {
            let uuid = after_eq.trim().trim_matches('"').trim();
            if !uuid.is_empty() {
                return Some(uuid.to_ascii_lowercase());
            }
        }
    }
    None
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn read_machine_id() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_macos_ioplatform_uuid() {
        let sample = r#"
+-o Root  <class IORegistryEntry, id 0x100000100>
    {
      "IOPlatformUUID" = "A1B2C3D4-E5F6-7890-ABCD-EF1234567890"
    }
"#;
        assert_eq!(
            parse_macos_platform_uuid(sample).as_deref(),
            Some("a1b2c3d4-e5f6-7890-abcd-ef1234567890")
        );
    }
}

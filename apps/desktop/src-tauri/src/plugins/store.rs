use super::manifest::Manifest;
use crate::error::{HostError, HostResult};
use crate::usage::UsageStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct InstalledRecord {
    pub id: String,
    pub version: String,
    pub enabled: bool,
    pub source: Option<String>,
    pub permissions: Vec<String>,
    pub scopes: Value,
    pub development: Option<super::developer::Registration>,
}

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "插件数据库操作失败")
}

fn validate_storage_scope(scope: Option<&str>) -> HostResult<&'static str> {
    match scope {
        None | Some("global") => Ok("global"),
        Some("device") => Ok("device"),
        Some("local") => Ok("local"),
        Some(_) => Err(HostError::new(
            "INVALID_ARGUMENT",
            "存储作用域必须是 global、device 或 local",
        )),
    }
}

fn write_entry(
    connection: &mut rusqlite::Connection,
    id: &str,
    key: &str,
    scope: &str,
    value: Option<&Value>,
) -> HostResult<()> {
    let Some(value) = value else {
        connection
            .execute(
                "DELETE FROM plugin_storage WHERE plugin_id=?1 AND key=?2",
                params![id, key],
            )
            .map_err(io)?;
        return Ok(());
    };
    let raw = serde_json::to_string(value).map_err(io)?;
    if raw.len() > 16 * 1024 * 1024 {
        return Err(HostError::new("QUOTA_EXCEEDED", "单项 KV 超过 16 MiB"));
    }
    let now = crate::util::now_millis_i64();
    let transaction = connection.transaction().map_err(io)?;
    let (size, count): (i64, i64) = transaction.query_row(
        "SELECT COALESCE(SUM(length(CAST(value_json AS BLOB))),0), COUNT(*) FROM plugin_storage WHERE plugin_id=?1 AND key<>?2",
        params![id,key], |row| Ok((row.get(0)?,row.get(1)?))).map_err(io)?;
    if size + raw.len() as i64 > 512 * 1024 * 1024 || count >= 50_000 {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件 KV 超过存储限额"));
    }
    transaction.execute(
        "INSERT INTO plugin_storage(plugin_id,key,scope,value_json,updated_at) VALUES(?1,?2,?3,?4,?5)
         ON CONFLICT(plugin_id,key) DO UPDATE SET scope=excluded.scope, value_json=excluded.value_json, updated_at=excluded.updated_at",
        params![id, key, scope, raw, now],
    ).map_err(io)?;
    transaction.commit().map_err(io)
}

impl UsageStore {
    pub fn plugin_records(&self) -> HostResult<Vec<InstalledRecord>> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut statement = connection
            .prepare("SELECT id,version,enabled,source_id FROM installed_plugin")
            .map_err(io)?;
        let records = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(io)?;
        let mut result = Vec::new();
        for record in records {
            let (id, version, enabled, source) = record.map_err(io)?;
            let mut statement = connection
                .prepare("SELECT permission,scope_json FROM plugin_grant WHERE plugin_id=?1")
                .map_err(io)?;
            let grants = statement
                .query_map([&id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(io)?;
            let mut permissions = Vec::new();
            let mut scopes = Value::Null;
            for grant in grants {
                let (permission, scope) = grant.map_err(io)?;
                permissions.push(permission);
                scopes = serde_json::from_str(&scope).map_err(io)?;
            }
            result.push(InstalledRecord {
                development: connection
                    .query_row(
                        "SELECT registration_json FROM development_plugin WHERE plugin_id=?1",
                        [&id],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
                    .map_err(io)?
                    .map(|raw| serde_json::from_str(&raw).map_err(io))
                    .transpose()?,
                id,
                version,
                enabled,
                source,
                permissions,
                scopes,
            });
        }
        Ok(result)
    }

    pub fn plugin_activate(
        &self,
        manifest: &Manifest,
        permissions: &[String],
        scopes: &Value,
        source: Option<&str>,
        development: Option<&super::developer::Registration>,
        enabled: Option<bool>,
    ) -> HostResult<()> {
        let mut connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let transaction = connection.transaction().map_err(io)?;
        transaction.execute("INSERT INTO installed_plugin(id,version,enabled,installed_at,source_id,manifest_json) VALUES(?1,?2,coalesce(?6,1),?3,?4,?5) ON CONFLICT(id) DO UPDATE SET version=excluded.version,source_id=excluded.source_id,manifest_json=excluded.manifest_json,enabled=coalesce(?6,installed_plugin.enabled)", params![manifest.id, manifest.version, super::now() as i64, source, serde_json::to_string(&manifest.stored()).map_err(io)?, enabled]).map_err(io)?;
        transaction
            .execute(
                "DELETE FROM development_plugin WHERE plugin_id=?1",
                [&manifest.id],
            )
            .map_err(io)?;
        if let Some(registration) = development {
            transaction
                .execute(
                    "INSERT INTO development_plugin(plugin_id,registration_json) VALUES(?1,?2)",
                    params![
                        manifest.id,
                        serde_json::to_string(registration).map_err(io)?
                    ],
                )
                .map_err(io)?;
        }
        transaction
            .execute(
                "DELETE FROM plugin_grant WHERE plugin_id=?1",
                [&manifest.id],
            )
            .map_err(io)?;
        for permission in permissions {
            transaction.execute("INSERT INTO plugin_grant(plugin_id,permission,scope_json,granted_at) VALUES(?1,?2,?3,?4)", params![manifest.id, permission, serde_json::to_string(scopes).map_err(io)?, super::now() as i64]).map_err(io)?;
        }
        transaction.commit().map_err(io)
    }

    pub fn plugin_enable(&self, id: &str, enabled: bool) -> HostResult<()> {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        connection
            .execute(
                "UPDATE installed_plugin SET enabled=?2 WHERE id=?1",
                params![id, enabled],
            )
            .map_err(io)?;
        Ok(())
    }

    pub fn plugin_http_grant(&self, id: &str, scopes: &Value) -> HostResult<()> {
        let mut connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let transaction = connection.transaction().map_err(io)?;
        let scopes = serde_json::to_string(scopes).map_err(io)?;
        transaction
            .execute(
                "UPDATE plugin_grant SET scope_json=?2 WHERE plugin_id=?1",
                params![id, scopes],
            )
            .map_err(io)?;
        transaction.execute("INSERT INTO plugin_grant(plugin_id,permission,scope_json,granted_at) VALUES(?1,'http',?2,?3) ON CONFLICT(plugin_id,permission) DO UPDATE SET scope_json=excluded.scope_json,granted_at=excluded.granted_at",params![id,scopes,super::now() as i64]).map_err(io)?;
        transaction.commit().map_err(io)
    }

    pub fn plugin_remove(&self, id: &str, remove_data: bool) -> HostResult<()> {
        let mut connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(io)?;
        let result = (|| -> HostResult<()> {
            let transaction = connection.transaction().map_err(io)?;
            transaction
                .execute("DELETE FROM installed_plugin WHERE id=?1", [id])
                .map_err(io)?;
            if remove_data {
                transaction
                    .execute("DELETE FROM recording_task WHERE owner_plugin_id=?1", [id])
                    .map_err(io)?;
                transaction
                    .execute("DELETE FROM plugin_storage WHERE plugin_id=?1", [id])
                    .map_err(io)?;
            }
            transaction.commit().map_err(io)
        })();
        let _ = connection.pragma_update(None, "synchronous", "NORMAL");
        result
    }

    /// 无清单卸载：旧插件无法提供配置与指令，直接清理其命令历史、存储、录制与自有资产。
    /// 返回需要删除文件的资产 id；仍被剪贴板引用的资产保留。
    pub fn plugin_purge(&self, id: &str) -> HostResult<Vec<String>> {
        let mut connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(io)?;
        let result = (|| -> HostResult<Vec<String>> {
            let transaction = connection.transaction().map_err(io)?;
            let pattern = format!("command:{id}:%");
            let assets: Vec<String> = {
                let mut statement = transaction
                    .prepare(
                        "SELECT id FROM asset WHERE owner_plugin_id=?1 AND NOT EXISTS(SELECT 1 FROM clipboard_asset c WHERE c.asset_id=asset.id)",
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
                .execute("DELETE FROM usage_records WHERE key LIKE ?1", [&pattern])
                .map_err(io)?;
            transaction
                .execute("DELETE FROM pinned_records WHERE key LIKE ?1", [&pattern])
                .map_err(io)?;
            transaction
                .execute("DELETE FROM installed_plugin WHERE id=?1", [id])
                .map_err(io)?;
            transaction.commit().map_err(io)?;
            Ok(assets)
        })();
        let _ = connection.pragma_update(None, "synchronous", "NORMAL");
        result
    }

    pub fn plugin_storage(
        &self,
        id: &str,
        method: &str,
        key: &str,
        value: &Value,
    ) -> HostResult<Value> {
        self.plugin_storage_scoped(id, method, key, value, None)
    }

    pub fn plugin_storage_scoped(
        &self,
        id: &str,
        method: &str,
        key: &str,
        value: &Value,
        scope: Option<&str>,
    ) -> HostResult<Value> {
        if key.len() > 128 || key.contains('\0') {
            return Err(HostError::new("INVALID_ARGUMENT", "KV 键无效"));
        }
        let resolved_scope = validate_storage_scope(scope)?;
        let mut connection = self
            .connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match method {
            "storage.get" => {
                let raw: Option<String> = connection
                    .query_row(
                        "SELECT value_json FROM plugin_storage WHERE plugin_id=?1 AND key=?2",
                        params![id, key],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(io)?;
                raw.map(|raw| serde_json::from_str(&raw).map_err(io))
                    .unwrap_or(Ok(Value::Null))
            }
            "storage.set" => {
                write_entry(&mut connection, id, key, resolved_scope, Some(value))?;
                Ok(Value::Null)
            }
            "storage.remove" => {
                write_entry(&mut connection, id, key, resolved_scope, None)?;
                Ok(Value::Null)
            }
            "storage.keys" => {
                let mut pattern = String::with_capacity(key.len() + 1);
                for ch in key.chars() {
                    if matches!(ch, '\\' | '%' | '_') {
                        pattern.push('\\');
                    }
                    pattern.push(ch);
                }
                pattern.push('%');
                let keys = if scope.is_some() {
                    let mut statement = connection
                        .prepare(
                            "SELECT key FROM plugin_storage WHERE plugin_id=?1 AND scope=?2 AND key LIKE ?3 ESCAPE '\\' ORDER BY key LIMIT 1000",
                        )
                        .map_err(io)?;
                    statement
                        .query_map(params![id, resolved_scope, pattern], |row| {
                            row.get::<_, String>(0)
                        })
                        .map_err(io)?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(io)?
                } else {
                    let mut statement = connection
                        .prepare(
                            "SELECT key FROM plugin_storage WHERE plugin_id=?1 AND key LIKE ?2 ESCAPE '\\' ORDER BY key LIMIT 1000",
                        )
                        .map_err(io)?;
                    statement
                        .query_map(params![id, pattern], |row| row.get::<_, String>(0))
                        .map_err(io)?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(io)?
                };
                Ok(serde_json::json!(keys))
            }
            _ => Err(HostError::new("INVALID_ARGUMENT", "KV 方法无效")),
        }
    }
}

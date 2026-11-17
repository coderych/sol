use super::manifest::{Manifest, validate_schema};
use crate::error::{HostError, HostResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

pub use crate::config_write::write_atomic;
use crate::config_write::{self, Item};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Document {
    #[serde(default)]
    pub plugin_id: String,
    #[serde(rename = "schemaVersion", alias = "settingsVersion")]
    pub settings_version: u32,
    pub revision: u64,
    pub values: Value,
    #[serde(default)]
    pub secret_refs: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upgrade {
    pub previous: Option<Document>,
    pub document: Document,
    pub(super) legacy: bool,
}

pub fn path(root: &Path, plugin_id: &str) -> PathBuf {
    root.join("plugin-settings")
        .join(format!("{plugin_id}.json"))
}

pub fn valid_reference(reference: &str) -> bool {
    uuid::Uuid::parse_str(reference).is_ok_and(|id| id.to_string() == reference)
}

pub fn ordinary_schema(schema: &Value) -> Value {
    let mut schema = schema.clone();
    strip_schema(&mut schema);
    schema
}

fn strip_schema(schema: &mut Value) {
    let secrets: Vec<String> = schema["properties"]
        .as_object()
        .map(|properties| {
            properties
                .iter()
                .filter(|(_, value)| value["writeOnly"] == true && value["x-sol-secret"] == true)
                .map(|(key, _)| key.clone())
                .collect()
        })
        .unwrap_or_default();
    if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
        required.retain(|key| !secrets.iter().any(|secret| key == secret));
    }
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        for secret in secrets {
            properties.insert(secret, Value::Bool(false));
        }
        for value in properties.values_mut() {
            strip_schema(value);
        }
    }
    if let Some(items) = schema.get_mut("items") {
        strip_schema(items);
    }
}

pub fn secret_fields(schema: &Value, prefix: &str) -> Vec<String> {
    let mut result = Vec::new();
    if let Some(properties) = schema["properties"].as_object() {
        for (name, value) in properties {
            let field = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}.{name}")
            };
            if value["writeOnly"] == true && value["x-sol-secret"] == true {
                result.push(field);
            } else {
                result.extend(secret_fields(value, &field));
            }
        }
    }
    result
}

pub fn secret_schema<'a>(schema: &'a Value, field: &str) -> Option<&'a Value> {
    fn find<'a>(schema: &'a Value, prefix: &str, field: &str) -> Option<&'a Value> {
        for (name, value) in schema["properties"].as_object()? {
            let name = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}.{name}")
            };
            if name == field && value["writeOnly"] == true && value["x-sol-secret"] == true {
                return Some(value);
            }
            if let Some(value) = find(value, &name, field) {
                return Some(value);
            }
        }
        None
    }
    find(schema, "", field)
}

pub fn validate_secrets(schema: &Value) -> HostResult<()> {
    fn check(value: &Value, field: Option<&str>, ids: &mut HashSet<String>) -> HostResult<()> {
        if value["x-sol-secret"] == true {
            let field = field.filter(|field| field.len() <= 128 && field.split('.').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))))
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "凭据必须声明为静态 properties 字段，字段 ID 仅允许字母、数字、点、横线和下划线"))?;
            if value["writeOnly"] != true
                || value["type"] != "string"
                || !ids.insert(field.into())
                || ids.len() > 128
            {
                return Err(HostError::new(
                    "INVALID_ARGUMENT",
                    "凭据字段须为 writeOnly 字符串，ID 不能重复，最多 128 项",
                ));
            }
        }
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    if key == "properties"
                        && let Some(prefix) = field
                        && let Some(properties) = child.as_object()
                    {
                        for (name, child) in properties {
                            let name = if prefix.is_empty() {
                                name.clone()
                            } else {
                                format!("{prefix}.{name}")
                            };
                            check(child, Some(&name), ids)?;
                        }
                    } else {
                        check(child, None, ids)?;
                    }
                }
            }
            Value::Array(values) => {
                for child in values {
                    check(child, None, ids)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    check(schema, Some(""), &mut HashSet::new())
}

pub(super) fn validate_document(manifest: &Manifest, document: &Document) -> HostResult<()> {
    if document.plugin_id != manifest.id
        || document.settings_version != manifest.settings_version
        || document.secret_refs.iter().any(|(field, reference)| {
            secret_schema(&manifest.settings_schema, field).is_none() || !valid_reference(reference)
        })
    {
        return Err(HostError::new(
            "CONFLICT",
            "插件配置或凭据字段不兼容，保留现有包与配置",
        ));
    }
    validate_schema(
        &ordinary_schema(&manifest.settings_schema),
        &document.values,
    )?;
    super::project_manifest(manifest, &document.values)?;
    Ok(())
}

pub(super) fn checked_document(manifest: &Manifest, value: &Value) -> HostResult<Document> {
    if value.as_object().is_none_or(|fields| fields.len() != 5)
        || [
            "pluginId",
            "schemaVersion",
            "revision",
            "values",
            "secretRefs",
        ]
        .iter()
        .any(|key| value.get(key).is_none())
    {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "插件待提交配置文档字段无效",
        ));
    }
    let document = serde_json::from_value(value.clone())
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "插件待提交配置文档无效"))?;
    validate_document(manifest, &document)?;
    if serde_json::to_vec_pretty(&document).map_or(true, |bytes| bytes.len() > 1024 * 1024) {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件待提交配置超过 1 MiB"));
    }
    Ok(document)
}

pub fn read(file: &Path) -> HostResult<Document> {
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .and_then(|file| file.take(1024 * 1024 + 1).read_to_end(&mut bytes))
        .map_err(|_| HostError::new("IO_ERROR", "插件配置无法读取"))?;
    if bytes.len() > 1024 * 1024 {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件配置超过 1 MiB"));
    }
    let raw: Value = serde_json::from_slice(&bytes)
        .map_err(|_| HostError::new("IO_ERROR", "插件配置文件无效"))?;
    if raw.get("pluginId").is_some() && raw.get("secretRefs").is_none() {
        return Err(HostError::new("IO_ERROR", "插件配置缺少凭据引用字段"));
    }
    let document: Document =
        serde_json::from_value(raw).map_err(|_| HostError::new("IO_ERROR", "插件配置文件无效"))?;
    if document.secret_refs.len() > 128
        || document
            .secret_refs
            .values()
            .any(|reference| !valid_reference(reference))
    {
        return Err(HostError::new("IO_ERROR", "插件凭据引用无效"));
    }
    Ok(document)
}

fn source(root: &Path, plugin_id: &str) -> HostResult<(Option<Document>, bool)> {
    super::activation::ensure_ready(root, plugin_id)?;
    config_write::ensure_clear(root, Item::Plugin(plugin_id))?;
    let file = path(root, plugin_id);
    let legacy = root.join("config").join(format!("{plugin_id}.json"));
    if file.exists() {
        Ok((Some(read(&file)?), false))
    } else if legacy.exists() {
        Ok((Some(read(&legacy)?), true))
    } else {
        Ok((None, false))
    }
}

pub(super) fn rollback(root: &Path, upgrade: &Upgrade) -> HostResult<()> {
    let file = path(root, &upgrade.document.plugin_id);
    if file.exists() {
        let current = read(&file)?;
        if !upgrade.legacy && upgrade.previous.as_ref() == Some(&current) {
            return Ok(());
        }
        if current != upgrade.document && upgrade.previous.as_ref() != Some(&current) {
            return Err(HostError::new(
                "CONFLICT",
                "配置在恢复期间已被外部修改，保留恢复记录",
            ));
        }
    }
    if let Some(previous) = upgrade.previous.as_ref().filter(|_| !upgrade.legacy) {
        write_atomic(&file, &json!(previous))?;
    } else if file.exists() {
        std::fs::remove_file(file)
            .map_err(|_| HostError::new("IO_ERROR", "配置恢复失败，保留恢复记录"))?;
    }
    Ok(())
}

fn merge_defaults(values: &mut Value, defaults: &Value) {
    if let (Some(values), Some(defaults)) = (values.as_object_mut(), defaults.as_object()) {
        for (key, default) in defaults {
            match values.get_mut(key) {
                Some(value) => merge_defaults(value, default),
                None => {
                    values.insert(key.clone(), default.clone());
                }
            }
        }
    }
}

/// 安装/注册预览只计算目标文档，不修改现有配置或迁移遗留文件。
pub fn prepare(root: &Path, manifest: &Manifest) -> HostResult<Upgrade> {
    let (previous, legacy) = source(root, &manifest.id)?;
    let mut document = previous.clone().unwrap_or_else(|| Document {
        plugin_id: manifest.id.clone(),
        settings_version: manifest.settings_version,
        revision: 0,
        values: manifest.settings_defaults.clone(),
        secret_refs: BTreeMap::new(),
    });
    if legacy && document.plugin_id.is_empty() {
        document.plugin_id = manifest.id.clone();
    }
    if document.settings_version > manifest.settings_version {
        return Err(HostError::new(
            "CONFLICT",
            "配置版本高于目标插件，保留现有包与配置",
        ));
    }
    document.settings_version = manifest.settings_version;
    merge_defaults(&mut document.values, &manifest.settings_defaults);
    validate_document(manifest, &document)?;
    if previous.as_ref().is_some_and(|previous| {
        previous.settings_version != document.settings_version || previous.values != document.values
    }) {
        document.revision = document
            .revision
            .checked_add(1)
            .ok_or_else(|| HostError::new("CONFLICT", "配置 revision 超出范围"))?;
    }
    if serde_json::to_vec_pretty(&document).map_or(true, |bytes| bytes.len() > 1024 * 1024) {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件配置超过 1 MiB"));
    }
    Ok(Upgrade {
        previous,
        document,
        legacy,
    })
}

pub fn load(root: &Path, manifest: &Manifest) -> HostResult<Document> {
    super::activation::ensure_ready(root, &manifest.id)?;
    config_write::recover(root, Item::Plugin(&manifest.id), |value| {
        checked_document(manifest, value).map(|_| ())
    })?;
    let (previous, legacy) = source(root, &manifest.id)?;
    if let Some(document) = previous
        .as_ref()
        .filter(|document| !legacy && document.settings_version == manifest.settings_version)
    {
        validate_document(manifest, document)?;
        return Ok(document.clone());
    }
    let upgrade = prepare(root, manifest)?;
    if previous.is_some() {
        config_write::persist(root, Item::Plugin(&manifest.id), &json!(upgrade.document))?;
        // 新文档已持久化；遗留文件删除失败时保留它，下次读取仍以新文档为准。
        if legacy {
            let _ = std::fs::remove_file(root.join("config").join(format!("{}.json", manifest.id)));
        }
    }
    Ok(upgrade.document)
}

pub fn check_current(root: &Path, manifest: &Manifest, current: &Document) -> HostResult<()> {
    if &load(root, manifest)? != current {
        return Err(HostError::new(
            "CONFLICT",
            "磁盘上的插件配置已改变，请重新加载",
        ));
    }
    Ok(())
}

pub fn persist(
    root: &Path,
    manifest: &Manifest,
    current: &Document,
    next: &Document,
) -> HostResult<()> {
    check_current(root, manifest, current)?;
    validate_document(manifest, next)?;
    let value = json!(next);
    if serde_json::to_vec_pretty(&value).map_or(true, |bytes| bytes.len() > 1024 * 1024) {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件配置超过 1 MiB"));
    }
    config_write::persist(root, Item::Plugin(&manifest.id), &value)
}

pub fn save(
    root: &Path,
    manifest: &Manifest,
    current: &Document,
    values: &Value,
    expected: u64,
) -> HostResult<Document> {
    if current.revision != expected {
        return Err(HostError::new("CONFLICT", "插件配置已变更，请重新读取"));
    }
    validate_schema(&ordinary_schema(&manifest.settings_schema), values)?;
    let next = Document {
        revision: current
            .revision
            .checked_add(1)
            .ok_or_else(|| HostError::new("CONFLICT", "配置 revision 超出范围"))?,
        values: values.clone(),
        ..current.clone()
    };
    persist(root, manifest, current, &next)?;
    Ok(next)
}

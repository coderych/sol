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
    pub plugin_id: String,
    pub revision: u64,
    pub values: Value,
    pub secret_refs: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upgrade {
    pub previous: Option<Document>,
    pub document: Document,
}

pub fn path(root: &Path, plugin_id: &str) -> PathBuf {
    crate::paths::plugin_settings_dir(root).join(format!("{plugin_id}.json"))
}

pub fn valid_reference(reference: &str) -> bool {
    uuid::Uuid::parse_str(reference).is_ok_and(|id| id.to_string() == reference)
}

const LIST_ITEM_ID: &str = "{id}";

fn valid_field_segment(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
}

pub fn list_id_field(schema: &Value) -> Option<&str> {
    schema
        .get("x-sol-list")
        .and_then(|marker| marker.get("id"))
        .and_then(Value::as_str)
}

fn resolve_field<'a>(schema: &'a Value, field: &str) -> Option<&'a Value> {
    let mut schema = schema;
    for part in field.split('.') {
        if part.is_empty() {
            return None;
        }
        schema = if schema.get("x-sol-list").is_some() {
            if !valid_field_segment(part) {
                return None;
            }
            schema.get("items")?
        } else {
            schema.get("properties")?.get(part)?
        };
    }
    Some(schema)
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
    resolve_field(schema, field)
        .filter(|value| value["writeOnly"] == true && value["x-sol-secret"] == true)
}

pub fn validate_secrets(schema: &Value) -> HostResult<()> {
    fn check(value: &Value, field: Option<&str>, ids: &mut HashSet<String>) -> HostResult<()> {
        if value["x-sol-secret"] == true {
            let field = field
                .filter(|field| {
                    field.len() <= 128
                        && field
                            .split('.')
                            .all(|part| part == LIST_ITEM_ID || valid_field_segment(part))
                })
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "凭据必须声明为静态 properties 字段或带稳定 ID 的列表项字段，字段 ID 仅允许字母、数字、点、横线和下划线"))?;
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
                let list = map.contains_key("x-sol-list");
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
                    } else if key == "items"
                        && list
                        && let Some(prefix) = field
                    {
                        check(child, Some(&format!("{prefix}.{LIST_ITEM_ID}")), ids)?;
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

fn invalid_list(message: &str) -> HostError {
    HostError::new("INVALID_ARGUMENT", message)
}

pub fn validate_lists_schema(schema: &Value) -> HostResult<()> {
    fn check(value: &Value) -> HostResult<()> {
        if let Value::Object(map) = value {
            if let Some(marker) = map.get("x-sol-list") {
                let marker = marker
                    .as_object()
                    .ok_or_else(|| invalid_list("x-sol-list 必须是对象"))?;
                if marker.keys().any(|key| key != "id") {
                    return Err(invalid_list("x-sol-list 包含未知字段"));
                }
                let id = marker
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid_list("x-sol-list.id 必须是字段名"))?;
                if map.get("type").and_then(Value::as_str) != Some("array") {
                    return Err(invalid_list("x-sol-list 只能用于数组 schema"));
                }
                if map
                    .get("maxItems")
                    .and_then(Value::as_u64)
                    .is_none_or(|max| !(1..=32).contains(&max))
                {
                    return Err(invalid_list("列表的 maxItems 必须是 1–32 的整数"));
                }
                let items = map
                    .get("items")
                    .ok_or_else(|| invalid_list("列表必须声明对象 items"))?;
                if items.get("type").and_then(Value::as_str) != Some("object") {
                    return Err(invalid_list("列表 items 必须是对象 schema"));
                }
                let id_schema = &items["properties"][id];
                if id_schema.get("type").and_then(Value::as_str) != Some("string")
                    || id_schema["x-sol-secret"] == true
                {
                    return Err(invalid_list("列表稳定 ID 字段必须是普通字符串"));
                }
            }
            for (key, child) in map {
                if key != "x-sol-list" {
                    check(child)?;
                }
            }
        } else if let Value::Array(values) = value {
            for child in values {
                check(child)?;
            }
        }
        Ok(())
    }
    check(schema)
}

pub fn validate_lists(schema: &Value, values: &Value) -> HostResult<()> {
    fn walk(schema: &Value, value: &Value) -> HostResult<()> {
        if let Some(id_field) = list_id_field(schema) {
            let items = value
                .as_array()
                .ok_or_else(|| invalid_list("列表配置必须是数组"))?;
            if items.len() > 32 {
                return Err(invalid_list("列表项超过 32 个"));
            }
            let mut seen = HashSet::new();
            for item in items {
                let id = item
                    .get(id_field)
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid_list("列表项缺少稳定 ID"))?;
                if id.len() > 64 || !valid_field_segment(id) {
                    return Err(invalid_list(
                        "列表项稳定 ID 只允许字母、数字、横线和下划线，最长 64 字符",
                    ));
                }
                if !seen.insert(id) {
                    return Err(invalid_list("列表项稳定 ID 不能重复"));
                }
                walk(&schema["items"], item)?;
            }
            return Ok(());
        }
        if let (Some(properties), Some(object)) =
            (schema["properties"].as_object(), value.as_object())
        {
            for (name, child) in properties {
                if let Some(child_value) = object.get(name) {
                    walk(child, child_value)?;
                }
            }
        }
        Ok(())
    }
    walk(schema, values)
}

pub(super) fn validate_document(manifest: &Manifest, document: &Document) -> HostResult<()> {
    if document.plugin_id != manifest.id
        || document.secret_refs.iter().any(|(field, reference)| {
            secret_schema(&manifest.settings_schema, field).is_none() || !valid_reference(reference)
        })
    {
        return Err(HostError::new(
            "CONFLICT",
            "插件配置或凭据字段不兼容，保留现有包与配置",
        ));
    }
    validate_lists(&manifest.settings_schema, &document.values)?;
    validate_schema(
        &ordinary_schema(&manifest.settings_schema),
        &document.values,
    )?;
    super::project_manifest(manifest, &document.values, super::VALIDATION_LOCALE)?;
    Ok(())
}

pub(super) fn checked_document(manifest: &Manifest, value: &Value) -> HostResult<Document> {
    if value.as_object().is_none_or(|fields| fields.len() != 4)
        || ["pluginId", "revision", "values", "secretRefs"]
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
    let document: Document = serde_json::from_slice(&bytes)
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "插件配置文件无效"))?;
    if document.secret_refs.len() > 128
        || document
            .secret_refs
            .values()
            .any(|reference| !valid_reference(reference))
    {
        return Err(HostError::new("INVALID_ARGUMENT", "插件凭据引用无效"));
    }
    Ok(document)
}

fn resettable(error: &HostError) -> bool {
    matches!(error.code.as_str(), "INVALID_ARGUMENT" | "CONFLICT")
}

fn source(root: &Path, plugin_id: &str) -> HostResult<Option<Document>> {
    super::activation::ensure_ready(root, plugin_id)?;
    config_write::ensure_clear(root, Item::Plugin(plugin_id))?;
    let file = path(root, plugin_id);
    if !file.exists() {
        return Ok(None);
    }
    match read(&file) {
        Ok(document) => Ok(Some(document)),
        // 旧形状、缺字段或损坏的配置不做迁移：按默认值重建由 load/prepare 完成。
        Err(error) if resettable(&error) => {
            log::warn!("插件配置已过期或无效，将重置为默认值：{}", error.code);
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

pub(super) fn rollback(root: &Path, upgrade: &Upgrade) -> HostResult<()> {
    let file = path(root, &upgrade.document.plugin_id);
    if file.exists() {
        let current = read(&file)?;
        if upgrade.previous.as_ref() == Some(&current) {
            return Ok(());
        }
        if current != upgrade.document && upgrade.previous.as_ref() != Some(&current) {
            return Err(HostError::new(
                "CONFLICT",
                "配置在恢复期间已被外部修改，保留恢复记录",
            ));
        }
    }
    if let Some(previous) = upgrade.previous.as_ref() {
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

/// 升级预览只计算目标文档，不修改现有配置；旧配置不兼容时明确报错，
/// 供备份恢复等需要保留原始数据的流程使用。
pub fn prepare(root: &Path, manifest: &Manifest) -> HostResult<Upgrade> {
    prepare_from(manifest, source(root, &manifest.id)?, false)
}

/// 安装/升级专用：旧配置可能残留已删除字段或字段类型已变更，先按目标 schema 收窄，
/// 仍不兼容时回退到默认值，避免「值不符合 schema」阻断安装。
pub fn prepare_for_install(root: &Path, manifest: &Manifest) -> HostResult<Upgrade> {
    prepare_from(manifest, source(root, &manifest.id)?, true)
}

/// 开发预览专用：丢弃与当前清单不兼容的旧配置，按默认值重新生成。
pub fn reset_for_development(root: &Path, manifest: &Manifest) -> HostResult<Upgrade> {
    let file = path(root, &manifest.id);
    if file.exists() {
        std::fs::remove_file(&file)
            .map_err(|error| HostError::new("IO_ERROR", format!("无法重置插件配置：{error}")))?;
    }
    prepare_from(manifest, None, false)
}

/// 按目标 schema 丢弃已删除的配置项，升级时保留仍存在的用户值。
fn prune_to_schema(schema: &Value, value: &mut Value) {
    match value {
        Value::Object(object) => {
            let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
                return;
            };
            object.retain(|key, _| properties.contains_key(key));
            for (key, child) in object.iter_mut() {
                if let Some(child_schema) = properties.get(key) {
                    prune_to_schema(child_schema, child);
                }
            }
        }
        Value::Array(items) => {
            if let Some(item_schema) = schema.get("items") {
                for item in items {
                    prune_to_schema(item_schema, item);
                }
            }
        }
        _ => {}
    }
}

fn prepare_from(
    manifest: &Manifest,
    previous: Option<Document>,
    lenient: bool,
) -> HostResult<Upgrade> {
    let mut document = previous.clone().unwrap_or_else(|| Document {
        plugin_id: manifest.id.clone(),
        revision: 0,
        values: manifest.settings_defaults.clone(),
        secret_refs: BTreeMap::new(),
    });
    if lenient && previous.is_some() {
        // 安装/升级时旧版本可能残留已删除的字段；直接校验会因
        // additionalProperties 失败。先按新 schema 收窄，再清理失效凭据。
        prune_to_schema(&manifest.settings_schema, &mut document.values);
        document
            .secret_refs
            .retain(|field, _| secret_schema(&manifest.settings_schema, field).is_some());
    }
    merge_defaults(&mut document.values, &manifest.settings_defaults);
    match validate_document(manifest, &document) {
        Ok(()) => {}
        Err(error) if lenient && previous.is_some() => {
            // 字段类型或结构不兼容时保留安装流程，回退到新默认值。
            log::warn!(
                "插件配置与当前清单不兼容，升级时重置为默认值：{}",
                error.code
            );
            document.values = manifest.settings_defaults.clone();
            document.secret_refs.clear();
            validate_document(manifest, &document)?;
        }
        Err(error) => return Err(error),
    }
    if previous.as_ref().is_some_and(|previous| {
        previous.values != document.values || previous.secret_refs != document.secret_refs
    }) {
        document.revision = document
            .revision
            .checked_add(1)
            .ok_or_else(|| HostError::new("CONFLICT", "配置 revision 超出范围"))?;
    }
    if serde_json::to_vec_pretty(&document).map_or(true, |bytes| bytes.len() > 1024 * 1024) {
        return Err(HostError::new("QUOTA_EXCEEDED", "插件配置超过 1 MiB"));
    }
    Ok(Upgrade { previous, document })
}

pub fn load(root: &Path, manifest: &Manifest) -> HostResult<Document> {
    super::activation::ensure_ready(root, &manifest.id)?;
    config_write::recover(root, Item::Plugin(&manifest.id), |value| {
        checked_document(manifest, value).map(|_| ())
    })?;
    let existed = path(root, &manifest.id)
        .try_exists()
        .map_err(|_| HostError::new("IO_ERROR", "插件配置无法读取"))?;
    let previous = source(root, &manifest.id)?;
    if let Some(document) = &previous {
        match validate_document(manifest, document) {
            Ok(()) => return Ok(document.clone()),
            Err(error) if resettable(&error) => {
                log::warn!("插件配置与当前清单不兼容，将重置为默认值：{}", error.code);
            }
            Err(error) => return Err(error),
        }
    }
    // 旧形状、缺字段或与当前清单不兼容：按默认值 + 空 secretRefs 重建并立即落盘。
    let upgrade = prepare_from(manifest, None, false)?;
    if existed {
        config_write::persist(root, Item::Plugin(&manifest.id), &json!(upgrade.document))?;
        if let Err(error) = super::secrets::cleanup(root, &upgrade.document) {
            log::warn!("插件配置已重置，旧凭据清理失败：{}", error.code);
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

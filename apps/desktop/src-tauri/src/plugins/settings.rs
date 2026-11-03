use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::manifest::ValidatedPlugin;
use super::schema;
use crate::error::{HostError, HostResult, PLUGIN_CONFLICT, PLUGIN_INVALID, PLUGIN_IO};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingsDocument {
    pub plugin_id: String,
    pub schema_version: u32,
    pub revision: u64,
    pub values: Value,
    #[serde(default)]
    pub secret_refs: BTreeMap<String, String>,
}

pub fn settings_dir() -> PathBuf {
    crate::paths::config_dir().join("plugin-settings")
}

pub fn settings_path(plugin_id: &str) -> PathBuf {
    settings_dir().join(format!("{plugin_id}.json"))
}

pub fn defaults_for(plugin: &ValidatedPlugin) -> Value {
    schema::merge_defaults(
        &plugin.settings_defaults,
        &Value::Object(Default::default()),
    )
}

/// 读取普通配置；损坏文件保留原内容并回退默认快照，诊断交给设置页展示。
pub fn load(plugin: &ValidatedPlugin) -> (PluginSettingsDocument, Vec<String>) {
    let mut diagnostics = Vec::new();
    let path = settings_path(&plugin.manifest.id);
    if !path.exists() {
        return (
            PluginSettingsDocument {
                plugin_id: plugin.manifest.id.clone(),
                schema_version: plugin.manifest.settings_version,
                revision: 0,
                values: defaults_for(plugin),
                secret_refs: BTreeMap::new(),
            },
            diagnostics,
        );
    }
    match std::fs::read_to_string(&path).ok().and_then(|raw| {
        serde_json::from_str::<PluginSettingsDocument>(&raw)
            .map_err(|error| error.to_string())
            .ok()
    }) {
        Some(document) if document.plugin_id == plugin.manifest.id => {
            let merged = schema::merge_defaults(&plugin.settings_defaults, &document.values);
            let values = schema::strip_secret_paths(&merged, &plugin.secret_fields);
            if values != merged {
                diagnostics.push("普通配置包含凭据字段，已忽略；请通过 setSecret 保存".into());
            }
            let mut issues = Vec::new();
            schema::validate_value(&plugin.settings_schema, &values, "values", &mut issues);
            if !issues.is_empty() {
                diagnostics.extend(issues);
            }
            (PluginSettingsDocument { values, ..document }, diagnostics)
        }
        Some(_) => {
            diagnostics.push("插件配置的 pluginId 与清单不一致，已使用默认值".into());
            fallback(plugin)
        }
        None => {
            diagnostics.push("插件配置损坏，已使用默认值并保留原文件".into());
            fallback(plugin)
        }
    }
}

fn fallback(plugin: &ValidatedPlugin) -> (PluginSettingsDocument, Vec<String>) {
    (
        PluginSettingsDocument {
            plugin_id: plugin.manifest.id.clone(),
            schema_version: plugin.manifest.settings_version,
            revision: 0,
            values: defaults_for(plugin),
            secret_refs: BTreeMap::new(),
        },
        Vec::new(),
    )
}

pub fn save(
    plugin: &ValidatedPlugin,
    values: Value,
    expected_revision: u64,
    document: &PluginSettingsDocument,
) -> HostResult<PluginSettingsDocument> {
    if document.revision != expected_revision {
        return Err(HostError::new(
            PLUGIN_CONFLICT,
            "插件配置已在其他窗口更新，请重新读取",
        ));
    }
    if !values.is_object() {
        return Err(HostError::new(PLUGIN_INVALID, "插件配置必须是对象"));
    }
    let mut issues = Vec::new();
    for field in &plugin.secret_fields {
        if find_field(&values, field).is_some() {
            issues.push(format!("{field}: 凭据字段必须通过 setSecret 保存"));
        }
    }
    schema::validate_value(&plugin.settings_schema, &values, "values", &mut issues);
    if !issues.is_empty() {
        return Err(HostError::with_detail(
            PLUGIN_INVALID,
            "插件配置校验失败",
            issues.join("；"),
        ));
    }
    let merged = schema::merge_defaults(&plugin.settings_defaults, &values);
    let next = PluginSettingsDocument {
        plugin_id: plugin.manifest.id.clone(),
        schema_version: plugin.manifest.settings_version,
        revision: document.revision + 1,
        values: merged,
        secret_refs: document.secret_refs.clone(),
    };
    persist(&next)?;
    Ok(next)
}

pub fn reset(
    plugin: &ValidatedPlugin,
    expected_revision: u64,
    document: &PluginSettingsDocument,
) -> HostResult<PluginSettingsDocument> {
    if document.revision != expected_revision {
        return Err(HostError::new(
            PLUGIN_CONFLICT,
            "插件配置已在其他窗口更新，请重新读取",
        ));
    }
    let next = PluginSettingsDocument {
        plugin_id: plugin.manifest.id.clone(),
        schema_version: plugin.manifest.settings_version,
        revision: document.revision + 1,
        values: defaults_for(plugin),
        secret_refs: document.secret_refs.clone(),
    };
    persist(&next)?;
    Ok(next)
}

pub fn persist(document: &PluginSettingsDocument) -> HostResult<()> {
    let dir = settings_dir();
    crate::paths::ensure(&dir)
        .map_err(|error| HostError::io(PLUGIN_IO, "无法创建插件配置目录", error))?;
    let path = settings_path(&document.plugin_id);
    let temp = temp_path(&path);
    let raw = serde_json::to_vec_pretty(document)
        .map_err(|error| HostError::io(PLUGIN_INVALID, "无法序列化插件配置", error))?;
    std::fs::write(&temp, raw)
        .map_err(|error| HostError::io(PLUGIN_IO, "无法写入插件配置", error))?;
    if let Err(error) = std::fs::rename(&temp, &path) {
        let _ = std::fs::remove_file(&temp);
        return Err(HostError::io(PLUGIN_IO, "无法替换插件配置", error));
    }
    Ok(())
}

fn temp_path(path: &Path) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    PathBuf::from(format!("{}.{stamp}.tmp", path.display()))
}

fn find_field<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = value;
    for part in path.split('.') {
        current = current.get(part)?;
    }
    Some(current)
}

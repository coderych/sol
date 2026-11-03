use serde_json::Value;

/// JSON Schema draft 2020-12 的最小可验证子集。
/// 插件配置只需要覆盖对象、数组、枚举与基础类型，复杂布局由 settingsEntry 提供。
pub fn validate_value(schema: &Value, value: &Value, path: &str, issues: &mut Vec<String>) {
    let Some(object) = schema.as_object() else {
        return;
    };
    if let Some(expected) = object.get("type")
        && !matches_type(expected, value)
    {
        issues.push(format!("{path}: 类型不符合 schema"));
        return;
    }
    if let Some(options) = object.get("enum").and_then(Value::as_array)
        && !options.iter().any(|option| option == value)
    {
        issues.push(format!("{path}: 不在允许的枚举值内"));
    }
    if let Some(constant) = object.get("const")
        && constant != value
    {
        issues.push(format!("{path}: 必须等于固定值"));
    }
    match value {
        Value::String(text) => {
            if let Some(min) = object.get("minLength").and_then(Value::as_u64)
                && (text.chars().count() as u64) < min
            {
                issues.push(format!("{path}: 长度不能少于 {min}"));
            }
            if let Some(max) = object.get("maxLength").and_then(Value::as_u64)
                && (text.chars().count() as u64) > max
            {
                issues.push(format!("{path}: 长度不能超过 {max}"));
            }
            if let Some(pattern) = object.get("pattern").and_then(Value::as_str) {
                match crate::plugins::manifest::compile_regex(pattern) {
                    Ok(regex) if !regex.is_match(text) => {
                        issues.push(format!("{path}: 不符合 pattern"));
                    }
                    Err(error) => issues.push(format!("{path}: pattern 无效（{error}）")),
                    _ => {}
                }
            }
        }
        Value::Number(number) => {
            if let Some(min) = object.get("minimum").and_then(Value::as_f64)
                && number.as_f64().is_some_and(|value| value < min)
            {
                issues.push(format!("{path}: 不能小于 {min}"));
            }
            if let Some(max) = object.get("maximum").and_then(Value::as_f64)
                && number.as_f64().is_some_and(|value| value > max)
            {
                issues.push(format!("{path}: 不能大于 {max}"));
            }
        }
        Value::Array(items) => {
            if let Some(min) = object.get("minItems").and_then(Value::as_u64)
                && (items.len() as u64) < min
            {
                issues.push(format!("{path}: 至少需要 {min} 项"));
            }
            if let Some(max) = object.get("maxItems").and_then(Value::as_u64)
                && (items.len() as u64) > max
            {
                issues.push(format!("{path}: 最多 {max} 项"));
            }
            if let Some(item_schema) = object.get("items") {
                for (index, item) in items.iter().enumerate() {
                    validate_value(item_schema, item, &format!("{path}[{index}]"), issues);
                }
            }
        }
        Value::Object(entries) => {
            if let Some(required) = object.get("required").and_then(Value::as_array) {
                for key in required.iter().filter_map(Value::as_str) {
                    if !entries.contains_key(key) {
                        issues.push(format!("{path}.{key}: 缺少必填字段"));
                    }
                }
            }
            let properties = object.get("properties").and_then(Value::as_object);
            for (key, entry) in entries {
                let child = format!("{path}.{key}");
                if let Some(property) = properties.and_then(|properties| properties.get(key)) {
                    validate_value(property, entry, &child, issues);
                    continue;
                }
                match object.get("additionalProperties") {
                    Some(Value::Bool(false)) => issues.push(format!("{child}: 不允许的字段")),
                    Some(Value::Object(_)) => {
                        validate_value(
                            object.get("additionalProperties").unwrap(),
                            entry,
                            &child,
                            issues,
                        );
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn matches_type(expected: &Value, value: &Value) -> bool {
    match expected {
        Value::String(name) => type_matches(name, value),
        Value::Array(names) => names
            .iter()
            .filter_map(Value::as_str)
            .any(|name| type_matches(name, value)),
        _ => true,
    }
}

fn type_matches(name: &str, value: &Value) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "number" => value.is_number(),
        _ => true,
    }
}

/// 收集 writeOnly + x-sol-secret 的稳定字段路径；普通配置不包含这些值。
pub fn collect_secret_fields(schema: &Value, path: &str, fields: &mut Vec<String>) {
    let Some(object) = schema.as_object() else {
        return;
    };
    if object.get("writeOnly").and_then(Value::as_bool) == Some(true)
        && object.get("x-sol-secret").and_then(Value::as_bool) == Some(true)
    {
        fields.push(path.to_string());
        return;
    }
    if let Some(properties) = object.get("properties").and_then(Value::as_object) {
        for (key, child) in properties {
            let child_path = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            collect_secret_fields(child, &child_path, fields);
        }
    }
    if let Some(items) = object.get("items") {
        collect_secret_fields(items, &format!("{path}[]"), fields);
    }
}

/// defaults 只补齐缺失字段；JSON Schema 的 default 注解不自动填值。
pub fn merge_defaults(defaults: &Value, values: &Value) -> Value {
    match (defaults, values) {
        (Value::Object(defaults), Value::Object(values)) => {
            let mut merged = values.clone();
            for (key, default) in defaults {
                let entry = merged.entry(key.clone()).or_insert_with(|| default.clone());
                if entry.is_object() && default.is_object() {
                    *entry = merge_defaults(default, entry);
                }
            }
            Value::Object(merged)
        }
        (_, values) => values.clone(),
    }
}

/// 从普通配置中剔除凭据字段，防止手工编辑文件后回显。
pub fn strip_secret_paths(value: &Value, fields: &[String]) -> Value {
    let mut stripped = value.clone();
    for field in fields {
        let parts: Vec<&str> = field.split('.').collect();
        strip_path(&mut stripped, &parts);
    }
    stripped
}

fn strip_path(value: &mut Value, parts: &[&str]) {
    let Some((head, rest)) = parts.split_first() else {
        return;
    };
    if rest.is_empty() {
        if let Some(map) = value.as_object_mut() {
            map.remove(*head);
        }
        return;
    }
    if let Some(next) = value.get_mut(*head) {
        strip_path(next, rest);
    }
}

/// 表单字段投影；宿主设置页按此顺序渲染基础控件。
pub fn form_fields(schema: &Value) -> Vec<FormField> {
    let Some(properties) = schema
        .as_object()
        .and_then(|object| object.get("properties"))
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    properties
        .iter()
        .filter_map(|(key, child)| {
            let object = child.as_object()?;
            let kind = object
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("string");
            let secret = object.get("writeOnly").and_then(Value::as_bool) == Some(true)
                && object.get("x-sol-secret").and_then(Value::as_bool) == Some(true);
            Some(FormField {
                key: key.clone(),
                title: object
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or(key)
                    .to_string(),
                kind: kind.to_string(),
                secret,
                options: object
                    .get("enum")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
                minimum: object.get("minimum").and_then(Value::as_f64),
                maximum: object.get("maximum").and_then(Value::as_f64),
            })
        })
        .collect()
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormField {
    pub key: String,
    pub title: String,
    pub kind: String,
    pub secret: bool,
    pub options: Vec<Value>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
}

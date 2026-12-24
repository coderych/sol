use crate::error::{HostError, HostResult};
use serde_json::{Map, Value, json};

#[derive(Debug)]
pub struct Compiled {
    pub schema: Value,
    pub form: Value,
    pub defaults: Value,
}

const MAX_FIELDS: usize = 128;
const MAX_DEPTH: usize = 4;
const FIELD_TYPES: &[&str] = &[
    "input", "number", "integer", "boolean", "select", "password", "list", "object",
];

fn invalid(message: impl Into<String>) -> HostError {
    HostError::new("INVALID_ARGUMENT", message)
}

pub fn compile(form: &Value) -> HostResult<Compiled> {
    let object = form
        .as_object()
        .ok_or_else(|| invalid("settingsSchema 必须是对象"))?;
    if object.keys().any(|key| key != "fields") {
        return Err(invalid("settingsSchema 包含未知属性"));
    }
    let fields = object
        .get("fields")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("settingsSchema.fields 必须是数组"))?;
    let compiled = compile_fields(fields, 0)?;
    Ok(Compiled {
        schema: compiled.schema,
        form: json!({"fields": fields}),
        defaults: compiled.defaults,
    })
}

struct Fields {
    schema: Value,
    defaults: Value,
}

struct Field {
    schema: Value,
    default: Option<Value>,
    required: bool,
}

fn compile_fields(fields: &[Value], depth: usize) -> HostResult<Fields> {
    if depth > MAX_DEPTH {
        return Err(invalid("settingsSchema 嵌套层数过深"));
    }
    if fields.len() > MAX_FIELDS {
        return Err(invalid("settingsSchema 字段过多"));
    }
    let mut properties = Map::new();
    let mut defaults = Map::new();
    let mut required = Vec::new();
    for field in fields {
        let key = field_key(field)?;
        if properties.contains_key(&key) {
            return Err(invalid(format!("字段 key 重复：{key}")));
        }
        let compiled = compile_field(field, &key, depth)?;
        properties.insert(key.clone(), compiled.schema);
        if let Some(default) = compiled.default {
            defaults.insert(key.clone(), default);
        }
        if compiled.required {
            required.push(json!(key));
        }
    }
    let mut schema = Map::new();
    schema.insert("type".into(), json!("object"));
    schema.insert("properties".into(), Value::Object(properties));
    if !required.is_empty() {
        schema.insert("required".into(), Value::Array(required));
    }
    schema.insert("additionalProperties".into(), json!(false));
    Ok(Fields {
        schema: Value::Object(schema),
        defaults: Value::Object(defaults),
    })
}

fn field_key(field: &Value) -> HostResult<String> {
    let key = field
        .as_object()
        .and_then(|map| map.get("key"))
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("字段必须声明 key"))?;
    if key.is_empty()
        || key.len() > 64
        || !key
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
    {
        return Err(invalid(
            "字段 key 只能包含字母、数字、横线和下划线，最长 64 字符",
        ));
    }
    Ok(key.into())
}

fn valid_locale(value: &str) -> bool {
    let mut parts = value.split('-');
    let Some(language) = parts.next() else {
        return false;
    };
    (2..=8).contains(&language.len())
        && language
            .chars()
            .all(|character| character.is_ascii_alphabetic())
        && parts.all(|part| {
            (1..=8).contains(&part.len())
                && part
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric())
        })
}

fn localized_value(
    value: &Value,
    name: &str,
    limit: usize,
    key: &str,
    required: bool,
) -> HostResult<Value> {
    match value {
        Value::String(text) if text.len() <= limit && (!required || !text.trim().is_empty()) => {
            Ok(value.clone())
        }
        Value::Object(entries) if !entries.is_empty() && entries.len() <= 16 => {
            for (locale, text) in entries {
                if !valid_locale(locale) {
                    return Err(invalid(format!(
                        "字段 {key} 的 {name} 使用了无效语言标记 {locale}"
                    )));
                }
                let Some(text) = text.as_str() else {
                    return Err(invalid(format!("字段 {key} 的 {name} 翻译必须是字符串")));
                };
                if text.trim().is_empty() || text.len() > limit {
                    return Err(invalid(format!(
                        "字段 {key} 的 {name} 翻译必须非空且不超过 {limit} 字符"
                    )));
                }
            }
            Ok(value.clone())
        }
        _ => Err(invalid(format!(
            "字段 {key} 的 {name} 必须是字符串或不超过 16 种语言的对象，每种语言不超过 {limit} 字符"
        ))),
    }
}

fn localized_text(
    map: &Map<String, Value>,
    name: &str,
    limit: usize,
    key: &str,
) -> HostResult<Option<Value>> {
    map.get(name)
        .map(|value| localized_value(value, name, limit, key, false))
        .transpose()
}

fn representative_text(value: &Value) -> &str {
    if let Some(text) = value.as_str() {
        return text;
    }
    let entries = value.as_object().expect("已校验的本地化对象");
    ["zh-CN", "en-US"]
        .iter()
        .find_map(|locale| entries.get(*locale).and_then(Value::as_str))
        .or_else(|| entries.values().find_map(Value::as_str))
        .unwrap_or_default()
}

fn flag(map: &Map<String, Value>, name: &str, key: &str) -> HostResult<bool> {
    match map.get(name) {
        None => Ok(false),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| invalid(format!("字段 {key} 的 {name} 必须是布尔值"))),
    }
}

fn span(map: &Map<String, Value>, key: &str) -> HostResult<()> {
    match map.get("span") {
        None => Ok(()),
        Some(value) => match value.as_u64() {
            Some(1..=12) => Ok(()),
            _ => Err(invalid(format!("字段 {key} 的 span 必须是 1–12 的整数"))),
        },
    }
}

fn layout(map: &Map<String, Value>, key: &str) -> HostResult<()> {
    match map.get("layout") {
        None => Ok(()),
        Some(value) => match value.as_str() {
            Some("inline" | "vertical") => Ok(()),
            _ => Err(invalid(format!(
                "字段 {key} 的 layout 必须是 inline 或 vertical"
            ))),
        },
    }
}

fn sync_scope(map: &Map<String, Value>, key: &str) -> HostResult<()> {
    match map.get("syncScope") {
        None => Ok(()),
        Some(value) => match value.as_str() {
            Some("global" | "device" | "local") => Ok(()),
            _ => Err(invalid(format!(
                "字段 {key} 的 syncScope 必须是 global、device 或 local"
            ))),
        },
    }
}

fn compile_field(field: &Value, key: &str, depth: usize) -> HostResult<Field> {
    let map = field
        .as_object()
        .ok_or_else(|| invalid(format!("字段 {key} 必须是对象")))?;
    let kind = map
        .get("type")
        .and_then(Value::as_str)
        .filter(|kind| FIELD_TYPES.contains(kind))
        .ok_or_else(|| invalid(format!("字段 {key} 的 type 无效")))?;
    let allowed: &[&str] = match kind {
        "input" => &[
            "key",
            "type",
            "label",
            "description",
            "span",
            "layout",
            "hidden",
            "syncScope",
            "value",
            "required",
            "minLength",
            "maxLength",
        ],
        "number" | "integer" => &[
            "key",
            "type",
            "label",
            "description",
            "span",
            "layout",
            "hidden",
            "syncScope",
            "value",
            "required",
            "min",
            "max",
            "step",
        ],
        "boolean" => &[
            "key",
            "type",
            "label",
            "description",
            "span",
            "layout",
            "hidden",
            "syncScope",
            "value",
            "required",
        ],
        "select" => &[
            "key",
            "type",
            "label",
            "description",
            "span",
            "layout",
            "hidden",
            "syncScope",
            "value",
            "required",
            "options",
        ],
        "password" => &[
            "key",
            "type",
            "label",
            "description",
            "span",
            "layout",
            "hidden",
            "syncScope",
            "value",
            "required",
            "minLength",
            "maxLength",
        ],
        "list" => &[
            "key",
            "type",
            "label",
            "description",
            "span",
            "hidden",
            "syncScope",
            "required",
            "item",
            "maxItems",
            "addLabel",
        ],
        "object" => &[
            "key",
            "type",
            "label",
            "description",
            "span",
            "hidden",
            "syncScope",
            "required",
            "fields",
        ],
        _ => unreachable!(),
    };
    for name in map.keys() {
        if !allowed.contains(&name.as_str()) {
            return Err(invalid(format!("字段 {key} 包含未知属性 {name}")));
        }
    }
    let label = localized_text(map, "label", 80, key)?;
    let description = localized_text(map, "description", 500, key)?;
    span(map, key)?;
    layout(map, key)?;
    sync_scope(map, key)?;
    let hidden = flag(map, "hidden", key)?;
    let required = flag(map, "required", key)?;
    let mut schema = Map::new();
    if let Some(label) = &label {
        schema.insert("title".into(), json!(representative_text(label)));
    }
    if let Some(description) = &description {
        schema.insert(
            "description".into(),
            json!(representative_text(description)),
        );
    }
    match kind {
        "input" => {
            let mut minimum_length = None;
            let mut maximum_length = None;
            for name in ["minLength", "maxLength"] {
                if let Some(value) = map.get(name) {
                    let value = value
                        .as_u64()
                        .filter(|value| *value <= 8192)
                        .ok_or_else(|| invalid(format!("字段 {key} 的 {name} 无效")))?;
                    if name == "minLength" {
                        minimum_length = Some(value);
                    } else {
                        maximum_length = Some(value);
                    }
                }
            }
            if let (Some(minimum), Some(maximum)) = (minimum_length, maximum_length)
                && minimum > maximum
            {
                return Err(invalid(format!(
                    "字段 {key} 的 minLength 不能大于 maxLength"
                )));
            }
            let value = match map.get("value") {
                None => String::new(),
                Some(value) => value
                    .as_str()
                    .ok_or_else(|| invalid(format!("字段 {key} 的 value 必须是字符串")))?
                    .to_owned(),
            };
            if value.len() > maximum_length.unwrap_or(u64::MAX) as usize {
                return Err(invalid(format!("字段 {key} 的 value 超过 maxLength")));
            }
            schema.insert("type".into(), json!("string"));
            if let Some(minimum) = minimum_length {
                schema.insert("minLength".into(), json!(minimum));
            }
            if let Some(maximum) = maximum_length {
                schema.insert("maxLength".into(), json!(maximum));
            }
            Ok(Field {
                schema: Value::Object(schema),
                default: Some(json!(value)),
                required,
            })
        }
        "number" | "integer" => {
            let integer = kind == "integer";
            let mut minimum = None;
            let mut maximum = None;
            for name in ["min", "max"] {
                if let Some(value) = map.get(name) {
                    let number = if integer {
                        value.as_i64().map(NumberValue::Integer)
                    } else {
                        value
                            .as_f64()
                            .filter(|value| value.is_finite())
                            .map(NumberValue::Float)
                    }
                    .ok_or_else(|| {
                        invalid(format!(
                            "字段 {key} 的 {name} 必须是{}",
                            if integer { "整数" } else { "数字" }
                        ))
                    })?;
                    if name == "min" {
                        minimum = Some(number);
                    } else {
                        maximum = Some(number);
                    }
                }
            }
            if let (Some(minimum), Some(maximum)) = (&minimum, &maximum)
                && minimum.value() > maximum.value()
            {
                return Err(invalid(format!("字段 {key} 的 min 不能大于 max")));
            }
            let value = match map.get("value") {
                None => None,
                Some(value) if integer => Some(
                    value
                        .as_i64()
                        .map(|value| json!(value))
                        .ok_or_else(|| invalid(format!("字段 {key} 的 value 必须是整数")))?,
                ),
                Some(value) => Some(
                    value
                        .as_f64()
                        .filter(|value| value.is_finite())
                        .map(|value| json!(value))
                        .ok_or_else(|| invalid(format!("字段 {key} 的 value 必须是数字")))?,
                ),
            };
            let default = value.unwrap_or_else(|| {
                if integer {
                    match (&minimum, &maximum) {
                        (Some(NumberValue::Integer(min)), _) => json!(min),
                        (None, Some(NumberValue::Integer(max))) if *max < 0 => json!(max),
                        _ => json!(0),
                    }
                } else {
                    match (&minimum, &maximum) {
                        (Some(NumberValue::Float(min)), _) => json!(min),
                        (None, Some(NumberValue::Float(max))) if *max < 0.0 => json!(max),
                        _ => json!(0),
                    }
                }
            });
            if let Some(value) = default.as_f64()
                && (minimum.as_ref().is_some_and(|min| value < min.value())
                    || maximum.as_ref().is_some_and(|max| value > max.value()))
            {
                return Err(invalid(format!(
                    "字段 {key} 的 value 必须在 min 和 max 之间"
                )));
            }
            schema.insert(
                "type".into(),
                json!(if integer { "integer" } else { "number" }),
            );
            if let Some(minimum) = minimum {
                schema.insert("minimum".into(), minimum.to_json());
            }
            if let Some(maximum) = maximum {
                schema.insert("maximum".into(), maximum.to_json());
            }
            Ok(Field {
                schema: Value::Object(schema),
                default: Some(default),
                required,
            })
        }
        "boolean" => {
            let value = match map.get("value") {
                None => false,
                Some(value) => value
                    .as_bool()
                    .ok_or_else(|| invalid(format!("字段 {key} 的 value 必须是布尔值")))?,
            };
            schema.insert("type".into(), json!("boolean"));
            Ok(Field {
                schema: Value::Object(schema),
                default: Some(json!(value)),
                required,
            })
        }
        "select" => {
            let options = map
                .get("options")
                .and_then(Value::as_array)
                .filter(|options| (1..=64).contains(&options.len()))
                .ok_or_else(|| invalid(format!("字段 {key} 的 options 必须是 1–64 项数组")))?;
            let mut values = Vec::new();
            for option in options {
                let option = option
                    .as_object()
                    .ok_or_else(|| invalid(format!("字段 {key} 的 options 项必须是对象")))?;
                if option
                    .keys()
                    .any(|name| !matches!(name.as_str(), "label" | "value"))
                {
                    return Err(invalid(format!("字段 {key} 的 options 项包含未知属性")));
                }
                let value = option
                    .get("value")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty() && value.len() <= 200)
                    .ok_or_else(|| invalid(format!("字段 {key} 的 options.value 无效")))?;
                if !option.contains_key("label")
                    || localized_text(option, "label", 80, key)?.is_none()
                {
                    return Err(invalid(format!("字段 {key} 的 options.label 无效")));
                }
                if values.iter().any(|existing| existing == value) {
                    return Err(invalid(format!("字段 {key} 的 options.value 不能重复")));
                }
                values.push(value.to_owned());
            }
            let value = match map.get("value") {
                None => values[0].clone(),
                Some(value) => {
                    let value = value
                        .as_str()
                        .filter(|value| values.iter().any(|option| option == value))
                        .ok_or_else(|| {
                            invalid(format!("字段 {key} 的 value 必须是 options 中的选项"))
                        })?;
                    value.to_owned()
                }
            };
            schema.insert("type".into(), json!("string"));
            schema.insert("enum".into(), json!(values));
            Ok(Field {
                schema: Value::Object(schema),
                default: Some(json!(value)),
                required,
            })
        }
        "password" => {
            if hidden {
                return Err(invalid(format!("字段 {key} 是密码字段，不能隐藏")));
            }
            if map.contains_key("value") {
                return Err(invalid(format!("字段 {key} 是密码字段，不能设置默认值")));
            }
            if required {
                return Err(invalid(format!("字段 {key} 是密码字段，不能标记必填")));
            }
            let mut minimum_length = None;
            let mut maximum_length = None;
            for name in ["minLength", "maxLength"] {
                if let Some(value) = map.get(name) {
                    let value = value
                        .as_u64()
                        .filter(|value| *value <= 8192)
                        .ok_or_else(|| invalid(format!("字段 {key} 的 {name} 无效")))?;
                    if name == "minLength" {
                        minimum_length = Some(value);
                    } else {
                        maximum_length = Some(value);
                    }
                }
            }
            if let (Some(minimum), Some(maximum)) = (minimum_length, maximum_length)
                && minimum > maximum
            {
                return Err(invalid(format!(
                    "字段 {key} 的 minLength 不能大于 maxLength"
                )));
            }
            schema.insert("type".into(), json!("string"));
            schema.insert("writeOnly".into(), json!(true));
            schema.insert("x-sol-secret".into(), json!(true));
            if let Some(minimum) = minimum_length {
                schema.insert("minLength".into(), json!(minimum));
            }
            if let Some(maximum) = maximum_length {
                schema.insert("maxLength".into(), json!(maximum));
            }
            Ok(Field {
                schema: Value::Object(schema),
                default: None,
                required: false,
            })
        }
        "list" => {
            let max_items = match map.get("maxItems") {
                None => 32,
                Some(value) => value
                    .as_u64()
                    .filter(|value| (1..=32).contains(value))
                    .ok_or_else(|| invalid(format!("字段 {key} 的 maxItems 必须是 1–32 的整数")))?,
            };
            if let Some(add_label) = map.get("addLabel") {
                localized_value(add_label, "addLabel", 40, key, true)
                    .map_err(|_| invalid(format!("字段 {key} 的 addLabel 无效")))?;
            }
            let item = map
                .get("item")
                .and_then(Value::as_object)
                .ok_or_else(|| invalid(format!("list 字段 {key} 必须声明 item")))?;
            if item
                .keys()
                .any(|name| !matches!(name.as_str(), "title" | "fields"))
            {
                return Err(invalid(format!("字段 {key} 的 item 包含未知属性")));
            }
            if let Some(title) = item.get("title") {
                localized_value(title, "title", 80, key, true)
                    .map_err(|_| invalid(format!("字段 {key} 的 item.title 无效")))?;
            }
            let item_fields = item
                .get("fields")
                .and_then(Value::as_array)
                .filter(|fields| !fields.is_empty())
                .ok_or_else(|| invalid(format!("list 字段 {key} 的 item.fields 必须是非空数组")))?;
            for item_field in item_fields {
                if field_key(item_field)? == "id" {
                    return Err(invalid(format!(
                        "list 字段 {key} 的列表项不能使用保留 key id"
                    )));
                }
            }
            let compiled = compile_fields(item_fields, depth + 1)?;
            let mut properties = Map::new();
            properties.insert("id".into(), json!({"type":"string","maxLength":64}));
            if let Some(Value::Object(fields)) = compiled.schema.get("properties") {
                properties.extend(fields.clone());
            }
            let mut item_required = vec![json!("id")];
            if let Some(Value::Array(fields)) = compiled.schema.get("required") {
                item_required.extend(fields.clone());
            }
            let items = json!({
                "type":"object",
                "properties":Value::Object(properties),
                "required":Value::Array(item_required),
                "additionalProperties":false
            });
            schema.insert("type".into(), json!("array"));
            schema.insert("maxItems".into(), json!(max_items));
            schema.insert("x-sol-list".into(), json!({"id":"id"}));
            schema.insert("items".into(), items);
            Ok(Field {
                schema: Value::Object(schema),
                default: Some(json!([])),
                required,
            })
        }
        "object" => {
            let fields = map
                .get("fields")
                .and_then(Value::as_array)
                .ok_or_else(|| invalid(format!("object 字段 {key} 必须声明 fields 数组")))?;
            let compiled = compile_fields(fields, depth + 1)?;
            schema.insert("type".into(), json!("object"));
            schema.insert(
                "properties".into(),
                compiled
                    .schema
                    .get("properties")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            );
            if let Some(required_fields) = compiled.schema.get("required") {
                schema.insert("required".into(), required_fields.clone());
            }
            schema.insert("additionalProperties".into(), json!(false));
            Ok(Field {
                schema: Value::Object(schema),
                default: Some(compiled.defaults),
                required,
            })
        }
        _ => unreachable!(),
    }
}

#[derive(Clone, Copy)]
enum NumberValue {
    Integer(i64),
    Float(f64),
}

impl NumberValue {
    fn value(self) -> f64 {
        match self {
            NumberValue::Integer(value) => value as f64,
            NumberValue::Float(value) => value,
        }
    }

    fn to_json(self) -> Value {
        match self {
            NumberValue::Integer(value) => json!(value),
            NumberValue::Float(value) => json!(value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({"fields":[
            {"key":"target","type":"select","label":"目标语言","span":6,"value":"zh-CN",
             "options":[{"label":"简体中文","value":"zh-CN"},{"label":"英语","value":"en"}]},
            {"key":"engine","type":"input","hidden":true,"value":"google"},
            {"key":"limit","type":"integer","label":"条数","min":10,"max":200,"value":60},
            {"key":"enabled","type":"boolean","value":true},
            {"key":"token","type":"password","label":"API Key"},
            {"key":"providers","type":"list","label":"供应商","addLabel":"添加供应商","maxItems":8,
             "item":{"title":"供应商","fields":[
                {"key":"name","type":"input","label":"名称","maxLength":40,"required":true},
                {"key":"format","type":"select","label":"接口格式","value":"openai",
                 "options":[{"label":"OpenAI 兼容","value":"openai"},{"label":"Anthropic","value":"anthropic"}]},
                {"key":"apiKey","type":"password","label":"API Key"}
             ]}},
            {"key":"service","type":"object","label":"服务","fields":[
                {"key":"url","type":"input","value":"https://example.com"},
                {"key":"token","type":"password","label":"Token"}
            ]}
        ]})
    }

    #[test]
    fn compiles_form_fields_into_schema_and_defaults() {
        let compiled = compile(&sample()).unwrap();
        let schema = &compiled.schema;
        assert_eq!(schema["type"], json!("object"));
        assert_eq!(schema["additionalProperties"], json!(false));
        assert_eq!(
            schema["properties"]["target"]["enum"],
            json!(["zh-CN", "en"])
        );
        assert_eq!(schema["properties"]["target"]["title"], json!("目标语言"));
        assert_eq!(schema["properties"]["engine"]["type"], json!("string"));
        assert_eq!(schema["properties"]["limit"]["type"], json!("integer"));
        assert_eq!(schema["properties"]["limit"]["minimum"], json!(10));
        assert_eq!(schema["properties"]["enabled"]["type"], json!("boolean"));
        assert_eq!(schema["properties"]["token"]["writeOnly"], json!(true));
        assert_eq!(schema["properties"]["token"]["x-sol-secret"], json!(true));
        let list = &schema["properties"]["providers"];
        assert_eq!(list["type"], json!("array"));
        assert_eq!(list["maxItems"], json!(8));
        assert_eq!(list["x-sol-list"]["id"], json!("id"));
        assert_eq!(list["items"]["type"], json!("object"));
        assert_eq!(list["items"]["required"], json!(["id", "name"]));
        assert_eq!(list["items"]["properties"]["id"]["type"], json!("string"));
        assert_eq!(
            list["items"]["properties"]["apiKey"]["x-sol-secret"],
            json!(true)
        );
        let service = &schema["properties"]["service"];
        assert_eq!(service["type"], json!("object"));
        assert_eq!(service["properties"]["url"]["type"], json!("string"));
        assert_eq!(service["properties"]["token"]["x-sol-secret"], json!(true));
        assert_eq!(
            compiled.defaults,
            json!({
                "target": "zh-CN",
                "engine": "google",
                "limit": 60,
                "enabled": true,
                "providers": [],
                "service": { "url": "https://example.com" }
            })
        );
        assert_eq!(compiled.form, sample());
    }

    #[test]
    fn accepts_localized_text_and_preserves_authoring_form() {
        let form = json!({"fields":[
            {"key":"target","type":"select",
             "label":{"zh-CN":"目标语言","en-US":"Target language"},
             "description":{"en-US":"Language used for results"},
             "options":[{"label":{"zh-CN":"简体中文","en-US":"Simplified Chinese"},"value":"zh-CN"}]},
            {"key":"providers","type":"list",
             "label":{"zh-CN":"供应商"},
             "addLabel":{"en-US":"Add provider"},
             "item":{"title":{"zh-CN":"供应商"},"fields":[
                {"key":"name","type":"input","label":{"en-US":"Name"}}
             ]}}
        ]});
        let compiled = compile(&form).expect("localized text should compile");
        assert_eq!(compiled.form, form);
        assert_eq!(
            compiled.schema["properties"]["target"]["title"],
            json!("目标语言")
        );
        assert_eq!(
            compiled.schema["properties"]["target"]["description"],
            json!("Language used for results")
        );
    }

    #[test]
    fn rejects_invalid_localized_text() {
        let reject = |mutate: fn(&mut Value), message: &str| {
            let mut form = json!({"fields":[
                {"key":"name","type":"input","label":{"zh-CN":"名称"}},
                {"key":"providers","type":"list","addLabel":{"zh-CN":"添加"},
                 "item":{"title":{"zh-CN":"供应商"},"fields":[{"key":"name","type":"input"}]}}
            ]});
            mutate(&mut form);
            let error = compile(&form).unwrap_err();
            assert!(
                error.message.contains(message),
                "{}: {}",
                message,
                error.message
            );
        };
        reject(|form| form["fields"][0]["label"] = json!({}), "label");
        reject(
            |form| form["fields"][0]["label"] = json!({"zh-CN": ""}),
            "label",
        );
        reject(
            |form| form["fields"][0]["label"] = json!({"zh-CN": 1}),
            "label",
        );
        reject(
            |form| form["fields"][0]["label"] = json!({"zh_CN": "名称"}),
            "label",
        );
        reject(
            |form| form["fields"][0]["label"] = json!({"zh-CN": "标".repeat(81)}),
            "label",
        );
        reject(
            |form| {
                form["fields"][0]["label"] = json!({
                    "aa":"名称","ab":"名称","ac":"名称","ad":"名称","ae":"名称",
                    "af":"名称","ag":"名称","ah":"名称","ai":"名称","aj":"名称",
                    "ak":"名称","al":"名称","am":"名称","an":"名称","ao":"名称",
                    "ap":"名称","aq":"名称"
                })
            },
            "label",
        );
        reject(|form| form["fields"][1]["addLabel"] = json!({}), "addLabel");
        reject(
            |form| form["fields"][1]["item"]["title"] = json!({"zh-CN": ""}),
            "title",
        );
        reject(
            |form| {
                form["fields"].as_array_mut().unwrap().push(json!({
                    "key":"target","type":"select","options":[{"label":{},"value":"a"}]
                }))
            },
            "label",
        );
    }

    #[test]
    fn rejects_legacy_language_table() {
        let form = json!({
            "languages": {"zh-CN": {"target.label": "目标语言"}},
            "fields": [{"key": "target", "type": "input"}]
        });
        let error = compile(&form).unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(error.message.contains("未知属性"));
    }

    #[test]
    fn rejects_invalid_field_definitions() {
        let reject = |mutate: fn(&mut Value), message: &str| {
            let mut form = sample();
            mutate(&mut form);
            let error = compile(&form).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT");
            assert!(
                error.message.contains(message),
                "{}: {}",
                message,
                error.message
            );
        };
        reject(|form| form["fields"][0]["unknown"] = json!(1), "未知");
        reject(|form| form["fields"][1]["key"] = json!("target"), "重复");
        reject(|form| form["fields"][1]["key"] = json!("bad.key"), "key");
        reject(|form| form["fields"][1]["type"] = json!("date"), "type");
        reject(|form| form["fields"][0]["span"] = json!(13), "span");
        reject(|form| form["fields"][4]["hidden"] = json!(true), "隐藏");
        reject(
            |form| form["fields"][4]["value"] = json!("secret"),
            "默认值",
        );
        reject(|form| form["fields"][0]["options"] = json!([]), "options");
        reject(|form| form["fields"][0]["value"] = json!("ja"), "选项");
        reject(|form| form["fields"][2]["value"] = json!(1.5), "整数");
        reject(
            |form| {
                form["fields"][5].as_object_mut().unwrap().remove("item");
            },
            "item",
        );
        reject(
            |form| form["fields"][5]["item"]["fields"][0]["key"] = json!("id"),
            "id",
        );
        reject(|form| form["fields"][5]["maxItems"] = json!(33), "maxItems");
        reject(|form| form["fields"][2]["min"] = json!(300), "min");
        reject(|form| form["fields"][2]["label"] = json!(1), "label");
        reject(
            |form| form["fields"][6]["fields"][0]["unexpected"] = json!(1),
            "未知",
        );
    }

    #[test]
    fn password_fields_accept_length_bounds() {
        let compiled = compile(&json!({"fields":[{
            "key":"token","type":"password","label":"API Key","minLength":4,"maxLength":64
        }]}))
        .unwrap();
        let token = &compiled.schema["properties"]["token"];
        assert_eq!(token["minLength"], json!(4));
        assert_eq!(token["maxLength"], json!(64));
        assert_eq!(token["writeOnly"], json!(true));
        let error = compile(&json!({"fields":[{
            "key":"token","type":"password","minLength":10,"maxLength":4
        }]}))
        .unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(error.message.contains("minLength"));
    }
}

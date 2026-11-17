use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{HostError, HostResult};

pub const SCHEMA: &str =
    include_str!("../../../../../packages/core/src/contracts/plugin-manifest.schema.json");

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    pub code: String,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub icon: Option<String>,
    pub runtime: Option<String>,
    pub handler: Option<String>,
    pub entry: Option<String>,
    pub presentation: Option<String>,
    pub instance: Option<String>,
    pub detachable: Option<bool>,
    pub after_success: Option<String>,
    pub role: Option<String>,
    pub matches: Option<Vec<Value>>,
    pub args_schema: Option<Value>,
    pub result_schema: Option<Value>,
    pub items_setting: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub schema_version: u32,
    pub api_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub icon: String,
    pub min_host_version: Option<String>,
    pub settings_schema: Value,
    pub settings_version: u32,
    pub settings_defaults: Value,
    pub settings_entry: Option<String>,
    pub permissions: Vec<String>,
    #[serde(default)]
    pub scopes: Value,
    pub commands: Vec<Command>,
    #[serde(default)]
    pub command_templates: Vec<Command>,
}

#[derive(Clone, Debug)]
pub struct Package {
    pub root: PathBuf,
    pub manifest: Manifest,
}

fn invalid(message: impl Into<String>) -> HostError {
    HostError::new("INVALID_ARGUMENT", message)
}

pub fn validate_schema(schema: &Value, value: &Value) -> HostResult<()> {
    reject_external_references(schema)?;
    let validator = jsonschema::draft202012::new(schema)
        .map_err(|_| invalid("JSON Schema 无效或引用不可用"))?;
    if let Some(error) = validator.iter_errors(value).next() {
        // 不返回 validator 的原始错误文本，避免把实例中的凭据带入错误。
        return Err(invalid(format!(
            "{}: 值不符合 schema",
            error.instance_path()
        )));
    }
    Ok(())
}

fn reject_external_references(value: &Value) -> HostResult<()> {
    match value {
        Value::Object(map) => {
            if map
                .get("$ref")
                .and_then(Value::as_str)
                .is_some_and(|value| !value.starts_with('#'))
            {
                return Err(invalid("schema 只允许文档内引用"));
            }
            for child in map.values() {
                reject_external_references(child)?;
            }
        }
        Value::Array(items) => {
            for child in items {
                reject_external_references(child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn relative_path(value: &str) -> HostResult<PathBuf> {
    if value.is_empty() || value.contains(['\\', ':', '\0']) {
        return Err(invalid("必须使用包内相对路径"));
    }
    let path = Path::new(value);
    if path
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
        || value
            .split('/')
            .any(|part| part == "." || part == ".." || part.is_empty())
    {
        return Err(invalid("路径越界或格式无效"));
    }
    Ok(path.to_path_buf())
}

pub fn resolve(root: &Path, value: &str) -> HostResult<PathBuf> {
    let relative = relative_path(value)?;
    let path = root.join(&relative);
    let canonical = path
        .canonicalize()
        .map_err(|_| invalid(format!("{value}: 文件不存在")))?;
    if !canonical.starts_with(root) || !canonical.is_file() {
        return Err(invalid(format!("{value}: 不属于插件包")));
    }
    let mut parent = root.to_path_buf();
    for part in relative.components() {
        parent.push(part);
        if std::fs::symlink_metadata(&parent)
            .map_err(|_| invalid("资源无法读取"))?
            .file_type()
            .is_symlink()
        {
            return Err(invalid("插件资源不允许符号链接"));
        }
    }
    Ok(canonical)
}

pub fn load(root: &Path, host_version: &str) -> HostResult<Package> {
    let root = root.canonicalize().map_err(|_| invalid("插件目录不存在"))?;
    let raw = std::fs::read(resolve(&root, "sol.plugin.json")?)
        .map_err(|_| invalid("无法读取插件清单"))?;
    if raw.len() > 1024 * 1024 {
        return Err(invalid("插件清单过大"));
    }
    let value: Value =
        serde_json::from_slice(&raw).map_err(|_| invalid("sol.plugin.json: JSON 无效"))?;
    validate_schema(
        &serde_json::from_str(SCHEMA).expect("内置清单 schema"),
        &value,
    )?;
    let manifest: Manifest = serde_json::from_value(value).map_err(|_| invalid("清单字段无效"))?;
    semver::Version::parse(&manifest.version).map_err(|_| invalid("version: 必须是 SemVer"))?;
    if let Some(minimum) = &manifest.min_host_version {
        let minimum = semver::Version::parse(minimum)
            .map_err(|_| invalid("minHostVersion: 必须是 SemVer"))?;
        if semver::Version::parse(host_version).map_err(|_| invalid("宿主版本无效"))? < minimum
        {
            return Err(invalid("minHostVersion: 请升级 Sol"));
        }
    }
    validate_icon(&root, &manifest.icon)?;
    if let Some(entry) = &manifest.settings_entry {
        validate_entry(&root, entry, "html")?;
    }
    let mut codes = HashSet::new();
    for (index, command) in manifest
        .commands
        .iter()
        .chain(&manifest.command_templates)
        .enumerate()
    {
        if !codes.insert(&command.code) {
            return Err(invalid(format!("commands[{index}].code: 重复 code")));
        }
        validate_command(&root, &manifest, command)?;
    }
    super::config::validate_secrets(&manifest.settings_schema)?;
    super::http::validate(&manifest)?;
    super::command_calls::validate_scopes(&manifest)?;
    validate_schema(
        &super::config::ordinary_schema(&manifest.settings_schema),
        &manifest.settings_defaults,
    )?;
    scan(&root)?;
    Ok(Package { root, manifest })
}

fn validate_entry(root: &Path, entry: &str, extension: &str) -> HostResult<()> {
    let path = resolve(root, entry)?;
    if path.extension().and_then(|value| value.to_str()) != Some(extension) {
        return Err(invalid(format!("{entry}: 入口扩展名必须是 {extension}")));
    }
    let bytes = std::fs::read(&path).map_err(|_| invalid("入口无法读取"))?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err(invalid("入口文件过大"));
    }
    if extension == "js" {
        let source =
            std::str::from_utf8(&bytes).map_err(|_| invalid("runtime: 必须是 UTF-8 JS"))?;
        let imports = regex::Regex::new(
            r#"(?m)(?:^|[;\n])\s*(?:import\s|export\s)|\b(?:import|require)\s*\("#,
        )
        .expect("内置正则");
        if imports.is_match(source) {
            return Err(invalid("runtime: 必须是无外部模块的自包含 bundle"));
        }
    }
    Ok(())
}

fn validate_command(root: &Path, manifest: &Manifest, command: &Command) -> HostResult<()> {
    if command.kind == "script" {
        if command.entry.is_some()
            || command.presentation.is_some()
            || command.instance.is_some()
            || command.detachable.is_some()
        {
            return Err(invalid(format!("{}: script 不允许 UI 字段", command.code)));
        }
        let runtime = command
            .runtime
            .as_deref()
            .ok_or_else(|| invalid("runtime: script 必填"))?;
        if command
            .handler
            .as_deref()
            .is_none_or(|handler| handler.trim().is_empty())
        {
            return Err(invalid("handler: script 必填"));
        }
        validate_entry(root, runtime, "js")?;
    } else {
        if command.runtime.is_some() || command.handler.is_some() || command.after_success.is_some()
        {
            return Err(invalid(format!("{}: ui 不允许 script 字段", command.code)));
        }
        validate_entry(
            root,
            command
                .entry
                .as_deref()
                .ok_or_else(|| invalid("entry: ui 必填"))?,
            "html",
        )?;
        let presentation = command.presentation.as_deref().unwrap_or("embedded");
        if command.detachable.is_some() && presentation != "embedded" {
            return Err(invalid("detachable: 仅 embedded 可配置"));
        }
        if presentation == "overlay"
            && (command.instance.as_deref() == Some("multiple")
                || !manifest.permissions.iter().any(|permission| {
                    matches!(permission.as_str(), "screen:capture" | "screen:record")
                }))
        {
            return Err(invalid("overlay: 需要捕获/录制权限且仅限 single"));
        }
    }
    if let Some(icon) = &command.icon {
        validate_icon(root, icon)?;
    }
    for rule in command.matches.iter().flatten() {
        validate_match(rule)?;
    }
    for schema in [command.args_schema.as_ref(), command.result_schema.as_ref()]
        .into_iter()
        .flatten()
    {
        reject_external_references(schema)?;
        jsonschema::draft202012::new(schema).map_err(|_| invalid("指令参数/结果 schema 无效"))?;
    }
    Ok(())
}

pub fn validate_match(rule: &Value) -> HostResult<()> {
    let schema: Value = serde_json::from_str(SCHEMA).expect("内置清单 schema");
    validate_schema(
        &json!({"$defs": schema["$defs"], "$ref": "#/$defs/match"}),
        rule,
    )?;
    for suffix in ["Length", "Count", "Width", "Height"] {
        if let (Some(min), Some(max)) = (
            rule[format!("min{suffix}")].as_u64(),
            rule[format!("max{suffix}")].as_u64(),
        ) && min > max
        {
            return Err(invalid(format!("min{suffix}: 不能大于 max{suffix}")));
        }
    }
    let pattern = if rule["type"] == "keyword" && rule["mode"] == "regexp" {
        rule["value"].as_str()
    } else {
        rule["regexp"].as_str()
    };
    if let Some(pattern) = pattern {
        regex::RegexBuilder::new(pattern)
            .size_limit(1024 * 1024)
            .build()
            .map_err(|_| invalid("matches: 正则无效或过大"))?;
    }
    Ok(())
}

fn scan(root: &Path) -> HostResult<()> {
    let mut total = 0u64;
    let walker = walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0
                || !matches!(entry.file_name().to_str(), Some("node_modules" | ".git"))
        });
    for (count, entry) in walker.enumerate() {
        let entry = entry.map_err(|_| invalid("插件包无法完整读取"))?;
        if count > 5000 || entry.file_type().is_symlink() {
            return Err(invalid("插件包超出文件限额或包含符号链接"));
        }
        if !entry.file_type().is_file() {
            continue;
        }
        total += entry
            .metadata()
            .map_err(|_| invalid("资源元数据不可用"))?
            .len();
        if total > 128 * 1024 * 1024 {
            return Err(invalid("插件包超过 128 MiB"));
        }
        let extension = entry
            .path()
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(
            extension.as_str(),
            "exe" | "dll" | "node" | "so" | "dylib" | "bat" | "cmd" | "ps1" | "sh"
        ) {
            return Err(invalid("插件包禁止携带可执行文件"));
        }
        use std::io::Read;
        let mut magic = [0u8; 4];
        let mut file = std::fs::File::open(entry.path()).map_err(|_| invalid("资源无法读取"))?;
        let length = file.read(&mut magic).map_err(|_| invalid("资源无法读取"))?;
        if length >= 2 && magic.starts_with(b"MZ")
            || length == 4
                && [
                    *b"\x7fELF",
                    [0xcf, 0xfa, 0xed, 0xfe],
                    [0xfe, 0xed, 0xfa, 0xcf],
                ]
                .contains(&magic)
        {
            return Err(invalid("插件包检测到原生可执行内容"));
        }
    }
    Ok(())
}

pub(crate) fn validate_icon(root: &Path, relative: &str) -> HostResult<()> {
    let path = resolve(root, relative)?;
    if path.extension().and_then(|extension| extension.to_str()) == Some("svg") {
        let bytes = std::fs::read(path).map_err(|_| invalid("icon: 无法读取"))?;
        if bytes.len() > 1024 * 1024 {
            return Err(invalid("icon: SVG 过大"));
        }
        let mut reader = quick_xml::Reader::from_reader(bytes.as_slice());
        let mut root_seen = false;
        loop {
            match reader
                .read_event()
                .map_err(|_| invalid("icon: SVG XML 无效"))?
            {
                quick_xml::events::Event::Start(element)
                | quick_xml::events::Event::Empty(element) => {
                    let name = element.name();
                    if !root_seen {
                        if name.as_ref() != "svg" {
                            return Err(invalid("icon: 必须是 SVG 文档"));
                        }
                        root_seen = true;
                    }
                    if !matches!(
                        name.as_ref(),
                        "svg"
                            | "g"
                            | "path"
                            | "rect"
                            | "circle"
                            | "ellipse"
                            | "line"
                            | "polyline"
                            | "polygon"
                            | "defs"
                            | "linearGradient"
                            | "radialGradient"
                            | "stop"
                            | "clipPath"
                            | "mask"
                            | "title"
                            | "desc"
                    ) {
                        return Err(invalid("icon: SVG 必须为静态图形"));
                    }
                    for attribute in element.attributes() {
                        let attribute = attribute.map_err(|_| invalid("icon: SVG 属性无效"))?;
                        if attribute.key.as_ref().starts_with("on")
                            || matches!(
                                attribute.key.as_ref(),
                                "href" | "xlink:href" | "src" | "style"
                            )
                        {
                            return Err(invalid("icon: SVG 不允许执行脚本或引用外部资源"));
                        }
                    }
                }
                quick_xml::events::Event::DocType(_) | quick_xml::events::Event::PI(_) => {
                    return Err(invalid("icon: SVG 不允许文档实体或处理指令"));
                }
                quick_xml::events::Event::Eof => break,
                _ => {}
            }
        }
        if !root_seen {
            return Err(invalid("icon: SVG 缺少根元素"));
        }
    } else {
        let mut reader = image::ImageReader::open(path)
            .map_err(|_| invalid("icon: 无法读取"))?
            .with_guessed_format()
            .map_err(|_| invalid("icon: 图像格式无效"))?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(64 * 1024 * 1024);
        reader.limits(limits);
        reader
            .decode()
            .map_err(|_| invalid("icon: 图像无效或超出尺寸限制"))?;
    }
    Ok(())
}

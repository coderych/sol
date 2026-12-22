use super::{config, distribution, manifest, sessions};
use crate::error::{HostError, HostResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager};

const TEMPLATES_FILE: &str = "dev-templates.json";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Registration {
    pub root: PathBuf,
    pub origin: Option<String>,
    pub snapshot: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Project {
    parent: String,
    id: String,
    name: String,
    description: Option<String>,
    kind: String,
    language: String,
    framework: String,
    icon: Option<String>,
    icon_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Patch {
    id: Option<String>,
    name: Option<String>,
    description: Option<String>,
    version: Option<String>,
    icon: Option<String>,
    icon_token: Option<String>,
}

#[derive(Deserialize)]
struct Templates {
    icons: BTreeMap<String, String>,
    vendor: BTreeMap<String, BTreeMap<String, String>>,
    projects: BTreeMap<String, TemplateProject>,
}

#[derive(Deserialize)]
struct TemplateProject {
    files: BTreeMap<String, String>,
}

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "工程文件操作失败")
}

fn templates() -> HostResult<Templates> {
    let path = super::market::official_market_dir()?.join(TEMPLATES_FILE);
    let bytes = std::fs::read(&path)
        .map_err(|_| HostError::new("IO_ERROR", "开发模板不可用，请重新构建并安装开发者工具"))?;
    if bytes.len() > 64 * 1024 * 1024 {
        return Err(HostError::new("QUOTA_EXCEEDED", "开发模板超过大小上限"));
    }
    serde_json::from_slice(&bytes)
        .map_err(|_| HostError::new("IO_ERROR", "开发模板内容无效，请重新构建开发者工具"))
}

fn checked_root(value: &str) -> HostResult<PathBuf> {
    let path = Path::new(value);
    if !path.is_absolute() {
        return Err(HostError::new("INVALID_ARGUMENT", "工程目录必须是绝对路径"));
    }
    let root = super::files::checked(path)?;
    if !root.is_dir() {
        return Err(HostError::new("INVALID_ARGUMENT", "工程目录不存在"));
    }
    Ok(root)
}

fn checked_parent(value: &str) -> HostResult<PathBuf> {
    let path = Path::new(value);
    if !path.is_absolute() {
        return Err(HostError::new("INVALID_ARGUMENT", "保存位置必须是绝对路径"));
    }
    let parent = super::files::checked(path)?;
    if !parent.is_dir() {
        return Err(HostError::new("INVALID_ARGUMENT", "保存位置不存在"));
    }
    Ok(parent)
}

fn valid_project_id(id: &str) -> bool {
    id.len() <= 128
        && id.split('.').count() >= 2
        && id.split('.').all(|part| {
            !part.is_empty()
                && part.len() <= 64
                && part.starts_with(|char: char| char.is_ascii_lowercase())
                && part
                    .chars()
                    .all(|char| char.is_ascii_lowercase() || char.is_ascii_digit() || char == '-')
        })
}

fn project_name(value: &str) -> HostResult<String> {
    let name = value.trim();
    if name.is_empty() || name.chars().count() > 128 {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "插件名称不能为空且不超过 128 个字符",
        ));
    }
    Ok(name.into())
}

fn project_description(value: Option<&str>) -> HostResult<Option<String>> {
    let Some(value) = value else { return Ok(None) };
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value.chars().count() > 500 {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "插件描述不超过 500 个字符",
        ));
    }
    Ok(Some(value.into()))
}

fn verify_version(value: &str) -> HostResult<()> {
    semver::Version::parse(value)
        .map(|_| ())
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "版本号必须是 SemVer，如 1.0.0"))
}

fn template_key(project: &Project) -> HostResult<String> {
    if !matches!(project.kind.as_str(), "ui" | "script" | "mixed") {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "类型必须是 ui、script 或 mixed",
        ));
    }
    if !matches!(project.language.as_str(), "ts" | "js") {
        return Err(HostError::new("INVALID_ARGUMENT", "语言必须是 ts 或 js"));
    }
    let framework = if project.kind == "script" {
        if project.framework != "base" {
            return Err(HostError::new("INVALID_ARGUMENT", "脚本插件不需要界面框架"));
        }
        "base"
    } else if matches!(project.framework.as_str(), "vue" | "react" | "vanilla") {
        project.framework.as_str()
    } else {
        return Err(HostError::new("INVALID_ARGUMENT", "请选择有效的界面框架"));
    };
    Ok(format!("{framework}|{}|{}", project.kind, project.language))
}

fn project_manifest(project: &Project) -> HostResult<Value> {
    if !valid_project_id(&project.id) {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "插件 ID 必须是小写反向域名，如 com.example.tool",
        ));
    }
    let name = project_name(&project.name)?;
    let description = project_description(project.description.as_deref())?;
    let mut commands = Vec::new();
    if project.kind != "script" {
        commands.push(json!({
            "code": "open",
            "name": "t:command.open",
            "type": "ui",
            "entry": "dist/index.html",
            "detachable": true,
            "matches": [
                {"type": "keyword", "value": name, "mode": "fuzzy"}
            ]
        }));
    }
    if project.kind != "ui" {
        commands.push(json!({
            "code": "copy-input",
            "name": "t:command.copyInput",
            "type": "script",
            "runtime": "dist/actions.js",
            "handler": "copyInput",
            "matches": [{"type": "text", "minLength": 1}]
        }));
    }
    let settings = if project.kind == "ui" {
        json!({"fields": []})
    } else {
        json!({"fields": [{"key": "prefix", "type": "input", "label": "t:settings.prefix", "required": true}]})
    };
    let permissions = if project.kind == "ui" {
        json!([])
    } else {
        json!(["clipboard:write"])
    };
    let mut zh = serde_json::Map::new();
    zh.insert("name".into(), json!(name));
    zh.insert("command.open".into(), json!("打开插件"));
    zh.insert("command.copyInput".into(), json!("复制输入"));
    zh.insert("settings.prefix".into(), json!("前缀"));
    let mut en = serde_json::Map::new();
    en.insert("name".into(), json!(name));
    en.insert("command.open".into(), json!("Open plugin"));
    en.insert("command.copyInput".into(), json!("Copy input"));
    en.insert("settings.prefix".into(), json!("Prefix"));
    if let Some(description) = &description {
        zh.insert("description".into(), json!(description));
        en.insert("description".into(), json!(description));
    }
    let mut value = json!({
        "id": project.id,
        "name": "t:name",
        "version": "0.1.0",
        "engines": {"sol": "^0.1.0"},
        "icon": "public/icon.svg",
        "languages": {"zh-CN": zh, "en-US": en},
        "settingsSchema": settings,
        "commands": commands,
        "permissions": permissions
    });
    if description.is_some() {
        value["description"] = json!("t:description");
    }
    manifest::validate_schema(
        &serde_json::from_str(manifest::SCHEMA).expect("内置清单 schema"),
        &value,
    )?;
    Ok(value)
}

fn project_files(project: &Project) -> HostResult<BTreeMap<String, String>> {
    let key = template_key(project)?;
    let templates = templates()?;
    let template = templates
        .projects
        .get(&key)
        .ok_or_else(|| HostError::new("NOT_FOUND", "所选模板不存在，请更新开发者工具"))?;
    let icon_key = project.icon.as_deref().unwrap_or("default");
    let icon = templates
        .icons
        .get(icon_key)
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "请选择有效的图标"))?;
    let mut files = template.files.clone();
    if let Some(base) = templates.vendor.get("base") {
        files.extend(base.clone());
    }
    if project.framework == "vue"
        && let Some(ui) = templates.vendor.get("ui")
    {
        files.extend(ui.clone());
    }
    let manifest = serde_json::to_string_pretty(&project_manifest(project)?)
        .map_err(|_| HostError::new("IO_ERROR", "无法生成插件清单"))?;
    for content in files.values_mut() {
        *content = content
            .replace("__PLUGIN_ID__", &project.id)
            .replace("__PLUGIN_NAME__", project.name.trim());
    }
    files.insert("public/icon.svg".into(), icon.clone());
    files.insert("sol.plugin.json".into(), manifest);
    Ok(files)
}

fn create(parent: &Path, name: &str, files: &BTreeMap<String, String>) -> HostResult<PathBuf> {
    let parent = parent.canonicalize().map_err(io)?;
    let root = parent.join(name);
    if root.parent() != Some(parent.as_path()) {
        return Err(HostError::new("INVALID_ARGUMENT", "插件 ID 不能作为目录名"));
    }
    if std::fs::symlink_metadata(&root).is_ok() {
        let existing = super::files::checked(&root)?;
        if existing != root || !existing.is_dir() {
            return Err(HostError::new(
                "PERMISSION_DENIED",
                "目标目录包含链接或路径越界",
            ));
        }
        if std::fs::read_dir(&root).map_err(io)?.next().is_some() {
            return Err(HostError::new(
                "CONFLICT",
                "同名工程目录已存在且不为空，请更换插件 ID 或保存位置",
            ));
        }
    } else {
        std::fs::create_dir(&root).map_err(io)?;
    }
    for relative in files.keys() {
        manifest::relative_path(relative)?;
    }
    let result = (|| -> HostResult<()> {
        for (relative, text) in files {
            let destination = root.join(relative);
            let mut directory = root.clone();
            for part in Path::new(relative).parent().unwrap().components() {
                directory.push(part);
                match std::fs::create_dir(&directory) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        let real = super::files::checked(&directory)?;
                        if real != directory || !real.starts_with(&root) || !real.is_dir() {
                            return Err(HostError::new(
                                "PERMISSION_DENIED",
                                "工程目录包含链接或路径越界",
                            ));
                        }
                    }
                    Err(error) => return Err(io(error)),
                }
            }
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&destination)
                .map_err(io)?;
            file.write_all(text.as_bytes()).map_err(io)?;
            file.sync_all().map_err(io)?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_dir_all(&root);
        return Err(error);
    }
    Ok(root)
}

fn local_origin(value: Option<&str>) -> HostResult<Option<String>> {
    let Some(value) = value else { return Ok(None) };
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let url = tauri::Url::parse(value)
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "开发服务器地址无效"))?;
    if url.scheme() != "http"
        || !matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
        || url.port().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || !matches!(url.path(), "" | "/")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "开发服务器地址必须是带端口本机 HTTP 地址，如 http://localhost:5173",
        ));
    }
    Ok(Some(url.origin().ascii_serialization()))
}

fn project_info(app: &AppHandle, root: &Path) -> HostResult<Value> {
    let package = manifest::load_meta(root)?;
    let manifest = &package.manifest;
    let locale = super::active_locale(app);
    let kind = if manifest.commands.iter().any(|command| command.kind == "ui") {
        if manifest
            .commands
            .iter()
            .any(|command| command.kind == "script")
        {
            "mixed"
        } else {
            "ui"
        }
    } else {
        "script"
    };
    let dependencies = std::fs::read(root.join("package.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|package| package.get("dependencies").cloned())
        .unwrap_or_else(|| json!({}));
    let framework = ["vue", "react", "preact", "svelte", "solid"]
        .into_iter()
        .find(|name| dependencies.get(*name).is_some())
        .unwrap_or_else(|| if kind == "script" { "" } else { "vanilla" });
    let language = if root.join("tsconfig.json").is_file() {
        "ts"
    } else {
        "js"
    };
    let development = super::installed(app, &manifest.id)
        .ok()
        .and_then(|plugin| plugin.development)
        .filter(|registration| registration.root.as_path() == root)
        .map(|registration| json!({"origin": registration.origin}));
    Ok(json!({
        "root": crate::platform::plain_path(root).to_string_lossy(),
        "id": manifest.id,
        "name": manifest::localize(&manifest.name, &locale, &manifest.languages),
        "description": manifest.description.as_ref().map(|description| manifest::localize(description, &locale, &manifest.languages)),
        "version": manifest.version,
        "iconUrl": super::icon_data_url(root, &manifest.icon).unwrap_or_default(),
        "kind": kind,
        "language": language,
        "framework": if framework.is_empty() { Value::Null } else { json!(framework) },
        "built": manifest::load(root).is_ok(),
        "development": development,
    }))
}

fn ensure_authorized_dir(
    app: &AppHandle,
    session: &sessions::Session,
    path: &Path,
    write: bool,
) -> HostResult<()> {
    let state = app.state::<crate::state::AppState>();
    let in_session = state
        .plugins
        .files
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .allows_dir(&session.plugin_id, &session.id, path, write);
    if in_session {
        return Ok(());
    }
    if super::files::remembered_allows_dir(&session.plugin_id, path, write) {
        return Ok(());
    }
    let in_dev = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .any(|plugin| {
            plugin
                .development
                .as_ref()
                .and_then(|dev| super::files::checked(&dev.root).ok())
                .is_some_and(|dev_root| path.starts_with(&dev_root))
        });
    if in_dev {
        return Ok(());
    }
    Err(HostError::new(
        "PERMISSION_DENIED",
        "工程目录未获用户选择授权，请先通过目录选择器授权该目录",
    ))
}

fn create_project(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    let project: Project = serde_json::from_value(request.params["project"].clone())
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "工程参数无效"))?;
    let parent = checked_parent(&project.parent)?;
    ensure_authorized_dir(app, session, &parent, true)?;
    if !valid_project_id(&project.id) {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "插件 ID 必须是小写反向域名，如 com.example.tool",
        ));
    }
    let files = project_files(&project)?;
    let root = create(&parent, &project.id, &files)?;
    super::files::remember_dir(&session.plugin_id, &root, true);
    if let Some(token) = project.icon_token.as_deref() {
        let result = (|| -> HostResult<()> {
            let (extension, bytes) = icon_bytes(app, session, token)?;
            let relative = write_icon(&root, &extension, &bytes)?;
            set_manifest_icon(&root, &relative)
        })();
        if let Err(error) = result {
            let _ = std::fs::remove_dir_all(&root);
            return Err(error);
        }
    }
    project_info(app, &root)
}

fn icon_bytes(
    app: &AppHandle,
    session: &sessions::Session,
    token: &str,
) -> HostResult<(String, Vec<u8>)> {
    let path = {
        let state = app.state::<crate::state::AppState>();
        let grants = state
            .plugins
            .files
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        grants.resolve(&session.plugin_id, &session.id, token, "", false)?
    };
    if !path.is_file() {
        return Err(HostError::new("INVALID_ARGUMENT", "图标必须是图片文件"));
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|value| {
            matches!(
                value.as_str(),
                "svg" | "png" | "jpg" | "jpeg" | "webp" | "gif"
            )
        })
        .ok_or_else(|| {
            HostError::new("INVALID_ARGUMENT", "图标只支持 SVG、PNG、JPEG、WebP 或 GIF")
        })?;
    let bytes = std::fs::read(&path).map_err(|_| HostError::new("IO_ERROR", "无法读取图标文件"))?;
    if bytes.is_empty() || bytes.len() > 512 * 1024 {
        return Err(HostError::new("QUOTA_EXCEEDED", "图标文件不能超过 512 KiB"));
    }
    Ok((extension, bytes))
}

fn write_icon(root: &Path, extension: &str, bytes: &[u8]) -> HostResult<String> {
    let directory = root.join("public");
    std::fs::create_dir_all(&directory).map_err(io)?;
    let directory = super::files::checked(&directory)?;
    if !directory.starts_with(root) {
        return Err(HostError::new("PERMISSION_DENIED", "图标目录超出工程范围"));
    }
    let relative = format!("public/icon.{extension}");
    let temporary = directory.join(super::id(".icon"));
    std::fs::write(&temporary, bytes).map_err(io)?;
    let result = std::fs::rename(&temporary, root.join(&relative)).map_err(io);
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map(|()| relative)
}

fn set_manifest_icon(root: &Path, relative: &str) -> HostResult<()> {
    let file = root.join("sol.plugin.json");
    let mut manifest: Value =
        serde_json::from_slice(&std::fs::read(&file).map_err(io)?).map_err(io)?;
    manifest["icon"] = json!(relative);
    super::files::write_text(
        &file,
        &serde_json::to_string_pretty(&manifest).map_err(io)?,
        true,
    )
}

fn update_project(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    let root = checked_root(super::bridge::string(&request.params, "root")?)?;
    ensure_authorized_dir(app, session, &root, true)?;
    let patch: Patch = serde_json::from_value(request.params["patch"].clone())
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "修改参数无效"))?;
    let file = root.join("sol.plugin.json");
    let mut manifest: Value =
        serde_json::from_slice(&std::fs::read(&file).map_err(io)?).map_err(io)?;
    if !manifest.is_object() {
        return Err(HostError::new("INVALID_ARGUMENT", "插件清单必须是对象"));
    }
    let previous_id = manifest["id"]
        .as_str()
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "插件清单缺少 id"))?
        .to_owned();
    let name = patch.name.as_deref().map(project_name).transpose()?;
    let description = if patch.description.is_some() {
        project_description(patch.description.as_deref())?
    } else {
        None
    };
    if let Some(version) = patch.version.as_deref() {
        verify_version(version)?;
    }
    if let Some(id) = patch.id.as_deref() {
        if !valid_project_id(id) {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "插件 ID 必须是小写反向域名，如 com.example.tool",
            ));
        }
        if id != previous_id {
            if super::installed(app, &previous_id)
                .ok()
                .is_some_and(|plugin| plugin.development.is_some())
            {
                return Err(HostError::new(
                    "CONFLICT",
                    "预览中不能修改插件 ID，请先停止预览",
                ));
            }
            if super::installed(app, id).is_ok() {
                return Err(HostError::new("CONFLICT", "新的插件 ID 已被安装"));
            }
            manifest["id"] = json!(id);
        }
    }
    if let Some(name) = &name {
        if let Some(languages) = manifest["languages"].as_object_mut() {
            for locale in languages.values_mut() {
                if locale.is_object() {
                    locale["name"] = json!(name);
                }
            }
            manifest["name"] = json!("t:name");
        } else {
            manifest["name"] = json!(name);
        }
    }
    if patch.description.is_some() {
        let has_languages = manifest
            .get("languages")
            .and_then(Value::as_object)
            .is_some();
        match description {
            Some(description) => {
                if has_languages {
                    manifest["description"] = json!("t:description");
                    if let Some(languages) = manifest["languages"].as_object_mut() {
                        for locale in languages.values_mut() {
                            if locale.is_object() {
                                locale["description"] = json!(description);
                            }
                        }
                    }
                } else {
                    manifest["description"] = json!(description);
                }
            }
            None => {
                if let Some(object) = manifest.as_object_mut() {
                    object.remove("description");
                }
                if let Some(languages) = manifest["languages"].as_object_mut() {
                    for locale in languages.values_mut() {
                        if locale.is_object() {
                            locale.as_object_mut().unwrap().remove("description");
                        }
                    }
                }
            }
        }
    }
    if let Some(version) = patch.version.as_deref() {
        manifest["version"] = json!(version);
    }
    if let Some(token) = patch.icon_token.as_deref() {
        let (extension, bytes) = icon_bytes(app, session, token)?;
        let relative = write_icon(&root, &extension, &bytes)?;
        manifest["icon"] = json!(relative);
    } else if let Some(icon) = patch.icon.as_deref() {
        let templates = templates()?;
        let content = templates
            .icons
            .get(icon)
            .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "请选择有效的图标"))?;
        let directory = root.join("public");
        std::fs::create_dir_all(&directory).map_err(io)?;
        super::files::write_text(&directory.join("icon.svg"), content, true)?;
        manifest["icon"] = json!("public/icon.svg");
    }
    manifest::validate_schema(
        &serde_json::from_str(manifest::SCHEMA).expect("内置清单 schema"),
        &manifest,
    )?;
    let text = serde_json::to_string_pretty(&manifest).map_err(io)?;
    super::files::write_text(&file, &text, true)?;
    if let Some(id) = patch.id.as_deref()
        && id != previous_id
        && let Ok(bytes) = std::fs::read(root.join("package.json"))
        && let Ok(mut package) = serde_json::from_slice::<Value>(&bytes)
        && package.is_object()
    {
        package["name"] = json!(id);
        super::files::write_text(
            &root.join("package.json"),
            &serde_json::to_string_pretty(&package).map_err(io)?,
            true,
        )?;
    }
    if let Some(version) = patch.version.as_deref()
        && let Ok(bytes) = std::fs::read(root.join("package.json"))
        && let Ok(mut package) = serde_json::from_slice::<Value>(&bytes)
        && package.is_object()
    {
        package["version"] = json!(version);
        super::files::write_text(
            &root.join("package.json"),
            &serde_json::to_string_pretty(&package).map_err(io)?,
            true,
        )?;
    }
    project_info(app, &root)
}
// 重载可更新构建内容和普通元数据；入口身份或授权变化需要再次注册。
fn check_reload(old: &super::Installed, new: &manifest::Manifest) -> HostResult<()> {
    let previous = &old.package.manifest;
    let entries = |manifest: &manifest::Manifest| {
        manifest
            .commands
            .iter()
            .chain(&manifest.command_templates)
            .map(|command| {
                json!([
                    command.code,
                    command.kind,
                    command.entry,
                    command.runtime,
                    command.handler,
                    command.presentation
                ])
            })
            .collect::<Vec<_>>()
    };
    if new.id != previous.id
        || new.settings_entry != previous.settings_entry
        || entries(new) != entries(previous)
    {
        return Err(HostError::new(
            "CONFLICT",
            "插件身份或入口已变更，请重新注册并授权",
        ));
    }
    if new
        .permissions
        .iter()
        .any(|permission| !old.permissions.contains(permission))
        || new.scopes != old.scopes
    {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "重载不能变更授权范围，请重新注册并授权",
        ));
    }
    Ok(())
}

fn snapshot(root: &Path, target: &Path, remote_ui: bool) -> HostResult<manifest::Package> {
    distribution::copy_build(root, target)?;
    manifest::load_dev(target, remote_ui)
}

fn development_configuration(manifest: &manifest::Manifest) -> HostResult<config::Upgrade> {
    match config::prepare(&crate::paths::root(), manifest) {
        Ok(configuration) => Ok(configuration),
        Err(error) if matches!(error.code.as_str(), "INVALID_ARGUMENT" | "CONFLICT") => {
            log::warn!(
                "开发预览配置与清单不兼容，将重建默认配置：{}（{}）",
                error.code,
                manifest.id
            );
            config::reset_for_development(&crate::paths::root(), manifest)
        }
        Err(error) => Err(error),
    }
}

async fn register(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    use tauri_plugin_dialog::DialogExt;
    let root = checked_root(super::bridge::string(&request.params, "root")?)?;
    ensure_authorized_dir(app, session, &root, false)?;
    let origin = match &request.params["origin"] {
        Value::Null => None,
        Value::String(value) => local_origin(Some(value))?,
        _ => {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "origin: 必须为字符串或 null",
            ));
        }
    };
    let target = distribution::staging_root().join(super::id("development"));
    std::fs::create_dir_all(&target).map_err(io)?;
    let result = async {
        let package = snapshot(&root, &target, origin.is_some())?;
        super::bridge::ensure_active(app, &session.id, request)?;
        if package
            .manifest
            .permissions
            .iter()
            .any(|permission| permission == "developer:manage")
        {
            return Err(HostError::new(
                "PERMISSION_DENIED",
                "开发注册不能声明 developer:manage",
            ));
        }
        let configuration = development_configuration(&package.manifest)?;
        let scopes = super::http::resolve(&package.manifest, &configuration.document.values)?;
        let digest = distribution::tree_digest(&target)?;
        let owner = app
            .get_window(&session.window)
            .ok_or_else(|| HostError::new("INVALID_CONTEXT", "授权窗口已关闭"))?;
        let _guard = super::bridge::DialogGuard::new(app, &session.window);
        let name = manifest::localize(
            &package.manifest.name,
            &super::active_locale(app),
            &package.manifest.languages,
        );
        let source = match &origin {
            Some(origin) => format!("{origin}（HMR 实时预览）"),
            None => "本地构建产物".into(),
        };
        let high_risk_notice = if package
            .manifest
            .permissions
            .iter()
            .any(|permission| permission == "process:exec")
        {
            "\n\n⚠️ 高危能力提醒：包含 process:exec（可在授权目录内执行系统命令）"
        } else {
            ""
        };
        let message = format!(
            "{} ({})\n版本：{}\n工程：{}\n来源：{}\n\n授予能力：{}\n范围：{}{}\n\n仅在信任此工程时确认。",
            name,
            package.manifest.id,
            package.manifest.version,
            crate::platform::plain_path(&root).display(),
            source,
            package.manifest.permissions.join("、"),
            scopes,
            high_risk_notice
        );
        let (sender, receiver) = tokio::sync::oneshot::channel();
        app.dialog()
            .message(message)
            .title("注册开发插件并授权")
            .parent(&owner)
            .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel)
            .show(move |answer| {
                let _ = sender.send(answer);
            });
        if !receiver.await.unwrap_or(false) {
            return Err(HostError::new("CANCELLED", "已取消开发注册"));
        }
        let state = app.state::<crate::state::AppState>();
        let _mutation = state.plugins.mutation.lock().await;
        super::bridge::ensure_active(app, &session.id, request)?;
        if distribution::tree_digest(&target)? != digest {
            return Err(HostError::new("CONFLICT", "授权中的构建快照已改变，请重新注册"));
        }
        if super::installed(app, &package.manifest.id)
            .is_ok_and(|plugin| plugin.development.is_none())
        {
            return Err(HostError::new(
                "CONFLICT",
                "已有正式安装，请先移除代码再注册开发工程",
            ));
        }
        if development_configuration(&package.manifest)? != configuration {
            return Err(HostError::new("CONFLICT", "授权期间配置已改变，请重新注册"));
        }
        let id = package.manifest.id.clone();
        activate(
            app,
            session,
            request,
            package,
            Registration {
                root: root.clone(),
                origin,
                snapshot: super::id("dev"),
            },
            None,
            scopes,
        )
        .await?;
        Ok(json!(id))
    }
    .await;
    distribution::cleanup(&target);
    result
}

async fn activate(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
    package: manifest::Package,
    registration: Registration,
    permissions: Option<Vec<String>>,
    scopes: Value,
) -> HostResult<()> {
    // 未构建的工程没有脚本运行时：这些动作不注册，避免启动器里出现必然失败的命令。
    let mut package = package;
    let root = package.root.clone();
    package.manifest.commands.retain(|command| {
        command
            .runtime
            .as_ref()
            .is_none_or(|runtime| root.join(runtime).is_file())
    });
    let state = app.state::<crate::state::AppState>();
    let previous = super::installed(app, &package.manifest.id).ok();
    let configuration = development_configuration(&package.manifest)?;
    let document = configuration.document.clone();
    if permissions.is_none() && super::http::resolve(&package.manifest, &document.values)? != scopes
    {
        return Err(HostError::new(
            "CONFLICT",
            "授权期间网络地址已改变，请重新注册",
        ));
    }
    let commands = super::project(&package, &document.values, &super::active_locale(app))?;
    let permissions = permissions.unwrap_or_else(|| package.manifest.permissions.clone());
    let directory = crate::paths::root()
        .join("plugins")
        .join(&package.manifest.id);
    std::fs::create_dir_all(&directory).map_err(io)?;
    let target = directory
        .canonicalize()
        .map_err(io)?
        .join(&registration.snapshot);
    // 开发预览激活/重载与停止预览保持一致：强制清理该开发插件的会话与未保存的录制/长图任务，避免旧开发任务阻塞预览。
    sessions::force_remove_plugin(app, &package.manifest.id).await?;
    super::record::remove_data(app, &package.manifest.id);
    super::bridge::ensure_active(app, &session.id, request)?;
    super::activation::commit(
        &crate::paths::root(),
        &package.manifest,
        &configuration,
        &registration.snapshot,
        || {
            std::fs::rename(&package.root, &target).map_err(io)?;
            state
                .usage
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_ref()
                .ok_or_else(|| HostError::new("IO_ERROR", "插件数据库不可用"))?
                .plugin_activate(
                    &package.manifest,
                    &permissions,
                    &scopes,
                    None,
                    Some(&registration),
                    None,
                )
        },
    )?;
    let plugin = super::Installed {
        scopes,
        enabled: previous.as_ref().is_none_or(|plugin| plugin.enabled),
        package: manifest::Package {
            root: target,
            manifest: package.manifest,
        },
        permissions,
        source: None,
        document,
        commands,
        development: Some(registration),
        compatible: true,
        incompatible: None,
    };
    state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(plugin.package.manifest.id.clone(), plugin);
    if let Some(previous) = previous.filter(|plugin| plugin.development.is_some()) {
        // 仅移走已激活过的宿主快照，绝不删除作者工程。
        let retired = distribution::staging_root().join(super::id("retired"));
        if std::fs::rename(previous.package.root, &retired).is_ok() {
            distribution::cleanup(&retired);
        }
    }
    crate::quick_actions::refresh_plugins(app);
    let _ = app.emit("plugins:changed", ());
    Ok(())
}

async fn reload(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    let id = super::bridge::string(&request.params, "pluginId")?.to_owned();
    let old = super::installed(app, &id)?;
    let registration = old
        .development
        .clone()
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "只可重载显式注册的开发插件"))?;
    if super::files::checked(&registration.root)? != registration.root {
        return Err(HostError::new(
            "TARGET_CHANGED",
            "开发工程根目录已变化，请重新注册",
        ));
    }
    let target = distribution::staging_root().join(super::id("reload"));
    std::fs::create_dir_all(&target).map_err(io)?;
    let result = async {
        let package = snapshot(&registration.root, &target, registration.origin.is_some())?;
        check_reload(&old, &package.manifest)?;
        let state = app.state::<crate::state::AppState>();
        let _mutation = state.plugins.mutation.lock().await;
        super::bridge::ensure_active(app, &session.id, request)?;
        if super::installed(app, &id)?.package.root != old.package.root {
            return Err(HostError::new("CONFLICT", "开发注册已变更，请重试"));
        }
        activate(
            app,
            session,
            request,
            package,
            Registration {
                snapshot: super::id("dev"),
                ..registration
            },
            Some(old.permissions),
            old.scopes,
        )
        .await?;
        Ok(Value::Null)
    }
    .await;
    distribution::cleanup(&target);
    result
}

async fn stop(app: &AppHandle, request: &super::bridge::Request) -> HostResult<Value> {
    let id = super::bridge::string(&request.params, "pluginId")?;
    let plugin = super::installed(app, id)?;
    if plugin.development.is_none() {
        return Err(HostError::new("INVALID_CONTEXT", "只可停止开发预览插件"));
    }
    distribution::uninstall_plugin_with(app, id, false, true).await?;
    Ok(Value::Null)
}

/// 打开开发预览插件的界面，省去从启动器再搜一次。
async fn open_preview(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    let id = super::bridge::string(&request.params, "pluginId")?;
    let plugin = super::installed(app, id)?;
    if plugin.development.is_none() {
        return Err(HostError::new("INVALID_CONTEXT", "只可打开开发预览插件"));
    }
    let command = plugin
        .commands
        .iter()
        .find(|command| command.kind == "ui")
        .map(|command| command.id.clone())
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "插件没有界面指令"))?;
    super::bridge::ensure_active(app, &session.id, request)?;
    // 启动会话会再次进入 bridge 分发，装箱打断 async 递归。
    let run = sessions::RunRequest {
        command_id: command,
        query: String::new(),
        input: None,
        args: None,
    };
    Box::pin(sessions::start_from(app, run, "plugin", None)).await
}

fn package(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    let root = checked_root(super::bridge::string(&request.params, "root")?)?;
    ensure_authorized_dir(app, session, &root, false)?;
    let token = super::bridge::string(&request.params, "destinationToken")?;
    let destination = {
        let state = app.state::<crate::state::AppState>();
        let grants = state
            .plugins
            .files
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        grants.resolve(&session.plugin_id, &session.id, token, "", true)?
    };
    if !destination.is_dir() {
        return Err(HostError::new("INVALID_ARGUMENT", "输出位置必须是目录"));
    }
    log::info!(
        "打包插件开始：{} → {}",
        root.display(),
        destination.display()
    );
    let staging = distribution::staging_root().join(super::id("package"));
    let built = staging.join("build");
    std::fs::create_dir_all(&built).map_err(io)?;
    let result = (|| {
        distribution::copy_build(&root, &built)?;
        let manifest = manifest::load(&built)?.manifest;
        if destination.starts_with(root.join("dist"))
            || destination.starts_with(root.join("public"))
            || destination.starts_with(root.join("assets"))
        {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "插件包不能输出到自己的构建资源目录",
            ));
        }
        let filename = format!("{}-{}.zip", manifest.id, manifest.version);
        let path = destination.join(&filename);
        if path.exists() {
            return Err(HostError::new("CONFLICT", "目标已存在，未覆盖原插件包"));
        }
        distribution::package(&built, &path, &app.package_info().version.to_string())?;
        Ok(json!({"path": path.to_string_lossy(), "name": filename}))
    })();
    distribution::cleanup(&staging);
    match &result {
        Ok(value) => log::info!(
            "打包插件完成：{}",
            value["path"].as_str().unwrap_or_default()
        ),
        Err(error) => log::warn!("打包插件失败：{}", error.message),
    }
    result
}

fn validate(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    let root = checked_root(super::bridge::string(&request.params, "root")?)?;
    ensure_authorized_dir(app, session, &root, false)?;
    let result = manifest::load(&root).and_then(|_| distribution::build_entries(&root));
    match &result {
        Ok(_) => log::info!("构建校验通过：{}", root.display()),
        Err(error) => log::warn!("构建校验未通过（{}）：{}", root.display(), error.message),
    }
    match result {
        Ok(_) => Ok(json!([])),
        Err(error) => {
            let (path, _) = error
                .message
                .split_once(':')
                .unwrap_or(("sol.plugin.json", ""));
            Ok(json!([{"path":path,"message":error.message,"severity":"error"}]))
        }
    }
}

fn reveal(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    let root = checked_root(super::bridge::string(&request.params, "root")?)?;
    ensure_authorized_dir(app, session, &root, false)?;
    crate::platform::reveal_path(&root)
        .map_err(|_| HostError::new("IO_ERROR", "无法打开工程目录"))?;
    Ok(Value::Null)
}

pub async fn execute(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    match request.method.as_str() {
        "developer.createProject" => create_project(app, session, request),
        "developer.projectInfo" => {
            let root = checked_root(super::bridge::string(&request.params, "root")?)?;
            ensure_authorized_dir(app, session, &root, false)?;
            project_info(app, &root)
        }
        "developer.updateProject" => update_project(app, session, request),
        "developer.register" => register(app, session, request).await,
        "developer.reload" => reload(app, session, request).await,
        "developer.open" => open_preview(app, session, request).await,
        "developer.stop" => stop(app, request).await,
        "developer.validate" => validate(app, session, request),
        "developer.package" => package(app, session, request),
        "developer.reveal" => reveal(app, session, request),
        _ => Err(HostError::new("INVALID_ARGUMENT", "未知的开发工具方法")),
    }
}

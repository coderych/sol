use super::{config, distribution, manifest, sessions};
use crate::error::{HostError, HostResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager};

pub const OFFICIAL_ID: &str = "com.sol.developer-tools";
pub fn is_official_id(id: &str) -> bool {
    matches!(id, "com.sol.developer-tools" | "com.sol.sdk-demo")
}
const TEMPLATES: &str =
    include_str!("../../../../../plugins/developer-tools/templates/projects.json");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Project {
    pub root_token: String,
    pub template: String,
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Registration {
    pub root: PathBuf,
    pub origin: Option<String>,
    pub snapshot: String,
}

pub fn local_origin(value: Option<&str>, development_build: bool) -> HostResult<Option<String>> {
    let Some(value) = value else { return Ok(None) };
    let url = tauri::Url::parse(value)
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "origin: URL 无效"))?;
    if url.scheme() != "http"
        || !matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "origin: 必须是无认证信息、路径和查询的本机 HTTP 来源",
        ));
    }
    if !development_build {
        return Err(HostError::new(
            "INVALID_CONTEXT",
            "发行版只加载本地构建产物；开发服务器需要 Sol 调试版",
        ));
    }
    Ok(Some(url.origin().ascii_serialization()))
}

// 重载可更新构建内容和普通元数据；入口身份或授权变化需要再次注册。
pub fn check_reload(old: &super::Installed, new: &manifest::Manifest) -> HostResult<()> {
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

async fn snapshot(
    root: &Path,
    origin: Option<&str>,
    target: &Path,
    host_version: &str,
) -> HostResult<manifest::Package> {
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        read_snapshot(root, origin, target, host_version),
    )
    .await
    .map_err(|_| HostError::new("TIMEOUT", "获取开发构建快照超时，保留现有插件"))?
}

async fn read_snapshot(
    root: &Path,
    origin: Option<&str>,
    target: &Path,
    host_version: &str,
) -> HostResult<manifest::Package> {
    distribution::copy_build(root, target)?;
    if let Some(origin) = local_origin(origin, cfg!(debug_assertions))? {
        // 只在显式注册/重载时获取本机已构建文件，页面仍通过宿主协议和 CSP 运行。
        let client = reqwest::Client::builder()
            .no_proxy()
            .resolve(
                "localhost",
                std::net::SocketAddr::from(([127, 0, 0, 1], 80)),
            )
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|_| HostError::new("NETWORK_ERROR", "无法创建开发来源连接"))?;
        let mut total = 0usize;
        for (relative, destination, _) in distribution::build_entries(target)? {
            if relative == "sol.plugin.json" {
                continue;
            }
            let mut url = tauri::Url::parse(&origin).map_err(io)?;
            url.set_path(&format!("/{relative}"));
            let mut response = client
                .get(url)
                .send()
                .await
                .map_err(|_| HostError::new("NETWORK_ERROR", "开发来源读取失败"))?;
            if !response.status().is_success() {
                return Err(HostError::new(
                    "NETWORK_ERROR",
                    format!("{relative}: 开发来源未返回构建产物"),
                ));
            }
            let mut output = std::fs::File::create(destination).map_err(io)?;
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_| HostError::new("NETWORK_ERROR", "开发来源响应中断"))?
            {
                total = total.saturating_add(chunk.len());
                if total > 128 * 1024 * 1024 {
                    return Err(HostError::new(
                        "QUOTA_EXCEEDED",
                        "开发来源构建产物超过 128 MiB",
                    ));
                }
                output.write_all(&chunk).map_err(io)?;
            }
            output.sync_all().map_err(io)?;
        }
    }
    manifest::load(target, host_version)
}

async fn register(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
    root: &Path,
) -> HostResult<Value> {
    use tauri_plugin_dialog::DialogExt;
    let origin = match &request.params["origin"] {
        Value::Null => None,
        Value::String(value) => local_origin(Some(value), cfg!(debug_assertions))?,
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
        let package = snapshot(root, origin.as_deref(), &target, &app.package_info().version.to_string()).await?;
        super::bridge::ensure_active(app, &session.id, request)?;
        if is_official_id(&package.manifest.id) || package.manifest.permissions.iter().any(|p| p == "developer:manage") {
            return Err(HostError::new("PERMISSION_DENIED", "开发注册不能声明官方身份或 developer:manage"));
        }
        let configuration = config::prepare(&crate::paths::root(), &package.manifest)?;
        let scopes = super::http::resolve(&package.manifest, &configuration.document.values)?;
        let digest = distribution::tree_digest(&target)?;
        let owner = app.get_window(&session.window).ok_or_else(|| HostError::new("INVALID_CONTEXT", "授权窗口已关闭"))?;
        let _guard = super::bridge::DialogGuard::new(app, &session.window);
        let message = format!("{} ({})\n版本：{}\n工程：{}\n来源：{}\n\n授予能力：{}\n范围：{}\n\n仅在信任此工程时确认。",
            package.manifest.name, package.manifest.id, package.manifest.version, root.display(),
            origin.as_deref().unwrap_or("本地构建产物"), package.manifest.permissions.join("、"), scopes);
        let (sender, receiver) = tokio::sync::oneshot::channel();
        app.dialog().message(message).title("注册开发插件并授权").parent(&owner)
            .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel)
            .show(move |answer| { let _ = sender.send(answer); });
        if !receiver.await.unwrap_or(false) {
            return Err(HostError::new("CANCELLED", "已取消开发注册"));
        }
        let state = app.state::<crate::state::AppState>();
        let _mutation = state.plugins.mutation.lock().await;
        super::bridge::ensure_active(app, &session.id, request)?;
        if distribution::tree_digest(&target)? != digest {
            return Err(HostError::new("CONFLICT", "授权中的构建快照已改变，请重新注册"));
        }
        if super::installed(app, &package.manifest.id).is_ok_and(|plugin| plugin.official || plugin.development.is_none()) {
            return Err(HostError::new("CONFLICT", "已有正式安装，请先移除代码再注册开发工程"));
        }
        if config::prepare(&crate::paths::root(), &package.manifest)? != configuration {
            return Err(HostError::new("CONFLICT", "授权期间配置已改变，请重新注册"));
        }
        let id = package.manifest.id.clone();
        activate(app, session, request, package, Registration { root: root.into(), origin, snapshot: super::id("dev") }, None, scopes).await?;
        Ok(json!(id))
    }.await;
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
    let state = app.state::<crate::state::AppState>();
    let previous = super::installed(app, &package.manifest.id).ok();
    let configuration = config::prepare(&crate::paths::root(), &package.manifest)?;
    let document = configuration.document.clone();
    if permissions.is_none() && super::http::resolve(&package.manifest, &document.values)? != scopes
    {
        return Err(HostError::new(
            "CONFLICT",
            "授权期间网络地址已改变，请重新注册",
        ));
    }
    let commands = super::project(&package, &document.values)?;
    let permissions = permissions.unwrap_or_else(|| package.manifest.permissions.clone());
    let directory = crate::paths::root()
        .join("plugins")
        .join(&package.manifest.id);
    std::fs::create_dir_all(&directory).map_err(io)?;
    let target = directory
        .canonicalize()
        .map_err(io)?
        .join(&registration.snapshot);
    sessions::remove_plugin(app, &package.manifest.id).await?;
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
        official: false,
        development: Some(registration),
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
    let id = request.params["pluginId"]
        .as_str()
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "缺少 pluginId"))?;
    let old = super::installed(app, id)?;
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
        let package = snapshot(
            &registration.root,
            registration.origin.as_deref(),
            &target,
            &app.package_info().version.to_string(),
        )
        .await?;
        check_reload(&old, &package.manifest)?;
        let state = app.state::<crate::state::AppState>();
        let _mutation = state.plugins.mutation.lock().await;
        super::bridge::ensure_active(app, &session.id, request)?;
        if super::installed(app, id)?.package.root != old.package.root {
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

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "工程文件操作失败")
}

pub fn project_files(project: &Project) -> HostResult<BTreeMap<String, String>> {
    if !matches!(project.template.as_str(), "script" | "ui" | "mixed") {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "请选择 script、ui 或 mixed 模板",
        ));
    }
    let templates: Value = serde_json::from_str(TEMPLATES).expect("内置工程模板");
    let mut files: BTreeMap<String, String> =
        serde_json::from_value(templates["common"].clone()).expect("通用模板");
    if project.template != "ui" {
        files.extend(
            serde_json::from_value::<BTreeMap<String, String>>(templates["script"].clone())
                .expect("script 模板"),
        );
    }
    if project.template != "script" {
        files.extend(
            serde_json::from_value::<BTreeMap<String, String>>(templates["ui"].clone())
                .expect("ui 模板"),
        );
    }
    let mut commands = Vec::new();
    if project.template != "ui" {
        commands.push(json!({"code":"copy-input","name":"复制输入","type":"script","runtime":"dist/actions.js","handler":"copyInput","matches":[{"type":"text","minLength":1}]}));
    }
    if project.template != "script" {
        commands.push(json!({"code":"inspect","name":"查看输入","type":"ui","entry":"dist/index.html","detachable":true,"matches":[{"type":"keyword","value":"inspect","mode":"exact"}]}));
    }
    let manifest = json!({"schemaVersion":1,"apiVersion":1,"id":project.id,"name":project.name,"version":"0.1.0","icon":"assets/icon.svg","settingsSchema":{"type":"object","properties":{"prefix":{"type":"string"}},"required":["prefix"],"additionalProperties":false},"settingsVersion":1,"settingsDefaults":{"prefix":""},"commands":commands,"permissions":if project.template == "ui" {vec![]} else {vec!["clipboard:write"]}});
    manifest::validate_schema(
        &serde_json::from_str(manifest::SCHEMA).expect("内置清单 schema"),
        &manifest,
    )?;
    if is_official_id(&project.id) || project.name.trim().is_empty() || project.name.len() > 128 {
        return Err(HostError::new("INVALID_ARGUMENT", "插件 ID 或名称无效"));
    }
    files.insert(
        "sol.plugin.json".into(),
        serde_json::to_string_pretty(&manifest).expect("清单 JSON"),
    );
    let mut package: Value =
        serde_json::from_str(&files["package.json"]).expect("模板 package.json");
    package["name"] = json!(project.id);
    package["devEngines"] =
        json!({"packageManager":{"name":"pnpm","version":"12.15.0","onFail":"download"}});
    package["engines"] = json!({"node":">=22.18.0"});
    package["dependencies"]["@sol/sdk"] = json!("file:vendor/sdk");
    package["dependencies"]["@sol/ui"] = json!("file:vendor/ui");
    // SDK 的公共声明重导出 core；pnpm 的严格依赖解析需要工程显式安装它。
    package["dependencies"]["@sol/core"] = json!("file:vendor/core");
    files.insert(
        "pnpm-workspace.yaml".into(),
        "packages:\n  - vendor/*\noverrides:\n  vite: npm:@voidzero-dev/vite-plus-core@1.3.0\npeerDependencyRules:\n  allowAny:\n    - vite\n".into(),
    );
    package["devDependencies"]["vite"] = json!("npm:@voidzero-dev/vite-plus-core@1.3.0");
    package["devDependencies"]["vite-plus"] = json!("1.3.0");
    if project.template == "script" {
        package["scripts"]["build"] = json!("vp pack");
    } else if project.template == "ui" {
        package["scripts"]["build"] = json!("vp build");
    }
    files.insert(
        "package.json".into(),
        serde_json::to_string_pretty(&package).expect("工程 package.json"),
    );
    files.insert(
        "vite.config.ts".into(),
        templates["config"][&project.template]
            .as_str()
            .expect("构建模板")
            .into(),
    );
    Ok(files)
}

pub fn create(root: &Path, files: &BTreeMap<String, String>) -> HostResult<()> {
    let root = root.canonicalize().map_err(io)?;
    if std::fs::read_dir(&root).map_err(io)?.next().is_some() {
        return Err(HostError::new(
            "CONFLICT",
            "目标目录必须为空，未覆盖已有文件",
        ));
    }
    // 写入前检查全部路径，失败只清理成功创建的条目。
    for relative in files.keys() {
        manifest::relative_path(relative)?;
    }
    let mut created_files = Vec::new();
    let mut created_dirs = Vec::new();
    let result = (|| -> HostResult<()> {
        for (relative, text) in files {
            let destination = root.join(relative);
            let mut parent = root.clone();
            for part in Path::new(relative).parent().unwrap().components() {
                parent.push(part);
                match std::fs::create_dir(&parent) {
                    Ok(()) => created_dirs.push(parent.clone()),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        let real = super::files::checked(&parent)?;
                        if real != parent || !real.starts_with(&root) || !real.is_dir() {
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
            created_files.push(destination);
            file.write_all(text.as_bytes()).map_err(io)?;
            file.sync_all().map_err(io)?;
        }
        Ok(())
    })();
    if result.is_err() {
        for file in created_files.iter().rev() {
            let _ = std::fs::remove_file(file);
        }
        for directory in created_dirs.iter().rev() {
            let _ = std::fs::remove_dir(directory);
        }
    }
    result
}

fn package(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
    root: &Path,
) -> HostResult<Value> {
    let token = request.params["destinationToken"]
        .as_str()
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "缺少输出目录令牌"))?;
    let staging = distribution::staging_root().join(super::id("package"));
    let built = staging.join("build");
    std::fs::create_dir_all(&built).map_err(io)?;
    let result = (|| {
        distribution::copy_build(root, &built)?;
        let manifest = manifest::load(&built, &app.package_info().version.to_string())?.manifest;
        let filename = format!("{}-{}.zip", manifest.id, manifest.version);
        let destination = || {
            app.state::<crate::state::AppState>()
                .plugins
                .files
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .resolve(&session.plugin_id, &session.id, token, &filename, true)
        };
        let path = destination()?;
        if path.starts_with(root.join("dist")) || path.starts_with(root.join("assets")) {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "插件包不能输出到自己的构建资源目录",
            ));
        }
        if path.exists() {
            return Err(HostError::new("CONFLICT", "目标已存在，未覆盖原插件包"));
        }
        let archive = staging.join("plugin.zip");
        distribution::package(&built, &archive, &app.package_info().version.to_string())?;
        let asset =
            super::assets::publish(app, session, request, &archive, "application/zip", None)?;
        let save = (|| {
            super::bridge::ensure_active(app, &session.id, request)?;
            let bytes = std::fs::read(archive).map_err(io)?;
            super::assets::write_file(&destination()?, &bytes, false)
        })();
        if let Err(error) = save {
            let _ = super::assets::release(app, session, &asset.id);
            return Err(error);
        }
        Ok(json!(asset.id))
    })();
    distribution::cleanup(&staging);
    result
}

pub async fn execute(
    app: &AppHandle,
    session: &sessions::Session,
    request: &super::bridge::Request,
) -> HostResult<Value> {
    if request.method == "developer.reload" {
        return reload(app, session, request).await;
    }
    let project: Option<Project> = if request.method == "developer.createProject" {
        Some(
            serde_json::from_value(request.params["project"].clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "工程参数无效"))?,
        )
    } else {
        None
    };
    let token = project
        .as_ref()
        .map(|project| project.root_token.as_str())
        .or_else(|| request.params["rootToken"].as_str())
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "缺少 rootToken"))?;
    let state = app.state::<crate::state::AppState>();
    let root = state
        .plugins
        .files
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .root(&session.plugin_id, &session.id, token, project.is_some())?;
    if request.method == "developer.register" {
        return register(app, session, request, &root).await;
    }
    if request.method == "developer.package" {
        return package(app, session, request, &root);
    }
    if let Some(project) = project {
        let mut files = project_files(&project)?;
        let official = super::installed(app, OFFICIAL_ID)?;
        let dependencies = manifest::resolve(&official.package.root, "dist/template-deps.json")?;
        files.extend(
            serde_json::from_slice::<BTreeMap<String, String>>(
                &std::fs::read(dependencies).map_err(io)?,
            )
            .map_err(io)?,
        );
        create(&root, &files)?;
        Ok(Value::Null)
    } else {
        // 与安装、加载和打包使用同一校验，开发依赖不参与产物检查。
        let result = manifest::load(&root, &app.package_info().version.to_string())
            .and_then(|_| distribution::build_entries(&root));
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
}

pub fn load_official(app: &AppHandle) -> HostResult<()> {
    load_bundled(app, "developer-tools", OFFICIAL_ID)?;
    load_bundled(app, "sdk-demo", "com.sol.sdk-demo")
}

fn load_bundled(app: &AppHandle, directory: &str, id: &str) -> HostResult<()> {
    let root = app
        .path()
        .resource_dir()
        .map_err(io)?
        .join("plugins")
        .join(directory);
    #[cfg(debug_assertions)]
    let root = if root.join("sol.plugin.json").is_file() {
        root
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../plugins")
            .join(directory)
    };
    let package = manifest::load(&root, &app.package_info().version.to_string())?;
    if package.manifest.id != id {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "随应用分发的官方插件身份不符",
        ));
    }
    let document = super::config::load(&crate::paths::root(), &package.manifest)?;
    let commands = super::project(&package, &document.values)?;
    let plugin = super::Installed {
        permissions: package.manifest.permissions.clone(),
        scopes: super::http::resolve(&package.manifest, &document.values)?,
        package,
        document,
        commands,
        enabled: true,
        source: None,
        official: true,
        development: None,
    };
    app.state::<crate::state::AppState>()
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(id.into(), plugin);
    Ok(())
}

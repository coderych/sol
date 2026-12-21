//! `workspace.recent` / `workspace.open`：读取编辑器的最近工作区记录。
//!
//! 编辑器把最近工作区写在各自的配置目录，插件没有任意文件读取权限，因此扫描与
//! 启动都放在宿主侧；插件只拿到工作区名称、路径与来源标识。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use serde::Serialize;
use serde_json::{Value, json};

use crate::error::{EDITOR_NOT_FOUND, HostError, HostResult};
use crate::plugins::bridge;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    Vscode,
    VscodeInsiders,
    Idea,
}

impl Source {
    fn parse(value: &str) -> HostResult<Self> {
        match value {
            "vscode" => Ok(Self::Vscode),
            "vscode-insiders" => Ok(Self::VscodeInsiders),
            "idea" => Ok(Self::Idea),
            _ => Err(HostError::new("INVALID_ARGUMENT", "未知的工作区来源")),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Vscode => "VS Code",
            Self::VscodeInsiders => "VS Code Insiders",
            Self::Idea => "IntelliJ IDEA",
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentWorkspace {
    pub source: Source,
    pub source_name: &'static str,
    pub name: String,
    pub path: String,
    pub opened_at: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Warning {
    pub source: Source,
    pub message: String,
}

pub async fn recent() -> HostResult<Value> {
    tauri::async_runtime::spawn_blocking(scan)
        .await
        .map_err(|_| HostError::new("IO_ERROR", "读取最近工作区失败"))?
}

pub async fn open(request: &bridge::Request) -> HostResult<Value> {
    let source = Source::parse(bridge::string(&request.params, "source")?)?;
    let path = bridge::string(&request.params, "path")?;
    let new_window = new_window_requested(&request.params);
    if !Path::new(path).exists() {
        return Err(HostError::new("TARGET_UNAVAILABLE", "工作区路径已不存在"));
    }
    let workspace = crate::plugins::files::checked(Path::new(path))?;
    if !is_valid_workspace_target(source, &workspace) {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "目标路径不是有效的工作区目录或工作区文件",
        ));
    }
    tauri::async_runtime::spawn_blocking(move || launch(source, &workspace, new_window))
        .await
        .map_err(|_| HostError::new("IO_ERROR", "启动编辑器失败"))??;
    Ok(Value::Null)
}

fn is_valid_workspace_target(source: Source, path: &Path) -> bool {
    if path.is_dir() {
        return true;
    }
    if !path.is_file() {
        return false;
    }
    match source {
        Source::Vscode | Source::VscodeInsiders => path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("code-workspace")),
        Source::Idea => {
            let ext_ok = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ipr"));
            let name_ok = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                matches!(
                    n,
                    "pom.xml"
                        | "build.gradle"
                        | "build.gradle.kts"
                        | "settings.gradle"
                        | "settings.gradle.kts"
                )
            });
            ext_ok || name_ok
        }
    }
}

/// 默认强制新窗口，避免打开项目时覆盖编辑器里已有的工作区；插件只能显式传 false 复用窗口。
fn new_window_requested(params: &Value) -> bool {
    params["newWindow"].as_bool().unwrap_or(true)
}

fn scan() -> HostResult<Value> {
    let mut items = Vec::new();
    let mut warnings = Vec::new();
    for source in [Source::Vscode, Source::VscodeInsiders] {
        match scan_vscode(source) {
            Ok(mut workspaces) => items.append(&mut workspaces),
            Err(warning) => warnings.push(warning),
        }
    }
    match scan_idea() {
        Ok(mut workspaces) => items.append(&mut workspaces),
        Err(warning) => warnings.push(warning),
    }
    items.sort_by_key(|item| std::cmp::Reverse(item.opened_at));
    let mut seen = std::collections::HashSet::new();
    items.retain(|item| seen.insert((item.source, item.path.clone())));
    Ok(json!({"items": items, "warnings": warnings}))
}

fn warning(source: Source, message: impl Into<String>) -> Warning {
    Warning {
        source,
        message: message.into(),
    }
}

fn home() -> Option<PathBuf> {
    dirs::home_dir()
}

fn vscode_user_dir(source: Source) -> Option<PathBuf> {
    let folder = match source {
        Source::Vscode => "Code",
        Source::VscodeInsiders => "Code - Insiders",
        Source::Idea => return None,
    };
    #[cfg(target_os = "windows")]
    let dir = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|root| root.join(folder).join("User"));
    #[cfg(target_os = "macos")]
    let dir = home().map(|root| {
        root.join("Library")
            .join("Application Support")
            .join(folder)
            .join("User")
    });
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let dir = home().map(|root| root.join(".config").join(folder).join("User"));
    dir
}

fn scan_vscode(source: Source) -> Result<Vec<RecentWorkspace>, Warning> {
    let Some(user) = vscode_user_dir(source) else {
        return Err(warning(source, "无法定位用户配置目录"));
    };
    if !user.join("workspaceStorage").is_dir() {
        return Err(warning(
            source,
            format!("未找到 {} 的最近工作区记录", source.label()),
        ));
    }
    Ok(collect_vscode(source, &user))
}

/// 扫描用户目录下的 workspaceStorage；每个工作区目录的 `workspace.json`
/// 保存文件夹或 `.code-workspace` 的 file URI，修改时间近似为最近打开时间。
fn collect_vscode(source: Source, user: &Path) -> Vec<RecentWorkspace> {
    let mut roots = vec![user.join("workspaceStorage")];
    if let Ok(entries) = std::fs::read_dir(user.join("profiles")) {
        for entry in entries.flatten() {
            let storage = entry.path().join("workspaceStorage");
            if storage.is_dir() {
                roots.push(storage);
            }
        }
    }
    let mut workspaces = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let workspace = entry.path().join("workspace.json");
            if !workspace.is_file() {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&workspace) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            let uri = value["folder"]
                .as_str()
                .or_else(|| value["workspace"].as_str());
            let Some(uri) = uri else {
                continue;
            };
            let Some(path) = file_uri_path(uri) else {
                continue;
            };
            if !path.exists() {
                continue;
            }
            workspaces.push(RecentWorkspace {
                source,
                source_name: source.label(),
                name: workspace_name(&path),
                path: path.to_string_lossy().into_owned(),
                opened_at: modified_at(&workspace),
            });
        }
    }
    workspaces
}

fn workspace_name(path: &Path) -> String {
    if path.is_dir() {
        return path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
    }
    path.file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn modified_at(path: &Path) -> Option<u64> {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
}

/// 把 `file:///c%3A/...` 转成本地路径；非 file 协议（远程工作区）直接跳过。
fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let url = url::Url::parse(uri).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    url.to_file_path().ok()
}

fn jetbrains_root() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let root = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|root| root.join("JetBrains"));
    #[cfg(target_os = "macos")]
    let root = home().map(|root| {
        root.join("Library")
            .join("Application Support")
            .join("JetBrains")
    });
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let root = home().map(|root| root.join(".config").join("JetBrains"));
    root
}

fn is_idea_product(name: &str) -> bool {
    name.starts_with("IntelliJIdea") || name.starts_with("IdeaIC")
}

fn scan_idea() -> Result<Vec<RecentWorkspace>, Warning> {
    let Some(root) = jetbrains_root() else {
        return Err(warning(Source::Idea, "无法定位 IDEA 配置目录"));
    };
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Err(warning(
            Source::Idea,
            "未找到 IntelliJ IDEA 的最近工作区记录",
        ));
    };
    let mut workspaces = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_idea_product(&name) {
            continue;
        }
        let file = entry.path().join("options").join("recentProjects.xml");
        let Ok(raw) = std::fs::read_to_string(&file) else {
            continue;
        };
        for recent in recent_workspace_entries(&raw) {
            if !recent.path.exists() {
                continue;
            }
            workspaces.push(RecentWorkspace {
                source: Source::Idea,
                source_name: Source::Idea.label(),
                name: workspace_name(&recent.path),
                path: recent.path.to_string_lossy().into_owned(),
                opened_at: recent.opened_at,
            });
        }
    }
    Ok(workspaces)
}

/// 解析出的 IDEA 最近项目；新版记录带有项目打开时间戳，可与 VS Code 记录混排。
#[derive(Debug, PartialEq, Eq)]
struct IdeaRecent {
    path: PathBuf,
    opened_at: Option<u64>,
}

/// IDEA 最近项目记录存在两代格式，宿主都兼容：
/// - 旧版：`recentPaths` 列表里的 `<option value="$USER_HOME$/..."/>`，越靠前越新；
/// - 新版（2022.3+ / 2026.x）：`additionalInfo` map 里的 `<entry key="...">`，
///   元信息中带 `projectOpenTimestamp` / `activationTimestamp`；`lastOpenedProject` 兜底。
///
/// 两者都展开 `$USER_HOME$`；其他未展开的宏（如 `$APPLICATION_HOME_DIR$`）跳过。
fn recent_workspace_entries(xml: &str) -> Vec<IdeaRecent> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut entries = Vec::new();
    // 三个嵌套容器的当前深度，0 表示未在容器内；End 事件统一减 1，归零即关闭。
    let mut component = 0usize;
    let mut recent_paths = 0usize;
    let mut entry: Option<(PathBuf, Option<u64>, usize)> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                if component > 0 {
                    component += 1;
                }
                if recent_paths > 0 {
                    recent_paths += 1;
                }
                if let Some((_, _, depth)) = entry.as_mut() {
                    *depth += 1;
                }
                let name = element.name();
                if component == 0
                    && name.as_ref() == "component"
                    && attribute(&element, "name").as_deref() == Some("RecentProjectsManager")
                {
                    component = 1;
                } else if component > 0 {
                    if name.as_ref() == "option"
                        && attribute(&element, "name").as_deref() == Some("recentPaths")
                    {
                        recent_paths = 1;
                    } else if name.as_ref() == "entry"
                        && let Some(path) =
                            attribute(&element, "key").and_then(|key| expand_idea_path(&key))
                    {
                        entry = Some((path, None, 1));
                    } else if name.as_ref() == "RecentProjectMetaInfo"
                        && attribute(&element, "hidden").as_deref() == Some("true")
                    {
                        // 欢迎页隐藏的内置项目不算用户最近工作区。
                        entry = None;
                    }
                }
            }
            Ok(Event::Empty(element)) => {
                if component == 0 || element.name().as_ref() != "option" {
                    continue;
                }
                let key = attribute(&element, "name");
                let value = attribute(&element, "value");
                if recent_paths > 0 {
                    if let Some(path) = value.as_deref().and_then(expand_idea_path) {
                        entries.push(IdeaRecent {
                            path,
                            opened_at: None,
                        });
                    }
                } else if key.as_deref() == Some("lastOpenedProject")
                    && let Some(path) = value.as_deref().and_then(expand_idea_path)
                {
                    entries.push(IdeaRecent {
                        path,
                        opened_at: None,
                    });
                }
                if let Some((_, time, _)) = entry.as_mut()
                    && time.is_none()
                    && matches!(
                        key.as_deref(),
                        Some("projectOpenTimestamp") | Some("activationTimestamp")
                    )
                {
                    *time = value.as_deref().and_then(|stamp| stamp.parse::<u64>().ok());
                }
            }
            Ok(Event::End(_)) => {
                component = component.saturating_sub(1);
                recent_paths = recent_paths.saturating_sub(1);
                if let Some((_, _, depth)) = entry.as_mut() {
                    *depth = depth.saturating_sub(1);
                    if *depth == 0
                        && let Some((path, opened_at, _)) = entry.take()
                    {
                        entries.push(IdeaRecent { path, opened_at });
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    entries
}

fn attribute(element: &quick_xml::events::BytesStart<'_>, key: &str) -> Option<String> {
    element
        .attributes()
        .flatten()
        .find(|attribute| attribute.key.as_ref() == key)
        .and_then(|attribute| {
            attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
        })
        .map(|value| value.into_owned())
}

fn expand_idea_path(value: &str) -> Option<PathBuf> {
    let home = home()?;
    let expanded = value.replace("$USER_HOME$", &home.to_string_lossy());
    if expanded.contains('$') {
        return None;
    }
    Some(PathBuf::from(expanded))
}

/// 强制新窗口的官方启动参数。
/// VS Code CLI 支持 `--new-window`（`-n`）；IDEA 的 Windows/Linux launcher 没有对应参数，
/// 其窗口策略由 IDE 自身的「Reuse window for opening project」设置决定，不能传未文档化的
/// `-n`，否则会被当成项目路径。macOS 通过 `open -n -a` 另作处理。
fn new_window_args(source: Source) -> &'static [&'static str] {
    match source {
        Source::Vscode | Source::VscodeInsiders => &["--new-window"],
        Source::Idea => &[],
    }
}

/// macOS 官方支持 `open -n -a <app> --args <path>` 启动新的 IDE 实例（新窗口）。
#[cfg(target_os = "macos")]
fn launch_idea_macos(executable: &Path, workspace: &Path) -> bool {
    // .../IntelliJ IDEA.app/Contents/MacOS/idea → .../IntelliJ IDEA.app
    let Some(app) = executable.ancestors().find(|ancestor| {
        ancestor
            .extension()
            .is_some_and(|extension| extension == "app")
    }) else {
        return false;
    };
    Command::new("/usr/bin/open")
        .arg("-n")
        .arg("-a")
        .arg(app)
        .arg("--args")
        .arg(workspace)
        .spawn()
        .is_ok()
}

/// 编辑器启动命令缺失时返回给插件的可操作指引，序列化进 `SolError.details`。
/// 插件窗口没有宿主 Toaster，只有把步骤渲染在页面里用户才看得见、来得及照做。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct EditorInstallHelp {
    source: Source,
    editor: String,
    command: String,
    reason: &'static str,
    title: String,
    hint: String,
    steps: Vec<String>,
    docs_url: String,
}

const VSCODE_DOCS: &str = "https://code.visualstudio.com/docs/editor/command-line";
const IDEA_DOCS: &str =
    "https://www.jetbrains.com/help/idea/working-with-the-ide-features-from-command-line.html";

fn vscode_command(source: Source) -> &'static str {
    match source {
        Source::Vscode => "code",
        Source::VscodeInsiders => "code-insiders",
        Source::Idea => "idea",
    }
}

/// Windows 安装目录名与展示名不同，PATH 提示必须用目录名才准确。
fn vscode_product_folder(source: Source) -> &'static str {
    match source {
        Source::Vscode => "Microsoft VS Code",
        Source::VscodeInsiders => "Microsoft VS Code Insiders",
        Source::Idea => "IntelliJ IDEA",
    }
}

/// 按当前平台给出「安装命令行命令」的具体步骤；操作名称取自编辑器官方文档。
fn install_help(source: Source, reason: &'static str) -> EditorInstallHelp {
    let name = source.label();
    let (command, docs_url, mut steps) = match source {
        Source::Vscode | Source::VscodeInsiders => {
            let command = vscode_command(source);
            #[cfg_attr(not(target_os = "windows"), allow(unused_variables))]
            let folder = vscode_product_folder(source);
            let mut steps = vec![format!(
                "确认已用安装程序安装 {name}；ZIP 解压版不会注册 {command} 命令，也不会注册 URL 协议。"
            )];
            #[cfg(target_os = "windows")]
            steps.push(format!(
                "重新运行安装程序，在「选择附加任务」勾选「添加到 PATH」；或把 {name} 的 bin 目录（用户安装默认 %LOCALAPPDATA%\\Programs\\{folder}\\bin，系统安装为 C:\\Program Files\\{folder}\\bin）加入 PATH 环境变量。"
            ));
            #[cfg(target_os = "macos")]
            steps.push(format!(
                "在 {name} 命令面板（⌘⇧P）执行「Shell Command: Install '{command}' and optionally 'copilot' commands in PATH」。"
            ));
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            steps.push(format!(
                "确认 {command} 在 $PATH 中；ZIP 安装时把 {name} 的 bin 目录加入 $PATH。"
            ));
            (command.to_string(), VSCODE_DOCS.to_string(), steps)
        }
        Source::Idea => {
            #[cfg(target_os = "windows")]
            let platform_step = "IDEA 已安装但打不开，通常是缺少命令行启动器：安装时在「安装选项」勾选「将 launchers 目录添加到 PATH」，或用 Toolbox 的「设置 → 工具 → Shell 脚本位置」生成 idea 命令，并把该目录（默认 %LOCALAPPDATA%\\JetBrains\\Toolbox\\scripts）加入 PATH 环境变量。".to_string();
            #[cfg(not(target_os = "windows"))]
            let platform_step = "在 IDEA 中执行 Tools → Create Command-line Launcher… 生成 idea 命令；Toolbox 安装请在设置中启用「生成 shell 脚本」。".to_string();
            (
                "idea".to_string(),
                IDEA_DOCS.to_string(),
                vec![
                    "确认已通过安装程序或 JetBrains Toolbox 安装 IntelliJ IDEA。".to_string(),
                    platform_step,
                ],
            )
        }
    };
    steps.push("完成后重启 Sol：新加的 PATH 环境变量需要重启应用才会生效。".to_string());
    let title = format!("需要安装 {name} 的命令行命令");
    let hint = format!(
        "没有找到可用的启动方式：安装目录、PATH 中的 {command} 命令以及编辑器注册的 URL 协议都不可用。请先安装 {command} 命令，或按下面的步骤把编辑器加入环境变量。"
    );
    EditorInstallHelp {
        source,
        editor: name.to_string(),
        command,
        reason,
        title,
        hint,
        steps,
        docs_url,
    }
}

fn editor_unavailable(source: Source, reason: &'static str, attempts: &[String]) -> HostError {
    let help = install_help(source, reason);
    let message = format!("{}。{}", help.title, help.hint);
    let data = serde_json::to_value(&help).unwrap_or_else(|_| json!({}));
    let mut error = HostError::with_data(EDITOR_NOT_FOUND, message, data);
    if !attempts.is_empty() {
        error.detail = Some(attempts.join("; "));
    }
    error
}

/// PATH 中的 CLI 命令候选；Windows 的 VS Code 命令是 `code.cmd`，IDEA 还有 `idea64.exe`。
fn path_command_names(source: Source) -> Vec<&'static str> {
    match source {
        Source::Vscode => vec!["code", "code.cmd"],
        Source::VscodeInsiders => vec!["code-insiders", "code-insiders.cmd"],
        Source::Idea => {
            #[cfg(target_os = "windows")]
            {
                // `idea` / `idea64` 靠 CreateProcessW 自动补 `.exe`；Toolbox 生成的脚本是
                // `.cmd`，安装器 bin 里还可能有 `.bat`，都必须显式列出。
                vec![
                    "idea",
                    "idea64",
                    "idea64.exe",
                    "idea.exe",
                    "idea.bat",
                    "idea.cmd",
                ]
            }
            #[cfg(not(target_os = "windows"))]
            {
                vec!["idea"]
            }
        }
    }
}

fn apply_launch_args(command: &mut Command, source: Source, workspace: &Path, new_window: bool) {
    if new_window {
        for argument in new_window_args(source) {
            command.arg(argument);
        }
    }
    command.arg(workspace);
}

/// Windows 下避免 `code.cmd` / `idea.bat` 启动时闪出控制台窗口。
#[cfg(target_os = "windows")]
fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(target_os = "windows"))]
fn hide_console(_: &mut Command) {}

fn launch(source: Source, workspace: &Path, new_window: bool) -> HostResult<()> {
    let mut attempts = Vec::new();
    // 命令存在但启动失败与命令根本找不到要分开诊断；前者不是 PATH 配置问题。
    let mut command_found = false;

    // 1) 标准安装目录里的编辑器主程序（不依赖 PATH）。
    if let Some(executable) = source_executable(source) {
        #[cfg(target_os = "macos")]
        if new_window && source == Source::Idea && launch_idea_macos(&executable, workspace) {
            return Ok(());
        }
        let mut command = Command::new(&executable);
        apply_launch_args(&mut command, source, workspace, new_window);
        hide_console(&mut command);
        match command.spawn() {
            Ok(_) => return Ok(()),
            Err(error) => {
                command_found |= error.kind() != std::io::ErrorKind::NotFound;
                attempts.push(format!("安装目录 {} ({error})", executable.display()));
            }
        }
    }

    // 2) PATH 中的命令行命令：用户手动加过 PATH，或编辑器装在非标准目录时靠它启动。
    for program in path_command_names(source) {
        let mut command = Command::new(program);
        apply_launch_args(&mut command, source, workspace, new_window);
        hide_console(&mut command);
        match command.spawn() {
            Ok(_) => return Ok(()),
            Err(error) => {
                command_found |= error.kind() != std::io::ErrorKind::NotFound;
                attempts.push(format!("{program} ({error})"));
            }
        }
    }

    // 2.5) Windows 兜底：进程 PATH 是应用启动时的快照，安装器后来新加的条目拿不到；
    //      而且安装器常往 PATH 写 `%产品名%` 变量引用（如 JetBrains 的 `%IntelliJ IDEA%`），
    //      引用是否被展开取决于登录时机。读注册表原始 PATH 展开 %VAR% 后按目录找命令，
    //      不依赖应用重启时机。
    #[cfg(target_os = "windows")]
    for file in registry_command_files(source) {
        for dir in registry_path_dirs() {
            let candidate = dir.join(file);
            if !candidate.is_file() {
                continue;
            }
            let mut command = Command::new(&candidate);
            apply_launch_args(&mut command, source, workspace, new_window);
            hide_console(&mut command);
            match command.spawn() {
                Ok(_) => return Ok(()),
                Err(error) => {
                    command_found = true;
                    attempts.push(format!("{} ({error})", candidate.display()));
                }
            }
        }
    }

    // 3) 编辑器注册的 URL 协议（只有 VS Code 系列有）。
    //    Windows 的 ShellExecuteW 在协议未注册时会弹系统「需要使用新应用以打开此链接」
    //    并返回一个 >32 的「成功」值，宿主会误以为编辑器已启动；必须先确认协议注册。
    let reason = if command_found {
        "editor-launch-failed"
    } else {
        "editor-command-missing"
    };
    let Some(url) = source_url(source, workspace, new_window)? else {
        attempts.push("编辑器没有可用的 URL 协议".to_string());
        return Err(editor_unavailable(source, reason, &attempts));
    };
    let scheme = url.split("://").next().unwrap_or_default();
    if !protocol_registered(scheme) {
        attempts.push(format!("{scheme}:// 协议未注册"));
        return Err(editor_unavailable(source, reason, &attempts));
    }
    match crate::platform::open_path(Path::new(&url)) {
        Ok(()) => Ok(()),
        Err(error) => {
            attempts.push(format!("{url} ({error})"));
            Err(editor_unavailable(source, reason, &attempts))
        }
    }
}

/// URL 回退使用的协议名；JetBrains 没有官方的「打开项目」协议，返回 None。
fn url_scheme(source: Source) -> Option<&'static str> {
    match source {
        Source::Vscode => Some("vscode"),
        Source::VscodeInsiders => Some("vscode-insiders"),
        Source::Idea => None,
    }
}

/// 只有 VS Code 系列注册了可打开文件的 URL 协议。IDEA 的 `idea://open?file=` 并非官方协议，
/// Windows 上未注册时系统只会弹出「需要使用新应用以打开此链接」，因此 IDEA 不走协议回退。
fn source_url(source: Source, workspace: &Path, new_window: bool) -> HostResult<Option<String>> {
    let Some(scheme) = url_scheme(source) else {
        return Ok(None);
    };
    let file = url::Url::from_file_path(workspace)
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "工作区路径无法转换为链接"))?;
    let path = file.as_str().trim_start_matches("file:///");
    // VS Code 的 URL handler 支持 `windowId=_blank`，等价于 `code -n`；缺省会复用当前窗口。
    let window = if new_window { "?windowId=_blank" } else { "" };
    Ok(Some(format!("{scheme}://file/{path}{window}")))
}

/// Windows 的 ShellExecuteW 在自定义协议未注册时不会报错，而是弹出系统的
/// 「需要使用新应用以打开此链接」对话框，且返回值仍 >32 被当作成功。
/// 因此打开 `vscode://` 前必须确认 HKCR 下确实有 shell\open\command 注册。
#[cfg(target_os = "windows")]
fn protocol_registered(scheme: &str) -> bool {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CLASSES_ROOT, KEY_READ};
    RegKey::predef(HKEY_CLASSES_ROOT)
        .open_subkey_with_flags(format!(r"{scheme}\shell\open\command"), KEY_READ)
        .is_ok()
}

#[cfg(not(target_os = "windows"))]
fn protocol_registered(_scheme: &str) -> bool {
    // /usr/bin/open 与 xdg-open 对未注册协议会直接返回失败，交给平台判断即可。
    true
}

/// 注册表 PATH 目录里逐个尝试的可执行文件名。这里没有 PATH 搜索的自动补 `.exe`
/// 行为，必须带完整扩展名；`.bat` / `.cmd` 由 `Command` 通过 cmd.exe 启动。
#[cfg(target_os = "windows")]
fn registry_command_files(source: Source) -> Vec<&'static str> {
    match source {
        Source::Vscode => vec!["code.cmd", "code.exe", "code.bat"],
        Source::VscodeInsiders => vec![
            "code-insiders.cmd",
            "code-insiders.exe",
            "code-insiders.bat",
        ],
        Source::Idea => vec!["idea64.exe", "idea.exe", "idea.bat", "idea.cmd"],
    }
}

/// 展开字符串里的 `%VAR%` 引用：变量名不分大小写、可以带空格（JetBrains 安装器
/// 写的 `%IntelliJ IDEA%` 就是这种）。查不到的引用按原样保留，与
/// `ExpandEnvironmentStrings` 行为一致，后续会因文件不存在被过滤掉。
#[cfg(target_os = "windows")]
fn expand_percent_refs(value: &str, vars: &std::collections::HashMap<String, String>) -> String {
    let mut result = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        result.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                match vars.get(&name.to_uppercase()) {
                    Some(replacement) => result.push_str(replacement),
                    None => result.push_str(&rest[start..=end + 1]),
                }
                rest = &after[end + 1..];
            }
            None => {
                result.push('%');
                rest = after;
            }
        }
    }
    result.push_str(rest);
    result
}

/// REG_SZ / REG_EXPAND_SZ 的注册表值按 UTF-16 解码为字符串；其余类型返回 None。
/// `enum_values` / `get_raw_value` 返回的都是未展开的原始字节，
/// `%VAR%` 展开统一交给 `expand_percent_refs` 处理。
#[cfg(target_os = "windows")]
fn reg_string(value: &winreg::RegValue) -> Option<String> {
    use winreg::enums::RegType;
    if !matches!(value.vtype, RegType::REG_SZ | RegType::REG_EXPAND_SZ) {
        return None;
    }
    let units: Vec<u16> = value
        .bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect();
    String::from_utf16(&units)
        .ok()
        .map(|text| text.trim_end_matches('\0').to_string())
}

/// 注册表原始 PATH 展开后的目录列表（系统 PATH 在前，用户 PATH 在后）。
/// 进程环境垫底，注册表里新装的变量以注册表为准；变量值里的嵌套引用最多再展开两轮。
#[cfg(target_os = "windows")]
fn registry_path_dirs() -> Vec<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};

    let machine = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            KEY_READ,
        )
        .ok();
    let user = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Environment")
        .ok();

    // 进程环境里系统变量是现成展开好的；注册表同名值（新装/改过）覆盖进程值。
    let mut vars: std::collections::HashMap<String, String> = std::env::vars()
        .map(|(name, value)| (name.to_uppercase(), value))
        .collect();
    if let Some(machine) = &machine {
        for (name, value) in machine.enum_values().flatten() {
            if let Some(text) = reg_string(&value) {
                vars.insert(name.to_uppercase(), text);
            }
        }
    }
    if let Some(user) = &user {
        for (name, value) in user.enum_values().flatten() {
            if let Some(text) = reg_string(&value) {
                vars.insert(name.to_uppercase(), text);
            }
        }
    }

    let mut raw_paths = Vec::new();
    if let Some(machine) = &machine {
        raw_paths.extend(
            machine
                .get_raw_value("Path")
                .ok()
                .and_then(|value| reg_string(&value)),
        );
    }
    if let Some(user) = &user {
        raw_paths.extend(
            user.get_raw_value("Path")
                .ok()
                .and_then(|value| reg_string(&value)),
        );
    }

    let mut dirs = Vec::new();
    for raw in raw_paths {
        // 变量值本身可能是 REG_EXPAND_SZ 嵌套引用，重复展开直到不再变化。
        let mut expanded = expand_percent_refs(&raw, &vars);
        for _ in 0..2 {
            let next = expand_percent_refs(&expanded, &vars);
            if next == expanded {
                break;
            }
            expanded = next;
        }
        dirs.extend(
            expanded
                .split(';')
                .filter(|entry| !entry.trim().is_empty())
                .map(PathBuf::from),
        );
    }
    dirs
}

fn source_executable(source: Source) -> Option<PathBuf> {
    match source {
        Source::Vscode | Source::VscodeInsiders => vscode_executable(source),
        Source::Idea => idea_executable(),
    }
}

#[cfg(target_os = "windows")]
fn vscode_executable(source: Source) -> Option<PathBuf> {
    let (folder, binary) = match source {
        Source::Vscode => ("Microsoft VS Code", "Code.exe"),
        Source::VscodeInsiders => ("Microsoft VS Code Insiders", "Code - Insiders.exe"),
        Source::Idea => return None,
    };
    let mut roots = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("Programs").join(folder));
    }
    for key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(programs) = std::env::var_os(key) {
            roots.push(PathBuf::from(programs).join(folder));
        }
    }
    roots
        .into_iter()
        .map(|root| root.join(binary))
        .find(|path| path.is_file())
}

#[cfg(target_os = "macos")]
fn vscode_executable(source: Source) -> Option<PathBuf> {
    let app = match source {
        Source::Vscode => "Visual Studio Code",
        Source::VscodeInsiders => "Visual Studio Code - Insiders",
        Source::Idea => return None,
    };
    let path = PathBuf::from("/Applications")
        .join(format!("{app}.app"))
        .join("Contents/MacOS/Electron");
    path.is_file().then_some(path)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn vscode_executable(source: Source) -> Option<PathBuf> {
    let (names, fallbacks): (&[&str], &[&str]) = match source {
        Source::Vscode => (
            &["code"],
            &[
                "/usr/bin/code",
                "/usr/local/bin/code",
                "/usr/share/code/bin/code",
                "/snap/bin/code",
                "/var/lib/flatpak/exports/bin/com.visualstudio.code",
            ],
        ),
        Source::VscodeInsiders => (
            &["code-insiders"],
            &[
                "/usr/bin/code-insiders",
                "/usr/local/bin/code-insiders",
                "/usr/share/code-insiders/bin/code-insiders",
                "/snap/bin/code-insiders",
                "/var/lib/flatpak/exports/bin/com.visualstudio.code.insiders",
            ],
        ),
        Source::Idea => return None,
    };
    if let Some(found) = find_in_path(names) {
        return Some(found);
    }
    if let Some(found) = fallbacks.iter().map(PathBuf::from).find(|p| p.is_file()) {
        return Some(found);
    }
    let flatpak_id = match source {
        Source::Vscode => "com.visualstudio.code",
        Source::VscodeInsiders => "com.visualstudio.code.insiders",
        Source::Idea => return None,
    };
    home()
        .map(|h| h.join(".local/share/flatpak/exports/bin").join(flatpak_id))
        .filter(|p| p.is_file())
}

#[cfg(target_os = "windows")]
fn idea_executable() -> Option<PathBuf> {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        let toolbox = local.join("JetBrains").join("Toolbox").join("apps");
        // Toolbox 1.x 产品目录是大写 `IDEA-U`/`IDEA-C`，2.x 改成了小写 `idea-U`/`idea-C`。
        for product in ["IDEA-U", "IDEA-C", "idea-U", "idea-C"] {
            let product = toolbox.join(product);
            let Ok(channels) = std::fs::read_dir(&product) else {
                continue;
            };
            for channel in channels.flatten() {
                let Ok(versions) = std::fs::read_dir(channel.path()) else {
                    continue;
                };
                for version in versions.flatten() {
                    let candidate = version.path().join("bin").join("idea64.exe");
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    for key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(programs) = std::env::var_os(key) {
            let entries = std::fs::read_dir(PathBuf::from(programs).join("JetBrains"))
                .into_iter()
                .flatten()
                .flatten();
            if let Some(found) = entries.into_iter().find_map(|entry| {
                let candidate = entry.path().join("bin").join("idea64.exe");
                candidate.is_file().then_some(candidate)
            }) {
                return Some(found);
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn idea_executable() -> Option<PathBuf> {
    [
        "/Applications/IntelliJ IDEA.app",
        "/Applications/IntelliJ IDEA CE.app",
    ]
    .iter()
    .map(|root| Path::new(root).join("Contents/MacOS/idea"))
    .find(|path| path.is_file())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn idea_executable() -> Option<PathBuf> {
    if let Some(found) = find_in_path(&["idea", "idea.sh"]) {
        return Some(found);
    }
    if let Some(home) = home() {
        let script = home.join(".local/share/JetBrains/Toolbox/scripts/idea");
        if script.is_file() {
            return Some(script);
        }
        let toolbox = home.join(".local/share/JetBrains/Toolbox/apps");
        for product in ["IDEA-U", "IDEA-C", "idea-U", "idea-C"] {
            let Ok(channels) = std::fs::read_dir(toolbox.join(product)) else {
                continue;
            };
            for channel in channels.flatten() {
                let Ok(versions) = std::fs::read_dir(channel.path()) else {
                    continue;
                };
                for version in versions.flatten() {
                    for bin in ["idea", "idea.sh"] {
                        let candidate = version.path().join("bin").join(bin);
                        if candidate.is_file() {
                            return Some(candidate);
                        }
                    }
                }
            }
        }
        for app_id in [
            "com.jetbrains.IntelliJ-IDEA-Ultimate",
            "com.jetbrains.IntelliJ-IDEA-Community",
        ] {
            let flatpak = home.join(".local/share/flatpak/exports/bin").join(app_id);
            if flatpak.is_file() {
                return Some(flatpak);
            }
        }
    }
    for candidate in [
        "/snap/bin/intellij-idea-ultimate",
        "/snap/bin/intellij-idea-community",
        "/var/lib/flatpak/exports/bin/com.jetbrains.IntelliJ-IDEA-Ultimate",
        "/var/lib/flatpak/exports/bin/com.jetbrains.IntelliJ-IDEA-Community",
        "/usr/local/bin/idea",
        "/usr/bin/idea",
    ] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Ok(entries) = std::fs::read_dir("/opt") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if !name.to_ascii_lowercase().starts_with("idea") {
                continue;
            }
            for bin in ["idea", "idea.sh"] {
                let candidate = entry.path().join("bin").join(bin);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uris_convert_to_local_paths() {
        #[cfg(windows)]
        assert_eq!(
            file_uri_path("file:///c%3A/Users/example/demo"),
            Some(PathBuf::from("c:/Users/example/demo"))
        );
        #[cfg(not(windows))]
        assert_eq!(
            file_uri_path("file:///c%3A/Users/example/demo"),
            Some(PathBuf::from("/c:/Users/example/demo"))
        );
        assert_eq!(file_uri_path("vscode-remote://ssh/home/demo"), None);
    }

    #[test]
    fn recent_workspace_xml_keeps_order_and_expands_home() {
        let home = home().unwrap();
        let xml = r#"<application><component name="RecentProjectsManager">
              <option name="recentPaths"><list>
                <option value="$USER_HOME$/one" />
                <option value="$USER_HOME$/two" />
                <option value="$UNKNOWN$/three" />
              </list></option>
              <option name="other"><list><option value="$USER_HOME$/ignored" /></list></option>
            </component></application>"#;
        let entries = recent_workspace_entries(xml);
        assert_eq!(
            entries,
            vec![
                IdeaRecent {
                    path: home.join("one"),
                    opened_at: None,
                },
                IdeaRecent {
                    path: home.join("two"),
                    opened_at: None,
                },
            ],
            "只收集 recentPaths 并展开 $USER_HOME$"
        );
    }

    #[test]
    fn recent_workspace_xml_reads_additional_info_map() {
        let home = home().unwrap();
        // IDEA 2022.3+ / 2026.x 的真实结构：路径在 entry key，时间戳在元信息 option 里。
        let xml = r#"<application>
  <component name="RecentProjectsManager">
    <option name="additionalInfo">
      <map>
        <entry key="$USER_HOME$/IdeaProjects/IdeaHome">
          <value>
            <RecentProjectMetaInfo frameTitle="IntelliJ IDEA Home" hidden="true" projectWorkspaceId="abc">
              <option name="binFolder" value="$APPLICATION_HOME_DIR$/bin" />
              <option name="projectOpenTimestamp" value="1796637980619" />
            </RecentProjectMetaInfo>
          </value>
        </entry>
        <entry key="$USER_HOME$/Workspace/sol">
          <value>
            <RecentProjectMetaInfo frameTitle="sol" opened="true" projectWorkspaceId="def">
              <option name="activationTimestamp" value="1796637992907" />
            </RecentProjectMetaInfo>
          </value>
        </entry>
      </map>
    </option>
    <option name="lastOpenedProject" value="$USER_HOME$/Workspace/sol" />
  </component>
</application>"#;
        let entries = recent_workspace_entries(xml);
        assert_eq!(
            entries,
            vec![
                IdeaRecent {
                    path: home.join("Workspace/sol"),
                    opened_at: Some(1_796_637_992_907),
                },
                IdeaRecent {
                    path: home.join("Workspace/sol"),
                    opened_at: None,
                },
            ],
            "hidden 的内置项目被跳过，未展开的宏被忽略，lastOpenedProject 兜底由调用方去重"
        );
    }

    #[test]
    fn workspace_storage_entries_become_recent_workspaces() {
        let temp = tempfile::tempdir().unwrap();
        let user = temp.path().join("User");
        let project = temp.path().join("Demo Project");
        std::fs::create_dir_all(&project).unwrap();
        let storage = user.join("workspaceStorage").join("hash");
        std::fs::create_dir_all(&storage).unwrap();
        let uri = url::Url::from_directory_path(&project).unwrap().to_string();
        std::fs::write(
            storage.join("workspace.json"),
            serde_json::to_vec(&serde_json::json!({"folder": uri})).unwrap(),
        )
        .unwrap();
        let workspaces = collect_vscode(Source::Vscode, &user);
        assert_eq!(workspaces.len(), 1);
        assert_eq!(workspaces[0].name, "Demo Project");
        assert_eq!(std::path::Path::new(&workspaces[0].path), project.as_path());
    }

    #[test]
    fn idea_products_are_limited_to_intellij() {
        assert!(is_idea_product("IntelliJIdea2024.1"));
        assert!(is_idea_product("IdeaIC2023.3"));
        assert!(!is_idea_product("WebStorm2024.1"));
    }

    #[cfg(windows)]
    #[test]
    fn source_urls_use_registered_protocols() {
        assert_eq!(url_scheme(Source::Vscode), Some("vscode"));
        assert_eq!(url_scheme(Source::VscodeInsiders), Some("vscode-insiders"));
        assert_eq!(
            url_scheme(Source::Idea),
            None,
            "IDEA 没有官方的打开项目 URL 协议"
        );
        let url = source_url(Source::Vscode, Path::new("C:/demo"), false).unwrap();
        assert_eq!(url.as_deref(), Some("vscode://file/C:/demo"));
        // Windows 未注册 idea:// 时 ShellExecuteW 会弹「需要使用新应用以打开此链接」，
        // 等同于打开失败，因此 IDEA 绝不生成协议链接。
        let url = source_url(Source::Idea, Path::new("C:/demo"), true).unwrap();
        assert_eq!(url, None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "诊断用：需要真实注册表环境"]
    fn registry_path_dirs_expands_installer_refs() {
        let dirs = registry_path_dirs();
        let hit = dirs
            .iter()
            .find(|dir| dir.join("idea64.exe").is_file() || dir.join("idea.exe").is_file());
        println!("registry PATH 目录数: {}", dirs.len());
        println!("含 IDEA 可执行文件的目录: {:?}", hit);
        assert!(hit.is_some(), "注册表 PATH 展开后应能找到 IDEA 的 bin 目录");
    }

    #[test]
    fn workspace_open_defaults_to_a_new_window() {
        assert!(new_window_requested(&json!({})));
        assert!(new_window_requested(&json!({"newWindow": true})));
        assert!(!new_window_requested(&json!({"newWindow": false})));
        // 非布尔值不关闭新窗口，避免旧插件传字符串时退化成复用窗口。
        assert!(new_window_requested(&json!({"newWindow": "false"})));
    }

    #[cfg(windows)]
    #[test]
    fn new_window_opening_uses_documented_editor_flags() {
        assert_eq!(new_window_args(Source::Vscode), ["--new-window"]);
        assert_eq!(new_window_args(Source::VscodeInsiders), ["--new-window"]);
        // IDEA 的桌面 launcher 没有官方新窗口参数，不能把 `-n` 当路径传进去。
        assert!(new_window_args(Source::Idea).is_empty());
        assert_eq!(
            source_url(Source::Vscode, Path::new("C:/demo"), true)
                .unwrap()
                .as_deref(),
            Some("vscode://file/C:/demo?windowId=_blank")
        );
        assert_eq!(
            source_url(Source::VscodeInsiders, Path::new("C:/demo"), true)
                .unwrap()
                .as_deref(),
            Some("vscode-insiders://file/C:/demo?windowId=_blank")
        );
        assert_eq!(
            source_url(Source::Vscode, Path::new("C:/demo"), false)
                .unwrap()
                .as_deref(),
            Some("vscode://file/C:/demo")
        );
        assert_eq!(
            source_url(Source::Idea, Path::new("C:/demo"), true).unwrap(),
            None
        );
    }

    #[test]
    fn install_help_names_the_command_and_platform_steps() {
        for source in [Source::Vscode, Source::VscodeInsiders, Source::Idea] {
            let help = install_help(source, "editor-command-missing");
            assert_eq!(help.editor, source.label());
            assert_eq!(help.reason, "editor-command-missing");
            assert!(!help.command.is_empty());
            assert!(help.title.contains(source.label()));
            assert!(help.hint.contains(&help.command));
            assert!(help.docs_url.starts_with("https://"));
            assert!(help.steps.len() >= 3, "安装步骤应包含平台操作与重启提醒");
            assert!(
                help.steps
                    .last()
                    .is_some_and(|step| step.contains("重启 Sol"))
            );
        }
        assert_eq!(install_help(Source::Vscode, "x").command, "code");
        assert_eq!(
            install_help(Source::VscodeInsiders, "x").command,
            "code-insiders"
        );
        assert_eq!(install_help(Source::Idea, "x").command, "idea");
    }

    #[test]
    fn editor_unavailable_carries_structured_install_help() {
        let error = editor_unavailable(Source::Vscode, "editor-command-missing", &["code".into()]);
        assert_eq!(error.code, EDITOR_NOT_FOUND);
        assert!(error.message.contains("安装"));
        let data = error.data.expect("错误应附带安装指引");
        assert_eq!(data["source"], "vscode");
        assert_eq!(data["editor"], "VS Code");
        assert_eq!(data["command"], "code");
        assert_eq!(data["reason"], "editor-command-missing");
        assert!(
            data["title"]
                .as_str()
                .is_some_and(|title| title.contains("VS Code"))
        );
        assert!(data["steps"].as_array().is_some());
        assert_eq!(error.detail.as_deref(), Some("code"));
    }

    #[test]
    fn launch_attempts_include_path_commands() {
        assert!(path_command_names(Source::Vscode).contains(&"code"));
        assert!(path_command_names(Source::Vscode).contains(&"code.cmd"));
        assert!(path_command_names(Source::VscodeInsiders).contains(&"code-insiders"));
        assert!(path_command_names(Source::Idea).contains(&"idea"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn registry_command_files_carry_full_extensions() {
        // 注册表 PATH 目录探测没有自动补 `.exe` 的搜索行为，候选必须带扩展名。
        for source in [Source::Vscode, Source::VscodeInsiders, Source::Idea] {
            assert!(
                registry_command_files(source)
                    .iter()
                    .all(|file| Path::new(file).extension().is_some()),
                "{} 的注册表候选都应带扩展名",
                source.label()
            );
        }
        assert!(registry_command_files(Source::Idea).contains(&"idea.exe"));
        assert!(registry_command_files(Source::Idea).contains(&"idea.cmd"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn percent_refs_expand_case_insensitive_names_with_spaces() {
        let vars = std::iter::once((
            "INTELLIJ IDEA".to_string(),
            r"C:\apps\JetBrains\idea\bin".to_string(),
        ))
        .collect::<std::collections::HashMap<String, String>>();
        // JetBrains 安装器写法：变量名带空格，PATH 里只有 %引用%。
        assert_eq!(
            expand_percent_refs(r"%IntelliJ IDEA%", &vars),
            r"C:\apps\JetBrains\idea\bin"
        );
        assert_eq!(
            expand_percent_refs(r"C:\bin;%IntelliJ IDEA%", &vars),
            r"C:\bin;C:\apps\JetBrains\idea\bin"
        );
        // 查不到的引用按原样保留，交给后续 is_file 过滤。
        assert_eq!(
            expand_percent_refs(r"%Unknown%\bin", &vars),
            r"%Unknown%\bin"
        );
        // 未配对的 % 不吞内容。
        assert_eq!(expand_percent_refs("50% off", &vars), "50% off");
        assert_eq!(expand_percent_refs("trailing%", &vars), "trailing%");
    }

    #[test]
    fn launch_args_keep_new_window_flag_before_path() {
        let mut command = Command::new("code");
        apply_launch_args(&mut command, Source::Vscode, Path::new("C:/demo"), true);
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, vec!["--new-window", "C:/demo"]);
    }
}

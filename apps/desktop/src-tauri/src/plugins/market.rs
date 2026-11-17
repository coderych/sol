use crate::{
    error::{HostError, HostResult},
    settings::PluginMarketSource,
    state::AppState,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::{AppHandle, Manager};

const INDEX_LIMIT: usize = 4 * 1024 * 1024;
const PACKAGE_LIMIT: usize = 128 * 1024 * 1024;
static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Index {
    schema_version: u64,
    plugins: Vec<Entry>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub name: Option<String>,
    pub description: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub offer_id: String,
    pub source_id: String,
    pub version: String,
    pub url: String,
    pub sha256: String,
    #[serde(skip)]
    pub entry: Entry,
    #[serde(skip)]
    pub source: PluginMarketSource,
    #[serde(skip)]
    location: Location,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    pub source_id: String,
    pub refreshed_at: Option<u64>,
    pub error: Option<HostError>,
}

#[derive(Clone, Serialize)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub version: String,
    pub offers: Vec<Offer>,
}

#[derive(Serialize)]
pub struct Snapshot {
    pub sources: Vec<SourceStatus>,
    pub plugins: Vec<Plugin>,
}

#[derive(Default)]
pub struct State {
    offers: Vec<Offer>,
    statuses: Vec<(PluginMarketSource, SourceStatus)>,
}

#[derive(Clone)]
enum Location {
    File(PathBuf),
    Remote(reqwest::Url),
}

fn invalid(message: &str) -> HostError {
    HostError::new("INVALID_ARGUMENT", message)
}
fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "无法读取市场文件或缓存")
}
fn network(error: reqwest::Error) -> HostError {
    HostError::new(
        if error.is_timeout() {
            "TIMEOUT"
        } else {
            "NETWORK_ERROR"
        },
        "市场连接或响应读取失败",
    )
}

fn digest(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes.as_ref())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn git_root(source: &PluginMarketSource) -> PathBuf {
    crate::paths::root()
        .join("cache/git-market")
        .join(digest(format!(
            "{}\n{}",
            source.url,
            source.reference.as_deref().unwrap_or("")
        )))
}

fn location(value: &str) -> HostResult<Location> {
    if value.len() > 8192 || value.chars().any(|c| c.is_control()) {
        return Err(invalid("市场地址无效"));
    }
    if Path::new(value).is_absolute() {
        return Ok(Location::File(value.into()));
    }
    let url = reqwest::Url::parse(value).map_err(|_| invalid("市场地址须为 URL 或绝对路径"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid("市场地址不允许内嵌凭据"));
    }
    match url.scheme() {
        "file" => Ok(Location::File(
            url.to_file_path()
                .map_err(|_| invalid("本地文件 URL 无效"))?,
        )),
        "http" | "https" => Ok(Location::Remote(url)),
        _ => Err(invalid("市场仅支持 HTTP(S) 或本地文件")),
    }
}

fn read_file(path: &Path, limit: usize) -> HostResult<Vec<u8>> {
    let path = super::files::checked(path)?;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(io)?
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() > limit {
        return Err(HostError::new("QUOTA_EXCEEDED", "市场文件超过大小上限"));
    }
    Ok(bytes)
}

async fn read(location: &Location, limit: usize) -> HostResult<Vec<u8>> {
    match location {
        Location::File(path) => {
            let path = path.clone();
            tauri::async_runtime::spawn_blocking(move || read_file(&path, limit))
                .await
                .map_err(io)?
        }
        Location::Remote(url) => {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .redirect(reqwest::redirect::Policy::custom(|attempt| {
                    let url = attempt.url();
                    if attempt.previous().len() >= 5
                        || !matches!(url.scheme(), "http" | "https")
                        || !url.username().is_empty()
                        || url.password().is_some()
                    {
                        attempt.error("市场重定向无效或超过五次")
                    } else {
                        attempt.follow()
                    }
                }))
                .build()
                .map_err(network)?;
            let mut response = client.get(url.clone()).send().await.map_err(network)?;
            if !response.status().is_success() {
                return Err(HostError::new(
                    "NETWORK_ERROR",
                    format!("市场响应状态 {}", response.status().as_u16()),
                ));
            }
            if response
                .content_length()
                .is_some_and(|size| size > limit as u64)
            {
                return Err(HostError::new("QUOTA_EXCEEDED", "市场响应超过大小上限"));
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(network)? {
                if bytes.len() + chunk.len() > limit {
                    return Err(HostError::new("QUOTA_EXCEEDED", "市场响应超过大小上限"));
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(bytes)
        }
    }
}

fn parse(bytes: &[u8], source: &PluginMarketSource, index: &Location) -> HostResult<Vec<Offer>> {
    let index_document: Index =
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
            .map_err(|_| invalid("市场索引不是有效 v1 JSON"))?;
    if index_document.schema_version != 1 || index_document.plugins.len() > 4096 {
        return Err(invalid("市场索引须为 v1 且最多包含 4096 个版本"));
    }
    let mut versions = BTreeSet::new();
    index_document
        .plugins
        .into_iter()
        .map(|entry| {
            if !crate::settings::is_plugin_command(&format!("{}:check", entry.id))
                || semver::Version::parse(&entry.version).is_err()
                || !versions.insert((entry.id.clone(), entry.version.clone()))
                || entry.sha256.len() != 64
                || !entry.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
                || entry.url.is_empty()
                || entry.url.len() > 8192
                || entry
                    .name
                    .as_ref()
                    .is_some_and(|name| name.trim().is_empty() || name.chars().count() > 128)
                || entry
                    .description
                    .as_ref()
                    .is_some_and(|description| description.chars().count() > 2048)
            {
                return Err(invalid("市场插件 ID、版本、包地址、摘要或元数据无效"));
            }
            let target = match index {
                Location::Remote(base) => location(
                    base.join(&entry.url)
                        .map_err(|_| invalid("相对包 URL 无效"))?
                        .as_str(),
                )?,
                Location::File(path) => {
                    if let Ok(absolute) = location(&entry.url) {
                        absolute
                    } else {
                        let relative = super::manifest::relative_path(&entry.url)?;
                        Location::File(
                            path.parent()
                                .ok_or_else(|| invalid("索引没有父目录"))?
                                .join(relative),
                        )
                    }
                }
            };
            if matches!(index, Location::Remote(_)) && matches!(target, Location::File(_)) {
                return Err(invalid("远程索引不能读取本机包路径"));
            }
            if source.kind == "git"
                && let Location::File(target) = &target
                && let Location::File(index) = index
                && !target.starts_with(index.parent().unwrap())
            {
                return Err(invalid("Git 市场包必须位于仓库内"));
            }
            Ok(Offer {
                offer_id: super::id("offer"),
                source_id: source.id.clone(),
                version: entry.version.clone(),
                url: entry.url.clone(),
                sha256: entry.sha256.to_ascii_lowercase(),
                entry,
                source: source.clone(),
                location: target,
            })
        })
        .collect()
}

async fn git(root: &Path, args: &[&str]) -> HostResult<()> {
    let mut command = tokio::process::Command::new("git");
    command
        .current_dir(root)
        .args([
            "-c",
            if cfg!(windows) {
                "core.hooksPath=NUL"
            } else {
                "core.hooksPath=/dev/null"
            },
            "-c",
            "credential.helper=",
            "-c",
            "core.askPass=",
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let child = command
        .spawn()
        .map_err(|_| HostError::new("IO_ERROR", "无法启动 Git，请安装 Git 后重试"))?;
    let status = tokio::time::timeout(Duration::from_secs(45), child.wait_with_output())
        .await
        .map_err(|_| HostError::new("TIMEOUT", "Git 市场刷新超时"))?
        .map_err(io)?
        .status;
    if !status.success() {
        return Err(HostError::new(
            "NETWORK_ERROR",
            "Git 市场读取失败，请检查地址和分支或标签",
        ));
    }
    Ok(())
}

async fn index_location(source: &PluginMarketSource) -> HostResult<Location> {
    let base = location(&source.url)?;
    if source.kind == "git" {
        let root = git_root(source);
        std::fs::create_dir_all(&root).map_err(io)?;
        let cache = super::files::checked(root.parent().unwrap())?;
        let root = super::files::checked(&root)?;
        if !root.starts_with(&cache) || root == cache {
            return Err(invalid("Git 缓存路径无效"));
        }
        if root.join(".git").exists() {
            super::files::checked(&root.join(".git"))?;
        }
        if !root.join(".git").exists() {
            git(&root, &["init", "--quiet"]).await?;
        }
        git(&root, &["config", "remote.origin.url", &source.url]).await?;
        let reference = source.reference.as_deref().unwrap_or("HEAD");
        git(
            &root,
            &["fetch", "--depth=1", "--no-tags", "origin", reference],
        )
        .await?;
        git(&root, &["reset", "--hard", "FETCH_HEAD"]).await?;
        git(&root, &["clean", "-ffdx"]).await?;
        Ok(Location::File(root.join("index.json")))
    } else if source.kind == "directory" {
        match base {
            Location::File(root) => Ok(Location::File(root.join("index.json"))),
            Location::Remote(mut url) => {
                if !url.path().ends_with('/') {
                    url.set_path(&format!("{}/", url.path()));
                }
                Ok(Location::Remote(
                    url.join("index.json")
                        .map_err(|_| invalid("市场目录 URL 无效"))?,
                ))
            }
        }
    } else {
        Ok(base)
    }
}

fn sources(app: &AppHandle) -> Vec<PluginMarketSource> {
    app.state::<AppState>()
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .value
        .plugin_sources
        .clone()
}

pub fn ensure_source(app: &AppHandle, source: &PluginMarketSource) -> HostResult<()> {
    if !source.enabled || !sources(app).contains(source) {
        return Err(HostError::new(
            "CONFLICT",
            "市场来源已变更或停用，请刷新后重新检查安装",
        ));
    }
    Ok(())
}

fn snapshot(state: &State, sources: &[PluginMarketSource]) -> Snapshot {
    let statuses = sources
        .iter()
        .map(|source| {
            state
                .statuses
                .iter()
                .find(|(previous, _)| previous == source)
                .map(|(_, status)| status.clone())
                .unwrap_or(SourceStatus {
                    source_id: source.id.clone(),
                    refreshed_at: None,
                    error: None,
                })
        })
        .collect();
    let mut groups: BTreeMap<String, Vec<Offer>> = BTreeMap::new();
    for offer in state
        .offers
        .iter()
        .filter(|offer| offer.source.enabled && sources.contains(&offer.source))
    {
        groups
            .entry(offer.entry.id.clone())
            .or_default()
            .push(offer.clone());
    }
    let plugins = groups
        .into_iter()
        .map(|(id, mut offers)| {
            offers.sort_by(|a, b| {
                semver::Version::parse(&b.version)
                    .unwrap()
                    .cmp_precedence(&semver::Version::parse(&a.version).unwrap())
                    .then_with(|| a.source_id.cmp(&b.source_id))
            });
            let highest = &offers[0];
            Plugin {
                name: highest.entry.name.clone().unwrap_or_else(|| id.clone()),
                description: highest.entry.description.clone(),
                version: highest.version.clone(),
                id,
                offers,
            }
        })
        .collect();
    Snapshot {
        sources: statuses,
        plugins,
    }
}

async fn refresh_source(source: &PluginMarketSource) -> HostResult<Vec<Offer>> {
    if !source.enabled {
        return Ok(Vec::new());
    }
    tokio::time::timeout(Duration::from_secs(60), async {
        let index = index_location(source).await?;
        parse(&read(&index, INDEX_LIMIT).await?, source, &index)
    })
    .await
    .map_err(|_| HostError::new("TIMEOUT", "市场来源刷新超时"))?
}

#[tauri::command]
pub async fn plugins_market(
    app: AppHandle,
    webview: tauri::Webview,
    refresh: bool,
) -> HostResult<Snapshot> {
    super::host_only(&webview)?;
    let _refresh = REFRESH.lock().await;
    let configured = sources(&app);
    if refresh {
        let mut next = State::default();
        let reads: Vec<_> = configured
            .iter()
            .map(|source| {
                let source = source.clone();
                tauri::async_runtime::spawn(async move { refresh_source(&source).await })
            })
            .collect();
        for (source, handle) in configured.iter().zip(reads) {
            let result = handle.await.map_err(io).and_then(|result| result);
            let error = match result {
                Ok(offers) => {
                    next.offers.extend(offers);
                    None
                }
                Err(error) => Some(error),
            };
            next.statuses.push((
                source.clone(),
                SourceStatus {
                    source_id: source.id.clone(),
                    refreshed_at: source.enabled.then(super::now),
                    error,
                },
            ));
        }
        if sources(&app) != configured {
            return Err(HostError::new("CONFLICT", "刷新期间市场来源已改变，请重试"));
        }
        *app.state::<AppState>()
            .plugins
            .market
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = next;
    }
    Ok(snapshot(
        &app.state::<AppState>()
            .plugins
            .market
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
        &configured,
    ))
}

#[tauri::command]
pub async fn plugins_market_prepare(
    app: AppHandle,
    webview: tauri::Webview,
    offer_id: String,
) -> HostResult<serde_json::Value> {
    super::host_only(&webview)?;
    let offer = app
        .state::<AppState>()
        .plugins
        .market
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .offers
        .iter()
        .find(|offer| offer.offer_id == offer_id)
        .cloned()
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "市场候选已失效，请刷新"))?;
    ensure_source(&app, &offer.source)?;
    // Git 刷新会替换工作树；读取期间固定缓存，避免路径校验后被 reset 改成链接。
    let git_read = if offer.source.kind == "git" {
        Some(REFRESH.lock().await)
    } else {
        None
    };
    if offer.source.kind == "git"
        && let Location::File(path) = &offer.location
        && !super::files::checked(path)?
            .starts_with(super::files::checked(&git_root(&offer.source))?)
    {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "Git 市场包不允许通过链接离开仓库",
        ));
    }
    let bytes = read(&offer.location, PACKAGE_LIMIT).await?;
    drop(git_read);
    tauri::async_runtime::spawn_blocking(move || {
        if digest(&bytes) != offer.sha256 {
            return Err(HostError::new(
                "CONFLICT",
                "市场包 SHA-256 与索引不符，已拒绝安装",
            ));
        }
        let target = super::distribution::staging_root().join(super::id("download"));
        std::fs::create_dir_all(&target).map_err(io)?;
        let result = (|| {
            let archive = target.join("package.zip");
            std::fs::write(&archive, bytes).map_err(io)?;
            super::distribution::prepare(&app, &archive, Some(offer))
        })();
        super::distribution::cleanup(&target);
        result
    })
    .await
    .map_err(io)?
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source() -> PluginMarketSource {
        PluginMarketSource {
            id: "test".into(),
            name: "测试".into(),
            kind: "index".into(),
            url: "https://example.com/market/index.json".into(),
            enabled: true,
            reference: None,
        }
    }
    fn entry(version: &str) -> serde_json::Value {
        serde_json::json!({"id":"org.sol.test","version":version,"url":format!("releases/{version}.zip"),"sha256":"a".repeat(64)})
    }
    #[test]
    fn index_resolves_relative_packages_and_rejects_wrong_identity_digest_and_duplicate_version() {
        let source = source();
        let index = location(&source.url).unwrap();
        let parse_entries = |plugins| {
            parse(
                &serde_json::to_vec(&serde_json::json!({"schemaVersion":1,"plugins":plugins}))
                    .unwrap(),
                &source,
                &index,
            )
        };
        let offers = parse_entries(vec![entry("1.0.0")]).unwrap();
        assert!(
            matches!(&offers[0].location, Location::Remote(url) if url.as_str() == "https://example.com/market/releases/1.0.0.zip")
        );
        assert!(parse_entries(vec![entry("1.0.0"), entry("1.0.0")]).is_err());
        for (field, value) in [
            ("id", "wrong"),
            ("version", "latest"),
            ("sha256", "bad"),
            ("url", "file:///private.zip"),
        ] {
            let mut item = entry("1.0.0");
            item[field] = serde_json::json!(value);
            assert!(parse_entries(vec![item]).is_err());
        }
    }
    #[test]
    fn aggregation_uses_semver_and_keeps_all_sources_without_reusing_changed_source_entries() {
        let first = source();
        let mut second = source();
        second.id = "other".into();
        let build = |source: &PluginMarketSource, version| {
            parse(
                &serde_json::to_vec(
                    &serde_json::json!({"schemaVersion":1,"plugins":[entry(version)]}),
                )
                .unwrap(),
                source,
                &location(&source.url).unwrap(),
            )
            .unwrap()
        };
        let state = State {
            offers: [build(&first, "1.9.0"), build(&second, "1.10.0")].concat(),
            statuses: Vec::new(),
        };
        let view = snapshot(&state, &[first.clone(), second.clone()]);
        assert_eq!(view.plugins[0].version, "1.10.0");
        assert_eq!(view.plugins[0].offers.len(), 2);
        second.url = "https://example.com/changed.json".into();
        assert_eq!(
            snapshot(&state, &[first, second]).plugins[0].offers.len(),
            1
        );
    }
    #[tokio::test]
    async fn disabled_source_does_not_access_missing_files_or_git() {
        for kind in ["index", "directory", "git"] {
            let mut source = source();
            source.enabled = false;
            source.kind = kind.into();
            source.url = "invalid://must-not-be-read".into();
            assert!(refresh_source(&source).await.unwrap().is_empty());
        }
    }
    #[test]
    fn local_packages_reject_traversal_and_git_cannot_reference_host_files() {
        let mut source = source();
        let root = std::env::temp_dir().join("sol-market-test");
        let index = Location::File(root.join("index.json"));
        let check = |source: &PluginMarketSource, url: &str| {
            let mut item = entry("1.0.0");
            item["url"] = serde_json::json!(url);
            parse(
                &serde_json::to_vec(&serde_json::json!({"schemaVersion":1,"plugins":[item]}))
                    .unwrap(),
                source,
                &index,
            )
        };
        assert!(
            matches!(&check(&source, "releases/1.0.0.zip").unwrap()[0].location, Location::File(path) if path == &root.join("releases/1.0.0.zip"))
        );
        assert!(check(&source, "../outside.zip").is_err());
        source.kind = "git".into();
        assert!(
            check(
                &source,
                &std::env::temp_dir().join("outside.zip").to_string_lossy()
            )
            .is_err()
        );
        assert!(check(&source, "https://example.com/package.zip").is_ok());
    }
}

use crate::{
    error::{HostError, HostResult},
    settings::{PluginMarketSource, SettingsDiagnostic, SettingsState},
    state::AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};
use tauri::{AppHandle, Manager};

use super::manifest::{Engines, Languages, LocalizedText};

const INDEX_LIMIT: usize = 4 * 1024 * 1024;
const PACKAGE_LIMIT: usize = 128 * 1024 * 1024;
static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static GIT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static MARKET_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let url = attempt.url();
            let downgraded = attempt
                .previous()
                .iter()
                .any(|prev| prev.scheme() == "https")
                && url.scheme() != "https";
            if attempt.previous().len() >= 5
                || downgraded
                || validate_remote_url(url, allow_local_market_urls()).is_err()
            {
                attempt.error("市场重定向无效、不安全或超过五次")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .expect("初始化市场 HTTP 客户端")
});

fn allow_local_market_urls() -> bool {
    cfg!(debug_assertions) || cfg!(test)
}

fn is_forbidden_v4(ip: Ipv4Addr, allow_local: bool) -> bool {
    let octets = ip.octets();
    let is_cgnat = octets[0] == 100 && (octets[1] & 0xc0) == 64;
    if ip.is_loopback() {
        return !allow_local;
    }
    ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || is_cgnat
}

fn is_forbidden_v6(ip: Ipv6Addr, allow_local: bool) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_forbidden_v4(v4, allow_local);
    }
    if ip.is_loopback() {
        return !allow_local;
    }
    let seg0 = ip.segments()[0];
    let is_ula = (seg0 & 0xfe00) == 0xfc00;
    let is_link_local = (seg0 & 0xffc0) == 0xfe80;
    ip.is_unspecified() || ip.is_multicast() || is_ula || is_link_local
}

fn is_forbidden_ip(ip: IpAddr, allow_local: bool) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_v4(v4, allow_local),
        IpAddr::V6(v6) => is_forbidden_v6(v6, allow_local),
    }
}

fn validate_remote_url(url: &reqwest::Url, allow_local: bool) -> HostResult<()> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(invalid("市场仅支持无凭据的 HTTP(S) 地址"));
    }
    match url.host() {
        Some(url::Host::Domain(domain)) => {
            let lower = domain.to_ascii_lowercase();
            if lower == "metadata.google.internal" {
                return Err(invalid("市场地址不允许指向内网元数据服务"));
            }
            if (lower == "localhost" || lower.ends_with(".localhost")) && !allow_local {
                return Err(invalid("生产环境下市场地址不允许指向本机回环"));
            }
            Ok(())
        }
        Some(url::Host::Ipv4(ip)) => {
            if is_forbidden_v4(ip, allow_local) {
                return Err(invalid("市场地址不允许指向私网或链路本地地址"));
            }
            Ok(())
        }
        Some(url::Host::Ipv6(ip)) => {
            if is_forbidden_v6(ip, allow_local) {
                return Err(invalid("市场地址不允许指向私网或链路本地地址"));
            }
            Ok(())
        }
        None => Err(invalid("市场地址缺少主机名")),
    }
}

fn sanitize_market_icon(raw: Option<String>) -> Option<String> {
    use base64::Engine;
    let icon = raw?.trim().to_owned();
    if icon.is_empty() || icon.len() > 2 * 1024 * 1024 {
        return None;
    }
    if let Some(rest) = icon.strip_prefix("data:") {
        let (meta, payload) = rest.split_once(',')?;
        let lower_meta = meta.to_ascii_lowercase();
        let mime = lower_meta.strip_suffix(";base64")?;
        if !matches!(
            mime,
            "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "image/svg+xml"
        ) {
            return None;
        }
        if mime == "image/svg+xml" {
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(payload.trim())
                .ok()?;
            super::manifest::validate_svg_bytes(&decoded).ok()?;
        }
        return Some(icon);
    }
    let parsed = reqwest::Url::parse(&icon).ok()?;
    validate_remote_url(&parsed, allow_local_market_urls()).ok()?;
    Some(icon)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Index {
    #[serde(default)]
    plugins: Vec<Entry>,
    #[serde(default)]
    directories: Vec<Directory>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Directory {
    id: String,
    version: Option<String>,
    path: String,
    /// 上架/更新时间（毫秒），由官方打包脚本写入；旧索引缺省时按未知处理。
    #[serde(default, rename = "publishedAt")]
    published_at: Option<u64>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketHttpScope {
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_setting: Option<String>,
    #[serde(default)]
    pub paths: Vec<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryScopes {
    #[serde(default)]
    pub http: Vec<MarketHttpScope>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryCommand {
    pub code: String,
    #[serde(default)]
    pub name: LocalizedText,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub matches: Option<Vec<Value>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketCommand {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matches: Option<Vec<Value>>,
    #[serde(skip)]
    name_text: LocalizedText,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub version: String,
    pub engines: Engines,
    pub url: String,
    pub sha256: String,
    pub name: Option<LocalizedText>,
    pub description: Option<LocalizedText>,
    #[serde(default)]
    pub changelog: Option<LocalizedText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// 可选的上架时间（毫秒）；远程/本地索引可提供，用于“可安装”列表排序。
    #[serde(default, rename = "publishedAt")]
    pub published_at: Option<u64>,
    #[serde(default)]
    pub commands: Vec<EntryCommand>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub scopes: Option<EntryScopes>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub offer_id: String,
    pub source_id: String,
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub changelog: Option<String>,
    /// 该版本上架/更新时间（毫秒）。
    pub published_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<MarketCommand>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub http_scopes: Vec<MarketHttpScope>,
    #[serde(skip)]
    pub entry: Entry,
    #[serde(skip)]
    pub source: PluginMarketSource,
    /// 目录报价保留清单语言表与原始元数据，快照时按当前语言重新投影。
    #[serde(skip)]
    languages: Languages,
    #[serde(skip)]
    changelog_text: Option<LocalizedText>,
    #[serde(skip)]
    location: Location,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    pub source_id: String,
    pub refreshed_at: Option<u64>,
    pub error: Option<HostError>,
    pub incompatible: usize,
}

pub struct ParseOutcome {
    pub offers: Vec<Offer>,
    /// 与当前 Sol SDK 不兼容的插件 ID；计数按去重后的插件数展示。
    pub incompatible_ids: BTreeSet<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub version: String,
    pub icon: Option<String>,
    /// 该插件所有报价中最新的上架/更新时间（毫秒），缺失时按未知处理。
    pub published_at: Option<u64>,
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

fn git_index(root: &Path, source: &PluginMarketSource) -> HostResult<PathBuf> {
    let relative = source
        .path
        .as_deref()
        .map(super::manifest::relative_path)
        .transpose()?
        .unwrap_or_default();
    Ok(root.join(relative).join("index.json"))
}

static OFFICIAL_MARKET: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn init_official_market(app: &AppHandle) -> HostResult<()> {
    #[cfg(debug_assertions)]
    let dir = {
        let _ = app;
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins")
    };
    #[cfg(not(debug_assertions))]
    let dir = app
        .path()
        .resource_dir()
        .map_err(io)?
        .join("official-market");
    let _ = OFFICIAL_MARKET.set(dir);
    Ok(())
}

pub(crate) fn official_market_dir() -> HostResult<PathBuf> {
    OFFICIAL_MARKET
        .get()
        .cloned()
        .ok_or_else(|| HostError::new("IO_ERROR", "官方市场目录尚未初始化"))
}

fn official_seed(sources: &mut Vec<PluginMarketSource>) -> Option<SettingsDiagnostic> {
    if sources
        .iter()
        .any(|source| source.id == crate::settings::OFFICIAL_SOURCE_ID)
    {
        return None;
    }
    if sources.len() >= 16 {
        return Some(SettingsDiagnostic {
            level: "warning".into(),
            code: "official_market_source_skipped".into(),
            message: "市场源已达 16 个上限，腾出位置后可手动添加官方源".into(),
        });
    }
    sources.push(PluginMarketSource {
        id: crate::settings::OFFICIAL_SOURCE_ID.into(),
        name: "官方插件".into(),
        kind: "directory".into(),
        url: crate::settings::OFFICIAL_SOURCE_URL.into(),
        reference: None,
        path: None,
        enabled: true,
    });
    None
}

pub fn seed_official_source(state: &mut SettingsState) -> HostResult<()> {
    if state.value.official_market_seeded {
        return Ok(());
    }
    state.value.official_market_seeded = true;
    let diagnostic = official_seed(&mut state.value.plugin_sources);
    let value = serde_json::to_value(&state.value).map_err(io)?;
    crate::settings::persist(state, &value, state.revision)?;
    if let Some(diagnostic) = diagnostic {
        state.diagnostics.push(diagnostic);
    }
    Ok(())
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
            let allow_local = allow_local_market_urls();
            validate_remote_url(url, allow_local)?;
            if let Some(url::Host::Domain(domain)) = url.host() {
                let port = url.port_or_known_default().unwrap_or(80);
                if let Ok(addrs) = tokio::net::lookup_host((domain, port)).await {
                    for addr in addrs {
                        if is_forbidden_ip(addr.ip(), allow_local) {
                            return Err(invalid("市场域名解析到了私网或受限地址"));
                        }
                    }
                }
            }
            let mut response = MARKET_CLIENT
                .get(url.clone())
                .send()
                .await
                .map_err(network)?;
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

fn entry_text(value: &Option<LocalizedText>, max: usize, allow_empty: bool) -> HostResult<()> {
    let Some(value) = value else {
        return Ok(());
    };
    let texts: Vec<&str> = match value {
        LocalizedText::Plain(text) => vec![text],
        LocalizedText::Table(table) => table.values().map(String::as_str).collect(),
    };
    if texts.is_empty()
        || texts
            .iter()
            .any(|text| text.chars().count() > max || (!allow_empty && text.trim().is_empty()))
    {
        return Err(invalid("市场插件 ID、版本、包地址、摘要或元数据无效"));
    }
    Ok(())
}

fn offer_compatible(engines: &Engines) -> HostResult<bool> {
    match super::manifest::check_engines_spec(engines) {
        Ok(()) => Ok(true),
        Err(error) if error.code == "INCOMPATIBLE_SDK" => Ok(false),
        Err(error) => Err(error),
    }
}

fn parse(
    bytes: &[u8],
    source: &PluginMarketSource,
    index: &Location,
    locale: &str,
) -> HostResult<ParseOutcome> {
    let index_document: Index =
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
            .map_err(|_| invalid("市场索引无效"))?;
    if index_document.plugins.len() > 4096 || index_document.directories.len() > 1024 {
        return Err(invalid("市场索引无效"));
    }
    let languages = Languages::new();
    let mut offers = Vec::new();
    let mut all_ids = BTreeSet::new();
    let mut compatible_ids = BTreeSet::new();
    for mut entry in index_document.plugins {
        if !crate::settings::is_plugin_command(&format!("{}:check", entry.id))
            || semver::Version::parse(&entry.version).is_err()
            || entry.sha256.len() != 64
            || !entry.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
            || entry.url.is_empty()
            || entry.url.len() > 8192
        {
            return Err(invalid("市场插件 ID、版本、包地址、摘要或元数据无效"));
        }
        entry.icon = sanitize_market_icon(entry.icon);
        entry_text(&entry.name, 128, false)?;
        entry_text(&entry.description, 2048, true)?;
        entry_text(&entry.changelog, 20_000, true)?;
        let id = entry.id.clone();
        all_ids.insert(id.clone());
        if !offer_compatible(&entry.engines)? {
            continue;
        }
        compatible_ids.insert(id);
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
        let changelog_text = entry.changelog.clone();
        let changelog = changelog_text
            .as_ref()
            .map(|text| super::manifest::localize(text, locale, &languages));
        let commands = entry
            .commands
            .iter()
            .map(|cmd| MarketCommand {
                id: format!("{}:{}", entry.id, cmd.code),
                name: super::manifest::localize(&cmd.name, locale, &languages),
                kind: cmd.kind.clone(),
                icon_url: None,
                matches: cmd.matches.clone(),
                name_text: cmd.name.clone(),
            })
            .collect();
        let permissions = entry.permissions.clone();
        let http_scopes = if permissions.iter().any(|p| p == "http") {
            entry
                .scopes
                .as_ref()
                .map(|scopes| scopes.http.clone())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        offers.push(Offer {
            offer_id: super::id("offer"),
            source_id: source.id.clone(),
            version: entry.version.clone(),
            url: entry.url.clone(),
            sha256: entry.sha256.to_ascii_lowercase(),
            changelog,
            published_at: entry.published_at,
            commands,
            permissions,
            http_scopes,
            entry,
            source: source.clone(),
            languages: Languages::new(),
            changelog_text,
            location: target,
        });
    }
    for directory in &index_document.directories {
        let outcome = directory_offers(index, source, directory, locale)?;
        compatible_ids.extend(outcome.offers.iter().map(|offer| offer.entry.id.clone()));
        all_ids.extend(outcome.incompatible_ids);
        offers.extend(outcome.offers);
    }
    let mut versions = BTreeSet::new();
    for offer in &offers {
        if !versions.insert((offer.entry.id.clone(), offer.version.clone())) {
            return Err(invalid("市场插件 ID 与版本重复"));
        }
    }
    // 只有零个可安装报价的插件 ID 才计为不兼容：同 ID 存在任一兼容版本即可安装。
    let incompatible_ids = all_ids.difference(&compatible_ids).cloned().collect();
    Ok(ParseOutcome {
        offers,
        incompatible_ids,
    })
}

fn zip_manifest(bytes: &[u8]) -> HostResult<Value> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| invalid("插件包不是有效 zip"))?;
    let entry = archive
        .by_name("sol.plugin.json")
        .map_err(|_| invalid("插件包缺少清单"))?;
    if entry.size() > 1024 * 1024 {
        return Err(invalid("插件清单过大"));
    }
    let mut manifest = Vec::new();
    entry
        .take(1024 * 1024 + 1)
        .read_to_end(&mut manifest)
        .map_err(io)?;
    serde_json::from_slice(&manifest).map_err(|_| invalid("插件清单 JSON 无效"))
}

struct ScannedPackage {
    path: PathBuf,
    sha256: String,
    manifest: Value,
    engines: Engines,
    compatible: bool,
    languages: Languages,
    name: Option<LocalizedText>,
    description: Option<LocalizedText>,
    changelog: Option<LocalizedText>,
    commands: Vec<MarketCommand>,
    permissions: Vec<String>,
    http_scopes: Vec<MarketHttpScope>,
}

fn directory_offers(
    index: &Location,
    source: &PluginMarketSource,
    directory: &Directory,
    locale: &str,
) -> HostResult<ParseOutcome> {
    let Location::File(index_file) = index else {
        return Err(invalid("目录索引必须位于本地文件"));
    };
    if !crate::settings::is_plugin_command(&format!("{}:check", directory.id)) {
        return Err(invalid("目录索引插件 ID 无效"));
    }
    let relative = super::manifest::relative_path(&directory.path)?;
    let index_dir = index_file
        .parent()
        .ok_or_else(|| invalid("索引没有父目录"))?;
    let index_dir = super::files::checked(index_dir)?;
    let root = super::files::checked(&index_dir.join(relative))?;
    if !root.starts_with(&index_dir) || !root.is_dir() {
        return Err(invalid("目录索引路径无效"));
    }
    let pinned = directory
        .version
        .as_ref()
        .map(|version| format!("{version}.zip"));
    let mut names: Vec<String> = std::fs::read_dir(&root)
        .map_err(io)?
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .filter(|name| name.ends_with(".zip") && pinned.as_ref().is_none_or(|file| name == file))
        .collect();
    names.sort();
    if pinned.is_some() && names.is_empty() {
        return Err(invalid("目录中缺少指定版本的插件包"));
    }
    if names.len() > 4096 {
        return Err(HostError::new("QUOTA_EXCEEDED", "目录索引包含过多插件包"));
    }
    let mut scanned: Vec<ScannedPackage> = Vec::new();
    for name in names {
        let path = super::files::checked(&root.join(&name))?;
        let metadata = std::fs::metadata(&path).map_err(io)?;
        if !metadata.is_file() || metadata.len() > PACKAGE_LIMIT as u64 {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "目录索引插件包超过大小上限",
            ));
        }
        let bytes = std::fs::read(&path).map_err(io)?;
        let sha256 = digest(&bytes);
        let manifest = zip_manifest(&bytes)?;
        let id = manifest
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if id != directory.id {
            return Err(invalid("目录内插件 ID 与索引不符"));
        }
        let version = manifest
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if directory.version.as_deref().is_some_and(|v| v != version)
            || semver::Version::parse(version).is_err()
        {
            return Err(invalid("目录内插件版本无效"));
        }
        let engines: Engines = serde_json::from_value(
            manifest
                .get("engines")
                .cloned()
                .ok_or_else(|| invalid("目录内插件清单缺少 engines"))?,
        )
        .map_err(|_| invalid("目录内插件 engines 无效"))?;
        let compatible = offer_compatible(&engines)?;
        let languages: Languages = manifest
            .get("languages")
            .cloned()
            .map(serde_json::from_value::<Languages>)
            .transpose()
            .map_err(|_| invalid("目录内插件语言表无效"))?
            .unwrap_or_default();
        let localize = |field: &str| -> HostResult<Option<LocalizedText>> {
            let Some(value) = manifest.get(field) else {
                return Ok(None);
            };
            serde_json::from_value(value.clone())
                .map(Some)
                .map_err(|_| invalid("目录内插件元数据无效"))
        };
        let name = localize("name")?;
        let description = localize("description")?;
        let changelog = localize("changelog")?;
        let name_text = name
            .as_ref()
            .map(|text| super::manifest::localize(text, locale, &languages));
        let description_text = description
            .as_ref()
            .map(|text| super::manifest::localize(text, locale, &languages));
        if name_text
            .as_ref()
            .is_some_and(|name| name.trim().is_empty() || name.chars().count() > 128)
            || description_text
                .as_ref()
                .is_some_and(|description| description.chars().count() > 2048)
        {
            return Err(invalid("目录内插件元数据无效"));
        }
        let raw_commands: Vec<EntryCommand> = manifest
            .get("commands")
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default();
        let mut commands = Vec::with_capacity(raw_commands.len());
        for cmd in raw_commands {
            let icon_url = if let Some(icon_path) = cmd.icon.as_deref().filter(|s| !s.is_empty()) {
                zip_icon(&bytes, icon_path).ok().flatten()
            } else {
                None
            };
            commands.push(MarketCommand {
                id: format!("{id}:{}", cmd.code),
                name: super::manifest::localize(&cmd.name, locale, &languages),
                kind: cmd.kind,
                icon_url,
                matches: cmd.matches,
                name_text: cmd.name,
            });
        }
        let permissions: Vec<String> = manifest
            .get("permissions")
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default();
        let http_scopes: Vec<MarketHttpScope> = if permissions.iter().any(|p| p == "http") {
            manifest
                .get("scopes")
                .and_then(|scopes| scopes.get("http"))
                .and_then(|value| serde_json::from_value(value.clone()).ok())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        scanned.push(ScannedPackage {
            path,
            sha256,
            manifest,
            engines,
            compatible,
            languages,
            name,
            description,
            changelog,
            commands,
            permissions,
            http_scopes,
        });
    }
    // 目录内没有任何兼容版本时才把该插件 ID 记为不兼容；有兼容版本即可安装。
    let incompatible_ids = if !scanned.is_empty() && scanned.iter().all(|scan| !scan.compatible) {
        BTreeSet::from([directory.id.clone()])
    } else {
        BTreeSet::new()
    };
    let max_index = scanned
        .iter()
        .enumerate()
        .filter(|(_, scan)| scan.compatible)
        .max_by(|(_, left), (_, right)| {
            let version = |scan: &ScannedPackage| {
                scan.manifest
                    .get("version")
                    .and_then(Value::as_str)
                    .and_then(|version| semver::Version::parse(version).ok())
            };
            version(left).cmp(&version(right))
        })
        .map(|(index, _)| index);
    let icon = if let Some(index) = max_index {
        let scan = &scanned[index];
        let bytes = std::fs::read(&scan.path).map_err(io)?;
        zip_icon(
            &bytes,
            scan.manifest
                .get("icon")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )?
    } else {
        None
    };
    let mut offers = Vec::new();
    for (index, scan) in scanned.into_iter().enumerate() {
        if !scan.compatible {
            continue;
        }
        let ScannedPackage {
            path,
            sha256,
            manifest,
            engines,
            languages,
            name,
            description,
            changelog: changelog_text,
            commands,
            permissions,
            http_scopes,
            ..
        } = scan;
        let id = manifest
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let version = manifest
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let url = format!("{}/{}", directory.path, name_of(&path));
        let entry_icon = if Some(index) == max_index {
            icon.clone()
        } else {
            None
        };
        let changelog = changelog_text
            .as_ref()
            .map(|text| super::manifest::localize(text, locale, &languages))
            .map(|text| text.chars().take(20_000).collect::<String>());
        offers.push(Offer {
            offer_id: super::id("offer"),
            source_id: source.id.clone(),
            version: version.clone(),
            url: url.clone(),
            sha256: sha256.clone(),
            changelog,
            published_at: directory.published_at,
            commands,
            permissions,
            http_scopes,
            entry: Entry {
                id: id.into(),
                version,
                engines,
                url,
                sha256,
                name,
                description,
                changelog: changelog_text.clone(),
                icon: entry_icon,
                published_at: directory.published_at,
                commands: Vec::new(),
                permissions: Vec::new(),
                scopes: None,
            },
            source: source.clone(),
            languages,
            changelog_text,
            location: Location::File(path),
        });
    }
    Ok(ParseOutcome {
        offers,
        incompatible_ids,
    })
}

fn zip_icon(bytes: &[u8], icon: &str) -> HostResult<Option<String>> {
    use base64::Engine;
    if icon.is_empty() {
        return Ok(None);
    }
    let relative = super::manifest::relative_path(icon)?;
    let Some(relative) = relative.to_str() else {
        return Ok(None);
    };
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| invalid("插件包不是有效 zip"))?;
    let Ok(entry) = archive.by_name(relative) else {
        return Ok(None);
    };
    if entry.size() > 4 * 1024 * 1024 {
        return Ok(None);
    }
    let mut icon_bytes = Vec::new();
    entry
        .take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut icon_bytes)
        .map_err(io)?;
    let extension = Path::new(relative)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mime = match extension.as_str() {
        "svg" => {
            if super::manifest::validate_svg_bytes(&icon_bytes).is_err() {
                return Ok(None);
            }
            "image/svg+xml"
        }
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return Ok(None),
    };
    Ok(Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(icon_bytes)
    )))
}

fn name_of(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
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
    if source.url == crate::settings::OFFICIAL_SOURCE_URL {
        return Ok(Location::File(official_market_dir()?.join("index.json")));
    }
    let base = location(&source.url)?;
    if source.kind == "git" {
        // 同一仓库不同 path 共用一个克隆，Git 操作必须串行。
        let _git = GIT.lock().await;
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
        let reference = source.reference.as_deref().unwrap_or("HEAD").trim();
        if reference.is_empty()
            || reference.starts_with('-')
            || reference
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(invalid("Git 分支或标签名称无效"));
        }
        git(
            &root,
            &["fetch", "--depth=1", "--no-tags", "origin", "--", reference],
        )
        .await?;
        git(&root, &["reset", "--hard", "FETCH_HEAD"]).await?;
        git(&root, &["clean", "-ffdx"]).await?;
        Ok(Location::File(git_index(&root, source)?))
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

fn snapshot(state: &State, sources: &[PluginMarketSource], locale: &str) -> Snapshot {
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
                    incompatible: 0,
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
            // 快照按当前语言重新投影，目录报价不会冻结刷新时的语言。
            for offer in &mut offers {
                offer.changelog = offer
                    .changelog_text
                    .as_ref()
                    .map(|text| super::manifest::localize(text, locale, &offer.languages))
                    .map(|text| text.chars().take(20_000).collect::<String>())
                    .filter(|text| !text.trim().is_empty());
                for cmd in &mut offer.commands {
                    cmd.name = super::manifest::localize(&cmd.name_text, locale, &offer.languages);
                }
            }
            let highest = &offers[0];
            let text = |value: &Option<LocalizedText>| {
                value
                    .as_ref()
                    .map(|value| super::manifest::localize(value, locale, &highest.languages))
                    .filter(|text| !text.trim().is_empty())
            };
            let name = text(&highest.entry.name).unwrap_or_else(|| id.clone());
            let description = text(&highest.entry.description);
            let published_at = offers.iter().filter_map(|offer| offer.published_at).max();
            Plugin {
                name,
                description,
                version: highest.version.clone(),
                icon: highest.entry.icon.clone(),
                id,
                published_at,
                offers,
            }
        })
        .collect();
    Snapshot {
        sources: statuses,
        plugins,
    }
}

async fn refresh_source(source: &PluginMarketSource, locale: &str) -> HostResult<ParseOutcome> {
    if !source.enabled {
        return Ok(ParseOutcome {
            offers: Vec::new(),
            incompatible_ids: BTreeSet::new(),
        });
    }
    tokio::time::timeout(Duration::from_secs(60), async {
        let index = index_location(source).await?;
        parse(&read(&index, INDEX_LIMIT).await?, source, &index, locale)
    })
    .await
    .map_err(|_| HostError::new("TIMEOUT", "市场来源刷新超时"))?
}

async fn refresh_locked(
    app: &AppHandle,
    configured: &[PluginMarketSource],
    locale: &str,
) -> HostResult<()> {
    let mut next = State::default();
    let reads: Vec<_> = configured
        .iter()
        .map(|source| {
            let source = source.clone();
            let locale = locale.to_owned();
            tauri::async_runtime::spawn(async move { refresh_source(&source, &locale).await })
        })
        .collect();
    for (source, handle) in configured.iter().zip(reads) {
        let result = handle.await.map_err(io).and_then(|result| result);
        let (error, incompatible) = match result {
            Ok(outcome) => {
                next.offers.extend(outcome.offers);
                (None, outcome.incompatible_ids)
            }
            Err(error) => (Some(error), BTreeSet::new()),
        };
        next.statuses.push((
            source.clone(),
            SourceStatus {
                source_id: source.id.clone(),
                refreshed_at: source.enabled.then(super::now),
                error,
                incompatible: incompatible.len(),
            },
        ));
    }
    if sources(app) != configured {
        return Err(HostError::new("CONFLICT", "刷新期间市场来源已改变，请重试"));
    }
    *app.state::<AppState>()
        .plugins
        .market
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = next;
    Ok(())
}

#[tauri::command]
pub async fn plugins_market(
    app: AppHandle,
    webview: tauri::Webview,
    refresh: bool,
) -> HostResult<Snapshot> {
    super::host_only(&webview)?;
    // 市场文案跟随当前语言在刷新与快照时投影；语言切换后重新拉取即可。
    let locale = super::active_locale(&app);
    let _refresh = REFRESH.lock().await;
    let configured = sources(&app);
    if refresh {
        refresh_locked(&app, &configured, &locale).await?;
    }
    Ok(snapshot(
        &app.state::<AppState>()
            .plugins
            .market
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
        &configured,
        &locale,
    ))
}

/// 下载并暂存一个市场报价，返回安装预览；供市场页面安装使用。
pub(super) async fn prepare_offer(app: &AppHandle, offer_id: &str) -> HostResult<Value> {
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
    ensure_source(app, &offer.source)?;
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
    let app = app.clone();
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

#[tauri::command]
pub async fn plugins_market_prepare(
    app: AppHandle,
    webview: tauri::Webview,
    offer_id: String,
) -> HostResult<Value> {
    super::host_only(&webview)?;
    prepare_offer(&app, &offer_id).await
}

/// 供云同步在未配置外部文件存储时，直接从官方或已配置的远程市场源恢复插件安装。
pub(crate) async fn install_from_market_for_sync(
    app: &AppHandle,
    plugin_id: &str,
    version: &str,
    source_id: Option<&str>,
    enabled: bool,
) -> HostResult<bool> {
    let find_offer_id = |app: &AppHandle| -> Option<String> {
        let state = app.state::<AppState>();
        let market = state
            .plugins
            .market
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let candidates: Vec<_> = market
            .offers
            .iter()
            .filter(|o| o.entry.id == plugin_id)
            .collect();
        if candidates.is_empty() {
            return None;
        }
        // 优先精确匹配 source_id + version，其次同 source_id 最新，其次精确 version，最后任意匹配
        if let Some(sid) = source_id
            && let Some(o) = candidates
                .iter()
                .find(|o| o.source.id == sid && o.version == version)
        {
            return Some(o.offer_id.clone());
        }
        if let Some(sid) = source_id
            && let Some(o) = candidates.iter().find(|o| o.source.id == sid)
        {
            return Some(o.offer_id.clone());
        }
        if let Some(o) = candidates.iter().find(|o| o.version == version) {
            return Some(o.offer_id.clone());
        }
        candidates.first().map(|o| o.offer_id.clone())
    };

    let mut offer_id = find_offer_id(app);
    if offer_id.is_none() {
        let locale = super::active_locale(app);
        let configured = sources(app);
        if !configured.is_empty() {
            let _refresh = REFRESH.lock().await;
            let _ = refresh_locked(app, &configured, &locale).await;
            offer_id = find_offer_id(app);
        }
    }
    let Some(offer_id) = offer_id else {
        return Ok(false);
    };
    let draft = prepare_offer(app, &offer_id).await?;
    super::distribution::install_draft_for_sync(app, draft, enabled).await?;
    Ok(true)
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
            path: None,
        }
    }
    fn entry(version: &str) -> serde_json::Value {
        serde_json::json!({"id":"org.sol.test","version":version,"engines":{"sol":"^0.1.0"},"url":format!("releases/{version}.zip"),"sha256":"a".repeat(64)})
    }
    fn index_bytes(plugins: Vec<serde_json::Value>) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({ "plugins": plugins })).unwrap()
    }
    fn write_plugin_zip(path: &Path, manifest: &serde_json::Value) {
        use std::io::Write;
        let file = std::fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("sol.plugin.json", options).unwrap();
        writer
            .write_all(serde_json::to_string(manifest).unwrap().as_bytes())
            .unwrap();
        writer.finish().unwrap();
    }
    #[test]
    fn index_without_schema_version_is_accepted() {
        let source = source();
        let index = location(&source.url).unwrap();
        let outcome = parse(&index_bytes(vec![entry("1.0.0")]), &source, &index, "zh-CN").unwrap();
        assert_eq!(outcome.offers.len(), 1);
        assert_eq!(outcome.incompatible_ids.len(), 0);
        let legacy = serde_json::to_vec(&serde_json::json!({
            "schemaVersion": 1,
            "plugins": [entry("1.0.0")]
        }))
        .unwrap();
        assert!(parse(&legacy, &source, &index, "zh-CN").is_err());
    }
    #[test]
    fn incompatible_offers_are_filtered_and_counted() {
        let source = source();
        let index = location(&source.url).unwrap();
        let mut incompatible = entry("1.0.0");
        incompatible["engines"] = serde_json::json!({"sol": ">=99.0.0"});
        let outcome = parse(&index_bytes(vec![incompatible]), &source, &index, "zh-CN").unwrap();
        assert!(outcome.offers.is_empty());
        assert_eq!(outcome.incompatible_ids.len(), 1);
        let state = State {
            offers: outcome.offers,
            statuses: Vec::new(),
        };
        assert!(
            snapshot(&state, std::slice::from_ref(&source), "zh-CN")
                .plugins
                .is_empty()
        );

        let outcome = parse(&index_bytes(vec![entry("1.0.0")]), &source, &index, "zh-CN").unwrap();
        assert_eq!(outcome.offers.len(), 1);
        assert_eq!(outcome.incompatible_ids.len(), 0);
    }
    #[test]
    fn snapshot_localizes_market_metadata_for_the_requested_locale() {
        let source = source();
        let index = location(&source.url).unwrap();
        let mut item = entry("1.0.0");
        item["name"] = serde_json::json!({"zh-CN": "市场插件", "en-US": "Market plugin"});
        item["description"] = serde_json::json!({"zh-CN": "描述", "en-US": "Description"});
        item["changelog"] = serde_json::json!({"zh-CN": "更新", "en-US": "Updated"});
        let outcome = parse(&index_bytes(vec![item]), &source, &index, "en-US").unwrap();
        let state = State {
            offers: outcome.offers,
            statuses: Vec::new(),
        };
        let view = snapshot(&state, &[source], "en-US");
        assert_eq!(view.plugins[0].name, "Market plugin");
        assert_eq!(view.plugins[0].description.as_deref(), Some("Description"));
        assert_eq!(
            view.plugins[0].offers[0].changelog.as_deref(),
            Some("Updated")
        );
    }
    #[test]
    fn directory_offers_read_engines_from_zip_manifest() {
        let root =
            std::env::temp_dir().join(format!("sol-market-engines-{}", uuid::Uuid::new_v4()));
        let releases = root.join("releases");
        std::fs::create_dir_all(&releases).unwrap();
        write_plugin_zip(
            &releases.join("1.0.0.zip"),
            &serde_json::json!({
                "id":"org.sol.test","name":"t:name","version":"1.0.0",
                "languages":{"zh-CN":{"name":"测试"}},
                "engines":{"sol":"^0.1.0"},"icon":"public/icon.svg"
            }),
        );
        write_plugin_zip(
            &releases.join("1.1.0.zip"),
            &serde_json::json!({
                "id":"org.sol.test","name":"测试","version":"1.1.0",
                "engines":{"sol":">=99.0.0"},"icon":"public/icon.svg"
            }),
        );
        let index_file = root.join("index.json");
        std::fs::write(
            &index_file,
            serde_json::to_string(&serde_json::json!({
                "directories":[{"id":"org.sol.test","path":"releases","publishedAt":1700000000000u64}]
            }))
            .unwrap(),
        )
        .unwrap();
        let outcome = parse(
            &std::fs::read(&index_file).unwrap(),
            &source(),
            &Location::File(index_file),
            "zh-CN",
        )
        .unwrap();
        assert_eq!(outcome.offers[0].published_at, Some(1_700_000_000_000));
        let versions: Vec<_> = outcome
            .offers
            .iter()
            .map(|offer| offer.version.as_str())
            .collect();
        assert_eq!(versions, ["1.0.0"]);
        // 1.0.0 可安装，因此该插件 ID 不计入不兼容；1.1.0 只是被过滤的报价。
        assert_eq!(outcome.incompatible_ids.len(), 0);
        let state = State {
            offers: outcome.offers,
            statuses: Vec::new(),
        };
        let view = snapshot(&state, &[source()], "zh-CN");
        assert_eq!(view.plugins.len(), 1);
        assert_eq!(view.plugins[0].name, "测试");
        assert_eq!(view.plugins[0].offers.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn official_market_bundle_covers_every_index_directory() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let workspace = manifest_dir.join("../../..");
        let index: Value =
            serde_json::from_slice(&std::fs::read(workspace.join("plugins/index.json")).unwrap())
                .unwrap();
        assert!(index.get("schemaVersion").is_none());
        let directories = index["directories"].as_array().unwrap();
        assert!(!directories.is_empty());
        let config: Value =
            serde_json::from_slice(&std::fs::read(manifest_dir.join("tauri.conf.json")).unwrap())
                .unwrap();
        let resources = config["bundle"]["resources"].as_object().unwrap();
        assert!(
            config["build"]["beforeBuildCommand"]
                .as_str()
                .unwrap()
                .contains("run plugin:package")
        );
        for directory in directories {
            let path = directory["path"].as_str().unwrap();
            let manifest: Value = serde_json::from_slice(
                &std::fs::read(
                    workspace
                        .join("plugins")
                        .join(path.trim_end_matches("/releases"))
                        .join("sol.plugin.json"),
                )
                .unwrap(),
            )
            .unwrap();
            assert_eq!(directory["version"], manifest["version"]);
            assert!(path.ends_with("/releases"), "{path}");
            let resource = format!("../../../plugins/{path}/");
            assert!(
                resources.contains_key(&resource),
                "缺少官方市场打包资源 {resource}"
            );
        }
    }
    #[test]
    fn directory_index_reads_versions_from_release_zips() {
        use std::io::Write;
        let root =
            std::env::temp_dir().join(format!("sol-market-directory-{}", uuid::Uuid::new_v4()));
        let releases = root.join("releases");
        std::fs::create_dir_all(&releases).unwrap();
        for version in ["1.0.0", "1.1.0"] {
            let file = std::fs::File::create(releases.join(format!("{version}.zip"))).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("sol.plugin.json", options).unwrap();
            let manifest = serde_json::json!({
                "id":"org.sol.test","name":"测试","version":version,"engines":{"sol":"^0.1.0"},
                "icon":"public/icon.svg","changelog":format!("- 版本 {version} 更新")
            });
            writer
                .write_all(serde_json::to_string(&manifest).unwrap().as_bytes())
                .unwrap();
            writer.start_file("public/icon.svg", options).unwrap();
            writer
                .write_all(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>")
                .unwrap();
            writer.finish().unwrap();
        }
        let index_file = root.join("index.json");
        std::fs::write(
            &index_file,
            serde_json::to_string(&serde_json::json!({
                "directories":[{"id":"org.sol.test","path":"releases"}]
            }))
            .unwrap(),
        )
        .unwrap();
        let pinned = serde_json::json!({
            "directories":[{"id":"org.sol.test","path":"releases","version":"1.0.0"}]
        });
        let selected = parse(
            &serde_json::to_vec(&pinned).unwrap(),
            &source(),
            &Location::File(index_file.clone()),
            "zh-CN",
        )
        .unwrap();
        assert_eq!(selected.offers.len(), 1);
        assert_eq!(selected.offers[0].version, "1.0.0");
        let outcome = parse(
            &std::fs::read(&index_file).unwrap(),
            &source(),
            &Location::File(index_file),
            "zh-CN",
        )
        .unwrap();
        let offers = outcome.offers;
        assert_eq!(outcome.incompatible_ids.len(), 0);
        let versions: Vec<_> = offers.iter().map(|offer| offer.version.as_str()).collect();
        assert_eq!(versions, ["1.0.0", "1.1.0"]);
        assert_eq!(offers[0].url, "releases/1.0.0.zip");
        assert_eq!(offers[0].sha256.len(), 64);
        assert_eq!(offers[0].changelog.as_deref(), Some("- 版本 1.0.0 更新"));
        assert_eq!(offers[1].changelog.as_deref(), Some("- 版本 1.1.0 更新"));
        assert!(offers[0].entry.icon.is_none());
        assert!(
            offers[1]
                .entry
                .icon
                .as_deref()
                .is_some_and(|icon| icon.starts_with("data:image/svg+xml;base64,"))
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn git_sources_select_the_index_under_the_configured_path() {
        let root = Path::new("cache/repo");
        let mut git = source();
        git.kind = "git".into();
        assert_eq!(git_index(root, &git).unwrap(), root.join("index.json"));
        git.path = Some("plugins/a".into());
        assert_eq!(
            git_index(root, &git).unwrap(),
            root.join("plugins/a/index.json")
        );
        git.path = Some("../escape".into());
        assert!(git_index(root, &git).is_err());
    }
    #[test]
    fn official_seed_adds_once_and_reports_the_source_limit() {
        let mut sources = Vec::new();
        assert!(official_seed(&mut sources).is_none());
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].id, crate::settings::OFFICIAL_SOURCE_ID);
        assert_eq!(sources[0].url, crate::settings::OFFICIAL_SOURCE_URL);
        assert!(official_seed(&mut sources).is_none());
        assert_eq!(sources.len(), 1);
        let mut full: Vec<_> = (0..16)
            .map(|index| PluginMarketSource {
                id: format!("source-{index}"),
                name: format!("来源 {index}"),
                kind: "index".into(),
                url: format!("https://example.com/{index}/index.json"),
                reference: None,
                path: None,
                enabled: true,
            })
            .collect();
        let diagnostic = official_seed(&mut full).unwrap();
        assert_eq!(full.len(), 16);
        assert_eq!(diagnostic.code, "official_market_source_skipped");
    }
    #[test]
    fn index_published_at_surfaces_on_the_snapshot_entry() {
        let source = source();
        let index = location(&source.url).unwrap();
        let mut item = entry("1.0.0");
        item["publishedAt"] = serde_json::json!(1_700_000_000_000u64);
        let offers = parse(&index_bytes(vec![item]), &source, &index, "zh-CN")
            .unwrap()
            .offers;
        assert_eq!(offers[0].published_at, Some(1_700_000_000_000));
        let view = snapshot(
            &State {
                offers,
                statuses: Vec::new(),
            },
            &[source],
            "zh-CN",
        );
        assert_eq!(view.plugins[0].published_at, Some(1_700_000_000_000));
    }
    #[test]
    fn index_resolves_relative_packages_and_rejects_wrong_identity_digest_and_duplicate_version() {
        let source = source();
        let index = location(&source.url).unwrap();
        let parse_entries = |plugins| parse(&index_bytes(plugins), &source, &index, "zh-CN");
        let offers = parse_entries(vec![entry("1.0.0")]).unwrap().offers;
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
                &index_bytes(vec![entry(version)]),
                source,
                &location(&source.url).unwrap(),
                "zh-CN",
            )
            .unwrap()
            .offers
        };
        let state = State {
            offers: [build(&first, "1.9.0"), build(&second, "1.10.0")].concat(),
            statuses: Vec::new(),
        };
        let view = snapshot(&state, &[first.clone(), second.clone()], "zh-CN");
        assert_eq!(view.plugins[0].version, "1.10.0");
        assert_eq!(view.plugins[0].offers.len(), 2);
        second.url = "https://example.com/changed.json".into();
        assert_eq!(
            snapshot(&state, &[first, second], "zh-CN").plugins[0]
                .offers
                .len(),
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
            let outcome = refresh_source(&source, "zh-CN").await.unwrap();
            assert!(outcome.offers.is_empty());
            assert_eq!(outcome.incompatible_ids.len(), 0);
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
            parse(&index_bytes(vec![item]), source, &index, "zh-CN")
        };
        assert!(
            matches!(&check(&source, "releases/1.0.0.zip").unwrap().offers[0].location, Location::File(path) if path == &root.join("releases/1.0.0.zip"))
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
    #[test]
    fn incompatible_counts_distinct_plugin_ids() {
        let source = source();
        let index = location(&source.url).unwrap();
        let incompatible = |version: &str| {
            let mut item = entry(version);
            item["engines"] = serde_json::json!({"sol": ">=99.0.0"});
            item
        };
        let outcome = parse(
            &index_bytes(vec![incompatible("1.0.0"), incompatible("1.1.0")]),
            &source,
            &index,
            "zh-CN",
        )
        .unwrap();
        assert!(outcome.offers.is_empty());
        assert_eq!(outcome.incompatible_ids.len(), 1);
    }
    #[test]
    fn incompatible_counts_only_ids_without_compatible_offers() {
        let source = source();
        let index = location(&source.url).unwrap();
        let incompatible = || {
            let mut item = entry("1.1.0");
            item["engines"] = serde_json::json!({"sol": ">=99.0.0"});
            item
        };
        let outcome = parse(
            &index_bytes(vec![entry("1.0.0"), incompatible()]),
            &source,
            &index,
            "zh-CN",
        )
        .unwrap();
        let versions: Vec<_> = outcome
            .offers
            .iter()
            .map(|offer| offer.version.as_str())
            .collect();
        assert_eq!(versions, ["1.0.0"]);
        assert!(outcome.incompatible_ids.is_empty());

        let outcome = parse(&index_bytes(vec![incompatible()]), &source, &index, "zh-CN").unwrap();
        assert!(outcome.offers.is_empty());
        assert_eq!(
            outcome.incompatible_ids,
            BTreeSet::from(["org.sol.test".to_string()])
        );
    }
    #[test]
    fn directory_without_compatible_versions_is_counted_incompatible() {
        let root =
            std::env::temp_dir().join(format!("sol-market-all-incompat-{}", uuid::Uuid::new_v4()));
        let releases = root.join("releases");
        std::fs::create_dir_all(&releases).unwrap();
        for version in ["1.0.0", "1.1.0"] {
            write_plugin_zip(
                &releases.join(format!("{version}.zip")),
                &serde_json::json!({
                    "id":"org.sol.test","name":"测试","version":version,
                    "engines":{"sol":">=99.0.0"}
                }),
            );
        }
        let index_file = root.join("index.json");
        std::fs::write(
            &index_file,
            serde_json::to_string(&serde_json::json!({
                "directories":[{"id":"org.sol.test","path":"releases"}]
            }))
            .unwrap(),
        )
        .unwrap();
        let outcome = parse(
            &std::fs::read(&index_file).unwrap(),
            &source(),
            &Location::File(index_file),
            "zh-CN",
        )
        .unwrap();
        assert!(outcome.offers.is_empty());
        assert_eq!(
            outcome.incompatible_ids,
            BTreeSet::from(["org.sol.test".to_string()])
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn snapshot_exposes_incompatible_status_count() {
        let source = source();
        let state = State {
            offers: Vec::new(),
            statuses: vec![(
                source.clone(),
                SourceStatus {
                    source_id: source.id.clone(),
                    refreshed_at: Some(1),
                    error: None,
                    incompatible: 2,
                },
            )],
        };
        let view = snapshot(&state, &[source], "zh-CN");
        assert_eq!(view.sources.len(), 1);
        assert_eq!(view.sources[0].incompatible, 2);
    }
    #[test]
    fn directory_metadata_relocalizes_on_snapshot_without_refresh() {
        let root = std::env::temp_dir().join(format!("sol-market-locale-{}", uuid::Uuid::new_v4()));
        let releases = root.join("releases");
        std::fs::create_dir_all(&releases).unwrap();
        write_plugin_zip(
            &releases.join("1.0.0.zip"),
            &serde_json::json!({
                "id":"org.sol.test","name":"t:name","version":"1.0.0",
                "description":{"zh-CN":"描述","en-US":"Description"},
                "changelog":"t:log",
                "languages":{
                    "zh-CN":{"name":"测试","log":"更新"},
                    "en-US":{"name":"Test","log":"Updated"}
                },
                "engines":{"sol":"^0.1.0"},"icon":"public/icon.svg"
            }),
        );
        let index_file = root.join("index.json");
        std::fs::write(
            &index_file,
            serde_json::to_string(&serde_json::json!({
                "directories":[{"id":"org.sol.test","path":"releases"}]
            }))
            .unwrap(),
        )
        .unwrap();
        let outcome = parse(
            &std::fs::read(&index_file).unwrap(),
            &source(),
            &Location::File(index_file),
            "zh-CN",
        )
        .unwrap();
        let state = State {
            offers: outcome.offers,
            statuses: Vec::new(),
        };
        let zh = snapshot(&state, &[source()], "zh-CN");
        assert_eq!(zh.plugins[0].name, "测试");
        assert_eq!(zh.plugins[0].description.as_deref(), Some("描述"));
        assert_eq!(zh.plugins[0].offers[0].changelog.as_deref(), Some("更新"));
        let en = snapshot(&state, &[source()], "en-US");
        assert_eq!(en.plugins[0].name, "Test");
        assert_eq!(en.plugins[0].description.as_deref(), Some("Description"));
        assert_eq!(
            en.plugins[0].offers[0].changelog.as_deref(),
            Some("Updated")
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn directory_offers_expose_commands_permissions_and_http_scopes() {
        let root = std::env::temp_dir().join(format!("sol-market-meta-{}", uuid::Uuid::new_v4()));
        let releases = root.join("releases");
        std::fs::create_dir_all(&releases).unwrap();
        write_plugin_zip(
            &releases.join("1.0.0.zip"),
            &serde_json::json!({
                "id":"org.sol.test","name":"t:name","version":"1.0.0",
                "languages":{
                    "zh-CN":{"name":"测试","cmd":"翻译"},
                    "en-US":{"name":"Test","cmd":"Translate"}
                },
                "engines":{"sol":"^0.1.0"},"icon":"public/icon.svg",
                "commands":[{
                    "code":"run",
                    "name":"t:cmd",
                    "type":"ui",
                    "matches":[{"type":"keyword","value":"fy","mode":"prefix"}]
                }],
                "permissions":["http","clipboard:write"],
                "scopes":{
                    "http":[{"originSetting":"baseUrl","paths":["/*"]}]
                }
            }),
        );
        let index_file = root.join("index.json");
        std::fs::write(
            &index_file,
            serde_json::to_string(&serde_json::json!({
                "directories":[{"id":"org.sol.test","path":"releases"}]
            }))
            .unwrap(),
        )
        .unwrap();
        let outcome = parse(
            &std::fs::read(&index_file).unwrap(),
            &source(),
            &Location::File(index_file),
            "zh-CN",
        )
        .unwrap();
        let state = State {
            offers: outcome.offers,
            statuses: Vec::new(),
        };
        let zh = snapshot(&state, &[source()], "zh-CN");
        let offer_zh = &zh.plugins[0].offers[0];
        assert_eq!(offer_zh.commands.len(), 1);
        assert_eq!(offer_zh.commands[0].id, "org.sol.test:run");
        assert_eq!(offer_zh.commands[0].name, "翻译");
        assert_eq!(offer_zh.commands[0].kind, "ui");
        assert_eq!(offer_zh.permissions, vec!["http", "clipboard:write"]);
        assert_eq!(offer_zh.http_scopes.len(), 1);
        assert_eq!(
            offer_zh.http_scopes[0].origin_setting.as_deref(),
            Some("baseUrl")
        );
        assert_eq!(offer_zh.http_scopes[0].paths, vec!["/*"]);

        let en = snapshot(&state, &[source()], "en-US");
        assert_eq!(en.plugins[0].offers[0].commands[0].name, "Translate");
        std::fs::remove_dir_all(root).unwrap();
    }
}

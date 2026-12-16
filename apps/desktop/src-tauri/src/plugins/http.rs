use super::{Installed, bridge, manifest::Manifest, sessions, sessions::Session, sse::SseDecoder};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use reqwest::{
    Url,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    sync::LazyLock,
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};

static HTTP_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(10))
        .build()
        .expect("初始化插件 HTTP 客户端")
});

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RESPONSE: usize = 4 * 1024 * 1024;
/// 流式对话的累计响应远大于普通请求，单独放宽上限。
const MAX_STREAM_RESPONSE: usize = 16 * 1024 * 1024;
/// 流式请求默认总超时与空闲超时；SDK 已按同一区间夹取，宿主再做兜底。
const STREAM_TIMEOUT: Duration = Duration::from_secs(120);
const STREAM_IDLE: Duration = Duration::from_secs(30);
const STREAM_MIN_MS: u64 = 1_000;
const STREAM_MAX_IDLE_MS: u64 = 60_000;
const STREAM_MAX_TIMEOUT_MS: u64 = 300_000;
/// 增量事件批量发送阈值：30ms / 512 字节 / 8 条事件，降低 eval 频率。
const STREAM_FLUSH_INTERVAL: Duration = Duration::from_millis(30);
const STREAM_FLUSH_BYTES: usize = 512;
const STREAM_FLUSH_EVENTS: usize = 8;
static REQUESTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(16);

fn invalid(message: &str) -> HostError {
    HostError::new("INVALID_ARGUMENT", message)
}
fn denied() -> HostError {
    HostError::new(
        "PERMISSION_DENIED",
        "请求地址不在已授权的 HTTP 范围内，请在插件管理中确认网络授权",
    )
}
fn network(error: reqwest::Error) -> HostError {
    // reqwest 错误可能包含带有凭据的 URL，不把原始错误写入响应或日志。
    if error.is_timeout() {
        HostError::new("TIMEOUT", "HTTP 请求超时")
    } else {
        HostError::new("NETWORK_ERROR", "HTTP 连接或响应读取失败")
    }
}
fn redact_credentials(text: &mut String, secrets: &[String]) {
    for secret in secrets.iter().filter(|secret| secret.len() >= 4) {
        if text.contains(secret.as_str()) {
            *text = text.replace(secret.as_str(), "[REDACTED]");
        }
    }
}
fn boundary_invisible(character: char) -> bool {
    character.is_whitespace()
        || matches!(
            character,
            '\u{00ad}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{2064}'
                | '\u{feff}'
        )
}
fn clean_url(value: &str) -> &str {
    value.trim_matches(boundary_invisible)
}
fn parse_url(value: &str) -> HostResult<Url> {
    let value = clean_url(value);
    let mut url = Url::parse(value).map_err(|_| invalid("HTTP 地址无效"))?;
    if value.len() > 8192
        || !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(invalid("只允许无内嵌认证信息的 HTTP(S) 地址"));
    }
    url.set_fragment(None);
    Ok(url)
}

fn is_forbidden_http_ip(ip: std::net::IpAddr, allow_loopback: bool) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            if v4.is_loopback() {
                return !allow_loopback;
            }
            let o = v4.octets();
            let cgnat = o[0] == 100 && (o[1] & 0xc0) == 64;
            v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || cgnat
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_forbidden_http_ip(std::net::IpAddr::V4(mapped), allow_loopback);
            }
            if v6.is_loopback() {
                return !allow_loopback;
            }
            let seg = v6.segments();
            let ula = (seg[0] & 0xfe00) == 0xfc00;
            let link_local = (seg[0] & 0xffc0) == 0xfe80;
            v6.is_unspecified() || v6.is_multicast() || ula || link_local
        }
    }
}

async fn validate_http_destination(url: &Url) -> HostResult<()> {
    let allow_loopback = cfg!(debug_assertions) || cfg!(test);
    let host = url
        .host_str()
        .ok_or_else(|| invalid("HTTP 地址缺少主机名"))?;
    let port = url.port_or_known_default().unwrap_or(443);
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        if is_forbidden_http_ip(ip, allow_loopback) {
            return Err(HostError::new(
                "PERMISSION_DENIED",
                "禁止插件 HTTP 请求访问本机、内网或链路本地地址",
            ));
        }
        return Ok(());
    }
    let lower = host.to_ascii_lowercase();
    if (lower == "localhost" || lower.ends_with(".localhost")) && !allow_loopback {
        return Err(HostError::new(
            "PERMISSION_DENIED",
            "禁止插件 HTTP 请求访问 localhost",
        ));
    }
    if let Ok(addrs) = tokio::net::lookup_host((host, port)).await {
        for addr in addrs {
            if is_forbidden_http_ip(addr.ip(), allow_loopback) {
                return Err(HostError::new(
                    "PERMISSION_DENIED",
                    "目标域名解析到受限的本机或内网地址，已阻止请求",
                ));
            }
        }
    }
    Ok(())
}
fn path(value: &str) -> HostResult<String> {
    let lower = value.to_ascii_lowercase();
    if value.len() > 2048 || lower.contains("%2f") || lower.contains("%5c") {
        return Err(invalid("HTTP 路径不允许编码分隔符"));
    }
    let decoded = percent_encoding::percent_decode_str(value)
        .decode_utf8()
        .map_err(|_| invalid("HTTP 路径编码无效"))?;
    if !decoded.starts_with('/')
        || decoded
            .chars()
            .any(|c| c.is_control() || matches!(c, '\\' | '%' | '?' | '#'))
    {
        return Err(invalid("HTTP 路径包含歧义编码或非法字符"));
    }
    Ok(decoded.into_owned())
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Scope {
    origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    origin_setting: Option<String>,
    paths: Vec<String>,
}
fn scopes(value: &Value) -> HostResult<Vec<Scope>> {
    match value.get("http") {
        Some(value) => {
            serde_json::from_value(value.clone()).map_err(|_| invalid("scopes.http 无效"))
        }
        None => Ok(vec![]),
    }
}
pub fn validate(manifest: &Manifest) -> HostResult<()> {
    let scopes = scopes(&manifest.scopes)?;
    let declares = manifest.permissions.iter().any(|p| p == "http");
    if declares == scopes.is_empty() || scopes.len() > 32 {
        return Err(invalid("http 权限必须声明 1–32 项 scopes.http"));
    }
    for scope in scopes {
        if scope.origin.is_some() == scope.origin_setting.is_some()
            || scope.paths.is_empty()
            || scope.paths.len() > 32
        {
            return Err(invalid(
                "HTTP 范围须选择 origin 或 originSetting，并声明 1–32 项路径",
            ));
        }
        if let Some(origin) = scope.origin {
            let parsed = parse_url(&origin)?;
            if parsed.path() != "/" || parsed.query().is_some() || origin.contains('#') {
                return Err(invalid("scopes.http.origin 不能包含路径、查询或片段"));
            }
        }
        if let Some(field) = scope.origin_setting {
            let mut schema = &manifest.settings_schema;
            if field.is_empty() || field.len() > 128 {
                return Err(invalid("originSetting 字段无效"));
            }
            for part in field.split('.') {
                if part.is_empty() {
                    return Err(invalid("originSetting 字段无效"));
                }
                if let Some(name) = part.strip_suffix("[]") {
                    schema = &schema["properties"][name];
                    if schema["type"] != "array" {
                        return Err(invalid("originSetting 的 [] 段必须指向数组字段"));
                    }
                    schema = &schema["items"];
                } else {
                    schema = &schema["properties"][part];
                }
            }
            if schema["type"] != "string" || schema["x-sol-secret"] == true {
                return Err(invalid("originSetting 必须指向静态普通字符串配置"));
            }
        }
        for pattern in scope.paths {
            let exact = pattern.strip_suffix("/*").unwrap_or(&pattern);
            let checked = if exact.is_empty() { "/" } else { exact };
            let decoded = path(checked)?;
            if decoded.contains('*')
                || path(parse_url(&format!("https://scope.invalid{checked}"))?.path())? != decoded
            {
                return Err(invalid("HTTP 范围仅支持精确路径或末尾 /*，不能包含点路径"));
            }
        }
    }
    Ok(())
}
fn field_values(values: &Value, field: &str) -> Vec<String> {
    let mut current = vec![values];
    for part in field.split('.') {
        let mut next = Vec::new();
        if let Some(name) = part.strip_suffix("[]") {
            for value in current {
                if let Some(items) = value.get(name).and_then(Value::as_array) {
                    next.extend(items.iter());
                }
            }
        } else {
            for value in current {
                if let Some(child) = value.get(part) {
                    next.push(child);
                }
            }
        }
        current = next;
    }
    current
        .into_iter()
        .filter_map(|value| {
            value
                .as_str()
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        })
        .collect()
}

fn normalize_field(value: &mut Value, parts: &[&str]) {
    let Some((head, rest)) = parts.split_first() else {
        return;
    };
    if let Some(name) = head.strip_suffix("[]") {
        if let Some(items) = value.get_mut(name).and_then(Value::as_array_mut) {
            for item in items {
                normalize_field(item, rest);
            }
        }
    } else if let Some(child) = value.get_mut(*head) {
        if rest.is_empty() {
            if let Some(text) = child.as_str() {
                *child = json!(clean_url(text));
            }
        } else {
            normalize_field(child, rest);
        }
    }
}

/// 保存前清理作 URL 使用的配置字段边界不可见字符，避免复制来源带入零宽字符。
pub fn normalize_origins(manifest: &Manifest, values: &Value) -> HostResult<Value> {
    let mut normalized = values.clone();
    for rule in scopes(&manifest.scopes)? {
        if let Some(field) = rule.origin_setting {
            let parts: Vec<&str> = field.split('.').collect();
            normalize_field(&mut normalized, &parts);
        }
    }
    Ok(normalized)
}

pub fn resolve(manifest: &Manifest, values: &Value) -> HostResult<Value> {
    let mut resolved = manifest.scopes.clone();
    if resolved.get("http").is_none() {
        return Ok(resolved);
    }
    let mut expanded = Vec::new();
    for rule in scopes(&resolved)? {
        let addresses = if let Some(field) = &rule.origin_setting {
            field_values(values, field)
        } else {
            rule.origin.clone().into_iter().collect()
        };
        for address in addresses {
            let address = clean_url(&address);
            if address.is_empty() {
                continue;
            }
            let origin = parse_url(address)?.origin().ascii_serialization();
            let mut expanded_rule = rule.clone();
            expanded_rule.origin = Some(origin);
            expanded.push(expanded_rule);
        }
    }
    if expanded.len() > 64 {
        return Err(invalid("HTTP 范围解析超过 64 项"));
    }
    resolved["http"] = json!(expanded);
    Ok(resolved)
}
fn matches(rules: &Value, url: &Url) -> HostResult<bool> {
    let requested = path(url.path())?;
    let origin = url.origin().ascii_serialization();
    for scope in scopes(rules)? {
        if scope.origin.as_deref() != Some(&origin) {
            continue;
        }
        for pattern in scope.paths {
            if let Some(prefix) = pattern.strip_suffix("/*") {
                let prefix = if prefix.is_empty() {
                    String::new()
                } else {
                    path(prefix)?
                };
                if requested.starts_with(&format!("{prefix}/")) {
                    return Ok(true);
                }
            } else if requested == path(&pattern)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
fn authorize_url(plugin: &Installed, url: &Url) -> HostResult<()> {
    if !plugin.enabled
        || !plugin.permissions.iter().any(|p| p == "http")
        || !matches(
            &resolve(&plugin.package.manifest, &plugin.document.values)?,
            url,
        )?
        || !matches(&plugin.scopes, url)?
    {
        return Err(denied());
    }
    Ok(())
}
pub fn summary(plugin: &Installed) -> Value {
    if !plugin
        .package
        .manifest
        .permissions
        .iter()
        .any(|p| p == "http")
    {
        return Value::Null;
    }
    match resolve(&plugin.package.manifest, &plugin.document.values) {
        Ok(current) => {
            json!({"scopes":current["http"],"authorized":plugin.permissions.iter().any(|p|p == "http") && current["http"] == plugin.scopes["http"] && scopes(&current).is_ok_and(|rules| rules.iter().all(|rule|rule.origin.is_some())),"error":null})
        }
        Err(error) => json!({"scopes":[],"authorized":false,"error":error.message}),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Auth {
    secret_field: String,
    placement: String,
    name: String,
    #[serde(default)]
    prefix: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Options {
    url: String,
    method: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    body: Option<Value>,
    #[serde(default)]
    auth: Vec<Auth>,
    response_type: Option<String>,
    max_response_bytes: Option<usize>,
    stream: Option<bool>,
    idle_timeout_ms: Option<u64>,
    timeout_ms: Option<u64>,
}
fn headers(values: &BTreeMap<String, String>) -> HostResult<HeaderMap> {
    if values.len() > 64 {
        return Err(invalid("HTTP 请求头过多"));
    }
    let mut headers = HeaderMap::new();
    for (name, value) in values {
        let name =
            HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid("HTTP 请求头名称无效"))?;
        if matches!(
            name.as_str(),
            "host"
                | "content-length"
                | "connection"
                | "transfer-encoding"
                | "proxy-authorization"
                | "proxy-connection"
                | "upgrade"
                | "te"
                | "trailer"
        ) {
            return Err(invalid("HTTP 连接与代理请求头由宿主管理"));
        }
        let mut value = HeaderValue::from_str(value).map_err(|_| invalid("HTTP 请求头值无效"))?;
        if matches!(name.as_str(), "authorization" | "cookie") {
            value.set_sensitive(true);
        }
        headers.insert(name, value);
    }
    Ok(headers)
}
fn form_body(body: &Option<Value>) -> HostResult<Vec<(String, String)>> {
    match body {
        None => Ok(vec![]),
        Some(Value::String(text)) => Ok(url::form_urlencoded::parse(text.as_bytes())
            .into_owned()
            .collect()),
        Some(Value::Object(values)) => values
            .iter()
            .map(|(name, value)| match value {
                Value::String(value) => Ok((name.clone(), value.clone())),
                Value::Number(_) | Value::Bool(_) => Ok((name.clone(), value.to_string())),
                _ => Err(invalid("表单正文只能包含字符串、数字和布尔值")),
            })
            .collect(),
        _ => Err(invalid("表单认证需要表单字符串或普通对象正文")),
    }
}

/// 校验通过后的流式超时配置。
#[derive(Debug)]
struct StreamOptions {
    idle: Duration,
    timeout: Duration,
}

/// 解析流式选项：`timeoutMs` 以桥请求为准（SDK 转发），其次选项，最后默认 120s。
///
/// 显式给出的空闲/总超时边界始终校验，避免非流式调用静默忽略笔误。
fn stream_options(
    request: &bridge::Request,
    options: &Options,
    ui_session: bool,
) -> HostResult<Option<StreamOptions>> {
    if let Some(idle) = options.idle_timeout_ms
        && !(STREAM_MIN_MS..=STREAM_MAX_IDLE_MS).contains(&idle)
    {
        return Err(invalid("HTTP 流空闲超时须在 1000–60000 毫秒"));
    }
    if let Some(timeout) = options.timeout_ms
        && !(STREAM_MIN_MS..=STREAM_MAX_TIMEOUT_MS).contains(&timeout)
    {
        return Err(invalid("HTTP 流总超时须在 1000–300000 毫秒"));
    }
    if options.stream != Some(true) {
        return Ok(None);
    }
    if !ui_session {
        return Err(HostError::new(
            "INVALID_CONTEXT",
            "流式 HTTP 仅支持页面会话",
        ));
    }
    let timeout = request
        .timeout_ms
        .or(options.timeout_ms)
        .unwrap_or(STREAM_TIMEOUT.as_millis() as u64)
        .clamp(STREAM_MIN_MS, STREAM_MAX_TIMEOUT_MS);
    let idle = options
        .idle_timeout_ms
        .unwrap_or(STREAM_IDLE.as_millis() as u64);
    Ok(Some(StreamOptions {
        idle: Duration::from_millis(idle),
        timeout: Duration::from_millis(timeout),
    }))
}

/// 流式请求的 `responseType` 固定按 text 处理；非流式保持原语义。
fn effective_response_type(stream: bool, response_type: Option<&str>) -> &str {
    if stream {
        "text"
    } else {
        response_type.unwrap_or("text")
    }
}

fn is_event_stream(headers: &HeaderMap) -> bool {
    headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("text/event-stream"))
}

/// 事件批量的发送条件；单独抽出便于测试。没有事件时不触发发送。
fn batch_ready(events: usize, bytes: usize, elapsed: Duration) -> bool {
    events > 0
        && (events >= STREAM_FLUSH_EVENTS
            || bytes >= STREAM_FLUSH_BYTES
            || elapsed >= STREAM_FLUSH_INTERVAL)
}

/// 累计读取字节是否超过限额；饱和加法避免超大 chunk 计数溢出后绕过检查。
fn stream_bytes_exceeded(current: usize, chunk: usize, limit: usize) -> bool {
    current.saturating_add(chunk) > limit
}

/// 待发送的 SSE 增量：事件已脱敏，`bytes` 是上次发送后读到的原始字节数。
struct StreamBatch {
    events: Vec<String>,
    bytes: usize,
    since: tokio::time::Instant,
    tail: String,
}

impl StreamBatch {
    fn new() -> Self {
        Self {
            events: Vec::new(),
            bytes: 0,
            since: tokio::time::Instant::now(),
            tail: String::new(),
        }
    }

    fn push(&mut self, events: Vec<String>, bytes: usize, secrets: &[String]) {
        let max_secret = secrets
            .iter()
            .filter(|s| s.len() >= 4)
            .map(|s| s.len())
            .max()
            .unwrap_or(0);
        for mut event in events {
            redact_credentials(&mut event, secrets);
            if max_secret > 1 && !self.tail.is_empty() {
                let mut joined = format!("{}{event}", self.tail);
                let boundary = self.tail.len();
                let before = joined.clone();
                redact_credentials(&mut joined, secrets);
                if joined != before {
                    let mut start = boundary.min(joined.len());
                    while start > 0 && !joined.is_char_boundary(start) {
                        start -= 1;
                    }
                    event = joined[start..].to_string();
                }
            }
            if max_secret > 1 {
                let keep = max_secret.saturating_sub(1);
                if event.len() <= keep {
                    self.tail = event.clone();
                } else {
                    let mut start = event.len() - keep;
                    while start < event.len() && !event.is_char_boundary(start) {
                        start += 1;
                    }
                    self.tail = event[start..].to_string();
                }
            }
            self.events.push(event);
        }
        self.bytes += bytes;
    }

    fn ready(&self) -> bool {
        batch_ready(self.events.len(), self.bytes, self.since.elapsed())
    }

    fn deadline(&self) -> tokio::time::Instant {
        self.since + STREAM_FLUSH_INTERVAL
    }

    fn take(&mut self) -> Vec<String> {
        self.bytes = 0;
        self.since = tokio::time::Instant::now();
        std::mem::take(&mut self.events)
    }

    /// fire-and-forget 发送；不持有任何 `AppState` 锁跨越 eval。
    fn flush(&mut self, app: &AppHandle, session: &Session, request_id: &str) {
        if self.events.is_empty() {
            return;
        }
        let events = self.take();
        sessions::event(
            app,
            session,
            "http-stream",
            &json!({"requestId": request_id, "events": events}),
        );
    }
}

/// 逐 chunk 读取 2xx SSE 响应，边解码边发送 `http-stream` 增量，返回累计原始文本。
#[allow(clippy::too_many_arguments)]
async fn stream_response(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
    mut response: reqwest::Response,
    status: u16,
    headers: BTreeMap<String, String>,
    limit: usize,
    options: &StreamOptions,
    deadline: tokio::time::Instant,
    secrets: &[String],
) -> HostResult<Value> {
    let mut decoder = SseDecoder::new();
    let mut raw = Vec::new();
    let mut batch = StreamBatch::new();
    let mut idle_at = tokio::time::Instant::now() + options.idle;
    let outcome: HostResult<()> = async {
        loop {
            // 每 chunk 前检查取消，drop response 即关闭连接。
            bridge::ensure_active(app, &session.id, request)?;
            tokio::select! {
                biased;
                _ = tokio::time::sleep_until(batch.deadline()), if !batch.events.is_empty() => {
                    batch.flush(app, session, &request.request_id);
                }
                chunk = tokio::time::timeout_at(idle_at.min(deadline), response.chunk()) => {
                    let chunk = chunk.map_err(|_| HostError::new("TIMEOUT", "HTTP 流式响应超时"))?;
                    let Some(chunk) = chunk.map_err(network)? else { break };
                    if stream_bytes_exceeded(raw.len(), chunk.len(), limit) {
                        return Err(HostError::new("QUOTA_EXCEEDED", "HTTP 响应超过限额"));
                    }
                    raw.extend_from_slice(&chunk);
                    let events = decoder.push_bytes(&chunk);
                    let done = events.last().is_some_and(|event| event == "[DONE]");
                    batch.push(events, chunk.len(), secrets);
                    idle_at = tokio::time::Instant::now() + options.idle;
                    if batch.ready() {
                        batch.flush(app, session, &request.request_id);
                    }
                    if done {
                        break;
                    }
                }
            }
        }
        Ok(())
    }
    .await;
    // 成功或失败都先 flush 已解码的增量；错误前展示的部分文本与宿主已发送内容一致。
    batch.push(decoder.finish(), 0, secrets);
    batch.flush(app, session, &request.request_id);
    outcome?;
    // 解码器已跳过非法字节；最终文本按 lossy 收尾，避免流式成功后因一处坏字节整体失败。
    let mut text = String::from_utf8_lossy(&raw).into_owned();
    redact_credentials(&mut text, secrets);
    Ok(json!({"status":status,"headers":headers,"body":text}))
}
pub async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let _permit = REQUESTS
        .try_acquire()
        .map_err(|_| HostError::new("QUOTA_EXCEEDED", "并发 HTTP 请求过多"))?;
    let raw = &request.params["request"];
    let mut options: Options =
        serde_json::from_value(raw.clone()).map_err(|_| invalid("HttpRequest 参数无效"))?;
    options.body = raw.get("body").cloned();
    let mut url = parse_url(&options.url)?;
    let mut method = options.method.as_deref().unwrap_or("GET").to_owned();
    if !matches!(method.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") {
        return Err(invalid("HTTP 方法不支持"));
    }
    let requested_response_type = options.response_type.as_deref().unwrap_or("text");
    let stream = stream_options(request, &options, session.webview.is_some())?;
    let streaming = stream.is_some();
    let max_response = if streaming {
        MAX_STREAM_RESPONSE
    } else {
        MAX_RESPONSE
    };
    let limit = options.max_response_bytes.unwrap_or(if streaming {
        2 * 1024 * 1024
    } else {
        1024 * 1024
    });
    if !matches!(requested_response_type, "text" | "json")
        || limit == 0
        || limit > max_response
        || options.auth.len() > 16
    {
        return Err(invalid(if streaming {
            "HTTP 响应类型或限额无效，流式最大响应为 16 MiB"
        } else {
            "HTTP 响应类型或限额无效，最大响应为 4 MiB"
        }));
    }
    let response_type = effective_response_type(stream.is_some(), options.response_type.as_deref());
    let deadline =
        tokio::time::Instant::now() + stream.as_ref().map_or(TIMEOUT, |stream| stream.timeout);
    let mut headers = headers(&options.headers)?;
    let mut seen = HashSet::new();
    for auth in &options.auth {
        if !matches!(auth.placement.as_str(), "header" | "query" | "form")
            || auth.name.is_empty()
            || auth.name.len() > 128
            || !seen.insert((
                auth.placement.clone(),
                if auth.placement == "header" {
                    auth.name.to_ascii_lowercase()
                } else {
                    auth.name.clone()
                },
            ))
        {
            return Err(invalid("HTTP 认证位置或名称无效或重复"));
        }
        if auth.placement == "header" {
            self::headers(&BTreeMap::from([(auth.name.clone(), String::new())]))?;
        }
    }
    let has_form = options.auth.iter().any(|auth| auth.placement == "form");
    let mut form = if has_form {
        if headers
            .get("content-type")
            .is_some_and(|value| value != "application/x-www-form-urlencoded")
        {
            return Err(invalid("表单认证的 Content-Type 不兼容"));
        }
        headers.insert(
            "content-type",
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );
        Some(form_body(&options.body)?)
    } else {
        None
    };
    let mut body = options.body.as_ref().map(|body| match body {
        Value::String(value) => value.clone(),
        _ => {
            if !headers.contains_key("content-type") {
                headers.insert("content-type", HeaderValue::from_static("application/json"));
            }
            body.to_string()
        }
    });
    let (credentials, raw_secrets) = {
        let state = app.state::<AppState>();
        let mutation = tokio::time::timeout_at(deadline, state.plugins.mutation.lock());
        tokio::pin!(mutation);
        let _mutation = loop {
            tokio::select! {
                result = &mut mutation => break result.map_err(|_| HostError::new("TIMEOUT", "HTTP 请求超时"))?,
                _ = tokio::time::sleep(Duration::from_millis(50)) => { bridge::ensure_active(app, &session.id, request)?; }
            }
        };
        bridge::ensure_active(app, &session.id, request)?;
        let plugin = super::installed(app, &session.plugin_id)?;
        authorize_url(&plugin, &url)?;
        let mut raw_secrets = Vec::new();
        let credentials = options
            .auth
            .iter()
            .map(|auth| {
                super::secrets::get(
                    &crate::paths::root(),
                    &plugin.package.manifest,
                    &plugin.document,
                    &auth.secret_field,
                )?
                .map(|value| {
                    raw_secrets.push(value.clone());
                    format!("{}{value}", auth.prefix)
                })
                .ok_or_else(|| HostError::new("NOT_FOUND", "HTTP 认证凭据尚未配置"))
            })
            .collect::<HostResult<Vec<_>>>()?;
        (credentials, raw_secrets)
    };
    let client = &*HTTP_CLIENT;
    let operation = async {
        let mut authenticated = true;
        for redirects in 0..=5 {
            bridge::ensure_active(app, &session.id, request)?;
            authorize_url(&super::installed(app, &session.plugin_id)?, &url)?;
            validate_http_destination(&url).await?;
            let mut destination = url.clone();
            let mut outgoing = headers.clone();
            let mut encoded_form = form.clone();
            if !authenticated && let Some(pairs) = &mut encoded_form {
                pairs.retain(|(name, _)| {
                    !options
                        .auth
                        .iter()
                        .any(|auth| auth.placement == "form" && &auth.name == name)
                });
            }
            if authenticated {
                for (auth, value) in options.auth.iter().zip(&credentials) {
                    match auth.placement.as_str() {
                        "header" => {
                            let mut value = HeaderValue::from_str(value)
                                .map_err(|_| invalid("凭据不能用于此 HTTP 请求头"))?;
                            value.set_sensitive(true);
                            outgoing.insert(
                                HeaderName::from_bytes(auth.name.as_bytes())
                                    .map_err(|_| invalid("认证请求头无效"))?,
                                value,
                            );
                        }
                        "query" => {
                            let pairs: Vec<_> = destination
                                .query_pairs()
                                .filter(|(name, _)| name != auth.name.as_str())
                                .map(|(name, value)| (name.into_owned(), value.into_owned()))
                                .collect();
                            destination.set_query(None);
                            destination
                                .query_pairs_mut()
                                .extend_pairs(pairs)
                                .append_pair(&auth.name, value);
                        }
                        "form" if encoded_form.is_some() => {
                            let pairs = encoded_form.as_mut().expect("表单已校验");
                            pairs.retain(|(name, _)| name != &auth.name);
                            pairs.push((auth.name.clone(), value.clone()));
                        }
                        _ => {}
                    }
                }
            }
            if destination.as_str().len() > 8192 {
                return Err(HostError::new("QUOTA_EXCEEDED", "HTTP 请求地址超过限额"));
            }
            let mut builder = client
                .request(
                    reqwest::Method::from_bytes(method.as_bytes()).expect("方法已校验"),
                    destination.clone(),
                )
                .headers(outgoing);
            if let Some(form) = encoded_form {
                builder = builder.body(
                    url::form_urlencoded::Serializer::new(String::new())
                        .extend_pairs(form)
                        .finish(),
                );
            } else if let Some(body) = &body {
                builder = builder.body(body.clone());
            }
            let mut response = builder.send().await.map_err(network)?;
            let status = response.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308)
                && response.headers().contains_key("location")
            {
                if redirects == 5 {
                    return Err(HostError::new("NETWORK_ERROR", "HTTP 重定向次数超过 5 次"));
                }
                let location = response.headers()["location"]
                    .to_str()
                    .map_err(|_| HostError::new("PROVIDER_ERROR", "HTTP 重定向地址无效"))?;
                let mut next = destination
                    .join(location)
                    .map_err(|_| HostError::new("PROVIDER_ERROR", "HTTP 重定向地址无效"))?;
                next = parse_url(next.as_str())?;
                if next.origin() != url.origin() {
                    authenticated = false;
                    headers.remove("authorization");
                    headers.remove("cookie");
                    for auth in &options.auth {
                        if auth.placement == "header" {
                            headers.remove(&auth.name);
                        }
                    }
                }
                // Location 可能复制当前查询中的凭据，移除后只在同源时重新注入。
                let pairs: Vec<_> = next
                    .query_pairs()
                    .filter(|(name, _)| {
                        !options
                            .auth
                            .iter()
                            .any(|auth| auth.placement == "query" && name == auth.name.as_str())
                    })
                    .map(|(name, value)| (name.into_owned(), value.into_owned()))
                    .collect();
                next.set_query(None);
                if !pairs.is_empty() {
                    next.query_pairs_mut().extend_pairs(pairs);
                }
                if status == 303 || (matches!(status, 301 | 302) && method == "POST") {
                    method = "GET".into();
                    body = None;
                    form = None;
                    headers.remove("content-type");
                }
                url = next;
                continue;
            }
            if response
                .content_length()
                .is_some_and(|length| length > limit as u64)
            {
                return Err(HostError::new("QUOTA_EXCEEDED", "HTTP 响应超过限额"));
            }
            let mut response_headers = BTreeMap::<String, String>::new();
            let mut header_size = 0;
            for (name, value) in response.headers() {
                header_size += name.as_str().len() + value.len();
                if header_size > 32 * 1024 {
                    return Err(HostError::new("QUOTA_EXCEEDED", "HTTP 响应头过大"));
                }
                if let Ok(value) = value.to_str() {
                    response_headers
                        .entry(name.to_string())
                        .and_modify(|old| {
                            old.push_str(", ");
                            old.push_str(value)
                        })
                        .or_insert_with(|| value.into());
                }
            }
            // 仅 2xx + text/event-stream 走增量；非 2xx 与非 SSE 2xx 完整读取，不发事件。
            if let Some(stream) = &stream
                && (200..300).contains(&status)
                && is_event_stream(response.headers())
            {
                return stream_response(
                    app,
                    session,
                    request,
                    response,
                    status,
                    response_headers,
                    limit,
                    stream,
                    deadline,
                    &raw_secrets,
                )
                .await;
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(network)? {
                if stream_bytes_exceeded(bytes.len(), chunk.len(), limit) {
                    return Err(HostError::new("QUOTA_EXCEEDED", "HTTP 响应超过限额"));
                }
                bytes.extend_from_slice(&chunk);
            }
            let mut text = String::from_utf8(bytes)
                .map_err(|_| HostError::new("PROVIDER_ERROR", "HTTP 响应不是有效 UTF-8 文本"))?;
            redact_credentials(&mut text, &raw_secrets);
            let body = if response_type == "json" {
                serde_json::from_str::<Value>(&text)
                    .map_err(|_| HostError::new("PROVIDER_ERROR", "HTTP 响应不是有效 JSON"))?
            } else {
                Value::String(text)
            };
            return Ok(json!({"status":status,"headers":response_headers,"body":body}));
        }
        unreachable!("重定向循环有显式上限")
    };
    let operation = tokio::time::timeout_at(deadline, operation);
    tokio::pin!(operation);
    loop {
        tokio::select! {
            result = &mut operation => { bridge::ensure_active(app, &session.id, request)?; return result.map_err(|_|HostError::new("TIMEOUT", "HTTP 请求超时"))?; }
            _ = tokio::time::sleep(Duration::from_millis(50)) => { bridge::ensure_active(app, &session.id, request)?; }
        }
    }
}

pub async fn authorize(
    app: &AppHandle,
    plugin_id: &str,
    owner: &tauri::Window,
) -> HostResult<Value> {
    use tauri_plugin_dialog::DialogExt;
    let plugin = super::installed(app, plugin_id)?;
    if !plugin
        .package
        .manifest
        .permissions
        .iter()
        .any(|p| p == "http")
    {
        return Err(denied());
    }
    let approved = resolve(&plugin.package.manifest, &plugin.document.values)?;
    // Bundled plugins are authorized by the host, without an installed_plugin row.
    // Reauthorizing an unchanged scope is also a no-op for installed packages.
    if plugin.permissions.iter().any(|p| p == "http") && plugin.scopes == approved {
        return Ok(summary(&plugin));
    }
    let scopes = scopes(&approved)?;
    if scopes.iter().any(|scope| scope.origin.is_none()) {
        return Err(invalid("请先配置 HTTP 服务地址"));
    }
    let destinations = scopes
        .iter()
        .map(|scope| {
            format!(
                "{}\n{}",
                scope.origin.as_deref().unwrap_or_default(),
                scope.paths.join("、")
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let _guard = bridge::DialogGuard::new(app, owner.label());
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .message(format!(
            "{} ({})\n版本：{}\n\n允许访问以下地址和路径，并向它们发送已配置的插件凭据：\n\n{}",
            super::manifest::localize(
                &plugin.package.manifest.name,
                &super::active_locale(app),
                &plugin.package.manifest.languages,
            ),
            plugin_id,
            plugin.package.manifest.version,
            destinations
        ))
        .title("授权插件网络访问")
        .parent(owner)
        .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel)
        .show(move |answer| {
            let _ = sender.send(answer);
        });
    if !receiver.await.unwrap_or(false) {
        return Err(HostError::new("CANCELLED", "已取消网络授权"));
    }
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    let current = super::installed(app, plugin_id)?;
    if current.package.root != plugin.package.root
        || resolve(&current.package.manifest, &current.document.values)? != approved
    {
        return Err(HostError::new(
            "CONFLICT",
            "授权期间插件或地址已改变，请重新确认",
        ));
    }
    state
        .usage
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .ok_or_else(|| HostError::new("IO_ERROR", "插件数据库不可用"))?
        .plugin_http_grant(plugin_id, &approved)?;
    let mut plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let current = plugins
        .get_mut(plugin_id)
        .ok_or_else(|| HostError::new("NOT_FOUND", "插件已移除"))?;
    current.scopes = approved;
    if !current.permissions.iter().any(|p| p == "http") {
        current.permissions.push("http".into());
    }
    drop(plugins);
    let _ = app.emit("plugins:changed", ());
    Ok(summary(&super::installed(app, plugin_id)?))
}

#[tauri::command]
pub async fn plugins_http_authorize(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
) -> HostResult<()> {
    super::host_only(&webview)?;
    let owner = webview.window();
    authorize(&app, &plugin_id, &owner).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn manifest() -> Manifest {
        serde_json::from_value(json!({"engines":{"sol":"^0.1.0"},"id":"com.example.http","name":"HTTP","version":"0.1.0","icon":"public/icon.png","permissions":["http"],"commands":[],"settingsSchema":{"type":"object","properties":{"endpoint":{"type":"string"}}},"settingsDefaults":{"endpoint":"https://api.example.com/v1/chat"},"scopes":{"http":[{"originSetting":"endpoint","paths":["/v1/*","/health"]}]}})).unwrap()
    }
    #[test]
    fn provider_urls_ignore_invisible_boundary_characters() {
        for value in [
            "\u{200b}https://example.com/v1",
            "\u{feff}https://example.com/v1",
            "\u{00a0}https://example.com/v1\u{200b}",
        ] {
            let url = parse_url(value).unwrap();
            assert_eq!(url.as_str(), "https://example.com/v1");
        }
    }

    #[test]
    fn normalizes_origin_settings_before_resolving() {
        let manifest = list_manifest();
        let normalized = normalize_origins(
            &manifest,
            &json!({"providers":[
                {"id":"a","baseUrl":"\u{200b}https://a.example.com/v1"},
                {"id":"b","baseUrl":"\u{200b}\u{feff}"}
            ]}),
        )
        .unwrap();
        assert_eq!(
            normalized["providers"][0]["baseUrl"],
            json!("https://a.example.com/v1")
        );
        assert_eq!(normalized["providers"][1]["baseUrl"], json!(""));
        let resolved = resolve(&manifest, &normalized).unwrap();
        assert_eq!(
            resolved["http"][0]["origin"],
            json!("https://a.example.com")
        );
    }

    #[test]
    fn scopes_reject_ambiguous_origins_paths_and_secret_settings() {
        let original = manifest();
        validate(&original).unwrap();
        for rule in [
            json!({"paths":["/*"]}),
            json!({"origin":"https://example.com","originSetting":"endpoint","paths":["/*"]}),
            json!({"origin":"https://user:password@example.com","paths":["/*"]}),
            json!({"origin":"https://example.com/path","paths":["/*"]}),
            json!({"origin":"https://example.com","paths":["/v1/../private"]}),
            json!({"origin":"https://example.com","paths":["/v1/*/tail"]}),
            json!({"origin":"https://example.com","paths":["/v1/%2Fprivate"]}),
            json!({"origin":"https://example.com","paths":["/v1/%252e"]}),
            json!({"originSetting":"missing","paths":["/*"]}),
        ] {
            let mut invalid = original.clone();
            invalid.scopes = json!({"http":[rule]});
            assert!(validate(&invalid).is_err());
        }
        let mut secret = original;
        secret.settings_schema["properties"]["endpoint"]["x-sol-secret"] = json!(true);
        assert!(validate(&secret).is_err());
    }
    fn list_manifest() -> Manifest {
        serde_json::from_value(json!({
            "engines":{"sol":"^0.1.0"},"id":"com.example.list","name":"List","version":"0.1.0",
            "icon":"public/icon.png","permissions":["http"],"commands":[],
            "settingsSchema":{"type":"object","properties":{
                "providers":{
                    "type":"array",
                    "x-sol-list":{"id":"id"},
                    "maxItems":2,
                    "items":{"type":"object","properties":{
                        "id":{"type":"string"},
                        "name":{"type":"string"},
                        "baseUrl":{"type":"string"},
                        "apiKey":{"type":"string","writeOnly":true,"x-sol-secret":true}
                    }}
                }
            }},
            "settingsDefaults":{"providers":[]},
            "scopes":{"http":[{"originSetting":"providers[].baseUrl","paths":["/*"]}]}
        }))
        .unwrap()
    }
    #[test]
    fn origin_settings_expand_across_list_items() {
        let manifest = list_manifest();
        validate(&manifest).unwrap();
        let resolved = resolve(
            &manifest,
            &json!({"providers":[
                {"id":"a","baseUrl":"https://a.example.com"},
                {"id":"b"},
                {"id":"c","baseUrl":"https://c.example.com"}
            ]}),
        )
        .unwrap();
        let origins: Vec<_> = resolved["http"]
            .as_array()
            .unwrap()
            .iter()
            .map(|scope| scope["origin"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            origins,
            vec!["https://a.example.com", "https://c.example.com"]
        );
        for field in [
            "providers.apiKey",
            "providers[].missing",
            "providers[].baseUrl[]",
            "missing[].baseUrl",
            "providers[]",
        ] {
            let mut invalid = manifest.clone();
            invalid.scopes = json!({"http":[{"originSetting":field,"paths":["/*"]}]});
            assert!(validate(&invalid).is_err(), "{field}");
        }
    }
    #[test]
    fn configured_origin_changes_cannot_expand_a_persisted_grant() {
        let manifest = manifest();
        let approved = resolve(&manifest, &manifest.settings_defaults).unwrap();
        let mut plugin = Installed {
            package: super::super::manifest::Package {
                root: std::path::PathBuf::new(),
                manifest: manifest.clone(),
            },
            enabled: true,
            permissions: vec!["http".into()],
            scopes: approved.clone(),
            source: None,
            document: super::super::config::Document {
                plugin_id: manifest.id,
                revision: 0,
                values: manifest.settings_defaults,
                secret_refs: BTreeMap::new(),
            },
            commands: vec![],
            development: None,
            compatible: true,
            incompatible: None,
        };
        for url in [
            "https://api.example.com/v1/chat",
            "https://api.example.com/health",
            "https://api.example.com:443/v1/chat?q=hello",
        ] {
            authorize_url(&plugin, &parse_url(url).unwrap()).unwrap();
        }
        for url in [
            "http://api.example.com/v1/chat",
            "https://api.example.com:8443/v1/chat",
            "https://api.example.com/v1",
            "https://api.example.com/v10/chat",
            "https://api.example.com/private",
            "https://api.example.com/v1/%252e/private",
        ] {
            assert!(authorize_url(&plugin, &parse_url(url).unwrap()).is_err());
        }
        plugin.document.values["endpoint"] = json!("https://other.example.com/v1/chat");
        assert_eq!(
            authorize_url(
                &plugin,
                &parse_url("https://other.example.com/v1/chat").unwrap()
            )
            .unwrap_err()
            .code,
            "PERMISSION_DENIED"
        );
        assert!(
            authorize_url(
                &plugin,
                &parse_url("https://api.example.com/v1/chat").unwrap()
            )
            .is_err()
        );
        plugin.scopes = resolve(&plugin.package.manifest, &plugin.document.values).unwrap();
        authorize_url(
            &plugin,
            &parse_url("https://other.example.com/v1/chat").unwrap(),
        )
        .unwrap();
    }
    fn multi_manifest() -> Manifest {
        serde_json::from_value(json!({
            "engines":{"sol":"^0.1.0"},"id":"com.example.multi","name":"Multi","version":"0.1.0",
            "icon":"public/icon.png","permissions":["http"],"commands":[],
            "settingsSchema":{"type":"object","properties":{
                "p1":{"type":"object","properties":{"baseUrl":{"type":"string"}}},
                "p2":{"type":"object","properties":{"baseUrl":{"type":"string"}}}
            }},
            "settingsDefaults":{"p1":{},"p2":{}},
            "scopes":{"http":[
                {"originSetting":"p1.baseUrl","paths":["/*"]},
                {"originSetting":"p2.baseUrl","paths":["/*"]}
            ]}
        }))
        .unwrap()
    }
    #[test]
    fn unresolved_origin_scopes_are_skipped() {
        let manifest = multi_manifest();
        let mut values = manifest.settings_defaults.clone();
        assert_eq!(resolve(&manifest, &values).unwrap()["http"], json!([]));
        values["p1"] = json!({"baseUrl":"https://a.example.com/v1"});
        let resolved = resolve(&manifest, &values).unwrap();
        let rules = resolved["http"].as_array().unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0]["origin"], json!("https://a.example.com"));
        assert_eq!(rules[0]["paths"], json!(["/*"]));
    }
    #[test]
    fn empty_scope_list_is_authorized_without_grant_change() {
        let manifest = multi_manifest();
        let scopes = resolve(&manifest, &manifest.settings_defaults).unwrap();
        let plugin = Installed {
            package: super::super::manifest::Package {
                root: std::path::PathBuf::new(),
                manifest: manifest.clone(),
            },
            enabled: true,
            permissions: vec!["http".into()],
            scopes: scopes.clone(),
            source: None,
            document: super::super::config::Document {
                plugin_id: manifest.id,
                revision: 0,
                values: manifest.settings_defaults,
                secret_refs: BTreeMap::new(),
            },
            commands: vec![],
            development: None,
            compatible: true,
            incompatible: None,
        };
        assert_eq!(summary(&plugin)["authorized"], json!(true));
    }
    #[test]
    fn clearing_a_provider_invalidates_the_grant_but_keeps_remaining_origins_usable() {
        let manifest = multi_manifest();
        let mut values = manifest.settings_defaults.clone();
        values["p1"] = json!({"baseUrl":"https://a.example.com"});
        values["p2"] = json!({"baseUrl":"https://b.example.com"});
        let approved = resolve(&manifest, &values).unwrap();
        let mut plugin = Installed {
            package: super::super::manifest::Package {
                root: std::path::PathBuf::new(),
                manifest: manifest.clone(),
            },
            enabled: true,
            permissions: vec!["http".into()],
            scopes: approved,
            source: None,
            document: super::super::config::Document {
                plugin_id: manifest.id,
                revision: 0,
                values,
                secret_refs: BTreeMap::new(),
            },
            commands: vec![],
            development: None,
            compatible: true,
            incompatible: None,
        };
        authorize_url(&plugin, &parse_url("https://a.example.com/v1").unwrap()).unwrap();
        authorize_url(&plugin, &parse_url("https://b.example.com/v1").unwrap()).unwrap();
        plugin.document.values["p2"] = json!({});
        assert_eq!(summary(&plugin)["authorized"], json!(false));
        authorize_url(&plugin, &parse_url("https://a.example.com/v1").unwrap()).unwrap();
        assert!(authorize_url(&plugin, &parse_url("https://b.example.com/v1").unwrap()).is_err());
    }
    #[test]
    fn response_bodies_redact_injected_credentials() {
        let mut text =
            String::from("{\"error\":\"bad key sk-live-123456\",\"again\":\"sk-live-123456\"}");
        redact_credentials(&mut text, &["sk-live-123456".into(), "ab".into()]);
        assert_eq!(
            text,
            "{\"error\":\"bad key [REDACTED]\",\"again\":\"[REDACTED]\"}"
        );
    }

    fn stream_request(timeout_ms: Option<u64>) -> bridge::Request {
        bridge::Request {
            request_id: "req-stream".into(),
            timeout_ms,
            invocation_id: None,
            method: "http.request".into(),
            params: json!({"request":{"url":"https://api.example.com/v1/chat","stream":true}}),
        }
    }

    fn stream_options_value(stream: bool, idle: Option<u64>, timeout: Option<u64>) -> Options {
        serde_json::from_value(json!({
            "url": "https://api.example.com/v1/chat",
            "stream": stream,
            "idleTimeoutMs": idle,
            "timeoutMs": timeout,
        }))
        .unwrap()
    }

    #[test]
    fn stream_options_reject_invalid_timeouts_and_limits() {
        let request = stream_request(None);
        for idle in [0, 999, 60_001, u64::MAX] {
            assert!(
                stream_options(
                    &request,
                    &stream_options_value(true, Some(idle), None),
                    true
                )
                .is_err(),
                "idle {idle}"
            );
        }
        for timeout in [0, 999, 300_001, u64::MAX] {
            assert!(
                stream_options(
                    &request,
                    &stream_options_value(true, None, Some(timeout)),
                    true
                )
                .is_err(),
                "timeout {timeout}"
            );
        }
        // 边界值有效，且非流式请求也不静默忽略显式给出的非法边界。
        let bounds = stream_options(
            &request,
            &stream_options_value(true, Some(1_000), Some(300_000)),
            true,
        )
        .unwrap()
        .unwrap();
        assert_eq!(bounds.idle, Duration::from_secs(1));
        assert_eq!(bounds.timeout, Duration::from_secs(300));
        assert!(
            stream_options(&request, &stream_options_value(false, Some(0), None), true).is_err()
        );

        // 默认 30s 空闲 / 120s 总超时。
        let defaults = stream_options(&request, &stream_options_value(true, None, None), true)
            .unwrap()
            .unwrap();
        assert_eq!(defaults.idle, Duration::from_secs(30));
        assert_eq!(defaults.timeout, Duration::from_secs(120));

        // 桥 request 的 timeoutMs 优先于选项，并按 1000..=300000 夹取。
        let preferred = stream_options(
            &stream_request(Some(5_000)),
            &stream_options_value(true, None, Some(60_000)),
            true,
        )
        .unwrap()
        .unwrap();
        assert_eq!(preferred.timeout, Duration::from_secs(5));
        let clamped = stream_options(
            &stream_request(Some(999_999)),
            &stream_options_value(true, None, None),
            true,
        )
        .unwrap()
        .unwrap();
        assert_eq!(clamped.timeout, Duration::from_secs(300));

        // 非流式返回 None；脚本会话禁止流式。
        assert!(
            stream_options(&request, &stream_options_value(false, None, None), true)
                .unwrap()
                .is_none()
        );
        let script =
            stream_options(&request, &stream_options_value(true, None, None), false).unwrap_err();
        assert_eq!(script.code, "INVALID_CONTEXT");
    }

    #[test]
    fn stream_requests_force_text_response_type() {
        assert_eq!(effective_response_type(true, Some("json")), "text");
        assert_eq!(effective_response_type(true, None), "text");
        assert_eq!(effective_response_type(false, Some("json")), "json");
        assert_eq!(effective_response_type(false, None), "text");
    }

    #[test]
    fn detects_event_stream_content_type() {
        let mut headers = HeaderMap::new();
        assert!(!is_event_stream(&headers));
        headers.insert(
            "content-type",
            HeaderValue::from_static("application/json; charset=utf-8"),
        );
        assert!(!is_event_stream(&headers));
        headers.insert(
            "content-type",
            HeaderValue::from_static("text/event-stream; charset=utf-8"),
        );
        assert!(is_event_stream(&headers));
        headers.insert(
            "content-type",
            HeaderValue::from_static("TEXT/EVENT-STREAM"),
        );
        assert!(is_event_stream(&headers));
    }

    #[test]
    fn stream_quota_counts_cumulative_bytes() {
        // 恰好等于限额仍可接收，任一字节超出即拒绝（默认流式限额 1 MiB）。
        assert!(!stream_bytes_exceeded(0, 1, 1024));
        assert!(!stream_bytes_exceeded(1023, 1, 1024));
        assert!(!stream_bytes_exceeded(0, 1024, 1024));
        assert!(stream_bytes_exceeded(1024, 1, 1024));
        assert!(stream_bytes_exceeded(1024 * 1024 - 1, 2, 1024 * 1024));
        // 饱和加法不因超大 chunk 计数溢出而放行。
        assert!(stream_bytes_exceeded(usize::MAX - 1, 8, 1024));
    }

    #[test]
    fn sse_chunks_are_batched_and_redacted() {
        // 批量阈值：8 条事件 / 512 字节 / 30ms（无事件时不按时间发送）。
        assert!(!batch_ready(0, 1024, Duration::from_secs(1)));
        assert!(!batch_ready(1, 511, Duration::from_millis(29)));
        assert!(batch_ready(1, 512, Duration::ZERO));
        assert!(batch_ready(8, 0, Duration::ZERO));
        assert!(batch_ready(1, 1, Duration::from_millis(30)));

        let mut decoder = SseDecoder::new();
        let mut batch = StreamBatch::new();
        // 固定 since，避免测试机卡顿导致时间阈值意外命中。
        batch.since = tokio::time::Instant::now() + Duration::from_secs(60);
        let secrets = vec!["sk-live-123456".to_string()];
        batch.push(
            decoder.push_bytes(br#"data: {"delta":"sk-live-123456"}"#),
            40,
            &secrets,
        );
        assert!(batch.events.is_empty());
        batch.push(decoder.push_bytes(b"\n\n"), 2, &secrets);
        assert_eq!(batch.events, vec![r#"{"delta":"[REDACTED]"}"#.to_string()]);
        assert!(!batch.ready());

        // 跨 chunk 的事件在后续空行到达时派发，跨事件边界的凭据不保证脱敏（已知风险）。
        let events = decoder.push_bytes(b"data: two\n\ndata: three\n\n");
        batch.push(events, 600, &secrets);
        assert!(batch.ready());
        assert_eq!(
            batch.take(),
            vec![
                r#"{"delta":"[REDACTED]"}"#.to_string(),
                "two".into(),
                "three".into()
            ]
        );
        assert!(batch.events.is_empty());
        assert!(!batch.ready());
    }
}

use super::{Installed, bridge, manifest::Manifest, sessions::Session};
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
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RESPONSE: usize = 4 * 1024 * 1024;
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
fn parse_url(value: &str) -> HostResult<Url> {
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
                schema = &schema["properties"][part];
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
pub fn resolve(manifest: &Manifest, values: &Value) -> HostResult<Value> {
    let mut resolved = manifest.scopes.clone();
    if resolved.get("http").is_none() {
        return Ok(resolved);
    }
    let mut rules = scopes(&resolved)?;
    for rule in &mut rules {
        let address = if let Some(field) = &rule.origin_setting {
            let mut value = values;
            for part in field.split('.') {
                value = &value[part];
            }
            value.as_str().filter(|value| !value.is_empty())
        } else {
            rule.origin.as_deref()
        };
        rule.origin = address
            .map(|value| parse_url(value).map(|url| url.origin().ascii_serialization()))
            .transpose()?;
    }
    resolved["http"] = json!(rules);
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

pub async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let deadline = tokio::time::Instant::now() + TIMEOUT;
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
    let response_type = options.response_type.as_deref().unwrap_or("text");
    let limit = options.max_response_bytes.unwrap_or(1024 * 1024);
    if !matches!(response_type, "text" | "json")
        || limit == 0
        || limit > MAX_RESPONSE
        || options.auth.len() > 16
    {
        return Err(invalid("HTTP 响应类型或限额无效，最大响应为 4 MiB"));
    }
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
    let credentials = {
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
        options
            .auth
            .iter()
            .map(|auth| {
                super::secrets::get(
                    &crate::paths::root(),
                    &plugin.package.manifest,
                    &plugin.document,
                    &auth.secret_field,
                )?
                .map(|value| format!("{}{value}", auth.prefix))
                .ok_or_else(|| HostError::new("NOT_FOUND", "HTTP 认证凭据尚未配置"))
            })
            .collect::<HostResult<Vec<_>>>()?
    };
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(network)?;
    let operation = async {
        let mut authenticated = true;
        for redirects in 0..=5 {
            bridge::ensure_active(app, &session.id, request)?;
            authorize_url(&super::installed(app, &session.plugin_id)?, &url)?;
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
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(network)? {
                if bytes.len() + chunk.len() > limit {
                    return Err(HostError::new("QUOTA_EXCEEDED", "HTTP 响应超过限额"));
                }
                bytes.extend_from_slice(&chunk);
            }
            let body = if response_type == "json" {
                serde_json::from_slice::<Value>(&bytes)
                    .map_err(|_| HostError::new("PROVIDER_ERROR", "HTTP 响应不是有效 JSON"))?
            } else {
                Value::String(String::from_utf8(bytes).map_err(|_| {
                    HostError::new("PROVIDER_ERROR", "HTTP 响应不是有效 UTF-8 文本")
                })?)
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

#[tauri::command]
pub async fn plugins_http_authorize(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
) -> HostResult<()> {
    use tauri_plugin_dialog::DialogExt;
    super::host_only(&webview)?;
    let plugin = super::installed(&app, &plugin_id)?;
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
        return Ok(());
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
    let owner = webview.window();
    let _guard = bridge::DialogGuard::new(&app, owner.label());
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .message(format!(
            "{} ({})\n版本：{}\n\n允许访问以下地址和路径，并向它们发送已配置的插件凭据：\n\n{}",
            plugin.package.manifest.name, plugin_id, plugin.package.manifest.version, destinations
        ))
        .title("授权插件网络访问")
        .parent(&owner)
        .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel)
        .show(move |answer| {
            let _ = sender.send(answer);
        });
    if !receiver.await.unwrap_or(false) {
        return Err(HostError::new("CANCELLED", "已取消网络授权"));
    }
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    let current = super::installed(&app, &plugin_id)?;
    if current.package.root != plugin.package.root
        || resolve(&current.package.manifest, &current.document.values)? != approved
    {
        return Err(HostError::new(
            "CONFLICT",
            "授权期间插件或地址已改变，请重新确认",
        ));
    }
    if !current.official {
        state
            .usage
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .ok_or_else(|| HostError::new("IO_ERROR", "插件数据库不可用"))?
            .plugin_http_grant(&plugin_id, &approved)?;
    }
    let mut plugins = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let current = plugins
        .get_mut(&plugin_id)
        .ok_or_else(|| HostError::new("NOT_FOUND", "插件已移除"))?;
    current.scopes = approved;
    if !current.permissions.iter().any(|p| p == "http") {
        current.permissions.push("http".into());
    }
    drop(plugins);
    let _ = app.emit("plugins:changed", ());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn manifest() -> Manifest {
        serde_json::from_value(json!({"schemaVersion":1,"apiVersion":1,"id":"com.example.http","name":"HTTP","version":"0.1.0","icon":"assets/icon.png","permissions":["http"],"commands":[],"settingsVersion":1,"settingsSchema":{"type":"object","properties":{"endpoint":{"type":"string"}}},"settingsDefaults":{"endpoint":"https://api.example.com/v1/chat"},"scopes":{"http":[{"originSetting":"endpoint","paths":["/v1/*","/health"]}]}})).unwrap()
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
                settings_version: 1,
                revision: 0,
                values: manifest.settings_defaults,
                secret_refs: BTreeMap::new(),
            },
            commands: vec![],
            official: false,
            development: None,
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
}

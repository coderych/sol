use super::{Area, Edit, Row, invalid};
use crate::error::{HostError, HostResult};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{env::VarError::NotPresent, time::Duration};
use url::Url;

const BUCKET: &str = "workspace-clipboard";
pub const ATTACHMENT_LIMIT: usize = 10 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipAdmission {
    Ready,
    Quota,
    TooLarge,
    Busy,
    Stale,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Member {
    pub id: String,
    pub email: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Session {
    pub user: Member,
    pub access_token: String,
    refresh_token: String,
    #[serde(default)]
    pub expires_at: u64,
    #[serde(default, skip_serializing)]
    expires_in: u64,
}

#[derive(Clone)]
pub struct Cloud {
    pub origin: String,
    key: String,
    http: Client,
}

impl Cloud {
    pub fn configured() -> Option<Self> {
        match (
            std::env::var("SOL_WORKSPACE_URL"),
            std::env::var("SOL_WORKSPACE_PUBLIC_KEY"),
        ) {
            (Ok(origin), Ok(key)) => Self::from_config(Some(&origin), Some(&key)),
            (Err(NotPresent), Err(NotPresent)) => Self::from_config(
                option_env!("SOL_WORKSPACE_URL"),
                option_env!("SOL_WORKSPACE_PUBLIC_KEY"),
            ),
            _ => None,
        }
    }

    fn from_config(origin: Option<&str>, key: Option<&str>) -> Option<Self> {
        let (origin, key) = match (origin, key) {
            (None, None) => (
                "https://ylwevehhjgbgourmpirq.supabase.co",
                "sb_publishable_uH1a6UG27ttKYzAptV72ow_tmAsr4pD",
            ),
            (Some(origin), Some(key)) => (origin, key),
            _ => return None,
        };
        let url = Url::parse(origin).ok()?;
        if url.host().is_none()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || !(url.scheme() == "https"
                || url.scheme() == "http"
                    && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")))
            || !public_key(key)
        {
            return None;
        }
        Some(Self {
            origin: url.as_str().trim_end_matches('/').into(),
            key: key.into(),
            http: Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(30))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .ok()?,
        })
    }

    fn request(&self, method: Method, path: &str, session: Option<&Session>) -> RequestBuilder {
        let request = self
            .http
            .request(method, format!("{}{path}", self.origin))
            .header("apikey", &self.key);
        match session {
            Some(token) => request.bearer_auth(&token.access_token),
            None => request,
        }
    }

    pub async fn authenticate(
        &self,
        signup: bool,
        email: &str,
        password: &str,
    ) -> HostResult<Option<Session>> {
        let path = if signup {
            "/auth/v1/signup"
        } else {
            "/auth/v1/token?grant_type=password"
        };
        let response = send(json_body(
            self.request(Method::POST, path, None),
            &json!({"email": email, "password":password}),
        ))
        .await?;
        let status = response.status();
        if !status.is_success() {
            let body: Value = read_json(response, 128 * 1024).await.unwrap_or(Value::Null);
            return Err(match body["error_code"].as_str() {
                Some("email_not_confirmed") => {
                    HostError::new("WORKSPACE_CONFIRM", "请先确认注册邮件，再登录")
                }
                Some("invalid_credentials") => {
                    HostError::new("WORKSPACE_CREDENTIALS", "邮箱或密码不正确")
                }
                Some("weak_password") => {
                    HostError::new("WORKSPACE_CREDENTIALS", "服务器要求更强的密码")
                }
                _ => rejected(status),
            });
        }
        let value: Value = read_json(response, 256 * 1024).await?;
        if signup && value.get("access_token").is_none_or(Value::is_null) {
            return Ok(None);
        }
        checked_session(serde_json::from_value(value).map_err(invalid)?).map(Some)
    }

    pub(super) async fn exchange_code(&self, code: &str, verifier: &str) -> HostResult<Session> {
        let response = send(json_body(
            self.request(Method::POST, "/auth/v1/token?grant_type=pkce", None),
            &json!({"auth_code": code, "code_verifier": verifier}),
        ))
        .await?;
        if matches!(response.status().as_u16(), 400 | 403) {
            return Err(HostError::new(
                "GITHUB_AUTH",
                "GitHub 授权无效或已过期，请重新登录",
            ));
        }
        checked_session(read_json(checked(response)?, 256 * 1024).await?)
    }

    pub async fn refresh(&self, session: &Session) -> HostResult<Session> {
        let response = send(json_body(
            self.request(
                Method::POST,
                "/auth/v1/token?grant_type=refresh_token",
                None,
            ),
            &json!({"refresh_token": session.refresh_token}),
        ))
        .await?;
        if matches!(response.status().as_u16(), 400 | 401 | 403) {
            return Err(HostError::new(
                "WORKSPACE_SESSION",
                "登录已过期，请重新登录",
            ));
        }
        let refreshed = checked_session(read_json(checked(response)?, 256 * 1024).await?)?;
        if refreshed.user.id != session.user.id {
            return Err(invalid("refresh account"));
        }
        Ok(refreshed)
    }

    pub async fn revoke(&self, session: &Session) {
        let _ = send(
            self.request(Method::POST, "/auth/v1/logout?scope=local", Some(session))
                .timeout(Duration::from_secs(5)),
        )
        .await;
    }

    async fn rpc<T: DeserializeOwned>(
        &self,
        session: &Session,
        name: &str,
        body: &Value,
    ) -> HostResult<T> {
        let request = self.request(Method::POST, &format!("/rest/v1/rpc/{name}"), Some(session));
        read_json(
            checked(send(json_body(request, body)).await?)?,
            32 * 1024 * 1024,
        )
        .await
    }

    pub async fn page(&self, session: &Session, area: Area, after: i64) -> HostResult<Vec<Row>> {
        self.rpc(
            session,
            "workspace_page",
            &json!({"p_area":area, "p_after":after}),
        )
        .await
    }

    pub async fn overview(
        &self,
        session: &Session,
        id: &str,
        version: &str,
        section: Option<super::OverviewSection>,
    ) -> HostResult<Option<super::Overview>> {
        let platform = match std::env::consts::OS {
            "windows" => "Windows",
            "macos" => "macOS",
            "linux" => "Linux",
            other => other,
        };
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let hostname = sysinfo::System::host_name();
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let hostname = std::env::var("COMPUTERNAME").ok();
        let name: String = hostname
            .as_deref()
            .unwrap_or("")
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        self.rpc(
            session,
            "workspace_overview",
            &json!({"p_id":id,"p_name":if name.is_empty() { platform } else { &name },
            "p_platform":platform,"p_version":version,"p_details":section.is_some(),"p_section":section}),
        )
        .await
    }

    pub async fn commit(
        &self,
        session: &Session,
        area: Area,
        edits: &[Edit],
    ) -> HostResult<Vec<Option<i64>>> {
        self.rpc(
            session,
            "workspace_commit",
            &json!({"p_area":area, "p_edits":edits}),
        )
        .await
    }

    pub async fn prepare_clip(
        &self,
        session: &Session,
        id: &str,
        body: &Value,
    ) -> HostResult<ClipAdmission> {
        self.rpc(
            session,
            "workspace_prepare_clip",
            &json!({"p_id":id,"p_body":body}),
        )
        .await
    }

    pub async fn upload(
        &self,
        session: &Session,
        key: &str,
        mime: &str,
        bytes: Vec<u8>,
    ) -> HostResult<()> {
        let size = bytes.len();
        let response = send(
            self.request(
                Method::POST,
                &format!("/storage/v1/object/{BUCKET}/{key}"),
                Some(session),
            )
            .header("content-type", mime)
            .header("cache-control", "max-age=0")
            .header("x-upsert", "false")
            .body(bytes),
        )
        .await?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        let error: Value = read_json(response, 64 * 1024).await.unwrap_or(Value::Null);
        if matches!(
            error["code"].as_str().or(error["error"].as_str()),
            Some("KeyAlreadyExists" | "Duplicate")
        ) || status == StatusCode::CONFLICT
        {
            let existing = self.download(session, key, size).await?;
            if key.rsplit(['/', '-']).next() == Some(&super::digest(&existing)) {
                return Ok(());
            }
            return Err(invalid("duplicate attachment digest"));
        }
        if status == StatusCode::PAYLOAD_TOO_LARGE
            || error["statusCode"].as_str() == Some("413")
            || error["code"].as_str() == Some("EntityTooLarge")
        {
            return Err(HostError::new(
                "WORKSPACE_ATTACHMENT_SIZE",
                "附件超过云端单文件限制",
            ));
        }
        Err(rejected(status))
    }

    pub async fn download(&self, session: &Session, key: &str, size: usize) -> HostResult<Vec<u8>> {
        let response = send(self.request(
            Method::GET,
            &format!("/storage/v1/object/authenticated/{BUCKET}/{key}"),
            Some(session),
        ))
        .await?;
        read_bytes(checked(response)?, size.min(ATTACHMENT_LIMIT)).await
    }

    pub async fn clean_retired(&self, session: &Session) -> HostResult<()> {
        let mut last_page = Vec::new();
        for _ in 0..16 {
            let prefixes: Vec<String> = self
                .rpc(session, "workspace_retired_images", &json!({}))
                .await?;
            if prefixes.is_empty() {
                break;
            }
            if prefixes == last_page {
                return Err(invalid("clipboard cleanup made no progress"));
            }
            checked(
                send(json_body(
                    self.request(
                        Method::DELETE,
                        &format!("/storage/v1/object/{BUCKET}"),
                        Some(session),
                    ),
                    &json!({"prefixes":prefixes}),
                ))
                .await?,
            )?;
            if prefixes.len() < 256 {
                break;
            }
            last_page = prefixes;
        }
        Ok(())
    }

    pub async fn publish_package(
        &self,
        session: &Session,
        plugin: &str,
        expected: i64,
        body: &Value,
        path: &std::path::Path,
    ) -> HostResult<Option<i64>> {
        let bytes = crate::plugins::distribution::archive_bytes(path)?;
        if body["sha256"] != super::digest(&bytes) {
            return Err(invalid("changed archive"));
        }
        let upload = uuid::Uuid::new_v4().to_string();
        let path = format!(
            "/storage/v1/object/plugin-uploads/{}/{upload}.zip",
            session.user.id
        );
        checked(
            send(
                self.request(Method::POST, &path, Some(session))
                    .timeout(Duration::from_secs(180))
                    .header("content-type", "application/zip")
                    .header("x-upsert", "false")
                    .body(bytes),
            )
            .await?,
        )?;
        let publication = json!({
            "upload": upload, "plugin": plugin, "version": body["version"],
            "sha256": body["sha256"], "enabled": body["enabled"], "expected": expected,
        });
        let request = self
            .request(Method::POST, "/functions/v1/publish-package", Some(session))
            .timeout(Duration::from_secs(180));
        let resp = checked(send(json_body(request, &publication)).await?)?;
        let result: Value = read_json(resp, 4096).await?;
        match result.get("revision") {
            Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_i64()
                .filter(|n| *n > 0 && *n >= expected)
                .map(Some)
                .ok_or_else(|| invalid("package receipt")),
            None => Err(invalid("package receipt")),
        }
    }

    pub async fn download_package(&self, session: &Session, hash: &str) -> HostResult<Vec<u8>> {
        if !super::is_digest(hash) {
            return Err(invalid("package hash"));
        }
        let path = format!("/storage/v1/object/authenticated/plugin-packages/{hash}.zip");
        let bytes = read_bytes(
            checked(
                send(
                    self.request(Method::GET, &path, Some(session))
                        .timeout(Duration::from_secs(180)),
                )
                .await?,
            )?,
            128 * 1024 * 1024,
        )
        .await?;
        if super::digest(&bytes) != hash {
            return Err(invalid("downloaded package"));
        }
        Ok(bytes)
    }
}

fn public_key(key: &str) -> bool {
    if let Some(suffix) = key.strip_prefix("sb_publishable_") {
        return !suffix.is_empty()
            && suffix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    }
    key.split('.')
        .nth(1)
        .and_then(|part| URL_SAFE_NO_PAD.decode(part).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|claims| claims["role"] == "anon")
}

fn checked_session(mut session: Session) -> HostResult<Session> {
    let id = uuid::Uuid::parse_str(&session.user.id).map_err(invalid)?;
    session.user.id = id.to_string();
    if session.expires_at == 0 {
        session.expires_at = super::seconds() + session.expires_in;
    }
    if session.access_token.is_empty()
        || session.refresh_token.is_empty()
        || session.expires_at <= super::seconds()
    {
        return Err(invalid("session"));
    }
    Ok(session)
}

fn json_body(request: RequestBuilder, value: &Value) -> RequestBuilder {
    request
        .header("content-type", "application/json")
        .body(value.to_string())
}

fn offline(_: reqwest::Error) -> HostError {
    HostError::new("WORKSPACE_NETWORK", "无法连接同步服务，稍后会重试")
}

async fn send(request: RequestBuilder) -> HostResult<Response> {
    request.send().await.map_err(offline)
}

fn rejected(status: StatusCode) -> HostError {
    let (code, message) = match status.as_u16() {
        401 => ("WORKSPACE_SESSION", "登录已过期，请重新登录"),
        429 => ("WORKSPACE_NETWORK", "同步请求过于频繁，稍后会重试"),
        500..=599 => ("WORKSPACE_NETWORK", "同步服务暂不可用，稍后会重试"),
        _ => ("WORKSPACE_REJECTED", "同步服务拒绝了请求"),
    };
    HostError::with_detail(code, message, status.as_u16())
}

fn checked(response: Response) -> HostResult<Response> {
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(rejected(response.status()))
    }
}

async fn read_bytes(mut response: Response, limit: usize) -> HostResult<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(invalid("response too large"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(offline)? {
        if bytes.len() + chunk.len() > limit {
            return Err(invalid("response too large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn read_json<T: DeserializeOwned>(response: Response, limit: usize) -> HostResult<T> {
    serde_json::from_slice(&read_bytes(response, limit).await?).map_err(invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_override_requires_a_complete_valid_pair() {
        let origin = Some("http://127.0.0.1:54321");
        let key = Some("sb_publishable_local");
        let cloud = Cloud::from_config(origin, key).unwrap();
        assert_eq!(cloud.origin, "http://127.0.0.1:54321");
        assert_eq!(cloud.key, "sb_publishable_local");
        assert!(Cloud::from_config(origin, None).is_none());
        assert!(Cloud::from_config(None, key).is_none());
        assert!(Cloud::from_config(origin, Some("sb_secret_sample")).is_none());
        assert!(Cloud::from_config(Some(""), key).is_none());
    }

    #[test]
    fn accepts_only_keys_with_public_roles() {
        let jwt = |role| {
            format!(
                "header.{}.signature",
                URL_SAFE_NO_PAD.encode(json!({"role":role}).to_string())
            )
        };
        assert!(public_key(&jwt("anon")));
        assert!(public_key("sb_publishable_sample"));
        assert!(!public_key(&jwt("service_role")));
        assert!(!public_key("sb_secret_sample"));
    }

    #[tokio::test]
    async fn exchanges_the_code_and_verifier_for_a_sol_session_only() {
        use tokio::{
            io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let mut cloud = Cloud::from_config(Some(&origin), Some("sb_publishable_test")).unwrap();
        cloud.http = Client::builder().no_proxy().build().unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let server = async {
            let (socket, _) = listener.accept().await.unwrap();
            let mut http = BufReader::new(socket);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert_ne!(http.read_line(&mut headers).await.unwrap(), 0);
            }
            assert!(headers.starts_with("POST /auth/v1/token?grant_type=pkce HTTP/1.1\r\n"));
            let headers = headers.to_ascii_lowercase();
            assert!(headers.contains("\r\napikey: sb_publishable_test\r\n"));
            let len = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            let mut body = vec![0; len];
            http.read_exact(&mut body).await.unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap(),
                json!({"auth_code":"code", "code_verifier":"verifier"})
            );
            let reply = json!({"user":{"id":id}, "access_token":"access", "refresh_token":"refresh", "expires_in":3600, "provider_token":"not-for-sol"}).to_string();
            http.get_mut()
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{reply}",
                        reply.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        };
        let (session, ()) = tokio::join!(cloud.exchange_code("code", "verifier"), server);
        let session = session.unwrap();
        assert_eq!(session.user.id, id);
        assert!(session.expires_at > super::super::seconds());
        assert!(
            serde_json::to_value(session)
                .unwrap()
                .get("provider_token")
                .is_none()
        );
    }
}

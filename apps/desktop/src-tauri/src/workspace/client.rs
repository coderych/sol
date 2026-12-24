use super::types::{
    AdoptDeviceResult, Area, AuthSession, AuthUser, MissingHashesResponse, PullResponse,
    PushResponse, QuotaEvictionResponse, RegisterPackageResponse, ServerOverview,
    SyncChangePayload,
};
use crate::error::{HostError, HostResult};
use base64::Engine;
use reqwest::{Client, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

const DEFAULT_SUPABASE_URL: &str = "https://ylwevehhjgbgourmpirq.supabase.co";
const DEFAULT_SUPABASE_PUBLISHABLE_KEY: &str = "sb_publishable_uH1a6UG27ttKYzAptV72ow_tmAsr4pD";

pub const PLUGIN_PACKAGES_BUCKET: &str = "sol-plugin-packages";
pub const CLIPBOARD_BLOBS_BUCKET: &str = "sol-clipboard-blobs";

#[derive(Clone)]
pub struct SupabaseClient {
    pub origin: String,
    pub publishable_key: String,
    http: Client,
}

#[derive(Deserialize)]
struct SupabaseTokenResponse {
    access_token: String,
    refresh_token: String,
    #[serde(default)]
    expires_in: u64,
    #[serde(default)]
    expires_at: Option<u64>,
    user: SupabaseUser,
}

#[derive(Deserialize)]
struct SupabaseUser {
    id: String,
    email: Option<String>,
    #[serde(default)]
    user_metadata: Value,
}

impl SupabaseUser {
    fn into_auth_user(self) -> AuthUser {
        let login = self
            .user_metadata
            .get("user_name")
            .or_else(|| self.user_metadata.get("preferred_username"))
            .or_else(|| self.user_metadata.get("full_name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| self.email.clone())
            .unwrap_or_else(|| self.id.clone());

        let avatar_url = self
            .user_metadata
            .get("avatar_url")
            .and_then(Value::as_str)
            .map(str::to_owned);

        AuthUser {
            id: self.id,
            login,
            email: self.email,
            avatar_url,
        }
    }
}

impl SupabaseTokenResponse {
    fn into_session(self) -> AuthSession {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let expires_at = self
            .expires_at
            .unwrap_or_else(|| now.saturating_add(self.expires_in.max(300)));
        AuthSession {
            access_token: self.access_token,
            refresh_token: self.refresh_token,
            expires_at,
            user: self.user.into_auth_user(),
        }
    }
}

fn is_forbidden_secret_key(key: &str) -> bool {
    let trimmed = key.trim();
    if trimmed.is_empty() || trimmed.starts_with("sb_secret_") {
        return true;
    }
    let mut parts = trimmed.split('.');
    if let (Some(_), Some(payload), Some(_), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
        && let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload)
        && let Ok(claims) = serde_json::from_slice::<Value>(&bytes)
        && claims.get("role").and_then(Value::as_str) == Some("service_role")
    {
        return true;
    }
    false
}

impl SupabaseClient {
    pub fn configured() -> Option<Self> {
        let raw_url = std::env::var("SOL_SUPABASE_URL")
            .ok()
            .or_else(|| option_env!("SOL_SUPABASE_URL").map(str::to_string))
            .unwrap_or_else(|| DEFAULT_SUPABASE_URL.to_string());

        let raw_key = std::env::var("SOL_SUPABASE_PUBLISHABLE_KEY")
            .ok()
            .or_else(|| option_env!("SOL_SUPABASE_PUBLISHABLE_KEY").map(str::to_string))
            .unwrap_or_else(|| DEFAULT_SUPABASE_PUBLISHABLE_KEY.to_string());

        Self::from_parts(&raw_url, &raw_key)
    }

    pub fn from_parts(raw_url: &str, raw_key: &str) -> Option<Self> {
        let key = raw_key.trim();
        if is_forbidden_secret_key(key) {
            return None;
        }
        let url = Url::parse(raw_url.trim()).ok()?;
        let valid_scheme = url.scheme() == "https"
            || (url.scheme() == "http"
                && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")));
        if !valid_scheme || url.host().is_none() {
            return None;
        }
        let origin = url.origin().ascii_serialization();
        let http = Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .ok()?;
        Some(Self {
            origin,
            publishable_key: key.to_string(),
            http,
        })
    }

    pub fn github_authorize_url(&self, redirect_to: &str, code_challenge: &str) -> HostResult<Url> {
        let mut url = Url::parse(&format!("{}/auth/v1/authorize", self.origin))
            .map_err(|e| HostError::with_detail("SYNC_OAUTH", "无效的 Supabase 地址", e))?;
        url.query_pairs_mut()
            .append_pair("provider", "github")
            .append_pair("redirect_to", redirect_to)
            .append_pair("code_challenge", code_challenge)
            .append_pair("code_challenge_method", "s256");
        Ok(url)
    }

    pub fn realtime_ws_url(&self) -> Option<String> {
        let mut url = Url::parse(&self.origin).ok()?;
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).ok()?;
        url.set_path("/realtime/v1/websocket");
        url.query_pairs_mut()
            .append_pair("apikey", &self.publishable_key)
            .append_pair("vsn", "1.0.0");
        Some(url.to_string())
    }

    pub async fn exchange_pkce_code(
        &self,
        auth_code: &str,
        code_verifier: &str,
    ) -> HostResult<AuthSession> {
        let resp: SupabaseTokenResponse = self
            .post_json(
                &format!("{}/auth/v1/token?grant_type=pkce", self.origin),
                None,
                &json!({
                    "auth_code": auth_code,
                    "code_verifier": code_verifier,
                }),
            )
            .await?;
        Ok(resp.into_session())
    }

    pub async fn refresh_session(&self, refresh_token: &str) -> HostResult<AuthSession> {
        let resp: SupabaseTokenResponse = self
            .post_json(
                &format!("{}/auth/v1/token?grant_type=refresh_token", self.origin),
                None,
                &json!({ "refresh_token": refresh_token }),
            )
            .await?;
        Ok(resp.into_session())
    }

    pub async fn ensure_fresh_session(&self, session: AuthSession) -> HostResult<AuthSession> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if session.expires_at > now + 60 {
            return Ok(session);
        }
        self.refresh_session(&session.refresh_token).await
    }

    pub async fn sign_out(&self, access_token: &str) {
        let _ = self
            .http
            .post(format!("{}/auth/v1/logout?scope=local", self.origin))
            .header("apikey", &self.publishable_key)
            .bearer_auth(access_token)
            .send()
            .await;
    }

    pub async fn pull(
        &self,
        access_token: &str,
        since: i64,
        device_id: &str,
        areas: &[Area],
    ) -> HostResult<PullResponse> {
        let areas_arr: Vec<&str> = areas.iter().map(|a| a.as_str()).collect();
        self.rpc(
            "sync_pull",
            access_token,
            &json!({
                "p_since": since,
                "p_device_id": device_id,
                "p_areas": areas_arr,
            }),
        )
        .await
    }

    pub async fn push(
        &self,
        access_token: &str,
        device_id: &str,
        device_name: &str,
        platform: &str,
        version: &str,
        changes: &[SyncChangePayload],
    ) -> HostResult<PushResponse> {
        self.rpc(
            "sync_push",
            access_token,
            &json!({
                "p_device_id": device_id,
                "p_device_name": device_name,
                "p_platform": platform,
                "p_version": version,
                "p_changes": changes,
            }),
        )
        .await
    }

    pub async fn overview(
        &self,
        access_token: &str,
        device_id: &str,
        device_name: &str,
        platform: &str,
        version: &str,
    ) -> HostResult<ServerOverview> {
        self.rpc(
            "sync_overview",
            access_token,
            &json!({
                "p_device_id": device_id,
                "p_device_name": device_name,
                "p_platform": platform,
                "p_version": version,
            }),
        )
        .await
    }

    pub async fn adopt_device(
        &self,
        access_token: &str,
        source_device_id: &str,
        target_device_id: &str,
        remove_source: bool,
    ) -> HostResult<AdoptDeviceResult> {
        self.rpc(
            "sync_adopt_device",
            access_token,
            &json!({
                "p_source_device_id": source_device_id,
                "p_target_device_id": target_device_id,
                "p_remove_source": remove_source,
            }),
        )
        .await
    }

    pub async fn remove_device(&self, access_token: &str, device_id: &str) -> HostResult<()> {
        let _: Value = self
            .rpc(
                "sync_remove_device",
                access_token,
                &json!({ "p_device_id": device_id }),
            )
            .await?;
        Ok(())
    }

    pub async fn evict_clipboard_for_quota(
        &self,
        access_token: &str,
        needed_bytes: u64,
        keep_keys: &[String],
    ) -> HostResult<QuotaEvictionResponse> {
        self.rpc(
            "sync_evict_clipboard_for_quota",
            access_token,
            &json!({
                "p_needed_bytes": needed_bytes,
                "p_keep_keys": keep_keys,
            }),
        )
        .await
    }

    pub async fn check_packages(
        &self,
        access_token: &str,
        hashes: &[String],
    ) -> HostResult<MissingHashesResponse> {
        self.rpc(
            "sync_check_packages",
            access_token,
            &json!({ "p_hashes": hashes }),
        )
        .await
    }

    pub async fn register_package(
        &self,
        access_token: &str,
        sha256: &str,
        plugin_id: &str,
        version: &str,
        byte_size: u64,
    ) -> HostResult<RegisterPackageResponse> {
        self.rpc(
            "sync_register_package",
            access_token,
            &json!({
                "p_sha256": sha256,
                "p_plugin_id": plugin_id,
                "p_version": version,
                "p_byte_size": byte_size,
            }),
        )
        .await
    }

    pub async fn check_clipboard_blobs(
        &self,
        access_token: &str,
        hashes: &[String],
    ) -> HostResult<MissingHashesResponse> {
        self.rpc(
            "sync_check_clipboard_blobs",
            access_token,
            &json!({ "p_hashes": hashes }),
        )
        .await
    }

    pub async fn register_clipboard_blob(
        &self,
        access_token: &str,
        sha256: &str,
        role: &str,
        mime_type: &str,
        byte_size: usize,
    ) -> HostResult<()> {
        let _: Value = self
            .rpc(
                "sync_register_clipboard_blob",
                access_token,
                &json!({
                    "p_sha256": sha256,
                    "p_role": role,
                    "p_mime_type": mime_type,
                    "p_byte_size": byte_size,
                }),
            )
            .await?;
        Ok(())
    }

    /// 上传内容寻址对象到 Supabase Storage；若对象已存在（409 / Duplicate），视为去重成功。
    pub async fn upload_storage_object(
        &self,
        access_token: &str,
        bucket: &str,
        object_path: &str,
        content_type: &str,
        bytes: Vec<u8>,
    ) -> HostResult<()> {
        let url = format!("{}/storage/v1/object/{bucket}/{object_path}", self.origin);
        let resp = self
            .http
            .post(&url)
            .header("apikey", &self.publishable_key)
            .bearer_auth(access_token)
            .header("Content-Type", content_type)
            .header("x-upsert", "false")
            .body(bytes)
            .send()
            .await
            .map_err(|e| HostError::with_detail("SYNC_NETWORK", "上传云端文件失败", e))?;

        let status = resp.status();
        if status.is_success() || status == StatusCode::CONFLICT {
            return Ok(());
        }
        if status == StatusCode::UNAUTHORIZED {
            return Err(HostError::new(
                "SYNC_UNAUTHORIZED",
                "登录会话已过期，请重新登录",
            ));
        }
        let text = resp.text().await.unwrap_or_default();
        if status == StatusCode::BAD_REQUEST && text.contains("Duplicate") {
            return Ok(());
        }
        log::warn!(
            "Supabase Storage 上传失败：bucket={bucket} path={object_path} status={status} body={text}"
        );
        Err(HostError::with_detail(
            "SYNC_STORAGE_UPLOAD",
            format!("上传云端文件失败 ({status})"),
            text,
        ))
    }

    pub async fn download_storage_object(
        &self,
        access_token: &str,
        bucket: &str,
        object_path: &str,
    ) -> HostResult<Vec<u8>> {
        let url = format!(
            "{}/storage/v1/object/authenticated/{bucket}/{object_path}",
            self.origin
        );
        let resp = self
            .http
            .get(&url)
            .header("apikey", &self.publishable_key)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| HostError::with_detail("SYNC_NETWORK", "下载云端文件失败", e))?;

        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err(HostError::new(
                "SYNC_UNAUTHORIZED",
                "登录会话已过期，请重新登录",
            ));
        }
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(HostError::with_detail(
                "SYNC_STORAGE_DOWNLOAD",
                format!("下载云端文件失败 ({status})"),
                text,
            ));
        }
        const MAX_DOWNLOAD_BYTES: usize = 128 * 1024 * 1024;
        if resp
            .content_length()
            .is_some_and(|len| len > MAX_DOWNLOAD_BYTES as u64)
        {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "云端文件超过 128 MiB 上限",
            ));
        }
        let mut resp = resp;
        let mut out = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| HostError::with_detail("SYNC_NETWORK", "读取云端文件内容失败", e))?
        {
            if out.len().saturating_add(chunk.len()) > MAX_DOWNLOAD_BYTES {
                return Err(HostError::new(
                    "QUOTA_EXCEEDED",
                    "云端文件超过 128 MiB 上限",
                ));
            }
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }

    pub async fn delete_storage_objects(
        &self,
        access_token: &str,
        bucket: &str,
        object_paths: &[String],
    ) -> HostResult<()> {
        if object_paths.is_empty() {
            return Ok(());
        }
        let url = format!("{}/storage/v1/object/{bucket}", self.origin);
        for chunk in object_paths.chunks(100) {
            let body = serde_json::to_vec(&json!({ "prefixes": chunk }))
                .map_err(|e| HostError::with_detail("SYNC_ENCODE", "序列化删除对象请求失败", e))?;
            let resp = self
                .http
                .delete(&url)
                .header("apikey", &self.publishable_key)
                .bearer_auth(access_token)
                .header("Content-Type", "application/json")
                .body(body)
                .send()
                .await
                .map_err(|e| HostError::with_detail("SYNC_NETWORK", "删除云端旧附件失败", e))?;

            let status = resp.status();
            if status == StatusCode::UNAUTHORIZED {
                return Err(HostError::new(
                    "SYNC_UNAUTHORIZED",
                    "登录会话已过期，请重新登录",
                ));
            }
            if !status.is_success() && status != StatusCode::NOT_FOUND {
                let text = resp.text().await.unwrap_or_default();
                log::warn!("清理云端淘汰附件失败 ({status}): {text}");
            }
        }
        Ok(())
    }

    async fn rpc<B: Serialize, T: DeserializeOwned>(
        &self,
        name: &str,
        access_token: &str,
        body: &B,
    ) -> HostResult<T> {
        self.post_json(
            &format!("{}/rest/v1/rpc/{name}", self.origin),
            Some(access_token),
            body,
        )
        .await
    }

    async fn post_json<B: Serialize, T: DeserializeOwned>(
        &self,
        url: &str,
        access_token: Option<&str>,
        body: &B,
    ) -> HostResult<T> {
        let bytes = serde_json::to_vec(body)
            .map_err(|e| HostError::with_detail("SYNC_ENCODE", "序列化同步请求失败", e))?;
        let mut req = self
            .http
            .post(url)
            .header("apikey", &self.publishable_key)
            .header("Content-Type", "application/json")
            .body(bytes);
        if let Some(token) = access_token {
            req = req.bearer_auth(token);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| HostError::with_detail("SYNC_NETWORK", "连接 Supabase 同步服务失败", e))?;
        parse_json(resp).await
    }
}

async fn parse_json<T: DeserializeOwned>(resp: reqwest::Response) -> HostResult<T> {
    let status = resp.status();
    if status == StatusCode::UNAUTHORIZED {
        return Err(HostError::new(
            "SYNC_UNAUTHORIZED",
            "登录会话已过期，请重新登录",
        ));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| HostError::with_detail("SYNC_NETWORK", "读取同步响应失败", e))?;
    if !status.is_success() {
        let body = String::from_utf8_lossy(&bytes).into_owned();
        return Err(HostError::with_detail(
            "SYNC_HTTP",
            format!("同步服务返回错误 ({status})"),
            body,
        ));
    }
    serde_json::from_slice::<T>(&bytes)
        .map_err(|e| HostError::with_detail("SYNC_DECODE", "解析同步响应失败", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_secret_keys_and_accepts_publishable_key() {
        assert!(SupabaseClient::from_parts(DEFAULT_SUPABASE_URL, "sb_secret_abc").is_none());
        let service_role_jwt = format!(
            "eyJhbGciOiJIUzI1NiJ9.{}.sig",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"role":"service_role"}"#)
        );
        assert!(SupabaseClient::from_parts(DEFAULT_SUPABASE_URL, &service_role_jwt).is_none());
        assert!(
            SupabaseClient::from_parts(DEFAULT_SUPABASE_URL, DEFAULT_SUPABASE_PUBLISHABLE_KEY)
                .is_some()
        );
    }

    #[test]
    fn builds_github_pkce_authorize_url_and_realtime_url() {
        let client =
            SupabaseClient::from_parts(DEFAULT_SUPABASE_URL, DEFAULT_SUPABASE_PUBLISHABLE_KEY)
                .unwrap();
        let auth = client
            .github_authorize_url(
                "http://127.0.0.1:53682/callback?state=state456",
                "challenge123",
            )
            .unwrap();
        assert_eq!(auth.path(), "/auth/v1/authorize");
        let params: std::collections::HashMap<_, _> = auth.query_pairs().into_owned().collect();
        assert_eq!(params.get("provider").map(String::as_str), Some("github"));
        assert_eq!(
            params.get("redirect_to").map(String::as_str),
            Some("http://127.0.0.1:53682/callback?state=state456")
        );
        assert_eq!(
            params.get("code_challenge").map(String::as_str),
            Some("challenge123")
        );
        assert_eq!(
            params.get("code_challenge_method").map(String::as_str),
            Some("s256")
        );
        assert!(!params.contains_key("state"));

        let ws = client.realtime_ws_url().unwrap();
        assert!(ws.starts_with("wss://ylwevehhjgbgourmpirq.supabase.co/realtime/v1/websocket?"));
        assert!(ws.contains("apikey=sb_publishable_"));
        assert!(ws.contains("vsn=1.0.0"));
    }
}

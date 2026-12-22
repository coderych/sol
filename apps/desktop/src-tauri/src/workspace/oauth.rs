use super::client::SupabaseClient;
use super::types::AuthSession;
use crate::error::{HostError, HostResult};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, oneshot};

const CONNECTION_READ_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct OAuthCancelMap {
    pending: Mutex<HashMap<String, oneshot::Sender<()>>>,
}

impl OAuthCancelMap {
    pub async fn register(&self, attempt: String) -> oneshot::Receiver<()> {
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(attempt, tx);
        rx
    }

    pub async fn cancel(&self, attempt: &str) {
        if let Some(tx) = self.pending.lock().await.remove(attempt) {
            let _ = tx.send(());
        }
    }

    pub async fn clear(&self, attempt: &str) {
        self.pending.lock().await.remove(attempt);
    }
}

fn generate_random_token(error_message: &str) -> HostResult<String> {
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw)
        .map_err(|e| HostError::with_detail("SYNC_OAUTH", error_message, e))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw))
}

fn generate_pkce() -> HostResult<(String, String)> {
    let verifier = generate_random_token("生成 PKCE 随机数失败")?;
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
    Ok((verifier, challenge))
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub async fn run_github_oauth(
    client: &SupabaseClient,
    cancel_map: Arc<OAuthCancelMap>,
    attempt: String,
    english: bool,
) -> HostResult<AuthSession> {
    let listener = match TcpListener::bind("127.0.0.1:53682").await {
        Ok(l) => l,
        Err(_) => TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| HostError::io("SYNC_OAUTH", "无法启动本地登录回调监听", e))?,
    };
    let port = listener
        .local_addr()
        .map_err(|e| HostError::io("SYNC_OAUTH", "读取回调端口失败", e))?
        .port();
    let (code_verifier, code_challenge) = generate_pkce()?;
    let state = generate_random_token("生成 OAuth state 随机数失败")?;
    // Supabase GoTrue 的 /auth/v1/authorize 不会把顶层 state 回传给客户端回调地址，
    // 但会保留 redirect_to 中附带的查询参数并追加 code，因此将 state 放在 redirect_to 上。
    let redirect_uri = format!("http://127.0.0.1:{port}/callback?state={state}");

    let auth_url = client.github_authorize_url(&redirect_uri, &code_challenge)?;
    crate::platform::open_path(Path::new(auth_url.as_str()))
        .map_err(|e| HostError::io("SYNC_OAUTH", "无法打开系统浏览器进行登录", e))?;

    let mut cancel_rx = cancel_map.register(attempt.clone()).await;

    let code_result = tokio::select! {
        _ = &mut cancel_rx => {
            Err(HostError::new("SYNC_OAUTH_CANCELLED", "已取消 GitHub 登录"))
        }
        _ = tokio::time::sleep(Duration::from_secs(300)) => {
            Err(HostError::new("SYNC_OAUTH_TIMEOUT", "GitHub 登录超时，请重试"))
        }
        accepted = accept_callback(&listener, &state, english) => accepted
    };

    cancel_map.clear(&attempt).await;
    let code = code_result?;
    client.exchange_pkce_code(&code, &code_verifier).await
}

async fn accept_callback(
    listener: &TcpListener,
    expected_state: &str,
    english: bool,
) -> HostResult<String> {
    let (failed_title, success_title, success_body, missing_code_msg, invalid_state_msg) =
        if english {
            (
                "Sol Sign-in Failed",
                "Signed In",
                "GitHub authorization completed. You can close this page and return to Sol.",
                "Missing authorization code.",
                "Invalid or mismatched OAuth state parameter.",
            )
        } else {
            (
                "Sol 登录失败",
                "登录成功",
                "已完成 GitHub 授权，可以关闭此页面并返回 Sol。",
                "缺少授权码",
                "登录状态校验失败，请重试",
            )
        };

    loop {
        let (mut stream, _) = listener
            .accept()
            .await
            .map_err(|e| HostError::io("SYNC_OAUTH", "接收登录回调失败", e))?;

        let mut buf = vec![0u8; 8192];
        let n = match tokio::time::timeout(CONNECTION_READ_TIMEOUT, stream.read(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => n,
            _ => continue,
        };
        let req_str = String::from_utf8_lossy(&buf[..n]);
        let first_line = req_str.lines().next().unwrap_or("");
        let path = first_line.split_whitespace().nth(1).unwrap_or("/");

        if !path.starts_with("/callback") {
            let _ = stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                .await;
            continue;
        }

        let parsed = url::Url::parse(&format!("http://127.0.0.1{path}"))
            .map_err(|e| HostError::with_detail("SYNC_OAUTH", "解析回调参数失败", e))?;
        let params: HashMap<String, String> = parsed.query_pairs().into_owned().collect();

        let returned_state = params.get("state").map(String::as_str);
        if returned_state != Some(expected_state) {
            let _ = respond_html(&mut stream, 400, failed_title, invalid_state_msg).await;
            return Err(HostError::new(
                "SYNC_OAUTH_FAILED",
                "GitHub 登录状态校验失败，请重试",
            ));
        }

        if let Some(err) = params.get("error") {
            let desc = params
                .get("error_description")
                .map(String::as_str)
                .unwrap_or(err.as_str());
            let _ = respond_html(&mut stream, 400, failed_title, desc).await;
            return Err(HostError::new(
                "SYNC_OAUTH_FAILED",
                format!("GitHub 登录失败：{desc}"),
            ));
        }

        if let Some(code) = params.get("code").filter(|c| !c.is_empty()) {
            let _ = respond_html(&mut stream, 200, success_title, success_body).await;
            return Ok(code.clone());
        }

        let _ = respond_html(&mut stream, 400, failed_title, missing_code_msg).await;
        return Err(HostError::new("SYNC_OAUTH_FAILED", "登录回调缺少授权码"));
    }
}

fn render_html(title: &str, message: &str) -> String {
    let title = escape_html(title);
    let message = escape_html(message);
    format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>{title}</title></head>\
         <body style='font-family:system-ui,sans-serif;padding:48px;text-align:center'>\
         <h2>{title}</h2><p>{message}</p></body></html>"
    )
}

async fn respond_html(
    stream: &mut tokio::net::TcpStream,
    status: u16,
    title: &str,
    message: &str,
) -> std::io::Result<()> {
    let reason = if status == 200 { "OK" } else { "Bad Request" };
    let body = render_html(title, message);
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_is_s256_of_verifier() {
        let (verifier, challenge) = generate_pkce().unwrap();
        assert!(verifier.len() >= 43);
        let expected = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(Sha256::digest(verifier.as_bytes()));
        assert_eq!(challenge, expected);
    }

    #[test]
    fn html_escapes_untrusted_callback_parameters() {
        let html = render_html("Sol <title>", "<script>alert(\"xss\" & '1')</script>");
        assert!(!html.contains("<script>"));
        assert!(
            html.contains("&lt;script&gt;alert(&quot;xss&quot; &amp; &#39;1&#39;)&lt;/script&gt;")
        );
    }
}

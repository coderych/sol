use super::remote::{Cloud, Session};
use crate::error::{HostError, HostResult};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use url::Url;

const ADDRESS: &str = "127.0.0.1:53682";

pub(super) fn cancelled() -> HostError {
    HostError::new("GITHUB_CANCELLED", "GitHub 登录已取消")
}

fn authorize_url(origin: &str, address: &str, verifier: &str) -> HostResult<Url> {
    let mut url = Url::parse(&format!("{origin}/auth/v1/authorize")).map_err(super::invalid)?;
    url.query_pairs_mut()
        .append_pair("provider", "github")
        .append_pair("redirect_to", &format!("http://{address}/callback"))
        .append_pair(
            "code_challenge",
            &URL_SAFE_NO_PAD.encode(Sha256::digest(verifier)),
        )
        .append_pair("code_challenge_method", "s256");
    Ok(url)
}

pub(super) async fn sign_in(cloud: &Cloud) -> HostResult<Session> {
    // Bind the allow-listed redirect before sending the user to their browser.
    let listener = TcpListener::bind(ADDRESS).await.map_err(|_| {
        HostError::new(
            "GITHUB_CALLBACK",
            "无法监听本机登录端口 53682，请关闭其他登录窗口后重试",
        )
    })?;
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|_| HostError::new("GITHUB_PKCE", "无法创建登录凭据"))?;
    let verifier = URL_SAFE_NO_PAD.encode(random);
    crate::files::open_url(authorize_url(&cloud.origin, ADDRESS, &verifier)?.into())?;
    let code = timeout(Duration::from_secs(300), wait_for_code(listener, ADDRESS))
        .await
        .map_err(|_| HostError::new("GITHUB_TIMEOUT", "等待 GitHub 授权超时，请重试"))??;
    cloud.exchange_code(&code, &verifier).await
}

async fn wait_for_code(listener: TcpListener, address: &str) -> HostResult<String> {
    loop {
        let (socket, _) = listener
            .accept()
            .await
            .map_err(|_| HostError::new("GITHUB_CALLBACK", "无法接收 GitHub 登录回调，请重试"))?;
        if let Ok(Some(result)) = timeout(Duration::from_secs(2), callback(socket, address)).await {
            return result;
        }
    }
}

async fn callback(mut socket: TcpStream, address: &str) -> Option<HostResult<String>> {
    let mut bytes = [0; 8192];
    let mut len = 0;
    let result = loop {
        let count = socket.read(&mut bytes[len..]).await.ok()?;
        if count == 0 {
            return None;
        }
        len += count;
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut request = httparse::Request::new(&mut headers);
        if request.parse(&bytes[..len]).ok()?.is_complete() {
            break callback_code(&request, address);
        }
    };
    let (status, body) = if result.is_some() {
        (
            "200 OK",
            "请回到 Sol 查看登录结果。You can close this tab and return to Sol.",
        )
    } else {
        ("404 Not Found", "Not found")
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = socket.write_all(response.as_bytes()).await;
    result
}

fn callback_code(request: &httparse::Request<'_, '_>, address: &str) -> Option<HostResult<String>> {
    let mut hosts = request
        .headers
        .iter()
        .filter(|h| h.name.eq_ignore_ascii_case("host"));
    if request.method != Some("GET")
        || hosts.next()?.value != address.as_bytes()
        || hosts.next().is_some()
    {
        return None;
    }
    let query = request.path?.strip_prefix("/callback?")?;
    let mut code = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "error" if value == "access_denied" => return Some(Err(cancelled())),
            "error" | "error_code" => {
                return Some(Err(HostError::new(
                    "GITHUB_AUTH",
                    "GitHub 授权未完成，请重试",
                )));
            }
            "code" if code.is_none() && (1..=1024).contains(&value.len()) => {
                code = Some(value.into_owned())
            }
            "code" => return None,
            _ => (),
        }
    }
    code.map(Ok)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn authorize_sends_the_rfc7636_challenge_not_the_verifier() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let url = authorize_url("https://sol.example", ADDRESS, verifier).unwrap();
        assert_eq!(url.path(), "/auth/v1/authorize");
        let query: HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(query["provider"], "github");
        assert_eq!(query["redirect_to"], "http://127.0.0.1:53682/callback");
        assert_eq!(query["code_challenge_method"], "s256");
        assert_eq!(
            query["code_challenge"],
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert!(!url.as_str().contains(verifier));
    }

    #[tokio::test]
    async fn loopback_ignores_other_requests_and_finishes_only_on_callback() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let browser = async {
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            let url = format!("http://{address}/callback?code=fixture");
            assert_eq!(client.post(&url).send().await.unwrap().status(), 404);
            assert_eq!(
                client
                    .get(&url)
                    .header("host", "other.test")
                    .send()
                    .await
                    .unwrap()
                    .status(),
                404
            );
            assert_eq!(
                client
                    .get(format!("http://{address}/favicon.ico"))
                    .send()
                    .await
                    .unwrap()
                    .status(),
                404
            );
            let reply = client.get(&url).send().await.unwrap();
            assert_eq!(reply.status(), 200);
            assert!(!reply.text().await.unwrap().contains("fixture"));
        };
        let (code, ()) = tokio::join!(wait_for_code(listener, &address), browser);
        assert_eq!(code.unwrap(), "fixture");
    }
}

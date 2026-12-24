use super::manifest;
use crate::state::AppState;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use tauri::{Manager, http};

fn byte_range(header: &str, size: usize) -> Option<(usize, usize)> {
    let (start, end) = header.strip_prefix("bytes=")?.split_once('-')?;
    let number = |value: &str| {
        (!value.is_empty() && value.bytes().all(|value| value.is_ascii_digit()))
            .then(|| value.parse::<u64>().ok())
            .flatten()
    };
    if size == 0 {
        return None;
    }
    if start.is_empty() {
        let count = number(end)?.min(size as u64) as usize;
        return (count > 0).then_some((size - count, size));
    }
    let start = usize::try_from(number(start)?).ok()?;
    let end = if end.is_empty() {
        size
    } else {
        number(end)?.min((size - 1) as u64) as usize + 1
    };
    (start < end && start < size).then_some((start, end))
}

#[cfg(test)]
fn asset_response(
    request: &http::Request<Vec<u8>>,
    mime: &str,
    mut bytes: Vec<u8>,
) -> http::Response<Vec<u8>> {
    let size = bytes.len();
    let mut response = http::Response::builder()
        .header("Content-Type", mime)
        .header("X-Content-Type-Options", "nosniff")
        .header("Accept-Ranges", "bytes")
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-store")
        .header("Content-Security-Policy", "default-src 'none'; sandbox");
    if !matches!(*request.method(), http::Method::GET | http::Method::HEAD) {
        return response
            .status(405)
            .header("Allow", "GET, HEAD")
            .body(Vec::new())
            .expect("有效方法拒绝响应");
    }
    let mut status = 200;
    // HEAD 和无法验证的 If-Range 按完整资源响应，避免宣称匹配未知验证器。
    if request.method() == http::Method::GET
        && !request.headers().contains_key("If-Range")
        && let Some(header) = request.headers().get("Range")
    {
        let Some((start, end)) = header
            .to_str()
            .ok()
            .and_then(|header| byte_range(header, size))
        else {
            return response
                .status(416)
                .header("Content-Range", format!("bytes */{size}"))
                .header("Content-Length", 0)
                .body(Vec::new())
                .expect("有效范围拒绝响应");
        };
        status = 206;
        response = response.header("Content-Range", format!("bytes {start}-{}/{size}", end - 1));
        bytes.truncate(end);
        bytes.drain(..start);
    }
    let length = bytes.len();
    if request.method() == http::Method::HEAD {
        bytes.clear();
    }
    response
        .status(status)
        .header("Content-Length", length)
        .body(bytes)
        .expect("有效资产响应")
}

fn asset_file_response(
    request: &http::Request<Vec<u8>>,
    mime: &str,
    size: usize,
    path: &Path,
) -> http::Response<Vec<u8>> {
    let mut response = http::Response::builder()
        .header("Content-Type", mime)
        .header("X-Content-Type-Options", "nosniff")
        .header("Accept-Ranges", "bytes")
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-store")
        .header("Content-Security-Policy", "default-src 'none'; sandbox");
    if !matches!(*request.method(), http::Method::GET | http::Method::HEAD) {
        return response
            .status(405)
            .header("Allow", "GET, HEAD")
            .body(Vec::new())
            .expect("有效方法拒绝响应");
    }
    if request.method() == http::Method::HEAD {
        return response
            .status(200)
            .header("Content-Length", size)
            .body(Vec::new())
            .expect("有效资产响应");
    }
    let mut status = 200;
    let mut range = (0usize, size);
    if !request.headers().contains_key("If-Range")
        && let Some(header) = request.headers().get("Range")
    {
        let Some((start, end)) = header
            .to_str()
            .ok()
            .and_then(|header| byte_range(header, size))
        else {
            return response
                .status(416)
                .header("Content-Range", format!("bytes */{size}"))
                .header("Content-Length", 0)
                .body(Vec::new())
                .expect("有效范围拒绝响应");
        };
        status = 206;
        range = (start, end);
        response = response.header("Content-Range", format!("bytes {start}-{}/{size}", end - 1));
    }
    let length = range.1.saturating_sub(range.0);
    let read_slice = || -> std::io::Result<Vec<u8>> {
        let mut file = std::fs::File::open(path)?;
        if range.0 > 0 {
            file.seek(SeekFrom::Start(range.0 as u64))?;
        }
        let mut bytes = Vec::with_capacity(length.min(4 * 1024 * 1024));
        file.take(length as u64).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let Ok(bytes) = read_slice() else {
        return http::Response::builder()
            .status(500)
            .header("Cache-Control", "no-store")
            .body(Vec::new())
            .expect("有效错误响应");
    };
    response
        .status(status)
        .header("Content-Length", bytes.len())
        .body(bytes)
        .expect("有效资产响应")
}

pub fn response(
    context: tauri::UriSchemeContext<'_, tauri::Wry>,
    request: http::Request<Vec<u8>>,
) -> http::Response<Vec<u8>> {
    if let Some((plugin, token)) = request
        .uri()
        .path()
        .trim_start_matches('/')
        .split_once("/__assets/")
    {
        let read = || {
            let app = context.app_handle();
            let session = app
                .state::<AppState>()
                .plugins
                .sessions
                .lock()
                .ok()?
                .entries
                .values()
                .find(|session| {
                    session.plugin_id == plugin
                        && session.webview.as_deref() == Some(context.webview_label())
                })
                .cloned()?;
            if !super::installed(app, plugin).ok()?.enabled {
                return None;
            }
            super::assets::url_file(app, &session, token).ok()
        };
        return match read() {
            Some((info, path)) => {
                asset_file_response(&request, &info.mime_type, info.byte_size as usize, &path)
            }
            None => http::Response::builder()
                .status(403)
                .header("Cache-Control", "no-store")
                .body(Vec::new())
                .expect("有效拒绝响应"),
        };
    }
    let read = || -> Option<(Vec<u8>, &'static str)> {
        let url = tauri::Url::parse(&request.uri().to_string()).ok()?;
        let (plugin_id, relative) = url.path().trim_start_matches('/').split_once('/')?;
        let app = context.app_handle();
        let state = app.state::<AppState>();
        let label = context.webview_label();
        let is_host = matches!(label, "main" | "settings") || label.starts_with("plugin-shell-");
        if !is_host {
            let sessions = state.plugins.sessions.lock().ok()?;
            if !sessions.entries.values().any(|session| {
                session.plugin_id == plugin_id && session.webview.as_deref() == Some(label)
            }) {
                return None;
            }
        }
        let plugins = state.plugins.installed.lock().ok()?;
        let plugin = plugins.get(plugin_id)?;
        if !plugin.enabled {
            return None;
        }
        let path = manifest::resolve(&plugin.package.root, relative).ok()?;
        let mime = match path.extension()?.to_str()? {
            "html" => "text/html; charset=utf-8",
            "js" | "mjs" => "text/javascript; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "svg" => "image/svg+xml",
            "woff2" => "font/woff2",
            "json" => "application/json",
            _ => return None,
        };
        if is_host && !mime.starts_with("image/") {
            return None;
        }
        Some((std::fs::read(path).ok()?, mime))
    };
    let (status, bytes, mime) = match read() {
        Some((bytes, mime)) => (200, bytes, mime),
        None => (403, Vec::new(), "text/plain"),
    };
    plugin_page_response(status, mime, bytes)
}

const PLUGIN_PAGE_CSP: &str = "default-src 'none'; script-src 'self' sol-plugin:; style-src 'self' sol-plugin: 'unsafe-inline'; img-src 'self' sol-plugin: data: blob:; media-src 'self' sol-plugin: blob:; font-src 'self' sol-plugin: data:; connect-src 'self' sol-plugin: ipc: http://ipc.localhost; frame-src 'none'; worker-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

fn plugin_page_response(status: u16, mime: &str, bytes: Vec<u8>) -> http::Response<Vec<u8>> {
    // WKWebView 下自定义协议 sol-plugin:// 需要显式放行协议源与 CORS，
    // 否则 Vite 构建的 <script type="module" crossorigin> 与样式表会被拦截。
    http::Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("X-Content-Type-Options", "nosniff")
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-store")
        .header("Content-Security-Policy", PLUGIN_PAGE_CSP)
        .body(bytes)
        .expect("有效协议响应")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges_return_exact_bytes_and_preserve_resource_headers() {
        for (range, expected, content_range) in [
            ("bytes=0-2", vec![0, 1, 2], "bytes 0-2/8"),
            ("bytes=5-", vec![5, 6, 7], "bytes 5-7/8"),
            ("bytes=-2", vec![6, 7], "bytes 6-7/8"),
            ("bytes=-99", vec![0, 1, 2, 3, 4, 5, 6, 7], "bytes 0-7/8"),
            ("bytes=6-18446744073709551615", vec![6, 7], "bytes 6-7/8"),
        ] {
            let request = http::Request::builder()
                .header("Range", range)
                .body(Vec::new())
                .unwrap();
            let response = asset_response(&request, "video/mp4", (0..8).collect());
            assert_eq!(response.status(), 206);
            assert_eq!(response.body(), &expected);
            assert_eq!(response.headers()["Content-Range"], content_range);
            assert_eq!(
                response.headers()["Content-Length"],
                expected.len().to_string()
            );
            assert_eq!(response.headers()["Accept-Ranges"], "bytes");
            assert_eq!(response.headers()["Content-Type"], "video/mp4");
            assert_eq!(response.headers()["Cache-Control"], "no-store");
        }
        for range in [
            "bytes=8-",
            "bytes=5-3",
            "bytes=-0",
            "bytes=0-1,3-4",
            "bytes=+1-2",
            "bytes=18446744073709551616-",
            "items=0-2",
        ] {
            let request = http::Request::builder()
                .header("Range", range)
                .body(Vec::new())
                .unwrap();
            let response = asset_response(&request, "video/mp4", (0..8).collect());
            assert_eq!(response.status(), 416, "{range}");
            assert!(response.body().is_empty());
            assert_eq!(response.headers()["Content-Range"], "bytes */8");
        }
        assert!(byte_range("bytes=0-", 0).is_none());
    }
    #[test]
    fn head_and_unknown_if_range_return_full_metadata_without_partial_claims() {
        let head = http::Request::builder()
            .method("HEAD")
            .header("Range", "bytes=1-2")
            .body(Vec::new())
            .unwrap();
        let response = asset_response(&head, "video/mp4", vec![1, 2, 3]);
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["Content-Length"], "3");
        assert!(response.body().is_empty());
        let conditional = http::Request::builder()
            .header("Range", "bytes=1-2")
            .header("If-Range", "\"unknown\"")
            .body(Vec::new())
            .unwrap();
        let response = asset_response(&conditional, "video/mp4", vec![1, 2, 3]);
        assert_eq!(response.status(), 200);
        assert_eq!(response.body(), &[1, 2, 3]);
        let post = http::Request::builder()
            .method("POST")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            asset_response(&post, "video/mp4", vec![1, 2, 3]).status(),
            405
        );
    }

    #[test]
    fn plugin_page_response_allows_custom_scheme_modules_and_cors() {
        let response =
            plugin_page_response(200, "text/html; charset=utf-8", b"<html></html>".to_vec());
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["Access-Control-Allow-Origin"], "*");
        let csp = response.headers()["Content-Security-Policy"]
            .to_str()
            .unwrap();
        assert!(csp.contains("script-src 'self' sol-plugin:"));
        assert!(csp.contains("style-src 'self' sol-plugin: 'unsafe-inline'"));
        assert!(csp.contains("connect-src 'self' sol-plugin: ipc: http://ipc.localhost"));
    }
}

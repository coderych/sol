use super::manifest;
use crate::state::AppState;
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

pub fn response(
    context: tauri::UriSchemeContext<'_, tauri::Wry>,
    request: http::Request<Vec<u8>>,
) -> http::Response<Vec<u8>> {
    if let Some((owner, id)) = request
        .uri()
        .path()
        .trim_start_matches('/')
        .split_once("/__record/")
    {
        if let Some(id) = id.strip_suffix("/result") {
            return match super::record::control::result(
                context.app_handle(),
                context.webview_label(),
                owner,
                id,
            ) {
                Some((info, bytes)) => asset_response(&request, &info.mime_type, bytes),
                None => http::Response::builder()
                    .status(403)
                    .header("Cache-Control", "no-store")
                    .body(Vec::new())
                    .expect("有效录制拒绝响应"),
            };
        }
        let bytes =
            super::record::control::page(context.app_handle(), context.webview_label(), owner, id);
        return http::Response::builder().status(if bytes.is_some(){200}else{403})
            .header("Content-Type","text/html; charset=utf-8").header("Cache-Control","no-store")
            .header("Content-Security-Policy","default-src 'none'; img-src 'self'; media-src 'self'; style-src 'unsafe-inline'; connect-src ipc: http://ipc.localhost; frame-src 'none'; base-uri 'none'; form-action 'none'")
            .body(bytes.unwrap_or_default()).expect("有效录制控制响应");
    }
    if let Some((plugin, id)) = request
        .uri()
        .path()
        .trim_start_matches('/')
        .split_once("/__scroll/")
    {
        let bytes =
            super::scroll::control::page(context.app_handle(), context.webview_label(), plugin, id);
        return http::Response::builder().status(if bytes.is_some(){200}else{403})
            .header("Content-Type","text/html; charset=utf-8").header("Cache-Control","no-store")
            .header("Content-Security-Policy","default-src 'none'; style-src 'unsafe-inline'; connect-src ipc: http://ipc.localhost; frame-src 'none'; base-uri 'none'; form-action 'none'")
            .body(bytes.unwrap_or_default()).expect("有效长图控制响应");
    }
    if let Some((plugin, id)) = request
        .uri()
        .path()
        .trim_start_matches('/')
        .split_once("/__pin/")
    {
        let bytes =
            super::image_pin::page(context.app_handle(), context.webview_label(), plugin, id);
        return http::Response::builder().status(if bytes.is_some(){200}else{403})
            .header("Content-Type","text/html; charset=utf-8").header("Cache-Control","no-store")
            .header("Content-Security-Policy","default-src 'none'; img-src 'self'; style-src 'unsafe-inline'; connect-src 'self' ipc: http://ipc.localhost; frame-src 'none'; base-uri 'none'; form-action 'none'")
            .body(bytes.unwrap_or_default()).expect("有效宿主图片响应");
    }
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
            super::assets::url_content(app, &session, token).ok()
        };
        return match read() {
            Some((info, bytes)) => asset_response(&request, &info.mime_type, bytes),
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
    http::Response::builder().status(status).header("Content-Type",mime).header("X-Content-Type-Options","nosniff").header("Cache-Control","no-store").header("Content-Security-Policy","default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self'; font-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost; frame-src 'none'; worker-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'").body(bytes).expect("有效协议响应")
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
}

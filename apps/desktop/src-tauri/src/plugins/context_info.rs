use super::{bridge, sessions::Session};
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use serde::Serialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowTarget {
    pub id: u64,
    pub title: String,
    pub app_name: String,
    pub app_path: String,
    pub pid: u32,
    pub bounds: Rect,
}

pub fn current_active_window() -> Option<WindowTarget> {
    native::active_window()
}

pub async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    match request.method.as_str() {
        "system.getPath" => {
            let name = bridge::string(&request.params, "name")?;
            let path = resolve_path(app, name)?;
            Ok(json!(path.to_string_lossy()))
        }
        "system.beep" => {
            native::beep();
            Ok(Value::Null)
        }
        "system.getActiveWindow" => {
            let result = tauri::async_runtime::spawn_blocking(native::active_window)
                .await
                .map_err(|_| HostError::new("IO_ERROR", "读取活动窗口失败"))?;
            Ok(json!(result))
        }
        "system.getCurrentFolderPath" => {
            let app_clone = app.clone();
            let Some(path) = tauri::async_runtime::spawn_blocking(move || {
                native::current_folder_path(&app_clone)
            })
            .await
            .map_err(|_| HostError::new("IO_ERROR", "读取当前目录失败"))?
            else {
                return Ok(Value::Null);
            };
            let state = app.state::<AppState>();
            let mut grants = state
                .plugins
                .files
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let token = grants.grant(
                &session.plugin_id,
                &session.id,
                &path,
                true,
                super::files::Access::Read,
            )?;
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .map_or_else(|| path.to_string_lossy().to_string(), ToOwned::to_owned);
            Ok(json!({
                "kind": "folder",
                "pathToken": token,
                "name": name,
                "displayPath": path.to_string_lossy(),
                "availability": "available",
            }))
        }
        "system.getCurrentBrowserUrl" => {
            let url = tauri::async_runtime::spawn_blocking(native::current_browser_url)
                .await
                .map_err(|_| HostError::new("IO_ERROR", "读取浏览器地址失败"))?;
            Ok(json!(url))
        }
        _ => Err(HostError::new("NOT_FOUND", "未知系统上下文接口")),
    }
}

fn resolve_path(app: &AppHandle, name: &str) -> HostResult<PathBuf> {
    let resolver = app.path();
    let result = match name {
        "home" => resolver.home_dir(),
        "desktop" => resolver.desktop_dir(),
        "documents" => resolver.document_dir(),
        "downloads" => resolver.download_dir(),
        "music" => resolver.audio_dir(),
        "pictures" => resolver.picture_dir(),
        "videos" => resolver.video_dir(),
        "temp" => resolver.temp_dir(),
        "appData" => resolver.app_data_dir(),
        _ => {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                format!("未知路径类型: {name}"),
            ));
        }
    };
    result.map_err(|_| HostError::new("IO_ERROR", "无法解析系统目录"))
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{CloseHandle, MAX_PATH, RECT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId,
    };

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBeep(utype: u32) -> i32;
    }

    pub fn beep() {
        unsafe {
            MessageBeep(0xFFFFFFFF);
        }
    }

    pub fn active_window() -> Option<WindowTarget> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return None;
            }
            let len = GetWindowTextLengthW(hwnd);
            let mut title_buf = vec![0u16; (len.max(0) as usize) + 1];
            let copied = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
            let title = String::from_utf16_lossy(&title_buf[..copied.max(0) as usize]);

            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            GetWindowRect(hwnd, &mut rect);

            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let app_path = if pid != 0 {
                process_image_path(pid).unwrap_or_default()
            } else {
                String::new()
            };
            let app_name = Path::new(&app_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();

            Some(WindowTarget {
                id: hwnd as usize as u64,
                title,
                app_name,
                app_path,
                pid,
                bounds: Rect {
                    x: rect.left as f64,
                    y: rect.top as f64,
                    width: (rect.right - rect.left).max(0) as f64,
                    height: (rect.bottom - rect.top).max(0) as f64,
                },
            })
        }
    }

    unsafe fn process_image_path(pid: u32) -> Option<String> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let mut buf = vec![0u16; MAX_PATH as usize * 2];
        let mut size = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) };
        unsafe {
            CloseHandle(handle);
        }
        if ok != 0 {
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        } else {
            None
        }
    }

    pub fn current_folder_path(app: &AppHandle) -> Option<PathBuf> {
        let win = active_window()?;
        if !win.app_name.eq_ignore_ascii_case("explorer") {
            return None;
        }
        let title = win.title.trim();
        let candidate = PathBuf::from(title);
        if candidate.is_absolute() && candidate.is_dir() {
            return Some(candidate);
        }
        let base = title
            .split(" - ")
            .next()
            .unwrap_or(title)
            .trim()
            .to_ascii_lowercase();
        let resolver = app.path();
        let mapped = match base.as_str() {
            "desktop" | "桌面" => resolver.desktop_dir().ok(),
            "documents" | "文档" => resolver.document_dir().ok(),
            "downloads" | "下载" => resolver.download_dir().ok(),
            "pictures" | "图片" => resolver.picture_dir().ok(),
            "music" | "音乐" => resolver.audio_dir().ok(),
            "videos" | "视频" => resolver.video_dir().ok(),
            _ => None,
        };
        mapped.filter(|path| path.is_dir())
    }

    pub fn current_browser_url() -> Option<String> {
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        };
        use windows::Win32::System::Variant::VARIANT;
        use windows::Win32::UI::Accessibility::{
            CUIAutomation, IUIAutomation, IUIAutomationValuePattern, TreeScope_Descendants,
            UIA_ControlTypePropertyId, UIA_EditControlTypeId, UIA_ValuePatternId,
        };

        let win = active_window()?;
        let name = win.app_name.to_ascii_lowercase();
        if !matches!(
            name.as_str(),
            "chrome" | "msedge" | "firefox" | "brave" | "opera" | "vivaldi" | "arc" | "chromium"
        ) {
            return None;
        }
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            let should_uninit = hr.is_ok();
            let result = (|| -> Option<String> {
                let automation: IUIAutomation =
                    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
                let hwnd = windows::Win32::Foundation::HWND(win.id as usize as *mut _);
                let root = automation.ElementFromHandle(hwnd).ok()?;
                let cond = automation
                    .CreatePropertyCondition(
                        UIA_ControlTypePropertyId,
                        &VARIANT::from(UIA_EditControlTypeId.0),
                    )
                    .ok()?;
                let found = root.FindAll(TreeScope_Descendants, &cond).ok()?;
                let count = found.Length().ok()?;
                for idx in 0..count.min(32) {
                    let Ok(elem) = found.GetElement(idx) else {
                        continue;
                    };
                    let Ok(pattern) =
                        elem.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    else {
                        continue;
                    };
                    let Ok(raw) = pattern.CurrentValue() else {
                        continue;
                    };
                    let text = raw.to_string();
                    let trimmed = text.trim();
                    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                        return Some(trimmed.to_string());
                    }
                    if !trimmed.is_empty()
                        && !trimmed.contains(' ')
                        && trimmed.contains('.')
                        && !trimmed.contains('\\')
                    {
                        return Some(format!("https://{trimmed}"));
                    }
                }
                None
            })();
            if should_uninit {
                CoUninitialize();
            }
            result
        }
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use std::process::Command;

    fn run_osascript(script: &str) -> Option<String> {
        let output = Command::new("/usr/bin/osascript")
            .args(["-e", script])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    pub fn beep() {
        let _ = Command::new("/usr/bin/osascript")
            .args(["-e", "beep"])
            .spawn();
    }

    pub fn active_window() -> Option<WindowTarget> {
        let script = r#"
tell application "System Events"
    set fp to first application process whose frontmost is true
    set pname to name of fp
    set pidVal to unix id of fp
    set ppath to POSIX path of (application file of fp as alias)
    set wtitle to ""
    set wx to 0
    set wy to 0
    set ww to 0
    set wh to 0
    try
        set fw to front window of fp
        set wtitle to name of fw
        set pos to position of fw
        set sz to size of fw
        set wx to item 1 of pos
        set wy to item 2 of pos
        set ww to item 1 of sz
        set wh to item 2 of sz
    end try
    return (pidVal as text) & linefeed & pname & linefeed & ppath & linefeed & wtitle & linefeed & (wx as text) & "," & (wy as text) & "," & (ww as text) & "," & (wh as text)
end tell"#;
        let out = run_osascript(script)?;
        let mut lines = out.lines();
        let pid: u32 = lines.next()?.trim().parse().ok()?;
        let app_name = lines.next()?.trim().to_string();
        let app_path = lines.next()?.trim().to_string();
        let title = lines.next().unwrap_or("").trim().to_string();
        let coords: Vec<f64> = lines
            .next()
            .unwrap_or("0,0,0,0")
            .split(',')
            .filter_map(|v| v.trim().parse::<f64>().ok())
            .collect();
        let (x, y, width, height) = if coords.len() == 4 {
            (coords[0], coords[1], coords[2].max(0.0), coords[3].max(0.0))
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        Some(WindowTarget {
            id: u64::from(pid),
            title,
            app_name,
            app_path,
            pid,
            bounds: Rect {
                x,
                y,
                width,
                height,
            },
        })
    }

    pub fn current_folder_path(_app: &AppHandle) -> Option<PathBuf> {
        let out = run_osascript(
            r#"tell application "Finder" to if (count of Finder windows) > 0 then return POSIX path of (target of front Finder window as alias)"#,
        )?;
        let path = PathBuf::from(out);
        path.is_dir().then_some(path)
    }

    pub fn current_browser_url() -> Option<String> {
        let win = active_window()?;
        let script = match win.app_name.as_str() {
            "Safari" => r#"tell application "Safari" to return URL of current tab of front window"#,
            "Google Chrome" => {
                r#"tell application "Google Chrome" to return URL of active tab of front window"#
            }
            "Microsoft Edge" => {
                r#"tell application "Microsoft Edge" to return URL of active tab of front window"#
            }
            "Brave Browser" => {
                r#"tell application "Brave Browser" to return URL of active tab of front window"#
            }
            "Arc" => r#"tell application "Arc" to return URL of active tab of front window"#,
            _ => return None,
        };
        run_osascript(script)
    }
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};

    pub fn beep() {
        if let Ok((conn, _)) = x11rb::connect(None) {
            let _ = conn.bell(0);
            let _ = conn.flush();
        }
    }

    pub fn active_window() -> Option<WindowTarget> {
        let (conn, screen_num) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen_num)?.root;
        let active_atom = conn
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let prop = conn
            .get_property(false, root, active_atom, AtomEnum::WINDOW, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        let win_id = prop.value32()?.next()?;
        if win_id == 0 {
            return None;
        }
        let utf8 = conn
            .intern_atom(false, b"UTF8_STRING")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let net_wm_name = conn
            .intern_atom(false, b"_NET_WM_NAME")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let title = conn
            .get_property(false, win_id, net_wm_name, utf8, 0, 1024)
            .ok()
            .and_then(|c| c.reply().ok())
            .filter(|r| !r.value.is_empty())
            .and_then(|r| String::from_utf8(r.value).ok())
            .or_else(|| {
                conn.get_property(false, win_id, AtomEnum::WM_NAME, AtomEnum::STRING, 0, 1024)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|r| String::from_utf8_lossy(&r.value).into_owned())
            })
            .unwrap_or_default();

        let pid_atom = conn
            .intern_atom(false, b"_NET_WM_PID")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let pid = conn
            .get_property(false, win_id, pid_atom, AtomEnum::CARDINAL, 0, 1)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32()?.next())
            .unwrap_or(0);
        let app_path = if pid != 0 {
            std::fs::read_link(format!("/proc/{pid}/exe"))
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let app_name = std::path::Path::new(&app_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();

        let geom = conn.get_geometry(win_id).ok()?.reply().ok()?;
        let pos = conn
            .translate_coordinates(win_id, root, 0, 0)
            .ok()?
            .reply()
            .ok()?;

        Some(WindowTarget {
            id: u64::from(win_id),
            title,
            app_name,
            app_path,
            pid,
            bounds: Rect {
                x: f64::from(pos.dst_x),
                y: f64::from(pos.dst_y),
                width: f64::from(geom.width),
                height: f64::from(geom.height),
            },
        })
    }

    pub fn current_folder_path(_app: &AppHandle) -> Option<PathBuf> {
        let win = active_window()?;
        let lower = win.app_name.to_ascii_lowercase();
        if !matches!(
            lower.as_str(),
            "nautilus" | "dolphin" | "thunar" | "nemo" | "pcmanfm" | "caja"
        ) {
            return None;
        }
        let candidate = PathBuf::from(win.title.trim());
        if candidate.is_absolute() && candidate.is_dir() {
            return Some(candidate);
        }
        None
    }

    pub fn current_browser_url() -> Option<String> {
        None
    }
}

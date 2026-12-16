use super::{bridge, sessions::Session};
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use serde::Deserialize;
use serde_json::Value;
use tauri::{AppHandle, Manager};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Point {
    x: f64,
    y: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TypeTextParams {
    text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PressKeyParams {
    key: String,
    #[serde(default)]
    modifiers: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MoveMouseParams {
    point: Point,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ClickMouseParams {
    point: Option<Point>,
    #[serde(default = "default_button")]
    button: String,
    #[serde(default)]
    double_click: bool,
}

fn default_button() -> String {
    "left".into()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartDragParams {
    path_tokens: Vec<String>,
}

pub async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    match request.method.as_str() {
        "input.typeText" => {
            let p: TypeTextParams = serde_json::from_value(request.params.clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "typeText 参数无效"))?;
            if p.text.len() > 16384 {
                return Err(HostError::new("INVALID_ARGUMENT", "文本过长"));
            }
            if session.presentation == "embedded"
                && let Some(main) = app.get_window("main")
            {
                let _ = main.hide();
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            }
            native::type_text(&p.text)?;
            Ok(Value::Null)
        }
        "input.pressKey" => {
            let p: PressKeyParams = serde_json::from_value(request.params.clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "pressKey 参数无效"))?;
            native::press_key(&p.key, &p.modifiers)?;
            Ok(Value::Null)
        }
        "input.moveMouse" => {
            let p: MoveMouseParams = serde_json::from_value(request.params.clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "moveMouse 参数无效"))?;
            native::move_mouse(p.point.x, p.point.y)?;
            Ok(Value::Null)
        }
        "input.clickMouse" => {
            let p: ClickMouseParams = serde_json::from_value(request.params.clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "clickMouse 参数无效"))?;
            if let Some(pt) = p.point {
                native::move_mouse(pt.x, pt.y)?;
            }
            native::click_mouse(&p.button, p.double_click)?;
            Ok(Value::Null)
        }
        "input.startDrag" => {
            let p: StartDragParams = serde_json::from_value(request.params.clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "startDrag 参数无效"))?;
            if p.path_tokens.is_empty() || p.path_tokens.len() > 64 {
                return Err(HostError::new("INVALID_ARGUMENT", "pathTokens 数量无效"));
            }
            let paths = {
                let state = app.state::<AppState>();
                let grants = state
                    .plugins
                    .files
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let mut paths = Vec::with_capacity(p.path_tokens.len());
                for token in &p.path_tokens {
                    let grant = grants.selected(&session.plugin_id, &session.id, token)?;
                    paths.push(grant);
                }
                paths
            };
            native::start_drag(app, &session.window, &paths).await?;
            Ok(Value::Null)
        }
        _ => Err(HostError::new("NOT_FOUND", "未知输入模拟接口")),
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;

    fn vk_from_name(key: &str) -> HostResult<u16> {
        let upper = key.trim().to_ascii_uppercase();
        let vk = match upper.as_str() {
            "ENTER" | "RETURN" => VK_RETURN,
            "TAB" => VK_TAB,
            "SPACE" | " " => VK_SPACE,
            "BACKSPACE" => VK_BACK,
            "ESCAPE" | "ESC" => VK_ESCAPE,
            "DELETE" | "DEL" => VK_DELETE,
            "INSERT" => VK_INSERT,
            "HOME" => VK_HOME,
            "END" => VK_END,
            "PAGEUP" => VK_PRIOR,
            "PAGEDOWN" => VK_NEXT,
            "UP" | "ARROWUP" => VK_UP,
            "DOWN" | "ARROWDOWN" => VK_DOWN,
            "LEFT" | "ARROWLEFT" => VK_LEFT,
            "RIGHT" | "ARROWRIGHT" => VK_RIGHT,
            "F1" => VK_F1,
            "F2" => VK_F2,
            "F3" => VK_F3,
            "F4" => VK_F4,
            "F5" => VK_F5,
            "F6" => VK_F6,
            "F7" => VK_F7,
            "F8" => VK_F8,
            "F9" => VK_F9,
            "F10" => VK_F10,
            "F11" => VK_F11,
            "F12" => VK_F12,
            s if s.len() == 1 => {
                let b = s.as_bytes()[0];
                if b.is_ascii_alphanumeric() {
                    b as u16
                } else {
                    return Err(HostError::new(
                        "INVALID_ARGUMENT",
                        format!("不支持的按键: {key}"),
                    ));
                }
            }
            _ => {
                return Err(HostError::new(
                    "INVALID_ARGUMENT",
                    format!("不支持的按键: {key}"),
                ));
            }
        };
        Ok(vk)
    }

    fn modifier_vk(name: &str) -> HostResult<u16> {
        match name.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Ok(VK_CONTROL),
            "alt" | "option" => Ok(VK_MENU),
            "shift" => Ok(VK_SHIFT),
            "meta" | "win" | "cmd" | "command" => Ok(VK_LWIN),
            _ => Err(HostError::new(
                "INVALID_ARGUMENT",
                format!("不支持的修饰键: {name}"),
            )),
        }
    }

    fn key_input(vk: u16, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    pub fn type_text(text: &str) -> HostResult<()> {
        let mut inputs = Vec::new();
        for unit in text.encode_utf16() {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: 0,
                        wScan: unit,
                        dwFlags: KEYEVENTF_UNICODE,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: 0,
                        wScan: unit,
                        dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        if inputs.is_empty() {
            return Ok(());
        }
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent == 0 {
            return Err(HostError::new(
                "OS_PERMISSION_DENIED",
                "系统拒绝文本输入模拟",
            ));
        }
        Ok(())
    }

    pub fn press_key(key: &str, modifiers: &[String]) -> HostResult<()> {
        let vk = vk_from_name(key)?;
        let mods: Vec<u16> = modifiers
            .iter()
            .map(|m| modifier_vk(m))
            .collect::<HostResult<_>>()?;
        let mut inputs = Vec::with_capacity(mods.len() * 2 + 2);
        for &m in &mods {
            inputs.push(key_input(m, false));
        }
        inputs.push(key_input(vk, false));
        inputs.push(key_input(vk, true));
        for &m in mods.iter().rev() {
            inputs.push(key_input(m, true));
        }
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent == 0 {
            return Err(HostError::new("OS_PERMISSION_DENIED", "系统拒绝按键模拟"));
        }
        Ok(())
    }

    pub fn move_mouse(x: f64, y: f64) -> HostResult<()> {
        if !x.is_finite()
            || !y.is_finite()
            || x < f64::from(i32::MIN)
            || x > f64::from(i32::MAX)
            || y < f64::from(i32::MIN)
            || y > f64::from(i32::MAX)
        {
            return Err(HostError::new("INVALID_ARGUMENT", "鼠标坐标无效"));
        }
        let ok = unsafe { SetCursorPos(x.round() as i32, y.round() as i32) };
        if ok == 0 {
            return Err(HostError::new("OS_PERMISSION_DENIED", "无法移动鼠标位置"));
        }
        Ok(())
    }

    pub fn click_mouse(button: &str, double_click: bool) -> HostResult<()> {
        let (down, up) = match button {
            "left" => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            _ => return Err(HostError::new("INVALID_ARGUMENT", "不支持的鼠标按键")),
        };
        let count = if double_click { 2 } else { 1 };
        let mut inputs = Vec::with_capacity(count * 2);
        for _ in 0..count {
            inputs.push(INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: 0,
                        dwFlags: down,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
            inputs.push(INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: 0,
                        dwFlags: up,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent == 0 {
            return Err(HostError::new(
                "OS_PERMISSION_DENIED",
                "系统拒绝鼠标点击模拟",
            ));
        }
        Ok(())
    }

    pub async fn start_drag(
        app: &AppHandle,
        _window: &str,
        paths: &[std::path::PathBuf],
    ) -> HostResult<()> {
        let mut wide_paths: Vec<Vec<u16>> = Vec::with_capacity(paths.len());
        for path in paths {
            let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            if !resolved.exists() {
                return Err(HostError::new(
                    "NOT_FOUND",
                    format!("待拖拽文件不存在：{}", path.display()),
                ));
            }
            // canonicalize 在 Windows 上会带 \\?\ 或 \\?\UNC\ 前缀，SHParseDisplayName 需普通 Win32 路径。
            let text = resolved.to_string_lossy();
            let trimmed = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
                format!(r"\\{rest}")
            } else if let Some(rest) = text.strip_prefix(r"\\?\") {
                rest.to_string()
            } else {
                text.into_owned()
            };
            let wide: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
            wide_paths.push(wide);
        }

        let (tx, rx) = tokio::sync::oneshot::channel::<HostResult<()>>();
        app.run_on_main_thread(move || {
            let res = run_ole_file_drag(&wide_paths);
            let _ = tx.send(res);
        })
        .map_err(|e| HostError::new("OS_ERROR", format!("无法在主线程发起拖拽：{e}")))?;

        rx.await
            .map_err(|_| HostError::new("OS_ERROR", "文件拖拽结果通道已关闭"))?
    }

    #[windows_core::implement(windows::Win32::System::Ole::IDropSource)]
    struct FileDropSource;

    impl windows::Win32::System::Ole::IDropSource_Impl for FileDropSource_Impl {
        fn QueryContinueDrag(
            &self,
            fescapepressed: windows::Win32::Foundation::BOOL,
            grfkeystate: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        ) -> windows::core::HRESULT {
            use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, S_OK};
            use windows::Win32::System::SystemServices::MK_LBUTTON;

            if fescapepressed.as_bool() {
                return DRAGDROP_S_CANCEL;
            }
            if (grfkeystate & MK_LBUTTON).0 == 0 {
                return DRAGDROP_S_DROP;
            }
            S_OK
        }

        fn GiveFeedback(
            &self,
            _dweffect: windows::Win32::System::Ole::DROPEFFECT,
        ) -> windows::core::HRESULT {
            windows::Win32::Foundation::DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    struct OleInitGuard(bool);

    impl Drop for OleInitGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    windows::Win32::System::Ole::OleUninitialize();
                }
            }
        }
    }

    struct PidlList(Vec<*mut windows::Win32::UI::Shell::Common::ITEMIDLIST>);

    impl Drop for PidlList {
        fn drop(&mut self) {
            for pidl in self.0.drain(..) {
                if !pidl.is_null() {
                    unsafe {
                        windows::Win32::System::Com::CoTaskMemFree(Some(pidl as *const _));
                    }
                }
            }
        }
    }

    fn run_ole_file_drag(wide_paths: &[Vec<u16>]) -> HostResult<()> {
        use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP};
        use windows::Win32::System::Com::IDataObject;
        use windows::Win32::System::Ole::{
            DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DoDragDrop, IDropSource, OleInitialize,
        };
        use windows::Win32::UI::Shell::{
            BHID_DataObject, SHCreateShellItemArrayFromIDLists, SHParseDisplayName,
        };
        use windows::core::PCWSTR;

        let ole_status = unsafe { OleInitialize(None) };
        let _ole_guard = OleInitGuard(ole_status.is_ok());

        let mut pidls = PidlList(Vec::with_capacity(wide_paths.len()));
        for wide in wide_paths {
            let mut pidl = std::ptr::null_mut();
            unsafe { SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None) }
                .map_err(|e| HostError::new("OS_ERROR", format!("解析文件路径 PIDL 失败：{e}")))?;
            pidls.0.push(pidl);
        }

        let const_pidls: Vec<*const windows::Win32::UI::Shell::Common::ITEMIDLIST> =
            pidls.0.iter().map(|&p| p as *const _).collect();
        let shell_items = unsafe { SHCreateShellItemArrayFromIDLists(&const_pidls) }
            .map_err(|e| HostError::new("OS_ERROR", format!("构建 Shell 文件集合失败：{e}")))?;
        drop(pidls);

        let data_object: IDataObject = unsafe { shell_items.BindToHandler(None, &BHID_DataObject) }
            .map_err(|e| HostError::new("OS_ERROR", format!("获取 IDataObject 失败：{e}")))?;

        let drop_source: IDropSource = FileDropSource.into();
        let mut effect = DROPEFFECT(0);
        let hr = unsafe {
            DoDragDrop(
                &data_object,
                &drop_source,
                DROPEFFECT_COPY | DROPEFFECT_LINK,
                &mut effect,
            )
        };
        if hr == DRAGDROP_S_DROP || hr == DRAGDROP_S_CANCEL || hr.is_ok() {
            Ok(())
        } else {
            Err(HostError::new(
                "OS_ERROR",
                format!("系统文件拖拽失败：{hr:?}"),
            ))
        }
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use objc2_core_foundation::CGPoint;
    use objc2_core_graphics::{
        CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID,
        CGEventTapLocation, CGEventType, CGMouseButton, CGPreflightPostEventAccess,
    };

    fn ensure_access() -> HostResult<()> {
        if !CGPreflightPostEventAccess() {
            return Err(HostError::new(
                "OS_PERMISSION_DENIED",
                "输入模拟需要 macOS「辅助功能」系统权限",
            ));
        }
        Ok(())
    }

    fn keycode_from_name(key: &str) -> HostResult<u16> {
        let upper = key.trim().to_ascii_uppercase();
        let code = match upper.as_str() {
            "A" => 0,
            "S" => 1,
            "D" => 2,
            "F" => 3,
            "H" => 4,
            "G" => 5,
            "Z" => 6,
            "X" => 7,
            "C" => 8,
            "V" => 9,
            "B" => 11,
            "Q" => 12,
            "W" => 13,
            "E" => 14,
            "R" => 15,
            "Y" => 16,
            "T" => 17,
            "1" => 18,
            "2" => 19,
            "3" => 20,
            "4" => 21,
            "6" => 22,
            "5" => 23,
            "9" => 25,
            "7" => 26,
            "8" => 28,
            "0" => 29,
            "O" => 31,
            "U" => 32,
            "I" => 34,
            "P" => 35,
            "ENTER" | "RETURN" => 36,
            "L" => 37,
            "J" => 38,
            "K" => 40,
            "N" => 45,
            "M" => 46,
            "TAB" => 48,
            "SPACE" | " " => 49,
            "BACKSPACE" => 51,
            "ESCAPE" | "ESC" => 53,
            "F5" => 96,
            "F6" => 97,
            "F7" => 98,
            "F3" => 99,
            "F8" => 100,
            "F9" => 101,
            "F11" => 103,
            "F10" => 109,
            "F12" => 111,
            "INSERT" => 114,
            "HOME" => 115,
            "PAGEUP" => 116,
            "DELETE" | "DEL" => 117,
            "F4" => 118,
            "END" => 119,
            "F2" => 120,
            "PAGEDOWN" => 121,
            "F1" => 122,
            "LEFT" | "ARROWLEFT" => 123,
            "RIGHT" | "ARROWRIGHT" => 124,
            "DOWN" | "ARROWDOWN" => 125,
            "UP" | "ARROWUP" => 126,
            _ => {
                return Err(HostError::new(
                    "INVALID_ARGUMENT",
                    format!("不支持的按键: {key}"),
                ));
            }
        };
        Ok(code)
    }

    fn modifier_flag(name: &str) -> HostResult<CGEventFlags> {
        match name.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Ok(CGEventFlags::MaskControl),
            "alt" | "option" => Ok(CGEventFlags::MaskAlternate),
            "shift" => Ok(CGEventFlags::MaskShift),
            "meta" | "win" | "cmd" | "command" => Ok(CGEventFlags::MaskCommand),
            _ => Err(HostError::new(
                "INVALID_ARGUMENT",
                format!("不支持的修饰键: {name}"),
            )),
        }
    }

    pub fn type_text(text: &str) -> HostResult<()> {
        ensure_access()?;
        if text.is_empty() {
            return Ok(());
        }
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            .ok_or_else(|| HostError::new("OS_ERROR", "无法创建 macOS 输入事件源"))?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        // macOS CGEventKeyboardSetUnicodeString 单次上限为 20 个 UTF-16 码元；避免在代理对中间切分。
        let mut idx = 0;
        while idx < utf16.len() {
            let mut end = (idx + 20).min(utf16.len());
            if end < utf16.len() && (0xD800..=0xDBFF).contains(&utf16[end - 1]) {
                end -= 1;
            }
            let chunk = &utf16[idx..end];
            idx = end;
            let down = CGEvent::new_keyboard_event(Some(&source), 0, true)
                .ok_or_else(|| HostError::new("OS_ERROR", "无法构造键盘按下事件"))?;
            let up = CGEvent::new_keyboard_event(Some(&source), 0, false)
                .ok_or_else(|| HostError::new("OS_ERROR", "无法构造键盘抬起事件"))?;
            unsafe {
                CGEvent::keyboard_set_unicode_string(Some(&down), chunk.len() as _, chunk.as_ptr());
                CGEvent::keyboard_set_unicode_string(Some(&up), chunk.len() as _, chunk.as_ptr());
            }
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&down));
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&up));
        }
        Ok(())
    }

    pub fn press_key(key: &str, modifiers: &[String]) -> HostResult<()> {
        ensure_access()?;
        let code = keycode_from_name(key)?;
        let mut flags = CGEventFlags::empty();
        for m in modifiers {
            flags |= modifier_flag(m)?;
        }
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            .ok_or_else(|| HostError::new("OS_ERROR", "无法创建 macOS 输入事件源"))?;
        let down = CGEvent::new_keyboard_event(Some(&source), code, true)
            .ok_or_else(|| HostError::new("OS_ERROR", "无法构造按键按下事件"))?;
        let up = CGEvent::new_keyboard_event(Some(&source), code, false)
            .ok_or_else(|| HostError::new("OS_ERROR", "无法构造按键抬起事件"))?;
        if !flags.is_empty() {
            CGEvent::set_flags(Some(&down), flags);
            CGEvent::set_flags(Some(&up), flags);
        }
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&down));
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&up));
        Ok(())
    }

    pub fn move_mouse(x: f64, y: f64) -> HostResult<()> {
        ensure_access()?;
        if !x.is_finite() || !y.is_finite() {
            return Err(HostError::new("INVALID_ARGUMENT", "鼠标坐标无效"));
        }
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            .ok_or_else(|| HostError::new("OS_ERROR", "无法创建 macOS 输入事件源"))?;
        let event = CGEvent::new_mouse_event(
            Some(&source),
            CGEventType::MouseMoved,
            CGPoint::new(x, y),
            CGMouseButton::Left,
        )
        .ok_or_else(|| HostError::new("OS_ERROR", "无法构造鼠标移动事件"))?;
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
        Ok(())
    }

    pub fn click_mouse(button: &str, double_click: bool) -> HostResult<()> {
        ensure_access()?;
        let (down_ty, up_ty, cg_button) = match button {
            "left" => (
                CGEventType::LeftMouseDown,
                CGEventType::LeftMouseUp,
                CGMouseButton::Left,
            ),
            "right" => (
                CGEventType::RightMouseDown,
                CGEventType::RightMouseUp,
                CGMouseButton::Right,
            ),
            "middle" => (
                CGEventType::OtherMouseDown,
                CGEventType::OtherMouseUp,
                CGMouseButton::Center,
            ),
            _ => return Err(HostError::new("INVALID_ARGUMENT", "不支持的鼠标按键")),
        };
        let loc = CGEvent::new(None)
            .map(|ev| CGEvent::location(Some(&ev)))
            .ok_or_else(|| HostError::new("OS_ERROR", "无法读取当前鼠标位置"))?;
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            .ok_or_else(|| HostError::new("OS_ERROR", "无法创建 macOS 输入事件源"))?;
        let count = if double_click { 2 } else { 1 };
        for click_state in 1..=count {
            let down = CGEvent::new_mouse_event(Some(&source), down_ty, loc, cg_button)
                .ok_or_else(|| HostError::new("OS_ERROR", "无法构造鼠标按下事件"))?;
            let up = CGEvent::new_mouse_event(Some(&source), up_ty, loc, cg_button)
                .ok_or_else(|| HostError::new("OS_ERROR", "无法构造鼠标抬起事件"))?;
            CGEvent::set_integer_value_field(
                Some(&down),
                CGEventField::MouseEventClickState,
                click_state,
            );
            CGEvent::set_integer_value_field(
                Some(&up),
                CGEventField::MouseEventClickState,
                click_state,
            );
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&down));
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&up));
        }
        Ok(())
    }

    pub async fn start_drag(
        _app: &AppHandle,
        _window: &str,
        paths: &[std::path::PathBuf],
    ) -> HostResult<()> {
        for path in paths {
            if !path.exists() {
                return Err(HostError::new(
                    "NOT_FOUND",
                    format!("待拖拽文件不存在：{}", path.display()),
                ));
            }
        }
        Err(HostError::new(
            "UNSUPPORTED_FEATURE",
            "macOS 暂不支持通过后台命令发起原生文件拖拽",
        ))
    }
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use crate::platform::x11;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, KEY_PRESS_EVENT,
        KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT, Window,
    };
    use x11rb::protocol::xtest::ConnectionExt as _;

    fn connect_x11() -> HostResult<(x11::NativeConnection, Window)> {
        if std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v.eq_ignore_ascii_case("wayland"))
            || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        {
            return Err(HostError::new(
                "UNSUPPORTED_PLATFORM",
                "Wayland 会话不支持全局输入模拟",
            ));
        }
        let display = std::env::var("DISPLAY")
            .map_err(|_| HostError::new("UNSUPPORTED_PLATFORM", "未检测到 X11 DISPLAY 环境"))?;
        let (conn, screen) = x11::connect(&display)?;
        let root = conn.setup().roots[screen].root;
        Ok((conn, root))
    }

    fn keysym_from_name(key: &str) -> HostResult<u32> {
        let upper = key.trim().to_ascii_uppercase();
        let sym = match upper.as_str() {
            "ENTER" | "RETURN" => 0xff0d,
            "TAB" => 0xff09,
            "SPACE" | " " => 0x0020,
            "BACKSPACE" => 0xff08,
            "ESCAPE" | "ESC" => 0xff1b,
            "DELETE" | "DEL" => 0xffff,
            "INSERT" => 0xff63,
            "HOME" => 0xff50,
            "END" => 0xff57,
            "PAGEUP" => 0xff55,
            "PAGEDOWN" => 0xff56,
            "UP" | "ARROWUP" => 0xff52,
            "DOWN" | "ARROWDOWN" => 0xff54,
            "LEFT" | "ARROWLEFT" => 0xff51,
            "RIGHT" | "ARROWRIGHT" => 0xff53,
            "F1" => 0xffbe,
            "F2" => 0xffbf,
            "F3" => 0xffc0,
            "F4" => 0xffc1,
            "F5" => 0xffc2,
            "F6" => 0xffc3,
            "F7" => 0xffc4,
            "F8" => 0xffc5,
            "F9" => 0xffc6,
            "F10" => 0xffc7,
            "F11" => 0xffc8,
            "F12" => 0xffc9,
            s if s.len() == 1 => {
                let b = s.as_bytes()[0];
                if b.is_ascii_alphabetic() {
                    u32::from(b.to_ascii_lowercase())
                } else if b.is_ascii_digit() {
                    u32::from(b)
                } else {
                    return Err(HostError::new(
                        "INVALID_ARGUMENT",
                        format!("不支持的按键: {key}"),
                    ));
                }
            }
            _ => {
                return Err(HostError::new(
                    "INVALID_ARGUMENT",
                    format!("不支持的按键: {key}"),
                ));
            }
        };
        Ok(sym)
    }

    fn modifier_keysym(name: &str) -> HostResult<u32> {
        match name.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Ok(0xffe3),
            "alt" | "option" => Ok(0xffe9),
            "shift" => Ok(0xffe1),
            "meta" | "win" | "cmd" | "command" => Ok(0xffeb),
            _ => Err(HostError::new(
                "INVALID_ARGUMENT",
                format!("不支持的修饰键: {name}"),
            )),
        }
    }

    fn lookup_keycode(
        min_keycode: u8,
        keysyms_per_keycode: usize,
        keysyms: &[u32],
        target: u32,
    ) -> Option<(u8, bool)> {
        if keysyms_per_keycode == 0 {
            return None;
        }
        for (idx, row) in keysyms.chunks(keysyms_per_keycode).enumerate() {
            let code = min_keycode.checked_add(idx as u8)?;
            if row.first().copied() == Some(target) {
                return Some((code, false));
            }
            if row.get(1).copied() == Some(target) {
                return Some((code, true));
            }
        }
        None
    }

    fn send_key(
        conn: &x11::NativeConnection,
        root: Window,
        keycode: u8,
        press: bool,
    ) -> HostResult<()> {
        let ev = if press {
            KEY_PRESS_EVENT
        } else {
            KEY_RELEASE_EVENT
        };
        conn.xtest_fake_input(ev, keycode, x11rb::CURRENT_TIME, root, 0, 0, 0)
            .map_err(x11::error)?;
        Ok(())
    }

    pub fn type_text(text: &str) -> HostResult<()> {
        if text.is_empty() {
            return Ok(());
        }
        let (conn, root) = connect_x11()?;
        let setup = conn.setup();
        let min = setup.min_keycode;
        let count = setup.max_keycode.saturating_sub(min).saturating_add(1);
        let map = conn
            .get_keyboard_mapping(min, count)
            .map_err(x11::error)?
            .reply()
            .map_err(x11::error)?;
        let per = usize::from(map.keysyms_per_keycode);
        let shift_code = lookup_keycode(min, per, &map.keysyms, 0xffe1).map(|(c, _)| c);

        for ch in text.chars() {
            let keysym = match ch {
                '\n' | '\r' => 0xff0d,
                '\t' => 0xff09,
                ' '..='~' => ch as u32,
                other => 0x0100_0000 | (other as u32),
            };
            let Some((keycode, needs_shift)) = lookup_keycode(min, per, &map.keysyms, keysym)
            else {
                return Err(HostError::new(
                    "UNSUPPORTED_FEATURE",
                    format!("当前 X11 键盘映射不支持字符: {ch}"),
                ));
            };
            if needs_shift && let Some(sc) = shift_code {
                send_key(&conn, root, sc, true)?;
            }
            send_key(&conn, root, keycode, true)?;
            send_key(&conn, root, keycode, false)?;
            if needs_shift && let Some(sc) = shift_code {
                send_key(&conn, root, sc, false)?;
            }
        }
        conn.flush().map_err(x11::error)?;
        Ok(())
    }

    pub fn press_key(key: &str, modifiers: &[String]) -> HostResult<()> {
        let keysym = keysym_from_name(key)?;
        let mod_syms: Vec<u32> = modifiers
            .iter()
            .map(|m| modifier_keysym(m))
            .collect::<HostResult<_>>()?;
        let (conn, root) = connect_x11()?;
        let setup = conn.setup();
        let min = setup.min_keycode;
        let count = setup.max_keycode.saturating_sub(min).saturating_add(1);
        let map = conn
            .get_keyboard_mapping(min, count)
            .map_err(x11::error)?
            .reply()
            .map_err(x11::error)?;
        let per = usize::from(map.keysyms_per_keycode);

        let (keycode, _) = lookup_keycode(min, per, &map.keysyms, keysym)
            .ok_or_else(|| HostError::new("INVALID_ARGUMENT", format!("无法映射按键: {key}")))?;
        let mut mod_codes = Vec::with_capacity(mod_syms.len());
        for sym in mod_syms {
            let (code, _) = lookup_keycode(min, per, &map.keysyms, sym)
                .ok_or_else(|| HostError::new("OS_ERROR", "无法映射 X11 修饰键"))?;
            mod_codes.push(code);
        }

        for &mc in &mod_codes {
            send_key(&conn, root, mc, true)?;
        }
        send_key(&conn, root, keycode, true)?;
        send_key(&conn, root, keycode, false)?;
        for &mc in mod_codes.iter().rev() {
            send_key(&conn, root, mc, false)?;
        }
        conn.flush().map_err(x11::error)?;
        Ok(())
    }

    pub fn move_mouse(x: f64, y: f64) -> HostResult<()> {
        if !x.is_finite()
            || !y.is_finite()
            || x < f64::from(i16::MIN)
            || x > f64::from(i16::MAX)
            || y < f64::from(i16::MIN)
            || y > f64::from(i16::MAX)
        {
            return Err(HostError::new("INVALID_ARGUMENT", "鼠标坐标无效"));
        }
        let (conn, root) = connect_x11()?;
        conn.xtest_fake_input(
            MOTION_NOTIFY_EVENT,
            0,
            x11rb::CURRENT_TIME,
            root,
            x.round() as i16,
            y.round() as i16,
            0,
        )
        .map_err(x11::error)?;
        conn.flush().map_err(x11::error)?;
        Ok(())
    }

    pub fn click_mouse(button: &str, double_click: bool) -> HostResult<()> {
        let detail = match button {
            "left" => 1,
            "middle" => 2,
            "right" => 3,
            _ => return Err(HostError::new("INVALID_ARGUMENT", "不支持的鼠标按键")),
        };
        let (conn, root) = connect_x11()?;
        let count = if double_click { 2 } else { 1 };
        for _ in 0..count {
            conn.xtest_fake_input(
                BUTTON_PRESS_EVENT,
                detail,
                x11rb::CURRENT_TIME,
                root,
                0,
                0,
                0,
            )
            .map_err(x11::error)?;
            conn.xtest_fake_input(
                BUTTON_RELEASE_EVENT,
                detail,
                x11rb::CURRENT_TIME,
                root,
                0,
                0,
                0,
            )
            .map_err(x11::error)?;
        }
        conn.flush().map_err(x11::error)?;
        Ok(())
    }

    pub async fn start_drag(
        _app: &AppHandle,
        _window: &str,
        paths: &[std::path::PathBuf],
    ) -> HostResult<()> {
        for path in paths {
            if !path.exists() {
                return Err(HostError::new(
                    "NOT_FOUND",
                    format!("待拖拽文件不存在：{}", path.display()),
                ));
            }
        }
        Err(HostError::new(
            "UNSUPPORTED_FEATURE",
            "Linux 暂不支持通过后台命令发起原生文件拖拽",
        ))
    }
}

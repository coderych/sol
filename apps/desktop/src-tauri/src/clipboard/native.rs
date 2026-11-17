#[cfg(not(any(target_os = "macos", target_os = "linux")))]
use crate::error::HostError;
use crate::error::HostResult;
use tauri::{AppHandle, Manager};

#[cfg(windows)]
fn html_bytes(html: &str) -> Vec<u8> {
    let header = |start: usize, end: usize, fragment_start: usize, fragment_end: usize| {
        format!(
            "Version:0.9\r\nStartHTML:{start:010}\r\nEndHTML:{end:010}\r\nStartFragment:{fragment_start:010}\r\nEndFragment:{fragment_end:010}\r\n"
        )
    };
    let start = header(0, 0, 0, 0).len();
    let body = if html.trim_start().to_ascii_lowercase().starts_with("<html") {
        html.to_owned()
    } else {
        format!("<html><body><!--StartFragment-->{html}<!--EndFragment--></body></html>")
    };
    let fragment_start = body
        .find("<!--StartFragment-->")
        .map_or(0, |index| index + 20);
    let fragment_end = body.find("<!--EndFragment-->").unwrap_or(body.len());
    let mut bytes = format!(
        "{}{body}",
        header(
            start,
            start + body.len(),
            start + fragment_start,
            start + fragment_end
        )
    )
    .into_bytes();
    bytes.push(0);
    bytes
}

#[cfg(windows)]
pub fn write(
    app: &AppHandle,
    window: &str,
    contents: Vec<clipboard_rs::ClipboardContent>,
) -> HostResult<()> {
    use clipboard_rs::ClipboardContent;
    use clipboard_rs::common::RustImage;
    use windows_sys::Win32::{
        Foundation::*,
        Graphics::Gdi::BITMAPV5HEADER,
        System::{DataExchange::*, Memory::*},
    };
    let io = || HostError::new("IO_ERROR", "原生剪贴板写入失败");
    struct Buffer {
        format: u32,
        handle: HGLOBAL,
    }
    impl Drop for Buffer {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    GlobalFree(self.handle);
                }
            }
        }
    }
    let register = |name: &str| -> HostResult<u32> {
        let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let format = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
        if format == 0 { Err(io()) } else { Ok(format) }
    };
    let mut encoded = Vec::new();
    for content in contents {
        match content {
            ClipboardContent::Text(text) => encoded.push((
                13,
                text.encode_utf16()
                    .chain(Some(0))
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>(),
            )),
            ClipboardContent::Html(html) => {
                encoded.push((register("HTML Format")?, html_bytes(&html)))
            }
            ClipboardContent::Rtf(rtf) => {
                let mut bytes = rtf.into_bytes();
                bytes.push(0);
                encoded.push((register("Rich Text Format")?, bytes));
            }
            ClipboardContent::Files(paths) => {
                let mut bytes = vec![0u8; 20];
                bytes[..4].copy_from_slice(&20u32.to_le_bytes());
                bytes[16..20].copy_from_slice(&1u32.to_le_bytes());
                for path in paths {
                    bytes.extend(
                        path.encode_utf16()
                            .chain(Some(0))
                            .flat_map(u16::to_le_bytes),
                    );
                }
                bytes.extend([0, 0]);
                encoded.push((15, bytes));
            }
            ClipboardContent::Image(image) => {
                let png = image.to_png().map_err(super::history::io)?;
                encoded.push((register("PNG")?, png.get_bytes().to_vec()));
                let pixels = image.to_rgba8().map_err(super::history::io)?;
                let mut header: BITMAPV5HEADER = unsafe { std::mem::zeroed() };
                header.bV5Size = std::mem::size_of::<BITMAPV5HEADER>() as u32;
                header.bV5Width = pixels.width() as i32;
                header.bV5Height = -(pixels.height() as i32);
                header.bV5Planes = 1;
                header.bV5BitCount = 32;
                header.bV5Compression = 3;
                header.bV5SizeImage = pixels.as_raw().len() as u32;
                header.bV5RedMask = 0x00ff0000;
                header.bV5GreenMask = 0x0000ff00;
                header.bV5BlueMask = 0x000000ff;
                header.bV5AlphaMask = 0xff000000;
                header.bV5CSType = 0x73524742;
                header.bV5Intent = 4;
                let mut bytes = unsafe {
                    std::slice::from_raw_parts(
                        (&header as *const BITMAPV5HEADER).cast::<u8>(),
                        std::mem::size_of::<BITMAPV5HEADER>(),
                    )
                }
                .to_vec();
                for pixel in pixels.as_raw().as_chunks::<4>().0 {
                    bytes.extend([pixel[2], pixel[1], pixel[0], pixel[3]]);
                }
                encoded.push((17, bytes));
            }
            ClipboardContent::Other(_, _) => {
                return Err(HostError::new("UNSUPPORTED_FORMAT", "不支持此剪贴板格式"));
            }
        }
    }
    if encoded.is_empty() {
        return Err(HostError::new("INVALID_ARGUMENT", "剪贴板内容为空"));
    }
    // 全部编码与内存分配在清空旧剪贴板前完成；文件对象最后提交。
    encoded.sort_by_key(|(format, _)| *format == 15);
    let mut buffers = Vec::new();
    for (format, bytes) in encoded {
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) };
        if handle.is_null() {
            return Err(io());
        }
        let buffer = Buffer { format, handle };
        let pointer = unsafe { GlobalLock(handle) };
        if pointer.is_null() {
            return Err(io());
        }
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer.cast::<u8>(), bytes.len());
            GlobalUnlock(handle);
        }
        buffers.push(buffer);
    }
    let owner = app
        .get_window(window)
        .ok_or_else(io)?
        .hwnd()
        .map_err(|_| io())?
        .0;
    let mut opened = false;
    for _ in 0..10 {
        if unsafe { OpenClipboard(owner) } != 0 {
            opened = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if !opened {
        return Err(io());
    }
    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }
    let _open = Open;
    if unsafe { EmptyClipboard() } == 0 {
        return Err(io());
    }
    for buffer in &mut buffers {
        if unsafe { SetClipboardData(buffer.format, buffer.handle) }.is_null() {
            return Err(io());
        }
        buffer.handle = std::ptr::null_mut();
    }
    Ok(())
}
#[cfg(target_os = "macos")]
#[path = "write/macos.rs"]
mod writer;

#[cfg(target_os = "macos")]
pub fn write(
    _: &AppHandle,
    _: &str,
    contents: Vec<clipboard_rs::ClipboardContent>,
) -> HostResult<()> {
    writer::write(contents)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn write(
    _: &AppHandle,
    _: &str,
    contents: Vec<clipboard_rs::ClipboardContent>,
) -> HostResult<()> {
    #[cfg(not(target_os = "linux"))]
    use clipboard_rs::Clipboard;
    super::context::get()
        .map_err(super::history::io)?
        .set(contents)
        .map_err(super::history::io)
}

#[cfg(windows)]
#[derive(Clone, Debug)]
pub struct Target {
    #[cfg(windows)]
    window: usize,
    #[cfg(windows)]
    process: u32,
    #[cfg(windows)]
    thread: u32,
    #[cfg(windows)]
    created_at: u64,
}

#[cfg(target_os = "macos")]
#[path = "paste/macos.rs"]
mod paste;
#[cfg(target_os = "linux")]
#[path = "paste/linux.rs"]
mod paste;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub use paste::Target;
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
#[derive(Clone, Debug)]
pub struct Target;

#[cfg(windows)]
fn process_created_at(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut created: FILETIME = std::mem::zeroed();
        let mut exit = std::mem::zeroed();
        let mut kernel = std::mem::zeroed();
        let mut user = std::mem::zeroed();
        let ok = GetProcessTimes(process, &mut created, &mut exit, &mut kernel, &mut user) != 0;
        CloseHandle(process);
        ok.then_some(((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64)
    }
}
pub fn remember_target<R: tauri::Runtime>(app: &AppHandle<R>) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };
        let window = unsafe { GetForegroundWindow() };
        if window.is_null() {
            return;
        }
        let mut process = 0;
        let thread = unsafe { GetWindowThreadProcessId(window, &mut process) };
        if process == std::process::id() {
            return;
        }
        let target = process_created_at(process).map(|created_at| Target {
            window: window as usize,
            process,
            thread,
            created_at,
        });
        *app.state::<crate::state::AppState>()
            .clipboard_target
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = target;
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let target = match paste::remember() {
            Ok(Some(target)) => Some(target),
            Ok(None) => return,
            Err(_) => None,
        };
        *app.state::<crate::state::AppState>()
            .clipboard_target
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = target;
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    let _ = app;
}
#[cfg(windows)]
pub fn paste(target: Option<Target>) -> HostResult<()> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let unavailable = |message: &str| HostError::new("TARGET_UNAVAILABLE", message);
    let Some(target) = target else {
        return Err(unavailable("未记录唤起前的目标窗口"));
    };
    let window = target.window as windows_sys::Win32::Foundation::HWND;
    unsafe {
        let mut process = 0;
        if IsWindow(window) == 0
            || IsWindowVisible(window) == 0
            || IsWindowEnabled(window) == 0
            || GetWindowThreadProcessId(window, &mut process) != target.thread
            || process != target.process
            || process_created_at(process) != Some(target.created_at)
        {
            return Err(unavailable("唤起前的目标窗口已关闭或改变"));
        }
        // 用户仍按着快捷键时不注入按键，避免组合成其他系统操作。
        if [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
            .iter()
            .any(|key| GetAsyncKeyState(*key as i32) < 0)
        {
            return Err(unavailable("组合键仍按下，无法发送粘贴按键"));
        }
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        if GetForegroundWindow() != window && SetForegroundWindow(window) == 0 {
            return Err(unavailable("系统拒绝恢复目标窗口焦点"));
        }
        // 不同输入队列之间的焦点切换可异步完成，确认目标已收到切换后才注入。
        for _ in 0..30 {
            if GetForegroundWindow() == window {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if GetForegroundWindow() != window
            || IsWindow(window) == 0
            || IsWindowVisible(window) == 0
            || IsWindowEnabled(window) == 0
            || GetWindowThreadProcessId(window, &mut process) != target.thread
            || process != target.process
            || process_created_at(process) != Some(target.created_at)
        {
            return Err(unavailable("目标窗口未完成焦点恢复或已改变"));
        }
        if [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
            .iter()
            .any(|key| GetAsyncKeyState(*key as i32) < 0)
        {
            return Err(unavailable("组合键仍按下，无法发送粘贴按键"));
        }
        let input = |key: u16, flags: u32| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let inputs = [
            input(VK_CONTROL, 0),
            input(b'V' as u16, 0),
            input(b'V' as u16, KEYEVENTF_KEYUP),
            input(VK_CONTROL, KEYEVENTF_KEYUP),
        ];
        let sent = SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
        if sent > 0 && sent < 4 {
            let release = [
                input(b'V' as u16, KEYEVENTF_KEYUP),
                input(VK_CONTROL, KEYEVENTF_KEYUP),
            ];
            SendInput(2, release.as_ptr(), std::mem::size_of::<INPUT>() as i32);
        }
        if sent == 4 {
            Ok(())
        } else {
            Err(unavailable("系统拒绝发送完整粘贴按键"))
        }
    }
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn paste(target: Option<Target>) -> HostResult<()> {
    paste::paste(target)
}
pub(crate) fn paste_capability() -> HostResult<()> {
    #[cfg(windows)]
    {
        Ok(())
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        paste::probe()
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        Err(HostError::new(
            "UNSUPPORTED_PLATFORM",
            "此平台尚不支持系统粘贴",
        ))
    }
}
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn paste(_: Option<Target>) -> HostResult<()> {
    Err(HostError::new(
        "UNSUPPORTED_PLATFORM",
        "此平台尚不支持系统粘贴",
    ))
}

#[cfg(windows)]
pub fn file_identity(file: &std::fs::File) -> HostResult<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(HostError::new("IO_ERROR", "无法复核快照来源身份"));
    }
    Ok((
        info.dwVolumeSerialNumber as u64,
        ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
    ))
}
#[cfg(not(windows))]
pub fn file_identity(file: &std::fs::File) -> HostResult<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let info = file.metadata().map_err(super::history::io)?;
    Ok((info.dev(), info.ino()))
}

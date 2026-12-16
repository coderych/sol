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
fn png_bytes(pixels: &image::RgbaImage) -> HostResult<Vec<u8>> {
    use image::ImageEncoder;
    let mut bytes = Vec::new();
    // 剪贴板数据是临时载荷，使用快速压缩避免大图按默认级别编码造成粘贴卡顿。
    image::codecs::png::PngEncoder::new_with_quality(
        &mut bytes,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Sub,
    )
    .write_image(
        pixels.as_raw(),
        pixels.width(),
        pixels.height(),
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|_| HostError::new("IO_ERROR", "图像编码失败"))?;
    Ok(bytes)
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
                let pixels = image.to_rgba8().map_err(super::history::io)?;
                encoded.push((register("PNG")?, png_bytes(&pixels)?));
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
                let header_size = std::mem::size_of::<BITMAPV5HEADER>();
                let raw = pixels.as_raw();
                let mut bytes = Vec::with_capacity(header_size + raw.len());
                bytes.extend_from_slice(unsafe {
                    std::slice::from_raw_parts(
                        (&header as *const BITMAPV5HEADER).cast::<u8>(),
                        header_size,
                    )
                });
                bytes.resize(header_size + raw.len(), 0);
                for (slot, pixel) in bytes[header_size..]
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(raw.as_chunks::<4>().0)
                {
                    slot[0] = pixel[2];
                    slot[1] = pixel[1];
                    slot[2] = pixel[0];
                    slot[3] = pixel[3];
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

#[cfg(target_os = "linux")]
pub fn write(
    _: &AppHandle,
    _: &str,
    contents: Vec<clipboard_rs::ClipboardContent>,
) -> HostResult<()> {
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
/// 回贴目标：后台低频跟踪到的最近非 Sol 前台窗口，由宿主在粘贴时优先使用。
pub fn live_target<R: tauri::Runtime>(app: &AppHandle<R>) -> Option<Target> {
    app.state::<crate::state::AppState>()
        .clipboard_target
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// 轮询等待条件成立；超时返回 false。
pub(crate) fn wait_until(
    timeout: std::time::Duration,
    interval: std::time::Duration,
    mut satisfied: impl FnMut() -> bool,
) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if satisfied() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(interval);
    }
}

/// 等待修饰键松开：用户仍按着快捷键时等待而不是立即失败，超时仍按下返回 false。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn wait_modifiers_released(
    timeout: std::time::Duration,
    interval: std::time::Duration,
    mut pressed: impl FnMut() -> bool,
) -> bool {
    wait_until(timeout, interval, || !pressed())
}

/// 当前前台窗口若无变更则复用缓存；供即时回贴目标捕获与常驻跟踪共用。
#[cfg(windows)]
fn capture_target() -> Option<Target> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GA_ROOTOWNER, GetAncestor, GetForegroundWindow, GetWindowThreadProcessId,
    };
    let foreground = unsafe { GetForegroundWindow() };
    if foreground.is_null() {
        return None;
    }
    // 菜单等临时顶层窗口归属应用主窗口，记录其根所有者才能回到可用目标。
    let mut window = foreground;
    if transient_surface(foreground) {
        let root = unsafe { GetAncestor(foreground, GA_ROOTOWNER) };
        if root.is_null() || transient_surface(root) || shell_surface(root) {
            return None;
        }
        window = root;
    }
    if shell_surface(window) {
        return None;
    }
    let mut process = 0;
    let thread = unsafe { GetWindowThreadProcessId(window, &mut process) };
    if process == std::process::id() {
        return None;
    }
    process_created_at(process).map(|created_at| Target {
        window: window as usize,
        process,
        thread,
        created_at,
    })
}

pub fn remember_target<R: tauri::Runtime>(app: &AppHandle<R>) {
    #[cfg(windows)]
    {
        // 前台仍是 Sol 或外壳窗口时保留上一次记录，不清空回贴目标。
        if let Some(target) = capture_target() {
            *app.state::<crate::state::AppState>()
                .clipboard_target
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(target);
        }
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let target = match paste::remember() {
            Ok(Some(target)) => Some(target),
            // 前台仍是 Sol 时保留上一次记录；缺少辅助功能权限时也不清空，
            // 用户授权后无需重新唤起即可继续回贴。
            Ok(None) => return,
            Err(error) if error.code == "OS_PERMISSION_DENIED" => return,
            Err(_) => None,
        };
        *app.state::<crate::state::AppState>()
            .clipboard_target
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = target;
    }
}

/// 当前前台窗口的即时目标，不写入跟踪状态。
/// 回贴前（宿主窗口已收起）用它优先拿到操作系统刚恢复的前台窗口。
pub fn foreground_target() -> Option<Target> {
    #[cfg(windows)]
    {
        capture_target()
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        paste::remember().ok().flatten()
    }
}

/// 目标是否仍可回贴：窗口可用，或同进程仍有可恢复的窗口。
pub fn target_usable(target: &Target) -> bool {
    #[cfg(windows)]
    {
        let window = target.window as windows_sys::Win32::Foundation::HWND;
        target_ready(window, target.process, target.thread, target.created_at)
            || find_process_window(target).is_some()
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        paste::target_usable(target)
    }
}

/// 系统外壳窗口（任务栏、开始菜单、桌面、通知）不适合作为回贴目标。
#[cfg(windows)]
fn shell_surface(window: windows_sys::Win32::Foundation::HWND) -> bool {
    matches!(
        window_class(window).as_deref(),
        Some(
            "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Progman"
                | "WorkerW"
                | "Windows.UI.Core.CoreWindow"
                | "TaskListThumbnailWnd"
        )
    )
}

/// 菜单、工具提示与输入法候选等临时窗口不是回贴目标。
#[cfg(windows)]
fn transient_surface(window: windows_sys::Win32::Foundation::HWND) -> bool {
    matches!(
        window_class(window).as_deref(),
        Some(
            "#32768"
                | "tooltips_class32"
                | "MSCTFIME UI"
                | "IME"
                | "ImeCandidateWindow"
                | "ImeCandidateUI"
        )
    )
}

#[cfg(windows)]
fn window_class(window: windows_sys::Win32::Foundation::HWND) -> Option<String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut class = [0u16; 128];
    let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    (length > 0).then(|| String::from_utf16_lossy(&class[..length as usize]))
}

#[cfg(windows)]
static FOREGROUND_WINDOW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
#[cfg(any(target_os = "macos", target_os = "linux"))]
static FOREGROUND_TARGET: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// 低频跟踪非 Sol 前景窗口，任务栏等路径唤起时仍保留最近一次回贴目标。
#[cfg(windows)]
pub fn track_foreground<R: tauri::Runtime>(app: &AppHandle<R>) {
    use std::sync::atomic::Ordering;
    let window = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if window.is_null() {
        return;
    }
    let value = window as isize;
    if FOREGROUND_WINDOW.swap(value, Ordering::Relaxed) == value {
        return;
    }
    remember_target(app);
}

/// macOS/X11 只在当前前台目标变化时重新记录，避免每个轮询周期都做一次
/// AX/X11 目标抓取；抓取失败（如缺少辅助功能权限）静默跳过，不刷错误。
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn track_foreground<R: tauri::Runtime>(app: &AppHandle<R>) {
    use std::sync::atomic::Ordering;
    let Some(id) = paste::foreground_id() else {
        return;
    };
    let value = i64::from(id);
    if FOREGROUND_TARGET.swap(value, Ordering::Relaxed) == value {
        return;
    }
    remember_target(app);
}

#[cfg(windows)]
fn target_ready(
    window: windows_sys::Win32::Foundation::HWND,
    process: u32,
    thread: u32,
    created_at: u64,
) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, IsWindow, IsWindowVisible,
    };
    unsafe {
        let mut current = 0;
        IsWindow(window) != 0
            && IsWindowVisible(window) != 0
            && IsWindowEnabled(window) != 0
            && GetWindowThreadProcessId(window, &mut current) == thread
            && current == process
            && process_created_at(current) == Some(created_at)
    }
}

#[cfg(windows)]
struct WindowFinder {
    process: u32,
    created_at: u64,
    best: Option<(windows_sys::Win32::Foundation::HWND, u32, u64)>,
}

#[cfg(windows)]
unsafe extern "system" fn find_window(
    window: windows_sys::Win32::Foundation::HWND,
    data: windows_sys::Win32::Foundation::LPARAM,
) -> i32 {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GW_OWNER, GetWindow, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
    };
    let finder = unsafe { &mut *(data as *mut WindowFinder) };
    unsafe {
        if IsWindowVisible(window) == 0
            || IsWindowEnabled(window) == 0
            || !GetWindow(window, GW_OWNER).is_null()
            || shell_surface(window)
            || transient_surface(window)
        {
            return 1;
        }
        let mut process = 0;
        let thread = GetWindowThreadProcessId(window, &mut process);
        if process != finder.process || process_created_at(process) != Some(finder.created_at) {
            return 1;
        }
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(window, &mut rect) == 0 {
            return 1;
        }
        let width = i64::from(rect.right - rect.left);
        let height = i64::from(rect.bottom - rect.top);
        if width <= 0 || height <= 0 {
            return 1;
        }
        let area = width as u64 * height as u64;
        if finder.best.as_ref().is_none_or(|(_, _, best)| area > *best) {
            finder.best = Some((window, thread, area));
        }
    }
    1
}

#[cfg(windows)]
fn find_process_window(target: &Target) -> Option<(windows_sys::Win32::Foundation::HWND, u32)> {
    use windows_sys::Win32::Foundation::LPARAM;
    use windows_sys::Win32::UI::WindowsAndMessaging::EnumWindows;
    let mut finder = WindowFinder {
        process: target.process,
        created_at: target.created_at,
        best: None,
    };
    let data = (&mut finder as *mut WindowFinder) as LPARAM;
    unsafe { EnumWindows(Some(find_window), data) };
    finder.best.map(|(window, thread, _)| (window, thread))
}

#[cfg(windows)]
fn modifiers_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(*key as i32) } < 0)
}

/// 目标窗口已是前台时直接成功；否则先直接请求，再借附加输入队列兜底。
#[cfg(windows)]
fn activate_foreground(
    window: windows_sys::Win32::Foundation::HWND,
    thread: u32,
    timeout: std::time::Duration,
) -> bool {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, SetForegroundWindow,
    };
    let foreground = || unsafe { GetForegroundWindow() == window };
    if foreground() {
        return true;
    }
    let started = std::time::Instant::now();
    unsafe {
        if SetForegroundWindow(window) != 0
            && wait_until(
                timeout / 2,
                std::time::Duration::from_millis(10),
                foreground,
            )
        {
            return true;
        }
    }
    let remaining = timeout.saturating_sub(started.elapsed());
    // 系统拒绝前台切换时临时附加目标线程的输入队列，越过前台锁定限制。
    let current = unsafe { GetCurrentThreadId() };
    let attached = unsafe { AttachThreadInput(current, thread, 1) } != 0;
    unsafe {
        BringWindowToTop(window);
        SetForegroundWindow(window);
    }
    if attached {
        unsafe {
            AttachThreadInput(current, thread, 0);
        }
    }
    wait_until(remaining, std::time::Duration::from_millis(10), foreground)
}

/// 隐藏临时覆盖层（如截图/录屏）后，将系统焦点恢复到唤起前的前台外部窗口。
pub fn restore_focus(target: Option<Target>) {
    #[cfg(windows)]
    {
        use std::time::Duration;
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic};
        let Some(target) = target else {
            return;
        };
        let mut window = target.window as windows_sys::Win32::Foundation::HWND;
        let mut thread = target.thread;
        unsafe {
            if !target_ready(window, target.process, thread, target.created_at) {
                let Some((found, found_thread)) = find_process_window(&target) else {
                    return;
                };
                window = found;
                thread = found_thread;
            }
            if IsIconic(window) != 0 || GetForegroundWindow() == window {
                return;
            }
        }
        let _ = activate_foreground(window, thread, Duration::from_millis(120));
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        if let Some(target) = target {
            paste::restore_focus(target);
        }
    }
}

#[cfg(windows)]
pub fn paste(target: Option<Target>) -> HostResult<()> {
    use std::time::Duration;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let unavailable = |message: &str| HostError::new("TARGET_UNAVAILABLE", message);
    let Some(target) = target else {
        return Err(unavailable("未记录唤起前的目标窗口"));
    };
    let mut window = target.window as windows_sys::Win32::Foundation::HWND;
    let mut thread = target.thread;
    unsafe {
        let mut process = 0;
        if !target_ready(window, target.process, thread, target.created_at) {
            // 原窗口失效时只回退到同一进程的可见窗口，避免粘贴到无关应用。
            let Some((found, found_thread)) = find_process_window(&target) else {
                log::warn!(
                    "回贴目标 {} 已失效且没有可用的同进程窗口（pid {}）",
                    target.window,
                    target.process
                );
                return Err(unavailable("唤起前的目标窗口已关闭或改变"));
            };
            log::info!(
                "回贴目标 {} 已失效，改用同进程窗口 {}（pid {}）",
                target.window,
                found as usize,
                target.process
            );
            window = found;
            thread = found_thread;
        }
        // 用户仍按着快捷键时等待松开，避免组合成其他系统操作。
        if !wait_modifiers_released(
            Duration::from_millis(1000),
            Duration::from_millis(20),
            modifiers_down,
        ) {
            return Err(unavailable("修饰键仍按下，请松开修饰键后重试"));
        }
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        if !activate_foreground(window, thread, Duration::from_millis(500)) {
            return Err(unavailable("系统拒绝恢复目标窗口焦点"));
        }
        // 不同输入队列之间的焦点切换可异步完成，确认目标已收到切换后才注入。
        if GetForegroundWindow() != window
            || !target_ready(window, target.process, thread, target.created_at)
            || GetWindowThreadProcessId(window, &mut process) != thread
            || process != target.process
        {
            return Err(unavailable("目标窗口未完成焦点恢复或已改变"));
        }
        if !wait_modifiers_released(
            Duration::from_millis(500),
            Duration::from_millis(20),
            modifiers_down,
        ) {
            return Err(unavailable("修饰键仍按下，请松开修饰键后重试"));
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
        let release = [
            input(b'V' as u16, KEYEVENTF_KEYUP),
            input(VK_CONTROL, KEYEVENTF_KEYUP),
        ];
        let send = || {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        let mut sent = send();
        if sent > 0 && sent < inputs.len() as u32 {
            // 部分发送成功时先释放可能残留的按键，再确认目标未变后整体重试一次。
            SendInput(
                release.len() as u32,
                release.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
            std::thread::sleep(Duration::from_millis(20));
            if GetForegroundWindow() != window
                || !target_ready(window, target.process, thread, target.created_at)
            {
                return Err(unavailable("重试粘贴前目标窗口已失去焦点或改变"));
            }
            // 重试前再次确认修饰键已松开：用户可能在这期间重新按下，避免组合成其他操作。
            if !wait_modifiers_released(
                Duration::from_millis(500),
                Duration::from_millis(20),
                modifiers_down,
            ) {
                return Err(unavailable("修饰键仍按下，请松开修饰键后重试"));
            }
            sent = send();
        }
        if sent == inputs.len() as u32 {
            Ok(())
        } else {
            SendInput(
                release.len() as u32,
                release.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn wait_modifiers_released_returns_immediately_when_keys_are_up() {
        let started = Instant::now();
        assert!(wait_modifiers_released(
            Duration::from_millis(50),
            Duration::from_millis(5),
            || false
        ));
        assert!(started.elapsed() < Duration::from_millis(40));
    }

    #[test]
    fn wait_modifiers_released_waits_until_the_user_lets_go() {
        let mut checks = 0;
        let released =
            wait_modifiers_released(Duration::from_millis(500), Duration::from_millis(5), || {
                checks += 1;
                checks < 4
            });
        assert!(released);
        assert_eq!(checks, 4);
    }

    #[test]
    fn wait_modifiers_released_times_out_while_keys_stay_down() {
        let started = Instant::now();
        assert!(!wait_modifiers_released(
            Duration::from_millis(40),
            Duration::from_millis(5),
            || true
        ));
        assert!(started.elapsed() >= Duration::from_millis(35));
    }

    #[test]
    fn wait_until_polls_until_the_condition_holds() {
        let mut remaining = 2;
        assert!(wait_until(
            Duration::from_millis(200),
            Duration::from_millis(5),
            || {
                remaining -= 1;
                remaining < 0
            }
        ));
        assert!(!wait_until(
            Duration::from_millis(30),
            Duration::from_millis(5),
            || false
        ));
    }
}

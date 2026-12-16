use super::{Kind, Rect, unavailable};
use crate::error::{HostError, HostResult};
use image::RgbaImage;
use std::{
    collections::VecDeque,
    path::Path,
    ptr,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureAccess,
            GraphicsCaptureAccessKind, GraphicsCaptureItem, GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{E_POINTER, HMODULE, HWND, S_OK},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::*,
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGIDevice},
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
                RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
            },
        },
        UI::Accessibility::{
            CUIAutomation, IUIAutomation, IUIAutomationElement, UIA_CustomControlTypeId,
            UIA_DocumentControlTypeId, UIA_GroupControlTypeId, UIA_PaneControlTypeId,
            UIA_WindowControlTypeId,
        },
    },
    core::{IInspectable, Interface, factory},
};
use windows_sys::Win32::{
    Foundation::{HWND as RawWindow, LPARAM, RECT},
    Graphics::{Dwm::*, Gdi::*},
    System::{RemoteDesktop::*, StationsAndDesktops::*},
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

#[path = "windows/scroll.rs"]
mod scroll;
pub(super) use scroll::{Target as ScrollTarget, Wheel};

fn error(value: windows::core::Error) -> HostError {
    log::warn!("Windows 捕获失败：HRESULT=0x{:08X}", value.code().0 as u32);
    if value.code().0 == 0x80070005u32 as i32 {
        HostError::new("OS_PERMISSION_DENIED", "系统拒绝读取屏幕来源")
    } else {
        HostError::new("IO_ERROR", "Windows 屏幕捕获失败")
    }
}
fn denied() -> HostError {
    HostError::new("OS_PERMISSION_DENIED", "桌面已锁定或当前输入桌面不可捕获")
}
struct Apartment(bool);
impl Apartment {
    fn new() -> HostResult<Self> {
        match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            Ok(()) => Ok(Self(true)),
            Err(err) if err.code() == windows::Win32::Foundation::RPC_E_CHANGED_MODE => {
                Ok(Self(false))
            }
            Err(err) => Err(error(err)),
        }
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { RoUninitialize() };
        }
    }
}
struct Dpi(DPI_AWARENESS_CONTEXT);
impl Dpi {
    fn new() -> HostResult<Self> {
        let original =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if original.is_null() {
            return Err(HostError::new("IO_ERROR", "无法读取物理屏幕坐标"));
        }
        Ok(Self(original))
    }
}
impl Drop for Dpi {
    fn drop(&mut self) {
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

pub(super) fn desktop() -> HostResult<()> {
    let mut buffer = ptr::null_mut();
    let mut length = 0;
    if unsafe {
        WTSQuerySessionInformationW(
            ptr::null_mut(),
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut length,
        )
    } == 0
    {
        return Err(denied());
    }
    let unlocked = if !buffer.is_null() && length as usize >= std::mem::size_of::<WTSINFOEXW>() {
        let info = unsafe { &*buffer.cast::<WTSINFOEXW>() };
        info.Level == 1
            && unsafe { info.Data.WTSInfoExLevel1.SessionFlags } == WTS_SESSIONSTATE_UNLOCK as i32
    } else {
        false
    };
    unsafe { WTSFreeMemory(buffer.cast()) };
    if !unlocked {
        return Err(denied());
    }
    let desktop = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS) };
    if desktop.is_null() {
        return Err(denied());
    }
    let mut name = [0u16; 64];
    let mut needed = 0;
    let valid = unsafe {
        GetUserObjectInformationW(
            desktop,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            std::mem::size_of_val(&name) as u32,
            &mut needed,
        )
    } != 0;
    unsafe { CloseDesktop(desktop) };
    if !valid
        || String::from_utf16_lossy(
            &name[..name.iter().position(|v| *v == 0).unwrap_or(name.len())],
        ) != "Default"
    {
        return Err(denied());
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Identity {
    Display { handle: usize, device: String },
    Window { handle: usize, pid: u32, birth: u64 },
}
struct Live {
    item: GraphicsCaptureItem,
    closed: Arc<AtomicBool>,
    token: i64,
}
impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.token);
    }
}
pub(super) struct Source {
    pub kind: Kind,
    pub name: String,
    pub bounds: Rect,
    pub content_bounds: Option<Rect>,
    pub scale_factor: f64,
    frame_bounds: Rect,
    identity: Identity,
    live: OnceLock<Live>,
}
struct Descriptor {
    identity: Identity,
    kind: Kind,
    name: String,
    bounds: Rect,
    content_bounds: Option<Rect>,
    frame_bounds: Rect,
    scale_factor: f64,
}
fn rect(value: RECT) -> HostResult<Rect> {
    let width =
        u32::try_from(i64::from(value.right) - i64::from(value.left)).map_err(|_| unavailable())?;
    let height =
        u32::try_from(i64::from(value.bottom) - i64::from(value.top)).map_err(|_| unavailable())?;
    let result = Rect {
        x: value.left,
        y: value.top,
        width,
        height,
    };
    result.edges()?;
    Ok(result)
}
fn monitor(handle: usize) -> HostResult<Descriptor> {
    let handle = handle as HMONITOR;
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(handle, &mut info.monitorInfo) } == 0 {
        return Err(unavailable());
    }
    let mut x = 0;
    let mut y = 0;
    if unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y) } < 0
        || x == 0
        || y == 0
    {
        return Err(unavailable());
    }
    let raw_name = String::from_utf16_lossy(
        &info.szDevice[..info
            .szDevice
            .iter()
            .position(|v| *v == 0)
            .unwrap_or(info.szDevice.len())],
    );
    let primary = (info.monitorInfo.dwFlags & 1) != 0;
    let display_label = raw_name
        .strip_prefix("\\\\.\\DISPLAY")
        .map(|num| format!("显示器 {num}"))
        .unwrap_or_else(|| raw_name.clone());
    let name = if primary {
        format!("{display_label}（主显示器）")
    } else {
        display_label
    };
    let bounds = rect(info.monitorInfo.rcMonitor)?;
    Ok(Descriptor {
        identity: Identity::Display {
            handle: handle as usize,
            device: raw_name,
        },
        kind: Kind::Display,
        name,
        bounds,
        content_bounds: None,
        frame_bounds: bounds,
        scale_factor: f64::from(x) / 96.0,
    })
}
fn window(handle: usize) -> HostResult<Descriptor> {
    let window = handle as RawWindow;
    if unsafe { IsWindow(window) } == 0
        || unsafe { IsWindowVisible(window) } == 0
        || unsafe { IsIconic(window) } != 0
    {
        return Err(unavailable());
    }
    let mut cloaked = 0u32;
    if unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            4,
        )
    } < 0
        || cloaked != 0
    {
        return Err(unavailable());
    }
    let mut affinity = 0;
    if unsafe { GetWindowDisplayAffinity(window, &mut affinity) } != 0 && affinity != WDA_NONE {
        return Err(unavailable());
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    if pid == 0 {
        return Err(unavailable());
    }
    let birth = super::super::process::active_birth(pid)?;
    let mut raw = RECT::default();
    let mut visible = RECT::default();
    if unsafe { GetWindowRect(window, &mut raw) } == 0
        || unsafe {
            DwmGetWindowAttribute(
                window,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&mut visible as *mut RECT).cast(),
                std::mem::size_of::<RECT>() as u32,
            )
        } < 0
    {
        return Err(unavailable());
    }
    let mut name = [0u16; 1024];
    // 对同进程窗口调用 GetWindowTextW 会同步发送 WM_GETTEXT 到主线程，
    // 在后台线程持锁枚举窗口时易与主线程互相等待导致卡死；InternalGetWindowText 直接读内核标题，不发消息。
    let length = if pid == std::process::id() {
        unsafe { InternalGetWindowText(window, name.as_mut_ptr(), name.len() as i32) }
    } else {
        unsafe { GetWindowTextW(window, name.as_mut_ptr(), name.len() as i32) }
    };
    if length <= 0 {
        return Err(unavailable());
    }
    let scale_factor =
        monitor(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) } as usize)?
            .scale_factor;
    Ok(Descriptor {
        identity: Identity::Window { handle, pid, birth },
        kind: Kind::Window,
        name: String::from_utf16_lossy(&name[..length as usize]),
        bounds: rect(visible)?,
        content_bounds: None,
        frame_bounds: rect(raw)?,
        scale_factor,
    })
}
unsafe extern "system" fn enum_monitor(
    handle: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> i32 {
    let handles = unsafe { &mut *(data as *mut Vec<usize>) };
    handles.push(handle as usize);
    (handles.len() <= 512) as i32
}
unsafe extern "system" fn enum_window(handle: RawWindow, data: LPARAM) -> i32 {
    let handles = unsafe { &mut *(data as *mut Vec<usize>) };
    handles.push(handle as usize);
    (handles.len() <= 32768) as i32
}
pub(super) fn sources() -> HostResult<Vec<Source>> {
    let _apartment = Apartment::new()?;
    let _dpi = Dpi::new()?;
    desktop()?;
    if !GraphicsCaptureSession::IsSupported().map_err(error)? {
        return Err(HostError::new(
            "UNSUPPORTED_FEATURE",
            "Windows Graphics Capture 不可用",
        ));
    }
    let mut monitors = Vec::new();
    let mut windows = Vec::new();
    if unsafe {
        EnumDisplayMonitors(
            ptr::null_mut(),
            ptr::null(),
            Some(enum_monitor),
            (&mut monitors as *mut Vec<usize>) as isize,
        )
    } == 0
        || unsafe {
            EnumWindows(
                Some(enum_window),
                (&mut windows as *mut Vec<usize>) as isize,
            )
        } == 0
    {
        return Err(HostError::new("IO_ERROR", "无法完整枚举屏幕来源"));
    }
    let mut automation: Option<Option<IUIAutomation>> = None;
    let mut result = Vec::new();
    for mut descriptor in monitors
        .into_iter()
        .map(monitor)
        .chain(windows.into_iter().map(window))
        .flatten()
    {
        if result.len() >= 512 {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "可捕获屏幕来源超过 512 项",
            ));
        }
        if let Identity::Window { handle, pid, .. } = descriptor.identity
            && is_browser_process(pid)
        {
            let uia = automation.get_or_insert_with(|| unsafe {
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
            });
            if let Some(uia) = uia.as_ref() {
                descriptor.content_bounds = browser_content_rect(uia, handle, descriptor.bounds);
            }
        }
        result.push(Source {
            kind: descriptor.kind,
            name: descriptor.name,
            bounds: descriptor.bounds,
            content_bounds: descriptor.content_bounds,
            scale_factor: descriptor.scale_factor,
            frame_bounds: descriptor.frame_bounds,
            identity: descriptor.identity,
            live: OnceLock::new(),
        });
    }
    desktop()?;
    Ok(result)
}
impl Source {
    fn ensure_live(&self) -> HostResult<&Live> {
        if let Some(live) = self.live.get() {
            return Ok(live);
        }
        let interop =
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(error)?;
        let item = match &self.identity {
            Identity::Display { handle, .. } => unsafe {
                interop.CreateForMonitor::<GraphicsCaptureItem>(
                    windows::Win32::Graphics::Gdi::HMONITOR(*handle as _),
                )
            },
            Identity::Window { handle, .. } => unsafe {
                interop.CreateForWindow::<GraphicsCaptureItem>(HWND(*handle as _))
            },
        }
        .map_err(error)?;
        let closed = Arc::new(AtomicBool::new(false));
        let flag = closed.clone();
        let token = item
            .Closed(
                &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                    flag.store(true, Ordering::Release);
                    Ok(())
                }),
            )
            .map_err(error)?;
        let _ = self.live.set(Live {
            item,
            closed,
            token,
        });
        Ok(self.live.get().unwrap())
    }
    pub fn same(&self, other: &Self) -> bool {
        !self
            .live
            .get()
            .is_some_and(|live| live.closed.load(Ordering::Acquire))
            && self.identity == other.identity
            && self.bounds == other.bounds
            && self.content_bounds == other.content_bounds
            && self.frame_bounds == other.frame_bounds
            && self.scale_factor == other.scale_factor
    }
    pub fn window_handle(&self) -> Option<usize> {
        match self.identity {
            Identity::Window { handle, .. } => Some(handle),
            Identity::Display { .. } => None,
        }
    }
    pub fn verify(&self) -> HostResult<()> {
        let _dpi = Dpi::new()?;
        desktop()?;
        if self
            .live
            .get()
            .is_some_and(|live| live.closed.load(Ordering::Acquire))
        {
            return Err(unavailable());
        }
        let descriptor = match self.identity {
            Identity::Display { handle, .. } => monitor(handle)?,
            Identity::Window { handle, .. } => window(handle)?,
        };
        if self.identity != descriptor.identity
            || self.bounds != descriptor.bounds
            || self.frame_bounds != descriptor.frame_bounds
            || self.scale_factor != descriptor.scale_factor
        {
            return Err(unavailable());
        }
        Ok(())
    }
    pub fn stream(&self, region: Rect, cursor: bool) -> HostResult<Stream<'_>> {
        Stream::new(self, region, cursor)
    }
    pub fn capture(
        &self,
        region: Rect,
        cursor: bool,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<RgbaImage> {
        active()?;
        // Fast path for single-frame display captures: GDI BitBlt (~5-10ms, zero flash, no WGC border/session overhead).
        if self.kind == Kind::Display {
            let _dpi = Dpi::new()?;
            desktop()?;
            if let Ok(mut gdi) = GdiStream::new(region, cursor) {
                let deadline = Instant::now() + Duration::from_secs(2);
                if let Ok(Some((image, _))) = gdi.next(deadline, &active) {
                    return Ok(image);
                }
            }
        }
        let mut stream = self.stream(region, cursor)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some((image, _timestamp)) = stream.next(deadline, &active)? {
                return Ok(image);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

pub(in crate::plugins) struct Stream<'a> {
    capture: Option<Capture>,
    gdi: Option<GdiStream>,
    context: ID3D11DeviceContext,
    device: ID3D11Device,
    source: &'a Source,
    region: Rect,
    _dpi: Dpi,
    _apartment: Apartment,
}
impl<'a> Stream<'a> {
    fn new(source: &'a Source, region: Rect, cursor: bool) -> HostResult<Self> {
        let apartment = Apartment::new()?;
        let dpi = Dpi::new()?;
        region.contained(source.bounds)?;
        region.pixels()?;
        source.verify()?;
        let (device, context) = device()?;
        let dxgi: IDXGIDevice = device.cast().map_err(error)?;
        let winrt: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
            .map_err(error)?
            .cast()
            .map_err(error)?;
        let live = source.ensure_live()?;
        let size = live.item.Size().map_err(error)?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(unavailable());
        }
        Rect {
            width: size.Width as u32,
            height: size.Height as u32,
            ..source.bounds
        }
        .pixels()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
        .map_err(error)?;
        let mut capture = Capture {
            pool,
            session: None,
        };
        capture.session = Some(
            capture
                .pool
                .CreateCaptureSession(&live.item)
                .map_err(error)?,
        );
        let session = capture.session.as_ref().unwrap();
        static BORDERLESS_GRANTED: AtomicBool = AtomicBool::new(false);
        if !BORDERLESS_GRANTED.load(Ordering::Acquire)
            && let Ok(op) =
                GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)
            && op.get().is_ok_and(|status| {
                status
                    == windows::Security::Authorization::AppCapabilityAccess::AppCapabilityAccessStatus::Allowed
            })
        {
            BORDERLESS_GRANTED.store(true, Ordering::Release);
        }
        if session.SetIsBorderRequired(false).is_err() && source.kind == Kind::Display {
            drop(capture);
            return Ok(Self {
                capture: None,
                gdi: Some(GdiStream::new(region, cursor)?),
                context,
                device,
                source,
                region,
                _dpi: dpi,
                _apartment: apartment,
            });
        }
        session.SetIsCursorCaptureEnabled(cursor).map_err(|_| {
            HostError::new(
                "UNSUPPORTED_FEATURE",
                "此 Windows 版本不支持所请求的光标捕获选项",
            )
        })?;
        session.StartCapture().map_err(error)?;
        Ok(Self {
            capture: Some(capture),
            gdi: None,
            context,
            device,
            source,
            region,
            _dpi: dpi,
            _apartment: apartment,
        })
    }
    // 每次最多读取一个真实帧；静态目标无新帧时由录制时间轴复用最后有效帧。
    pub fn next(
        &mut self,
        deadline: Instant,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<Option<(RgbaImage, u64)>> {
        active()?;
        self.source.verify()?;
        if let Some(gdi) = &mut self.gdi {
            return gdi.next(deadline, &active);
        }
        if Instant::now() >= deadline {
            return Err(HostError::new("TIMEOUT", "读取屏幕帧超时"));
        }
        let capture = self.capture.as_ref().ok_or_else(unavailable)?;
        let frame = match capture.pool.TryGetNextFrame() {
            Ok(frame) => Frame(frame),
            // WinRT 允许无新帧时成功返回 null；windows-rs 将它表示为 code=0 的空错误。
            Err(value) if value.code() == S_OK || value.code() == E_POINTER => return Ok(None),
            Err(value) => return Err(error(value)),
        };
        let size = frame.0.ContentSize().map_err(error)?;
        let origin = frame_origin(
            self.source.bounds,
            self.source.frame_bounds,
            size.Width,
            size.Height,
        )?;
        self.region.contained(origin).map_err(|_| unavailable())?;
        let x = u32::try_from(i64::from(self.region.x) - i64::from(origin.x))
            .map_err(|_| unavailable())?;
        let y = u32::try_from(i64::from(self.region.y) - i64::from(origin.y))
            .map_err(|_| unavailable())?;
        let access: IDirect3DDxgiInterfaceAccess =
            frame.0.Surface().map_err(error)?.cast().map_err(error)?;
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.map_err(error)?;
        let timestamp = u64::try_from(frame.0.SystemRelativeTime().map_err(error)?.Duration)
            .map_err(|_| unavailable())?;
        let image = pixels(
            &self.device,
            &self.context,
            &texture,
            x,
            y,
            self.region.width,
            self.region.height,
            deadline,
            &active,
        )?;
        self.source.verify()?;
        active()?;
        Ok(Some((image, timestamp)))
    }
}
fn frame_origin(visible: Rect, raw: Rect, width: i32, height: i32) -> HostResult<Rect> {
    let matches = |rect: Rect| {
        i64::from(width) == i64::from(rect.width) && i64::from(height) == i64::from(rect.height)
    };
    if matches(visible) {
        Ok(visible)
    } else if matches(raw) {
        Ok(raw)
    } else {
        Err(unavailable())
    }
}
struct GdiStream {
    region: Rect,
    cursor: bool,
    freq: i64,
    last_frame: Option<Instant>,
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut std::ffi::c_void,
}

impl Drop for GdiStream {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_dc.is_null() {
                if !self.old_obj.is_null() {
                    SelectObject(self.mem_dc, self.old_obj);
                }
                if !self.bitmap.is_null() {
                    DeleteObject(self.bitmap.cast());
                }
                DeleteDC(self.mem_dc);
            } else if !self.bitmap.is_null() {
                DeleteObject(self.bitmap.cast());
            }
        }
    }
}

impl GdiStream {
    fn new(region: Rect, cursor: bool) -> HostResult<Self> {
        let mut freq = 0i64;
        if unsafe { QueryPerformanceFrequency(&mut freq) }.is_err() || freq <= 0 {
            return Err(unavailable());
        }
        let w = region.width;
        let h = region.height;
        let screen_dc = unsafe { GetDC(ptr::null_mut()) };
        if screen_dc.is_null() {
            return Err(unavailable());
        }
        let mem_dc = unsafe { CreateCompatibleDC(screen_dc) };
        unsafe { ReleaseDC(ptr::null_mut(), screen_dc) };
        if mem_dc.is_null() {
            return Err(unavailable());
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [RGBQUAD {
                rgbBlue: 0,
                rgbGreen: 0,
                rgbRed: 0,
                rgbReserved: 0,
            }],
        };

        let mut bits: *mut std::ffi::c_void = ptr::null_mut();
        let bitmap = unsafe {
            CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0)
        };
        if bitmap.is_null() || bits.is_null() {
            unsafe {
                if !bitmap.is_null() {
                    DeleteObject(bitmap.cast());
                }
                DeleteDC(mem_dc);
            }
            return Err(unavailable());
        }
        let old_obj = unsafe { SelectObject(mem_dc, bitmap.cast()) };

        Ok(Self {
            region,
            cursor,
            freq,
            last_frame: None,
            mem_dc,
            bitmap,
            old_obj,
            bits,
        })
    }

    fn next(
        &mut self,
        deadline: Instant,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<Option<(RgbaImage, u64)>> {
        if let Some(prev) = self.last_frame {
            let min_gap = Duration::from_millis(4);
            let elapsed = prev.elapsed();
            if elapsed < min_gap {
                let wait =
                    (min_gap - elapsed).min(deadline.saturating_duration_since(Instant::now()));
                if !wait.is_zero() {
                    std::thread::sleep(wait);
                }
            }
        }
        active()?;
        if Instant::now() >= deadline {
            return Err(HostError::new("TIMEOUT", "读取屏幕帧超时"));
        }

        let w = self.region.width;
        let h = self.region.height;
        let screen_dc = unsafe { GetDC(ptr::null_mut()) };
        if screen_dc.is_null() {
            return Err(unavailable());
        }
        struct ScreenDcGuard(HDC);
        impl Drop for ScreenDcGuard {
            fn drop(&mut self) {
                unsafe { ReleaseDC(ptr::null_mut(), self.0) };
            }
        }
        let _screen_guard = ScreenDcGuard(screen_dc);

        let ok = unsafe {
            BitBlt(
                self.mem_dc,
                0,
                0,
                w as i32,
                h as i32,
                screen_dc,
                self.region.x,
                self.region.y,
                SRCCOPY,
            )
        };
        if ok == 0 {
            return Err(unavailable());
        }

        if self.cursor {
            let mut ci: CURSORINFO = unsafe { std::mem::zeroed() };
            ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
            if unsafe { GetCursorInfo(&mut ci) } != 0 && (ci.flags & CURSOR_SHOWING) != 0 {
                let mut ii: ICONINFO = unsafe { std::mem::zeroed() };
                let (hx, hy) = if unsafe { GetIconInfo(ci.hCursor, &mut ii) } != 0 {
                    if !ii.hbmMask.is_null() {
                        unsafe { DeleteObject(ii.hbmMask.cast()) };
                    }
                    if !ii.hbmColor.is_null() {
                        unsafe { DeleteObject(ii.hbmColor.cast()) };
                    }
                    (ii.xHotspot as i32, ii.yHotspot as i32)
                } else {
                    (0, 0)
                };
                unsafe {
                    DrawIconEx(
                        self.mem_dc,
                        ci.ptScreenPos.x - self.region.x - hx,
                        ci.ptScreenPos.y - self.region.y - hy,
                        ci.hCursor,
                        0,
                        0,
                        0,
                        ptr::null_mut(),
                        DI_NORMAL,
                    );
                }
            }
        }

        unsafe { GdiFlush() };
        let pixel_count = (w as usize) * (h as usize);
        let byte_len = pixel_count * 4;
        let slice = unsafe { std::slice::from_raw_parts(self.bits.cast::<u8>(), byte_len) };
        let mut rgba = vec![0u8; byte_len];
        let (src_pre, src_u32, src_suf) = unsafe { slice.align_to::<u32>() };
        let (dst_pre, dst_u32, dst_suf) = unsafe { rgba.align_to_mut::<u32>() };
        if src_pre.is_empty() && src_suf.is_empty() && dst_pre.is_empty() && dst_suf.is_empty() {
            for (d, &s) in dst_u32.iter_mut().zip(src_u32.iter()) {
                *d = (s & 0x0000_FF00)
                    | ((s & 0x00FF_0000) >> 16)
                    | ((s & 0x0000_00FF) << 16)
                    | 0xFF00_0000;
            }
        } else {
            for (dst, src) in rgba
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(slice.as_chunks::<4>().0)
            {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = 255;
            }
        }
        let image = RgbaImage::from_raw(w, h, rgba).ok_or_else(unavailable)?;

        let mut counter = 0i64;
        if unsafe { QueryPerformanceCounter(&mut counter) }.is_err() {
            return Err(unavailable());
        }
        let timestamp = ((u128::from(counter.max(0) as u64) * 10_000_000)
            / u128::from(self.freq as u64)) as u64;
        self.last_frame = Some(Instant::now());
        Ok(Some((image, timestamp)))
    }
}

struct Capture {
    pool: Direct3D11CaptureFramePool,
    session: Option<GraphicsCaptureSession>,
}
impl Drop for Capture {
    fn drop(&mut self) {
        if let Some(session) = &self.session {
            let _ = session.Close();
        }
        let _ = self.pool.Close();
    }
}
struct Frame(Direct3D11CaptureFrame);
impl Drop for Frame {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}
fn device() -> HostResult<(ID3D11Device, ID3D11DeviceContext)> {
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut device = None;
        let mut context = None;
        if unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .is_ok()
            && let (Some(device), Some(context)) = (device, context)
        {
            return Ok((device, context));
        }
    }
    Err(HostError::new(
        "UNSUPPORTED_FEATURE",
        "无法创建屏幕捕获图形设备",
    ))
}
#[allow(clippy::too_many_arguments)]
fn pixels(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    texture: &ID3D11Texture2D,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    deadline: Instant,
    active: &impl Fn() -> HostResult<()>,
) -> HostResult<RgbaImage> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
        || u64::from(x) + u64::from(width) > u64::from(desc.Width)
        || u64::from(y) + u64::from(height) > u64::from(desc.Height)
    {
        return Err(unavailable());
    }
    desc.Width = width;
    desc.Height = height;
    desc.BindFlags = 0;
    desc.MiscFlags = 0;
    desc.Usage = D3D11_USAGE_STAGING;
    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    let mut staging = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut staging)) }.map_err(error)?;
    let staging: ID3D11Texture2D = staging.ok_or_else(unavailable)?;
    let output: ID3D11Resource = staging.cast().map_err(error)?;
    let input: ID3D11Resource = texture.cast().map_err(error)?;
    let region = D3D11_BOX {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
        front: 0,
        back: 1,
    };
    unsafe {
        context.CopySubresourceRegion(Some(&output), 0, 0, 0, 0, Some(&input), 0, Some(&region))
    };
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    loop {
        active()?;
        if Instant::now() >= deadline {
            return Err(HostError::new("TIMEOUT", "读取屏幕帧超时"));
        }
        match unsafe {
            context.Map(
                Some(&output),
                0,
                D3D11_MAP_READ,
                D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                Some(&mut mapped),
            )
        } {
            Ok(()) => break,
            Err(value) if value.code().0 == 0x887A000Au32 as i32 => {
                std::thread::sleep(Duration::from_millis(2))
            }
            Err(value) => return Err(error(value)),
        }
    }
    let result = (|| {
        let stride = width as usize * 4;
        if mapped.pData.is_null() || (mapped.RowPitch as usize) < stride {
            return Err(unavailable());
        }
        let mut bytes = vec![0u8; stride * height as usize];
        for row in 0..height as usize {
            let pixels = unsafe {
                std::slice::from_raw_parts(
                    mapped
                        .pData
                        .cast::<u8>()
                        .add(row * mapped.RowPitch as usize),
                    stride,
                )
            };
            bytes[row * stride..(row + 1) * stride].copy_from_slice(pixels);
        }
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            // WGC 的 BGRA 帧使用预乘 alpha；转换成 PNG 所需的直通 RGBA。
            let alpha = u32::from(pixel[3]);
            if alpha > 0 && alpha < 255 {
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
        RgbaImage::from_raw(width, height, bytes).ok_or_else(unavailable)
    })();
    unsafe { context.Unmap(Some(&output), 0) };
    result
}

fn is_browser_executable_name(stem: &str) -> bool {
    matches!(
        stem.to_ascii_lowercase().as_str(),
        "chrome"
            | "msedge"
            | "firefox"
            | "brave"
            | "opera"
            | "vivaldi"
            | "arc"
            | "chromium"
            | "360chrome"
            | "360chromex"
            | "360se"
            | "qqbrowser"
            | "sogouexplorer"
            | "centbrowser"
            | "waterfox"
            | "librewolf"
            | "zen"
            | "floorp"
            | "thorium"
            | "yandex"
            | "maxthon"
            | "liebao"
            | "ucbrowser"
            | "quark"
            | "2345explorer"
    )
}

fn is_browser_process(pid: u32) -> bool {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        },
    };
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return false;
    }
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
    unsafe { CloseHandle(handle) };
    if ok == 0 || len == 0 {
        return false;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    Path::new(&path)
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(is_browser_executable_name)
}

fn intersect_content_rect(window_bounds: Rect, doc: Rect) -> Option<Rect> {
    let win_right = i64::from(window_bounds.x) + i64::from(window_bounds.width);
    let win_bottom = i64::from(window_bounds.y) + i64::from(window_bounds.height);
    let doc_right = i64::from(doc.x) + i64::from(doc.width);
    let doc_bottom = i64::from(doc.y) + i64::from(doc.height);
    let left = i64::from(window_bounds.x).max(i64::from(doc.x));
    let top = i64::from(window_bounds.y).max(i64::from(doc.y));
    let right = win_right.min(doc_right);
    let bottom = win_bottom.min(doc_bottom);
    if right <= left || bottom <= top {
        return None;
    }
    let width = u32::try_from(right - left).ok()?;
    let height = u32::try_from(bottom - top).ok()?;
    // 忽略过小的内嵌文档，以及与整窗完全重合（如 F11 全屏）无需单独区分的区域。
    if width < 120 || height < 120 {
        return None;
    }
    if width >= window_bounds.width && height >= window_bounds.height {
        return None;
    }
    Some(Rect {
        x: i32::try_from(left).ok()?,
        y: i32::try_from(top).ok()?,
        width,
        height,
    })
}

fn browser_content_rect(
    automation: &IUIAutomation,
    hwnd: usize,
    window_bounds: Rect,
) -> Option<Rect> {
    let root = unsafe { automation.ElementFromHandle(HWND(hwnd as _)) }.ok()?;
    let walker = unsafe { automation.ControlViewWalker() }.ok()?;
    let mut queue: VecDeque<(IUIAutomationElement, u8)> = VecDeque::new();
    queue.push_back((root, 0));
    let mut visited = 0usize;
    let mut best: Option<Rect> = None;
    let mut best_area = 0u64;

    while let Some((element, depth)) = queue.pop_front() {
        visited += 1;
        if visited > 128 {
            break;
        }
        let Ok(control_type) = (unsafe { element.CurrentControlType() }) else {
            continue;
        };
        if control_type == UIA_DocumentControlTypeId {
            if let Ok(bounds) = (unsafe { element.CurrentBoundingRectangle() })
                && let Ok(doc_rect) = rect(RECT {
                    left: bounds.left,
                    top: bounds.top,
                    right: bounds.right,
                    bottom: bounds.bottom,
                })
                && let Some(candidate) = intersect_content_rect(window_bounds, doc_rect)
            {
                let area = u64::from(candidate.width) * u64::from(candidate.height);
                if area > best_area {
                    best_area = area;
                    best = Some(candidate);
                }
            }
            // 不进入 Document 内部 DOM 树，确保枚举耗时控制在毫秒级。
            continue;
        }
        if depth >= 12 {
            continue;
        }
        if depth > 0
            && control_type != UIA_WindowControlTypeId
            && control_type != UIA_PaneControlTypeId
            && control_type != UIA_CustomControlTypeId
            && control_type != UIA_GroupControlTypeId
        {
            continue;
        }
        let mut child = unsafe { walker.GetFirstChildElement(&element) }.ok();
        while let Some(current) = child {
            let next = unsafe { walker.GetNextSiblingElement(&current) }.ok();
            queue.push_back((current, depth + 1));
            child = next;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_geometry_is_mapped_without_rescaling() {
        let visible = Rect {
            x: -1900,
            y: 100,
            width: 800,
            height: 600,
        };
        let raw = Rect {
            x: -1908,
            y: 92,
            width: 816,
            height: 616,
        };
        assert_eq!(frame_origin(visible, raw, 800, 600).unwrap(), visible);
        assert_eq!(frame_origin(visible, raw, 816, 616).unwrap(), raw);
        assert_eq!(
            frame_origin(visible, raw, 801, 600).unwrap_err().code,
            "TARGET_UNAVAILABLE"
        );
    }

    #[test]
    fn browser_executable_names_match_browsers_and_exclude_editors() {
        assert!(is_browser_executable_name("chrome"));
        assert!(is_browser_executable_name("MSEdge"));
        assert!(is_browser_executable_name("firefox"));
        assert!(is_browser_executable_name("brave"));
        assert!(!is_browser_executable_name("Code"));
        assert!(!is_browser_executable_name("Antigravity"));
    }

    #[test]
    fn intersect_content_rect_clamps_and_filters_fullscreen_or_tiny_docs() {
        let win = Rect {
            x: 100,
            y: 50,
            width: 1400,
            height: 900,
        };
        // Normal browser viewport below 88px header/address bar
        let viewport = Rect {
            x: 100,
            y: 138,
            width: 1400,
            height: 812,
        };
        assert_eq!(intersect_content_rect(win, viewport), Some(viewport));
        // Fullscreen document identical to outer window is skipped
        assert_eq!(intersect_content_rect(win, win), None);
        // Tiny embedded document is skipped
        assert_eq!(
            intersect_content_rect(
                win,
                Rect {
                    x: 120,
                    y: 140,
                    width: 80,
                    height: 80,
                }
            ),
            None
        );
    }
}

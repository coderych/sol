use super::{Kind, Rect, unavailable};
use crate::error::{HostError, HostResult};
use image::RgbaImage;
use std::{
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
            GraphicsCaptureSession,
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
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
            RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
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
struct Apartment;
impl Apartment {
    fn new() -> HostResult<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(error)?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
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
    pub scale_factor: f64,
    frame_bounds: Rect,
    identity: Identity,
    live: Live,
}
struct Descriptor {
    identity: Identity,
    kind: Kind,
    name: String,
    bounds: Rect,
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
    let name = String::from_utf16_lossy(
        &info.szDevice[..info
            .szDevice
            .iter()
            .position(|v| *v == 0)
            .unwrap_or(info.szDevice.len())],
    );
    let bounds = rect(info.monitorInfo.rcMonitor)?;
    Ok(Descriptor {
        identity: Identity::Display {
            handle: handle as usize,
            device: name.clone(),
        },
        kind: Kind::Display,
        name,
        bounds,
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
    if pid == 0 || pid == std::process::id() {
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
    let length = unsafe { GetWindowTextW(window, name.as_mut_ptr(), name.len() as i32) };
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
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(error)?;
    let mut result = Vec::new();
    for descriptor in monitors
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
        let item = match &descriptor.identity {
            Identity::Display { handle, .. } => unsafe {
                interop.CreateForMonitor::<GraphicsCaptureItem>(
                    windows::Win32::Graphics::Gdi::HMONITOR(*handle as _),
                )
            },
            Identity::Window { handle, .. } => unsafe {
                interop.CreateForWindow::<GraphicsCaptureItem>(HWND(*handle as _))
            },
        };
        let Ok(item) = item else {
            continue;
        };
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
        let source = Source {
            kind: descriptor.kind,
            name: descriptor.name,
            bounds: descriptor.bounds,
            scale_factor: descriptor.scale_factor,
            frame_bounds: descriptor.frame_bounds,
            identity: descriptor.identity,
            live: Live {
                item,
                closed,
                token,
            },
        };
        if source.verify().is_ok() {
            result.push(source);
        }
    }
    desktop()?;
    Ok(result)
}
impl Source {
    pub fn same(&self, other: &Self) -> bool {
        !self.live.closed.load(Ordering::Acquire)
            && self.identity == other.identity
            && self.bounds == other.bounds
            && self.frame_bounds == other.frame_bounds
            && self.scale_factor == other.scale_factor
    }
    pub fn verify(&self) -> HostResult<()> {
        let _dpi = Dpi::new()?;
        desktop()?;
        if self.live.closed.load(Ordering::Acquire) {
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
        let mut stream = self.stream(region, cursor)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some((image, _timestamp)) = stream.next(deadline, &active)? {
                return Ok(image);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

pub(in crate::plugins) struct Stream<'a> {
    capture: Capture,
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
        let size = source.live.item.Size().map_err(error)?;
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
                .CreateCaptureSession(&source.live.item)
                .map_err(error)?,
        );
        let session = capture.session.as_ref().unwrap();
        session.SetIsCursorCaptureEnabled(cursor).map_err(|_| {
            HostError::new(
                "UNSUPPORTED_FEATURE",
                "此 Windows 版本不支持所请求的光标捕获选项",
            )
        })?;
        session.StartCapture().map_err(error)?;
        Ok(Self {
            capture,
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
        if Instant::now() >= deadline {
            return Err(HostError::new("TIMEOUT", "读取屏幕帧超时"));
        }
        let frame = match self.capture.pool.TryGetNextFrame() {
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
}

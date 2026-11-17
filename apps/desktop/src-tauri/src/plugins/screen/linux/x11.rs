use super::{Kind, Rect, pixels, unavailable};
use crate::error::{HostError, HostResult};
use crate::platform::x11::{self, NativeConnection, error as io};
use image::{Pixel, RgbaImage};
use std::time::Instant;
use x11rb::{
    connection::Connection,
    protocol::{
        composite::{ConnectionExt as _, Redirect},
        randr::ConnectionExt as _,
        xfixes::ConnectionExt as _,
        xproto::*,
    },
};

#[path = "compose.rs"]
mod compose;
#[path = "scroll.rs"]
mod scroll;
pub(super) use scroll::{ScrollTarget, Wheel};
#[derive(Clone, PartialEq, Eq)]
enum Identity {
    Display(Atom),
    Window {
        window: Window,
        process: u32,
        birth: String,
    },
}
#[derive(Clone)]
pub(super) struct Source {
    pub kind: Kind,
    pub name: String,
    pub bounds: Rect,
    pub scale_factor: f64,
    identity: Identity,
    display: String,
    root: Window,
    visual: Visualid,
    depth: u8,
    border: u16,
}
struct Desktop {
    connection: NativeConnection,
    root: Window,
    display: String,
    scale: f64,
}
impl Desktop {
    fn new() -> HostResult<Self> {
        if super::wayland() {
            return Err(HostError::new(
                "UNSUPPORTED_FEATURE",
                "Wayland 会话应使用门户屏幕捕获后端",
            ));
        }
        let display = std::env::var("DISPLAY").map_err(io)?;
        let (connection, screen) = x11::connect(&display)?;
        let root = connection.setup().roots[screen].root;
        let mut desktop = Self {
            connection,
            root,
            display,
            scale: 1.0,
        };
        desktop.scale = desktop.current_scale();
        Ok(desktop)
    }
    fn current_scale(&self) -> f64 {
        std::env::var("GDK_SCALE")
            .ok()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite() && (1.0..=8.0).contains(value))
            .or_else(|| {
                self.property(self.root, "RESOURCE_MANAGER", AtomEnum::STRING, 32768)
                    .ok()
                    .and_then(|reply| String::from_utf8(reply.value).ok())
                    .and_then(|resources| {
                        resources.lines().find_map(|line| {
                            line.strip_prefix("Xft.dpi:")
                                .and_then(|value| value.trim().parse::<f64>().ok())
                        })
                    })
                    .map(|dpi| dpi / 96.0)
                    .filter(|value| value.is_finite() && (1.0..=8.0).contains(value))
            })
            .unwrap_or(1.0)
    }
    fn atom(&self, name: &str) -> HostResult<Atom> {
        Ok(self
            .connection
            .intern_atom(false, name.as_bytes())
            .map_err(io)?
            .reply()
            .map_err(io)?
            .atom)
    }
    fn property(
        &self,
        window: Window,
        name: &str,
        kind: AtomEnum,
        limit: u32,
    ) -> HostResult<GetPropertyReply> {
        self.connection
            .get_property(false, window, self.atom(name)?, kind, 0, limit)
            .map_err(io)?
            .reply()
            .map_err(io)
    }
    fn cardinal(&self, window: Window, name: &str) -> HostResult<u32> {
        self.property(window, name, AtomEnum::CARDINAL, 1)?
            .value32()
            .and_then(|mut values| values.next())
            .ok_or_else(unavailable)
    }
    fn clients(&self) -> HostResult<Vec<Window>> {
        let reply = self.property(
            self.root,
            "_NET_CLIENT_LIST_STACKING",
            AtomEnum::WINDOW,
            4096,
        )?;
        if reply.bytes_after != 0 {
            return Err(HostError::new("QUOTA_EXCEEDED", "桌面窗口超过 4096 项"));
        }
        Ok(reply
            .value32()
            .map(|values| values.collect())
            .unwrap_or_default())
    }
    fn monitors(&self) -> HostResult<Vec<x11rb::protocol::randr::MonitorInfo>> {
        self.connection
            .randr_get_monitors(self.root, true)
            .map_err(io)?
            .reply()
            .map(|reply| reply.monitors)
            .map_err(io)
    }
    fn window(&self, window: Window) -> HostResult<Source> {
        let attributes = self
            .connection
            .get_window_attributes(window)
            .map_err(io)?
            .reply()
            .map_err(io)?;
        if attributes.map_state != MapState::VIEWABLE {
            return Err(unavailable());
        }
        let geometry = self
            .connection
            .get_geometry(window)
            .map_err(io)?
            .reply()
            .map_err(io)?;
        let position = self
            .connection
            .translate_coordinates(window, self.root, 0, 0)
            .map_err(io)?
            .reply()
            .map_err(io)?;
        if geometry.root != self.root || !position.same_screen {
            return Err(unavailable());
        }
        let process = self.cardinal(window, "_NET_WM_PID")?;
        let name = self
            .property(window, "_NET_WM_NAME", AtomEnum::ANY, 1024)
            .ok()
            .and_then(|reply| String::from_utf8(reply.value).ok())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("窗口 {window}"));
        Ok(Source {
            kind: Kind::Window,
            name,
            bounds: Rect {
                x: i32::from(position.dst_x),
                y: i32::from(position.dst_y),
                width: u32::from(geometry.width),
                height: u32::from(geometry.height),
            },
            scale_factor: self.scale,
            identity: Identity::Window {
                window,
                process,
                birth: birth(process)?,
            },
            display: self.display.clone(),
            root: self.root,
            visual: attributes.visual,
            depth: geometry.depth,
            border: geometry.border_width,
        })
    }
    fn verify(&self, source: &Source) -> HostResult<()> {
        if self.root != source.root
            || self.display != source.display
            || self.current_scale() != source.scale_factor
        {
            return Err(unavailable());
        }
        match source.identity {
            Identity::Display(name) => {
                let monitor = self
                    .monitors()?
                    .into_iter()
                    .find(|monitor| monitor.name == name)
                    .ok_or_else(unavailable)?;
                if source.bounds
                    != (Rect {
                        x: i32::from(monitor.x),
                        y: i32::from(monitor.y),
                        width: u32::from(monitor.width),
                        height: u32::from(monitor.height),
                    })
                {
                    return Err(unavailable());
                }
            }
            Identity::Window { window, .. } => {
                let current = self.window(window)?;
                if !source.same(&current) {
                    return Err(unavailable());
                }
            }
        }
        Ok(())
    }
}
fn birth(process: u32) -> HostResult<String> {
    let stat =
        std::fs::read_to_string(format!("/proc/{process}/stat")).map_err(|_| unavailable())?;
    let (_, fields) = stat.rsplit_once(')').ok_or_else(unavailable)?;
    if fields
        .split_whitespace()
        .next()
        .is_none_or(|state| matches!(state, "Z" | "X"))
    {
        return Err(unavailable());
    }
    let ticks = fields
        .split_whitespace()
        .nth(19)
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or_else(unavailable)?;
    let boot =
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id").map_err(|_| unavailable())?;
    Ok(format!("{}:{ticks}", boot.trim()))
}
pub(super) fn sources() -> HostResult<Vec<Source>> {
    let desktop = Desktop::new()?;
    let screen = desktop
        .connection
        .setup()
        .roots
        .iter()
        .find(|screen| screen.root == desktop.root)
        .ok_or_else(unavailable)?;
    let mut sources = Vec::new();
    for monitor in desktop.monitors()? {
        let bounds = Rect {
            x: i32::from(monitor.x),
            y: i32::from(monitor.y),
            width: u32::from(monitor.width),
            height: u32::from(monitor.height),
        };
        bounds.edges()?;
        let name = desktop
            .connection
            .get_atom_name(monitor.name)
            .map_err(io)?
            .reply()
            .map(|reply| String::from_utf8_lossy(&reply.name).into_owned())
            .map_err(io)?;
        sources.push(Source {
            kind: Kind::Display,
            name,
            bounds,
            scale_factor: desktop.scale,
            identity: Identity::Display(monitor.name),
            display: desktop.display.clone(),
            root: desktop.root,
            visual: screen.root_visual,
            depth: screen.root_depth,
            border: 0,
        });
    }
    for window in desktop.clients()? {
        if let Ok(source) = desktop.window(window)
            && !matches!(source.identity, Identity::Window { process, .. } if process == std::process::id())
        {
            sources.push(source);
        }
    }
    Ok(sources)
}
pub(super) fn probe_input(manual: bool) -> HostResult<()> {
    let desktop = Desktop::new()?;
    if manual {
        use x11rb::protocol::xinput::ConnectionExt as _;
        desktop
            .connection
            .xinput_xi_query_version(2, 0)
            .map_err(io)?
            .reply()
            .map_err(io)?;
    }
    // Probe native descriptors/subscription support without scrolling or
    // injecting any input into the user's foreground application.
    desktop.clients()?;
    Ok(())
}
impl Source {
    pub fn same(&self, other: &Self) -> bool {
        self.identity == other.identity
            && self.bounds == other.bounds
            && self.scale_factor == other.scale_factor
            && self.display == other.display
            && self.root == other.root
            && self.visual == other.visual
            && self.depth == other.depth
            && self.border == other.border
    }
    pub fn verify(&self) -> HostResult<()> {
        Desktop::new()?.verify(self)
    }
    pub fn stream(&self, rect: Rect, cursor: bool) -> HostResult<Stream<'_>> {
        rect.contained(self.bounds)?;
        rect.pixels()?;
        let desktop = Desktop::new()?;
        desktop.verify(self)?;
        let mut stream = Stream {
            source: self,
            desktop,
            rect,
            cursor,
            pixmap: None,
            redirected: false,
            excluded: false,
        };
        if let Identity::Window { window, .. } = self.identity {
            let pixmap = stream.desktop.connection.generate_id().map_err(io)?;
            if stream
                .desktop
                .connection
                .composite_name_window_pixmap(window, pixmap)
                .map_err(io)?
                .check()
                .is_err()
            {
                stream
                    .desktop
                    .connection
                    .composite_redirect_window(window, Redirect::AUTOMATIC)
                    .map_err(io)?
                    .check()
                    .map_err(io)?;
                stream.redirected = true;
                stream
                    .desktop
                    .connection
                    .composite_name_window_pixmap(window, pixmap)
                    .map_err(io)?
                    .check()
                    .map_err(io)?;
            }
            stream.pixmap = Some(pixmap);
        }
        Ok(stream)
    }
    pub fn record_stream(&self, rect: Rect, cursor: bool) -> HostResult<Stream<'_>> {
        let mut stream = self.stream(rect, cursor)?;
        stream.excluded = self.kind == Kind::Display;
        Ok(stream)
    }
    pub fn capture(
        &self,
        rect: Rect,
        cursor: bool,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<RgbaImage> {
        self.stream(rect, cursor)?
            .next(Instant::now() + std::time::Duration::from_secs(3), active)?
            .map(|(image, _)| image)
            .ok_or_else(unavailable)
    }
}
pub(in crate::plugins) struct Stream<'a> {
    source: &'a Source,
    desktop: Desktop,
    rect: Rect,
    cursor: bool,
    pixmap: Option<Pixmap>,
    redirected: bool,
    excluded: bool,
}
impl Drop for Stream<'_> {
    fn drop(&mut self) {
        if let Some(pixmap) = self.pixmap {
            let _ = self.desktop.connection.free_pixmap(pixmap);
        }
        if self.redirected
            && let Identity::Window { window, .. } = self.source.identity
        {
            let _ = self
                .desktop
                .connection
                .composite_unredirect_window(window, Redirect::AUTOMATIC);
        }
        let _ = self.desktop.connection.flush();
    }
}
pub(super) fn now() -> HostResult<u64> {
    let mut time = std::mem::MaybeUninit::<libc::timespec>::uninit();
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, time.as_mut_ptr()) } != 0 {
        return Err(io(std::io::Error::last_os_error()));
    }
    let time = unsafe { time.assume_init() };
    u64::try_from(i128::from(time.tv_sec) * 10_000_000 + i128::from(time.tv_nsec) / 100).map_err(io)
}
impl Stream<'_> {
    pub fn stop(mut self, active: impl Fn() -> HostResult<()>) -> HostResult<()> {
        active()?;
        self.desktop
            .connection
            .stream()
            .arm(Instant::now() + std::time::Duration::from_secs(3));
        if let Some(pixmap) = self.pixmap.take() {
            self.desktop
                .connection
                .free_pixmap(pixmap)
                .map_err(io)?
                .check()
                .map_err(io)?;
        }
        if self.redirected
            && let Identity::Window { window, .. } = self.source.identity
        {
            self.desktop
                .connection
                .composite_unredirect_window(window, Redirect::AUTOMATIC)
                .map_err(io)?
                .check()
                .map_err(io)?;
            self.redirected = false;
        }
        self.desktop.connection.flush().map_err(io)?;
        active()
    }
    pub fn next(
        &mut self,
        deadline: Instant,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<Option<(RgbaImage, u64)>> {
        active()?;
        self.desktop.connection.stream().arm(deadline);
        if Instant::now() >= deadline {
            return Err(HostError::new("TIMEOUT", "屏幕捕获超时"));
        }
        self.desktop.verify(self.source)?;
        let (drawable, x, y) = if let Some(pixmap) = self.pixmap {
            (
                pixmap,
                i64::from(self.rect.x) - i64::from(self.source.bounds.x)
                    + i64::from(self.source.border),
                i64::from(self.rect.y) - i64::from(self.source.bounds.y)
                    + i64::from(self.source.border),
            )
        } else {
            (
                self.desktop.root,
                i64::from(self.rect.x),
                i64::from(self.rect.y),
            )
        };
        let reply = if self.excluded {
            compose::capture(&self.desktop, self.rect)?
        } else {
            self.desktop
                .connection
                .get_image(
                    ImageFormat::Z_PIXMAP,
                    drawable,
                    i16::try_from(x).map_err(io)?,
                    i16::try_from(y).map_err(io)?,
                    u16::try_from(self.rect.width).map_err(io)?,
                    u16::try_from(self.rect.height).map_err(io)?,
                    u32::MAX,
                )
                .map_err(io)?
                .reply()
                .map_err(io)?
        };
        let timestamp = now()?;
        let setup = self.desktop.connection.setup();
        let format = setup
            .pixmap_formats
            .iter()
            .find(|format| format.depth == reply.depth)
            .ok_or_else(unavailable)?;
        if !matches!(format.bits_per_pixel, 16 | 24 | 32)
            || !matches!(format.scanline_pad, 8 | 16 | 32)
        {
            return Err(HostError::new("UNSUPPORTED_FORMAT", "屏幕像素格式不受支持"));
        }
        let visual = setup
            .roots
            .iter()
            .flat_map(|root| &root.allowed_depths)
            .flat_map(|depth| &depth.visuals)
            .find(|visual| {
                visual.visual_id == self.source.visual && visual.class == VisualClass::TRUE_COLOR
            })
            .ok_or_else(unavailable)?;
        let masks = [
            visual.red_mask,
            visual.green_mask,
            visual.blue_mask,
            if reply.depth == 32 {
                !(visual.red_mask | visual.green_mask | visual.blue_mask)
            } else {
                0
            },
        ];
        let stride = (self.rect.width as usize * usize::from(format.bits_per_pixel))
            .div_ceil(usize::from(format.scanline_pad))
            * usize::from(format.scanline_pad)
            / 8;
        let mut image = pixels::decode(
            &reply.data,
            (self.rect.width, self.rect.height),
            pixels::Format {
                bytes_per_pixel: usize::from(format.bits_per_pixel) / 8,
                stride,
                little_endian: setup.image_byte_order == ImageOrder::LSB_FIRST,
                masks,
            },
        )?;
        if self.cursor {
            let cursor = self
                .desktop
                .connection
                .xfixes_get_cursor_image()
                .map_err(io)?
                .reply()
                .map_err(io)?;
            let pixels = usize::from(cursor.width) * usize::from(cursor.height);
            if pixels == 0 || pixels > 512 * 512 || cursor.cursor_image.len() != pixels {
                return Err(HostError::new("PROVIDER_ERROR", "光标像素尺寸无效"));
            }
            for (index, value) in cursor.cursor_image.into_iter().enumerate() {
                let x = i64::from(cursor.x) - i64::from(cursor.xhot) - i64::from(self.rect.x)
                    + (index % usize::from(cursor.width)) as i64;
                let y = i64::from(cursor.y) - i64::from(cursor.yhot) - i64::from(self.rect.y)
                    + (index / usize::from(cursor.width)) as i64;
                if x >= 0
                    && y >= 0
                    && x < i64::from(self.rect.width)
                    && y < i64::from(self.rect.height)
                {
                    let alpha = value >> 24;
                    if alpha != 0 {
                        let channel =
                            |shift: u32| (((value >> shift) & 255u32) * 255 / alpha).min(255) as u8;
                        image.get_pixel_mut(x as u32, y as u32).blend(&image::Rgba([
                            channel(16),
                            channel(8),
                            channel(0),
                            alpha as u8,
                        ]));
                    }
                }
            }
        }
        active()?;
        self.desktop.verify(self.source)?;
        if Instant::now() >= deadline {
            return Err(HostError::new("TIMEOUT", "屏幕捕获超时"));
        }
        Ok(Some((image, timestamp)))
    }
}

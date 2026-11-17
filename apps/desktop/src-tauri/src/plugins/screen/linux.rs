use super::{Kind, Rect, pixels, unavailable};
use crate::error::{HostError, HostResult};
use image::RgbaImage;
use std::time::Instant;

#[path = "linux/portal.rs"]
mod portal;
#[path = "linux/x11.rs"]
mod x11;

pub(super) fn wayland() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|value| value.eq_ignore_ascii_case("wayland"))
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
}
enum Backend {
    X11(x11::Source),
    Portal(portal::Source),
}
pub(super) struct Source {
    pub kind: Kind,
    pub name: String,
    pub bounds: Rect,
    pub scale_factor: f64,
    pub coordinate_space: Option<&'static str>,
    pub cursor_included: Option<bool>,
    backend: Backend,
}
impl From<x11::Source> for Source {
    fn from(source: x11::Source) -> Self {
        Self {
            kind: source.kind,
            name: source.name.clone(),
            bounds: source.bounds,
            scale_factor: source.scale_factor,
            coordinate_space: None,
            cursor_included: None,
            backend: Backend::X11(source),
        }
    }
}
impl From<portal::Source> for Source {
    fn from(source: portal::Source) -> Self {
        Self {
            kind: source.kind,
            name: source.name.clone(),
            bounds: source.bounds,
            scale_factor: source.scale_factor,
            coordinate_space: Some("source"),
            cursor_included: Some(source.cursor),
            backend: Backend::Portal(source),
        }
    }
}
pub(super) fn sources() -> HostResult<Vec<Source>> {
    if wayland() {
        return portal::sources().map(|sources| sources.into_iter().map(Source::from).collect());
    }
    x11::sources().map(|sources| sources.into_iter().map(Source::from).collect())
}
pub(super) async fn select(
    kind: Kind,
    cursor: bool,
    deadline: Instant,
    active: &impl Fn() -> HostResult<()>,
) -> HostResult<Option<(Source, RgbaImage)>> {
    portal::select(kind, cursor, deadline, active)
        .await
        .map(|source| source.map(|(source, image)| (Source::from(source), image)))
}
pub(super) fn probe_input(manual: bool) -> HostResult<()> {
    if wayland() {
        return Err(HostError::new(
            "UNSUPPORTED_FEATURE",
            "此 Wayland 门户未提供目标输入监听或定向滚动",
        ));
    }
    x11::probe_input(manual)
}
pub(super) fn now() -> HostResult<u64> {
    x11::now()
}
impl Source {
    pub fn same(&self, other: &Self) -> bool {
        match (&self.backend, &other.backend) {
            (Backend::X11(a), Backend::X11(b)) => a.same(b),
            (Backend::Portal(a), Backend::Portal(b)) => a.same(b),
            _ => false,
        }
    }
    pub fn verify(&self) -> HostResult<()> {
        match &self.backend {
            Backend::X11(source) => source.verify(),
            Backend::Portal(source) => source.verify(),
        }
    }
    pub fn record_stream(&self, rect: Rect, cursor: bool) -> HostResult<Stream<'_>> {
        match &self.backend {
            Backend::X11(source) => source
                .record_stream(rect, cursor)
                .map(|stream| Stream::X11(Box::new(stream))),
            Backend::Portal(source) => {
                if source.kind == Kind::Display {
                    return Err(HostError::new(
                        "UNSUPPORTED_FEATURE",
                        "此 Wayland 门户不能排除 Sol 控制窗口，请选择独立窗口录制",
                    ));
                }
                source.stream(rect, cursor).map(Stream::Portal)
            }
        }
    }
    pub fn capture(
        &self,
        rect: Rect,
        cursor: bool,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<RgbaImage> {
        match &self.backend {
            Backend::X11(source) => source.capture(rect, cursor, active),
            Backend::Portal(source) => source.capture(rect, cursor, active),
        }
    }
}
pub(in crate::plugins) enum Stream<'a> {
    X11(Box<x11::Stream<'a>>),
    Portal(portal::Stream<'a>),
}
impl Stream<'_> {
    pub fn next(
        &mut self,
        deadline: Instant,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<Option<(RgbaImage, u64)>> {
        match self {
            Self::X11(stream) => stream.next(deadline, active),
            Self::Portal(stream) => stream.next(deadline, active),
        }
    }
    pub fn stop(self, active: impl Fn() -> HostResult<()>) -> HostResult<()> {
        match self {
            Self::X11(stream) => (*stream).stop(active),
            Self::Portal(stream) => stream.stop(active),
        }
    }
}
pub(in crate::plugins) struct ScrollTarget(x11::ScrollTarget);
impl ScrollTarget {
    pub(in crate::plugins::screen) fn new(source: &Source, rect: Rect) -> HostResult<Self> {
        match &source.backend {
            Backend::X11(source) => x11::ScrollTarget::new(source, rect).map(Self),
            Backend::Portal(_) => Err(HostError::new(
                "UNSUPPORTED_FEATURE",
                "Wayland 门户未提供目标窗口的定向滚动",
            )),
        }
    }
    pub fn scroll(&self) -> HostResult<()> {
        self.0.scroll()
    }
}
pub(in crate::plugins) struct Wheel(x11::Wheel);
impl Wheel {
    pub(in crate::plugins::screen) fn new(source: &Source, rect: Rect) -> HostResult<Self> {
        match &source.backend {
            Backend::X11(source) => x11::Wheel::new(source, rect).map(Self),
            Backend::Portal(_) => Err(HostError::new(
                "UNSUPPORTED_FEATURE",
                "Wayland 门户未提供目标输入监听",
            )),
        }
    }
    pub fn pending(&self) -> HostResult<bool> {
        self.0.pending()
    }
}

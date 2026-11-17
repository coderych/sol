use super::{Kind, Rect};
use crate::error::{HostError, HostResult};
pub(super) struct Source {
    pub kind: Kind,
    pub name: String,
    pub bounds: Rect,
    pub scale_factor: f64,
}
fn unsupported<T>() -> HostResult<T> {
    Err(HostError::new(
        "UNSUPPORTED_PLATFORM",
        "此平台尚未提供原生屏幕捕获",
    ))
}
pub(super) fn sources() -> HostResult<Vec<Source>> {
    unsupported()
}
impl Source {
    pub fn stream(&self, _: Rect, _: bool) -> HostResult<Stream<'_>> {
        unsupported()
    }
    pub fn same(&self, _: &Self) -> bool {
        false
    }
    pub fn verify(&self) -> HostResult<()> {
        unsupported()
    }
    pub fn capture(
        &self,
        _: Rect,
        _: bool,
        _: impl Fn() -> HostResult<()>,
    ) -> HostResult<image::RgbaImage> {
        unsupported()
    }
}
pub(in crate::plugins) struct Stream<'a>(std::marker::PhantomData<&'a Source>);
impl Stream<'_> {
    pub fn next(
        &mut self,
        _: std::time::Instant,
        _: impl Fn() -> HostResult<()>,
    ) -> HostResult<Option<(image::RgbaImage, u64)>> {
        unsupported()
    }
}
pub(super) struct ScrollTarget;
impl ScrollTarget {
    pub fn new(_: &Source, _: Rect) -> HostResult<Self> {
        unsupported()
    }
    pub fn scroll(&self) -> HostResult<()> {
        unsupported()
    }
}
pub(super) struct Wheel;
impl Wheel {
    pub fn new(_: &Source, _: Rect) -> HostResult<Self> {
        unsupported()
    }
    pub fn pending(&self) -> HostResult<bool> {
        unsupported()
    }
}

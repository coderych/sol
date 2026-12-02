use super::{Kind, Rect, pixels, unavailable};
use crate::error::{HostError, HostResult};
use gstreamer::{self as gst, prelude::*};
use gstreamer_app::AppSink;
use image::RgbaImage;
use std::{
    collections::HashMap,
    os::fd::{AsRawFd, OwnedFd},
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use zbus::{
    Connection, Proxy,
    zvariant::{OwnedObjectPath, Value},
};

const SERVICE: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SCREENCAST: &str = "org.freedesktop.portal.ScreenCast";
type Options = HashMap<&'static str, Value<'static>>;
static GRANTS: LazyLock<Mutex<Vec<Weak<Grant>>>> = LazyLock::new(Mutex::default);

fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "Wayland 门户或 PipeWire 采集失败")
}
fn dbus(error: zbus::Error) -> HostError {
    if let zbus::Error::MethodError(name, _, _) = &error {
        if name.as_str().ends_with("NotAllowed") || name.as_str().ends_with("AccessDenied") {
            return HostError::new("OS_PERMISSION_DENIED", "系统门户拒绝屏幕访问");
        }
        if name.as_str().ends_with("ServiceUnknown") || name.as_str().ends_with("UnknownInterface")
        {
            return HostError::new("UNSUPPORTED_FEATURE", "未安装支持 ScreenCast 的桌面门户");
        }
    }
    io(error)
}
fn wait_frame<T>(mut next: impl FnMut() -> HostResult<Option<T>>) -> HostResult<T> {
    loop {
        if let Some(frame) = next()? {
            return Ok(frame);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
struct Grant {
    connection: Connection,
    session: OwnedObjectPath,
    runtime: tokio::runtime::Handle,
    closed: Arc<AtomicBool>,
    stop: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    node: u32,
    kind: Kind,
    name: String,
    bounds: Rect,
    scale_factor: f64,
    cursor: bool,
}
impl Drop for Grant {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        if let Some(stop) = self
            .stop
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            let _ = stop.send(());
        }
    }
}
#[derive(Clone)]
pub(super) struct Source {
    pub kind: Kind,
    pub name: String,
    pub bounds: Rect,
    pub scale_factor: f64,
    pub cursor: bool,
    grant: Arc<Grant>,
}
impl Source {
    fn new(grant: Arc<Grant>) -> Self {
        Self {
            kind: grant.kind,
            name: grant.name.clone(),
            bounds: grant.bounds,
            scale_factor: grant.scale_factor,
            cursor: grant.cursor,
            grant,
        }
    }
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.grant, &other.grant)
    }
    pub fn verify(&self) -> HostResult<()> {
        if self.grant.closed.load(Ordering::Acquire) {
            return Err(HostError::new(
                "OS_PERMISSION_DENIED",
                "门户共享已结束或权限已撤回，请重新选择",
            ));
        }
        Ok(())
    }
    pub fn stream(&self, rect: Rect, cursor: bool) -> HostResult<Stream<'_>> {
        self.verify()?;
        rect.contained(self.bounds)?;
        rect.pixels()?;
        if cursor != self.cursor {
            return Err(HostError::new(
                "UNSUPPORTED_FEATURE",
                "请使 includeCursor 与门户授权时的光标模式一致",
            ));
        }
        // Open a fresh PipeWire connection on every capture/resume; duplicating an old
        // socket does not create a new PipeWire protocol connection.
        let remote = self
            .grant
            .runtime
            .block_on(remote(&self.grant.connection, &self.grant.session))?;
        let transport = Transport::new(remote, self.grant.node)?;
        self.verify()?;
        Ok(Stream {
            source: self,
            rect,
            transport,
        })
    }
    pub fn capture(
        &self,
        rect: Rect,
        cursor: bool,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<RgbaImage> {
        let mut stream = self.stream(rect, cursor)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let result = wait_frame(|| stream.next(deadline, &active));
        let stopped = stream.stop(|| Ok(()));
        let frame = result?;
        stopped?;
        active()?;
        Ok(frame.0)
    }
}
pub(super) fn sources() -> HostResult<Vec<Source>> {
    let mut grants = GRANTS.lock().unwrap_or_else(|error| error.into_inner());
    let mut sources = Vec::new();
    grants.retain(|grant| {
        let Some(grant) = grant.upgrade() else {
            return false;
        };
        if grant.closed.load(Ordering::Acquire) {
            return false;
        }
        sources.push(Source::new(grant));
        true
    });
    if sources.is_empty() {
        return Err(HostError::new(
            "UNSUPPORTED_FEATURE",
            "Wayland 门户屏幕来源尚未支持",
        ));
    }
    Ok(sources)
}
async fn remote(connection: &Connection, session: &OwnedObjectPath) -> HostResult<OwnedFd> {
    let proxy = Proxy::new(connection, SERVICE, PATH, SCREENCAST)
        .await
        .map_err(dbus)?;
    let empty = Options::new();
    let fd: zbus::zvariant::OwnedFd = tokio::time::timeout(
        Duration::from_secs(3),
        proxy.call("OpenPipeWireRemote", &(session, empty)),
    )
    .await
    .map_err(|_| HostError::new("TIMEOUT", "PipeWire 连接准备超时"))?
    .map_err(dbus)?;
    Ok(fd.into())
}
struct Transport {
    pipeline: gst::Pipeline,
    sink: AppSink,
    _remote: OwnedFd,
    offset: i128,
    last: Option<u64>,
}
impl Transport {
    fn new(remote: OwnedFd, node: u32) -> HostResult<Self> {
        gst::init().map_err(io)?;
        for element in ["pipewiresrc", "videoconvert", "appsink"] {
            if gst::ElementFactory::find(element).is_none() {
                return Err(HostError::new(
                    "UNSUPPORTED_FEATURE",
                    format!("缺少 GStreamer 插件：{element}"),
                ));
            }
        }
        let pipeline = gst::parse::launch("pipewiresrc name=source do-timestamp=false ! videoconvert ! video/x-raw,format=RGBA ! appsink name=output sync=false").map_err(io)?.downcast::<gst::Pipeline>().map_err(|_| io("pipeline"))?;
        let source = pipeline.by_name("source").ok_or_else(|| io("source"))?;
        source.set_property("fd", remote.as_raw_fd());
        source.set_property("path", node.to_string());
        let sink = pipeline
            .by_name("output")
            .ok_or_else(|| io("sink"))?
            .downcast::<AppSink>()
            .map_err(|_| io("sink type"))?;
        sink.set_max_buffers(1);
        sink.set_drop(true);
        sink.set_wait_on_eos(false);
        let clock = gst::glib::Object::new::<gst::SystemClock>();
        clock.set_clock_type(gst::ClockType::Monotonic);
        pipeline.use_clock(Some(&clock));
        let before = super::now()?;
        let native = clock.time().nseconds();
        let after = super::now()?;
        if after < before || after - before > 100_000 {
            return Err(io("clock calibration"));
        }
        let offset = i128::from(before + (after - before) / 2) * 100 - i128::from(native);
        let transport = Self {
            pipeline,
            sink,
            _remote: remote,
            offset,
            last: None,
        };
        transport
            .pipeline
            .set_state(gst::State::Playing)
            .map_err(io)?;
        Ok(transport)
    }
    fn next(
        &mut self,
        deadline: Instant,
        active: &impl Fn() -> HostResult<()>,
    ) -> HostResult<Option<(RgbaImage, u64)>> {
        active()?;
        if Instant::now() >= deadline {
            return Err(HostError::new("TIMEOUT", "门户未返回有效视频帧"));
        }
        if let Some(message) = self
            .pipeline
            .bus()
            .ok_or_else(|| io("bus"))?
            .timed_pop_filtered(gst::ClockTime::ZERO, &[gst::MessageType::Error])
        {
            if let gst::MessageView::Error(error) = message.view() {
                if error.error().matches(gst::ResourceError::NotAuthorized) {
                    return Err(HostError::new(
                        "OS_PERMISSION_DENIED",
                        "系统拒绝访问门户视频流",
                    ));
                }
                if error.error().matches(gst::ResourceError::NotFound) {
                    return Err(HostError::new("TARGET_UNAVAILABLE", "门户来源已关闭"));
                }
            }
            return Err(io("native pipeline"));
        }
        if let Some(sample) = self.sink.try_pull_sample(gst::ClockTime::ZERO) {
            let buffer = sample.buffer().ok_or_else(|| io("frame buffer"))?;
            if buffer.flags().intersects(
                gst::BufferFlags::CORRUPTED | gst::BufferFlags::GAP | gst::BufferFlags::DECODE_ONLY,
            ) {
                return Err(HostError::new(
                    "PROVIDER_ERROR",
                    "门户未返回完整可展示的视频帧",
                ));
            }
            let image = pixels::gstreamer(&sample)?;
            let base = self.pipeline.base_time().ok_or_else(|| io("base time"))?;
            let pts = buffer.pts().ok_or_else(|| io("frame time"))?;
            let pts = sample
                .segment()
                .and_then(|segment| segment.downcast_ref::<gst::ClockTime>())
                .and_then(|segment| segment.to_running_time(pts))
                .ok_or_else(|| io("frame segment"))?;
            let timestamp = u64::try_from(
                (i128::from(base.nseconds()) + i128::from(pts.nseconds()) + self.offset) / 100,
            )
            .map_err(io)?;
            if timestamp > super::now()?.saturating_add(100_000)
                || self.last.is_some_and(|last| last > timestamp)
            {
                return Err(HostError::new("PROVIDER_ERROR", "门户视频时间戳超前或倒退"));
            }
            self.last = Some(timestamp);
            active()?;
            return Ok(Some((image, timestamp)));
        }
        if self.sink.is_eos() {
            return Err(HostError::new("TARGET_UNAVAILABLE", "门户来源已关闭"));
        }
        Ok(None)
    }
    fn stop(self) -> HostResult<()> {
        self.pipeline.set_state(gst::State::Null).map_err(io)?;
        if self.pipeline.state(gst::ClockTime::from_seconds(3)).1 != gst::State::Null {
            return Err(HostError::new("TIMEOUT", "PipeWire 采集停止超时"));
        }
        Ok(())
    }
}
impl Drop for Transport {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}
pub(in crate::plugins) struct Stream<'a> {
    source: &'a Source,
    rect: Rect,
    transport: Transport,
}
impl Stream<'_> {
    pub fn next(
        &mut self,
        deadline: Instant,
        active: impl Fn() -> HostResult<()>,
    ) -> HostResult<Option<(RgbaImage, u64)>> {
        self.source.verify()?;
        let frame = self.transport.next(deadline, &active)?;
        self.source.verify()?;
        frame
            .map(|(image, timestamp)| {
                if image.dimensions() != (self.source.bounds.width, self.source.bounds.height) {
                    return Err(unavailable());
                }
                Ok((
                    image::imageops::crop_imm(
                        &image,
                        self.rect.x as u32,
                        self.rect.y as u32,
                        self.rect.width,
                        self.rect.height,
                    )
                    .to_image(),
                    timestamp,
                ))
            })
            .transpose()
    }
    pub fn stop(self, active: impl Fn() -> HostResult<()>) -> HostResult<()> {
        let result = self.transport.stop();
        active()?;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idle_stream_returns_control_to_the_recording_worker() {
        gst::init().unwrap();
        let pipeline = gst::parse::launch("appsrc is-live=true ! appsink name=output sync=false")
            .unwrap()
            .downcast::<gst::Pipeline>()
            .unwrap();
        let sink = pipeline
            .by_name("output")
            .unwrap()
            .downcast::<AppSink>()
            .unwrap();
        pipeline.set_state(gst::State::Playing).unwrap();
        let mut transport = Transport {
            pipeline,
            sink,
            _remote: std::fs::File::open("/dev/null").unwrap().into(),
            offset: 0,
            last: None,
        };
        assert!(
            transport
                .next(Instant::now() + Duration::from_secs(1), &|| Ok(()))
                .unwrap()
                .is_none()
        );
        transport.stop().unwrap();
    }
}

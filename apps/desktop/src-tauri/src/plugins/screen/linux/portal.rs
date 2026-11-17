use super::{Kind, Rect, pixels, unavailable};
use crate::error::{HostError, HostResult};
use futures_util::{FutureExt, StreamExt};
use gstreamer::{self as gst, prelude::*};
use gstreamer_app::AppSink;
use image::RgbaImage;
use std::{
    collections::HashMap,
    future::Future,
    os::fd::{AsRawFd, OwnedFd},
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use zbus::{
    Connection, Proxy,
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

const SERVICE: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SCREENCAST: &str = "org.freedesktop.portal.ScreenCast";
type Values = HashMap<String, OwnedValue>;
type Options = HashMap<&'static str, Value<'static>>;
static NEXT: AtomicU64 = AtomicU64::new(0);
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
fn token() -> String {
    format!(
        "sol_{}_{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
fn object(connection: &Connection, section: &str, token: &str) -> HostResult<OwnedObjectPath> {
    let owner = connection
        .unique_name()
        .ok_or_else(|| io("bus identity"))?
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    OwnedObjectPath::try_from(format!("{PATH}/{section}/{owner}/{token}")).map_err(io)
}
async fn poll<T>(
    future: impl Future<Output = HostResult<T>>,
    deadline: Instant,
    active: &impl Fn() -> HostResult<()>,
) -> HostResult<T> {
    let mut future = std::pin::pin!(future);
    loop {
        active()?;
        if Instant::now() >= deadline {
            return Err(HostError::new("TIMEOUT", "屏幕门户等待已超时"));
        }
        tokio::select! { result = &mut future => return result, _ = tokio::time::sleep(Duration::from_millis(25)) => {} }
    }
}
async fn close(connection: &Connection, path: &OwnedObjectPath, interface: &str) {
    let _ = tokio::time::timeout(Duration::from_secs(3), async {
        if let Ok(proxy) = Proxy::new(connection, SERVICE, path, interface).await {
            let _ = proxy.call::<_, _, ()>("Close", &()).await;
        }
    })
    .await;
}
async fn request<B: serde::Serialize + zbus::zvariant::DynamicType>(
    proxy: &Proxy<'_>,
    method: &'static str,
    body: B,
    path: OwnedObjectPath,
    deadline: Instant,
    active: &impl Fn() -> HostResult<()>,
) -> HostResult<Values> {
    let connection = proxy.connection();
    let request = Proxy::new(connection, SERVICE, &path, "org.freedesktop.portal.Request")
        .await
        .map_err(dbus)?;
    let mut signals = request.receive_signal("Response").await.map_err(dbus)?;
    let result = poll(
        async {
            let returned: OwnedObjectPath = proxy.call(method, &body).await.map_err(dbus)?;
            if returned != path {
                close(connection, &returned, "org.freedesktop.portal.Request").await;
                return Err(io("request identity"));
            }
            let message = signals
                .next()
                .await
                .ok_or_else(|| io("portal response ended"))?;
            let (code, values): (u32, Values) = message.body().deserialize().map_err(dbus)?;
            match code {
                0 => Ok(values),
                1 => Err(HostError::new("USER_CANCELLED", "已取消系统屏幕选择")),
                _ => Err(HostError::new(
                    "PROVIDER_ERROR",
                    "系统门户无法完成此次屏幕选择",
                )),
            }
        },
        deadline,
        active,
    )
    .await;
    if result.is_err() {
        close(connection, &path, "org.freedesktop.portal.Request").await;
    }
    result
}
struct StreamInfo {
    node: u32,
    size: Option<(i32, i32)>,
    name: String,
}
fn streams(mut values: Values, kind: Kind) -> HostResult<StreamInfo> {
    let streams: Vec<(u32, Values)> = values
        .remove("streams")
        .ok_or_else(|| io("missing streams"))?
        .try_into()
        .map_err(io)?;
    if streams.len() != 1 || streams[0].0 == 0 {
        return Err(io("stream count"));
    }
    let (node, mut properties) = streams.into_iter().next().unwrap();
    let expected = if kind == Kind::Display { 1 } else { 2 };
    if let Some(value) = properties.remove("source_type") {
        let actual: u32 = value.try_into().map_err(io)?;
        if actual != expected {
            return Err(io("source type"));
        }
    }
    let size = properties
        .remove("size")
        .map(|size| size.try_into())
        .transpose()
        .map_err(io)?;
    let name = properties
        .remove("name")
        .and_then(|name| String::try_from(name).ok())
        .filter(|name| !name.is_empty() && name.len() <= 1024)
        .unwrap_or_else(|| {
            if kind == Kind::Display {
                "门户选择的显示器".into()
            } else {
                "门户选择的窗口".into()
            }
        });
    Ok(StreamInfo { node, size, name })
}
fn scale(size: Option<(i32, i32)>, pixels: (u32, u32)) -> HostResult<f64> {
    let Some((width, height)) = size else {
        return Ok(1.);
    };
    if width <= 0 || height <= 0 {
        return Err(io("portal logical size"));
    }
    let x = f64::from(pixels.0) / f64::from(width);
    let y = f64::from(pixels.1) / f64::from(height);
    if !x.is_finite() || !(0.25..=8.).contains(&x) || (x - y).abs() > x * 0.01 {
        return Err(HostError::new(
            "UNSUPPORTED_FORMAT",
            "门户图像与来源尺寸的比例不一致",
        ));
    }
    Ok(x)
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
                "请使 includeCursor 与 screen.select 时选择的光标模式一致",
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
            "OS_PERMISSION_DENIED",
            "请先调用 screen.select，在系统门户中选择屏幕来源",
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
pub(super) async fn select(
    kind: Kind,
    cursor: bool,
    deadline: Instant,
    active: &impl Fn() -> HostResult<()>,
) -> HostResult<Option<(Source, RgbaImage)>> {
    active()?;
    let connection = poll(
        async { Connection::session().await.map_err(dbus) },
        deadline.min(Instant::now() + Duration::from_secs(3)),
        active,
    )
    .await?;
    let session_token = token();
    let session = object(&connection, "session", &session_token)?;
    let result = async {
        let proxy = Proxy::new(&connection, SERVICE, PATH, SCREENCAST).await.map_err(dbus)?;
        let types: u32 = poll(async { proxy.get_property("AvailableSourceTypes").await.map_err(dbus) }, deadline, active).await?;
        let modes: u32 = poll(async { proxy.get_property("AvailableCursorModes").await.map_err(dbus) }, deadline, active).await?;
        let source_type = if kind == Kind::Display { 1u32 } else { 2u32 };
        let cursor_mode = if cursor { 2u32 } else { 1u32 };
        if types & source_type == 0 || modes & cursor_mode == 0 { return Err(HostError::new("UNSUPPORTED_FEATURE", "系统门户不支持所选来源或光标模式")); }
        let handle = token();
        let create = Options::from([("handle_token", Value::from(handle.clone())), ("session_handle_token", Value::from(session_token.clone()))]);
        let response = request(&proxy, "CreateSession", (create,), object(&connection, "request", &handle)?, deadline, active).await?;
        let value = response.get("session_handle").ok_or_else(|| io("session response"))?;
        let returned = OwnedObjectPath::try_from(value.try_clone().map_err(io)?).or_else(|_| String::try_from(value.try_clone()?).and_then(OwnedObjectPath::try_from)).map_err(io)?;
        if returned != session { close(&connection, &returned, "org.freedesktop.portal.Session").await; return Err(io("session identity")); }
        let session_proxy = Proxy::new(&connection, SERVICE, &session, "org.freedesktop.portal.Session").await.map_err(dbus)?;
        let mut ended = session_proxy.receive_signal("Closed").await.map_err(dbus)?;
        let handle = token();
        let select = Options::from([("handle_token", Value::from(handle.clone())), ("types", Value::from(source_type)), ("multiple", Value::from(false)), ("cursor_mode", Value::from(cursor_mode))]);
        request(&proxy, "SelectSources", (&session, select), object(&connection, "request", &handle)?, deadline, active).await?;
        let handle = token();
        let start = Options::from([("handle_token", Value::from(handle.clone()))]);
        let response = request(&proxy, "Start", (&session, "", start), object(&connection, "request", &handle)?, deadline, active).await?;
        let StreamInfo { node, size: logical_size, name } = streams(response, kind)?;
        let remote = poll(remote(&connection, &session), deadline, active).await?;
        let cancelled = Arc::new(AtomicBool::new(false));
        let stopped = cancelled.clone();
        let mut measure = tokio::task::spawn_blocking(move || {
            let mut transport = Transport::new(remote, node)?;
            let first_deadline = deadline.min(Instant::now() + Duration::from_secs(3));
            let frame = wait_frame(|| transport.next(first_deadline, &|| if stopped.load(Ordering::Acquire) { Err(HostError::new("CANCELLED", "门户选择已取消")) } else { Ok(()) }))?;
            transport.stop()?;
            Ok::<_, HostError>(frame.0)
        });
        let image = match poll(async { (&mut measure).await.map_err(io)? }, deadline, active).await {
            Ok(image) => image,
            Err(error) => { cancelled.store(true, Ordering::Release); if !measure.is_finished() { let _ = measure.await; } return Err(error); }
        };
        active()?;
        if ended.next().now_or_never().is_some() { return Err(HostError::new("OS_PERMISSION_DENIED", "门户共享已结束或权限已撤回")); }
        let scale_factor = scale(logical_size, image.dimensions())?;
        let closed = Arc::new(AtomicBool::new(false));
        let (stop, mut stopped) = tokio::sync::oneshot::channel();
        let monitor_connection = connection.clone();
        let monitor_session = session.clone();
        let state = closed.clone();
        tokio::spawn(async move {
            tokio::select! { _ = ended.next() => {}, _ = &mut stopped => {}, _ = monitor_connection.closed() => {} }
            state.store(true, Ordering::Release);
            close(&monitor_connection, &monitor_session, "org.freedesktop.portal.Session").await;
            let _ = monitor_connection.close().await;
        });
        let grant = Arc::new(Grant { connection: connection.clone(), session: session.clone(), runtime: tokio::runtime::Handle::current(), closed, stop: Mutex::new(Some(stop)), node, kind, name, bounds: Rect { x: 0, y: 0, width: image.width(), height: image.height() }, scale_factor, cursor });
        let mut grants = GRANTS.lock().unwrap_or_else(|error| error.into_inner());
        grants.retain(|grant| grant.upgrade().is_some_and(|grant| !grant.closed.load(Ordering::Acquire)));
        grants.push(Arc::downgrade(&grant));
        Ok((Source::new(grant), image))
    }.await;
    match result {
        Ok(source) => Ok(Some(source)),
        Err(error) => {
            close(&connection, &session, "org.freedesktop.portal.Session").await;
            let _ = connection.close().await;
            if error.code == "USER_CANCELLED" {
                Ok(None)
            } else {
                Err(error)
            }
        }
    }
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
    fn response(streams: Vec<(u32, Values)>) -> Values {
        HashMap::from([(
            "streams".into(),
            OwnedValue::try_from(Value::from(streams)).unwrap(),
        )])
    }
    #[test]
    fn stream_metadata_requires_one_nonzero_node_and_matching_source_type() {
        let properties = Values::from([
            ("source_type".into(), 2u32.into()),
            (
                "size".into(),
                OwnedValue::try_from(Value::from((800i32, 600i32))).unwrap(),
            ),
            (
                "name".into(),
                OwnedValue::try_from(Value::from("Editor")).unwrap(),
            ),
        ]);
        let stream = streams(response(vec![(42, properties.clone())]), Kind::Window).unwrap();
        assert_eq!(
            (stream.node, stream.size, stream.name.as_str()),
            (42, Some((800, 600)), "Editor")
        );
        for values in [
            Values::new(),
            response(vec![]),
            response(vec![(0, properties.clone())]),
            response(vec![(42, properties.clone()), (43, properties.clone())]),
            response(vec![(
                42,
                Values::from([("source_type".into(), 1u32.into())]),
            )]),
            response(vec![(42, Values::from([("size".into(), 12u32.into())]))]),
            Values::from([("streams".into(), 12u32.into())]),
        ] {
            assert!(streams(values, Kind::Window).is_err());
        }
        assert_eq!(
            streams(response(vec![(42, Values::new())]), Kind::Display)
                .unwrap()
                .name,
            "门户选择的显示器"
        );
    }
    #[test]
    fn source_scale_uses_logical_size_without_assuming_desktop_coordinates() {
        assert_eq!(scale(Some((800, 600)), (1600, 1200)).unwrap(), 2.);
        assert_eq!(scale(None, (1600, 1200)).unwrap(), 1.);
        for (logical, pixels) in [
            (Some((0, 600)), (1600, 1200)),
            (Some((-800, 600)), (1600, 1200)),
            (Some((800, 600)), (1600, 1100)),
            (Some((800, 600)), (0, 0)),
            (Some((800, 600)), (8000, 6000)),
        ] {
            assert!(scale(logical, pixels).is_err());
        }
    }
    #[tokio::test]
    async fn cancelled_and_expired_portal_waits_do_not_poll_the_operation() {
        for (deadline, code) in [
            (Instant::now() + Duration::from_secs(1), "CANCELLED"),
            (Instant::now() - Duration::from_secs(1), "TIMEOUT"),
        ] {
            let future = async {
                panic!("a cancelled operation was polled");
                #[allow(unreachable_code)]
                Ok::<(), HostError>(())
            };
            let active = || {
                if code == "CANCELLED" {
                    Err(HostError::new("CANCELLED", "cancelled"))
                } else {
                    Ok(())
                }
            };
            assert_eq!(
                poll(future, deadline, &active).await.unwrap_err().code,
                code
            );
        }
    }
}

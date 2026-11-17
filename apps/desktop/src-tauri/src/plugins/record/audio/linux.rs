pub use super::mix::{Packet, Track as Kind};
use super::native::{
    engine::{Pipe, initialize, io},
    pcm,
};
use crate::error::{HostError, HostResult};
use gstreamer::{self as gst, prelude::*};
use gstreamer_app::AppSink;
use libpulse_binding::{
    callbacks::ListResult,
    context::{Context, FlagSet, State},
    mainloop::standard::{IterateResult, Mainloop},
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    time::{Duration, Instant},
};

pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    source: String,
    monitor: Option<String>,
}
struct Defaults {
    cookie: u32,
    sink: Option<String>,
    source: Option<String>,
}
struct Connection {
    context: Context,
    mainloop: Mainloop,
}
impl Drop for Connection {
    fn drop(&mut self) {
        self.context.disconnect();
    }
}
impl Connection {
    fn tick(&mut self, deadline: Instant) -> HostResult<()> {
        if Instant::now() >= deadline {
            return Err(HostError::new("TIMEOUT", "Linux 音频服务查询超时"));
        }
        if !matches!(self.mainloop.iterate(false), IterateResult::Success(_))
            || matches!(self.context.get_state(), State::Failed | State::Terminated)
        {
            if libpulse_binding::error::Code::try_from(self.context.errno())
                == Ok(libpulse_binding::error::Code::Access)
            {
                return Err(HostError::new(
                    "OS_PERMISSION_DENIED",
                    "Linux 音频服务拒绝访问",
                ));
            }
            return Err(HostError::new(
                "TARGET_UNAVAILABLE",
                "PulseAudio 或 PipeWire 音频兼容服务不可用",
            ));
        }
        std::thread::sleep(Duration::from_millis(2));
        Ok(())
    }
}
fn devices_with_defaults() -> HostResult<(Vec<Device>, Defaults)> {
    let mainloop = Mainloop::new().ok_or_else(|| io("Pulse mainloop"))?;
    let context =
        Context::new(&mainloop, "Sol audio devices").ok_or_else(|| io("Pulse context"))?;
    let mut connection = Connection { context, mainloop };
    connection
        .context
        .connect(None, FlagSet::NOAUTOSPAWN, None)
        .map_err(io)?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while connection.context.get_state() != State::Ready {
        connection.tick(deadline)?;
    }
    let defaults = Rc::new(RefCell::new(None));
    let sources = Rc::new(RefCell::new(Vec::new()));
    let finished = Rc::new(RefCell::new(None));
    let server_result = defaults.clone();
    let mut server = connection
        .context
        .introspect()
        .get_server_info(move |info| {
            *server_result.borrow_mut() = Some(Defaults {
                cookie: info.cookie,
                sink: info.default_sink_name.as_ref().map(|name| name.to_string()),
                source: info
                    .default_source_name
                    .as_ref()
                    .map(|name| name.to_string()),
            });
        });
    let source_result = sources.clone();
    let source_done = finished.clone();
    let mut request = connection
        .context
        .introspect()
        .get_source_info_list(move |result| match result {
            ListResult::Item(info) => {
                if let Some(name) = &info.name {
                    if source_result.borrow().len() >= 2048
                        || name.is_empty()
                        || name.len() > 900
                        || name.contains('\0')
                    {
                        *source_done.borrow_mut() = Some(Err(HostError::new(
                            "QUOTA_EXCEEDED",
                            "Linux 音源列表或标识超过限制",
                        )));
                        return;
                    }
                    source_result.borrow_mut().push((
                        info.index,
                        name.to_string(),
                        info.description
                            .as_ref()
                            .map_or_else(|| name.to_string(), |name| name.to_string()),
                        info.monitor_of_sink.is_some(),
                        info.monitor_of_sink_name
                            .as_ref()
                            .map(|name| name.to_string()),
                    ));
                }
            }
            ListResult::End => {
                if source_done.borrow().is_none() {
                    *source_done.borrow_mut() = Some(Ok(()));
                }
            }
            ListResult::Error => {
                *source_done.borrow_mut() = Some(Err(io("Pulse source query")));
            }
        });
    while defaults.borrow().is_none() || finished.borrow().is_none() {
        if let Err(error) = connection.tick(deadline) {
            server.cancel();
            request.cancel();
            return Err(error);
        }
    }
    finished
        .borrow_mut()
        .take()
        .ok_or_else(|| io("source query result"))??;
    let defaults = defaults
        .borrow_mut()
        .take()
        .ok_or_else(|| io("server defaults"))?;
    let devices = sources
        .borrow_mut()
        .drain(..)
        .map(|(index, source, name, system, monitor)| Device {
            id: format!("pulse:{}:{index}:{source}", defaults.cookie),
            name,
            kind: if system {
                Kind::System
            } else {
                Kind::Microphone
            },
            source,
            monitor,
        })
        .collect();
    Ok((devices, defaults))
}
pub fn devices() -> HostResult<Vec<Device>> {
    Ok(devices_with_defaults()?.0)
}
fn device(kind: Kind, id: Option<&str>) -> HostResult<Device> {
    let (devices, defaults) = devices_with_defaults()?;
    select(devices, defaults, kind, id)
}
fn select(
    devices: Vec<Device>,
    defaults: Defaults,
    kind: Kind,
    id: Option<&str>,
) -> HostResult<Device> {
    devices
        .into_iter()
        .find(|device| {
            let same_kind = matches!(
                (kind, device.kind),
                (Kind::System, Kind::System) | (Kind::Microphone, Kind::Microphone)
            );
            same_kind
                && if let Some(id) = id {
                    device.id == id
                } else {
                    match kind {
                        Kind::System => device.monitor == defaults.sink && defaults.sink.is_some(),
                        Kind::Microphone => Some(&device.source) == defaults.source.as_ref(),
                    }
                }
        })
        .ok_or_else(|| {
            HostError::new(
                "TARGET_UNAVAILABLE",
                "默认或所选音源不存在、已更换或类型不匹配",
            )
        })
}
pub struct Capture {
    pipe: Pipe,
    sink: AppSink,
    pending: VecDeque<Packet>,
    offset: i128,
    last_end: Option<u64>,
}
impl Capture {
    pub fn new(kind: Kind, id: Option<&str>) -> HostResult<Self> {
        if id.is_some_and(|id| id.is_empty() || id.len() > 1024 || id.contains('\0')) {
            return Err(HostError::new("INVALID_ARGUMENT", "音源设备 ID 无效"));
        }
        let device = device(kind, id)?;
        initialize(&["pulsesrc", "audioconvert", "audioresample", "appsink"])?;
        let pipe = Pipe::new(
            "pulsesrc name=source provide-clock=false buffer-time=1000000 latency-time=10000 ! audioconvert ! audioresample ! audio/x-raw,format=F32LE,layout=interleaved,rate=48000,channels=2 ! appsink name=output sync=false",
        )?;
        pipe.element("source")?
            .set_property("device", &device.source);
        let clock = gst::glib::Object::new::<gst::SystemClock>();
        clock.set_clock_type(gst::ClockType::Monotonic);
        pipe.0.use_clock(Some(&clock));
        let before = super::super::screen::now()?;
        let native = clock.time().nseconds();
        let after = super::super::screen::now()?;
        if after < before || after - before > 100_000 {
            return Err(HostError::new(
                "PROVIDER_ERROR",
                "原生音源时钟校准超时或倒退",
            ));
        }
        let offset = i128::from(before + (after - before) / 2) * 100 - i128::from(native);
        let sink = super::native::engine::sink(&pipe, "output")?;
        pipe.start()?;
        let mut capture = Self {
            pipe,
            sink,
            pending: VecDeque::new(),
            offset,
            last_end: None,
        };
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            if let Some(sample) = capture
                .sink
                .try_pull_sample(gst::ClockTime::from_mseconds(10))
            {
                let packet = capture.packet(&sample)?;
                capture.pending.push_back(packet);
                return Ok(capture);
            }
            capture.pipe.check()?;
            if capture.sink.is_eos() {
                return Err(HostError::new("TARGET_UNAVAILABLE", "音源已断开"));
            }
            if Instant::now() >= deadline {
                return Err(HostError::new("TIMEOUT", "音源未返回有效同步样本"));
            }
        }
    }
    fn packet(&mut self, sample: &gst::Sample) -> HostResult<Packet> {
        let buffer = sample.buffer().ok_or_else(|| io("audio buffer"))?;
        if buffer.flags().intersects(
            gst::BufferFlags::CORRUPTED | gst::BufferFlags::GAP | gst::BufferFlags::DECODE_ONLY,
        ) {
            return Err(HostError::new("PROVIDER_ERROR", "音源未返回完整 PCM 样本"));
        }
        let samples = pcm(sample)?;
        let base = self
            .pipe
            .0
            .base_time()
            .ok_or_else(|| io("capture base time"))?;
        let pts = buffer.pts().ok_or_else(|| io("capture PTS"))?;
        let pts = sample
            .segment()
            .and_then(|segment| segment.downcast_ref::<gst::ClockTime>())
            .and_then(|segment| segment.to_running_time(pts))
            .ok_or_else(|| io("capture segment"))?;
        let timestamp = u64::try_from(
            (i128::from(base.nseconds()) + i128::from(pts.nseconds()) + self.offset) / 100,
        )
        .map_err(io)?;
        if timestamp > super::super::screen::now()?.saturating_add(100_000) {
            return Err(HostError::new("PROVIDER_ERROR", "音源时间戳超前"));
        }
        let discontinuity = buffer.flags().contains(gst::BufferFlags::DISCONT)
            || self
                .last_end
                .is_some_and(|end| end.abs_diff(timestamp) > 20_000);
        self.last_end = Some(
            timestamp
                .checked_add((samples.len() / 2) as u64 * 10_000_000 / 48000)
                .ok_or_else(|| io("capture end"))?,
        );
        Ok(Packet {
            timestamp,
            samples,
            discontinuity,
        })
    }
    pub fn read(&mut self) -> HostResult<Vec<Packet>> {
        self.pipe.check()?;
        let mut output: Vec<_> = self.pending.drain(..).collect();
        let mut frames = output
            .iter()
            .map(|packet| packet.samples.len() / 2)
            .sum::<usize>();
        while let Some(sample) = self.sink.try_pull_sample(gst::ClockTime::ZERO) {
            let packet = self.packet(&sample)?;
            frames += packet.samples.len() / 2;
            if frames > 48000 {
                return Err(HostError::new("QUOTA_EXCEEDED", "音源采集积压超过一秒"));
            }
            output.push(packet);
        }
        if self.sink.is_eos() {
            return Err(HostError::new("TARGET_UNAVAILABLE", "音源已断开"));
        }
        Ok(output)
    }
    pub fn stop(self) -> HostResult<()> {
        self.pipe.0.set_state(gst::State::Null).map_err(io)?;
        if self.pipe.0.state(gst::ClockTime::from_seconds(3)).1 != gst::State::Null {
            return Err(HostError::new("TIMEOUT", "Linux 音源停止超时"));
        }
        Ok(())
    }
}
pub fn probe(kind: Kind) -> HostResult<()> {
    Capture::new(kind, None)?.stop()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn defaults(source: &str) -> Defaults {
        Defaults {
            cookie: 1,
            sink: Some("speakers".into()),
            source: Some(source.into()),
        }
    }
    fn devices() -> Vec<Device> {
        vec![
            Device {
                id: "pulse:1:2:monitor".into(),
                name: "Speakers".into(),
                kind: Kind::System,
                source: "monitor".into(),
                monitor: Some("speakers".into()),
            },
            Device {
                id: "pulse:1:3:mic".into(),
                name: "Microphone".into(),
                kind: Kind::Microphone,
                source: "mic".into(),
                monitor: None,
            },
        ]
    }
    #[test]
    fn real_monitor_identity_drives_system_default_and_stale_ids_never_fall_back() {
        assert_eq!(
            select(devices(), defaults("mic"), Kind::System, None)
                .unwrap()
                .source,
            "monitor"
        );
        assert_eq!(
            select(devices(), defaults("mic"), Kind::Microphone, None)
                .unwrap()
                .source,
            "mic"
        );
        assert!(
            select(
                devices(),
                defaults("mic"),
                Kind::Microphone,
                Some("pulse:1:2:monitor")
            )
            .is_err()
        );
        assert!(
            select(
                devices(),
                defaults("mic"),
                Kind::Microphone,
                Some("pulse:0:3:mic")
            )
            .is_err()
        );
        assert!(select(devices(), defaults("monitor"), Kind::Microphone, None).is_err());
        assert_eq!(
            select(
                devices(),
                defaults("monitor"),
                Kind::Microphone,
                Some("pulse:1:3:mic")
            )
            .unwrap()
            .source,
            "mic"
        );
    }
}

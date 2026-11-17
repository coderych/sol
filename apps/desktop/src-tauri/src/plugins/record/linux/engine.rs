use crate::error::{HostError, HostResult};
use gstreamer::{self as gst, prelude::*};
use gstreamer_app::AppSink;
use std::time::{Duration, Instant};

pub fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "Linux 媒体管线失败")
}
pub fn initialize(elements: &[&str]) -> HostResult<()> {
    gst::init().map_err(io)?;
    for element in elements {
        if gst::ElementFactory::find(element).is_none() {
            return Err(HostError::new(
                "UNSUPPORTED_FEATURE",
                format!("缺少 GStreamer 插件：{element}"),
            ));
        }
    }
    Ok(())
}
pub struct Pipe(pub gst::Pipeline);
impl Pipe {
    pub fn new(description: &str) -> HostResult<Self> {
        let element = gst::parse::launch(description).map_err(io)?;
        Ok(Self(
            element
                .downcast::<gst::Pipeline>()
                .map_err(|_| io("pipeline"))?,
        ))
    }
    pub fn element(&self, name: &str) -> HostResult<gst::Element> {
        self.0.by_name(name).ok_or_else(|| io("missing element"))
    }
    pub fn start(&self) -> HostResult<()> {
        self.0.set_state(gst::State::Playing).map_err(io)?;
        self.check()
    }
    pub fn check(&self) -> HostResult<()> {
        let bus = self.0.bus().ok_or_else(|| io("missing bus"))?;
        if let Some(message) =
            bus.timed_pop_filtered(gst::ClockTime::ZERO, &[gst::MessageType::Error])
        {
            return Err(message_error(&message));
        }
        Ok(())
    }
    pub fn complete(&self, active: &dyn Fn() -> HostResult<()>) -> HostResult<()> {
        let deadline = Instant::now() + Duration::from_secs(30);
        let bus = self.0.bus().ok_or_else(|| io("missing bus"))?;
        loop {
            active()?;
            if Instant::now() >= deadline {
                return Err(HostError::new("TIMEOUT", "Linux 媒体封装超时"));
            }
            if let Some(message) = bus.timed_pop_filtered(
                gst::ClockTime::from_mseconds(10),
                &[gst::MessageType::Error, gst::MessageType::Eos],
            ) {
                return match message.view() {
                    gst::MessageView::Eos(_) => Ok(()),
                    _ => Err(message_error(&message)),
                };
            }
        }
    }
    pub fn sample(
        &self,
        sink: &AppSink,
        active: &dyn Fn() -> HostResult<()>,
    ) -> HostResult<Option<gst::Sample>> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            active()?;
            self.check()?;
            if let Some(sample) = sink.try_pull_sample(gst::ClockTime::from_mseconds(10)) {
                return Ok(Some(sample));
            }
            if sink.is_eos() {
                return Ok(None);
            }
            if Instant::now() >= deadline {
                return Err(HostError::new("TIMEOUT", "Linux 媒体解码超时"));
            }
        }
    }
}
impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}
fn message_error(message: &gst::MessageRef) -> HostError {
    if let gst::MessageView::Error(error) = message.view() {
        let error = error.error();
        if error.matches(gst::ResourceError::NotAuthorized) {
            return HostError::new("OS_PERMISSION_DENIED", "系统拒绝访问 Linux 媒体或音源");
        }
        if error.matches(gst::ResourceError::NotFound) {
            return HostError::new("TARGET_UNAVAILABLE", "Linux 媒体或音源已不可用");
        }
    }
    io("native media error")
}
pub fn sink(pipe: &Pipe, name: &str) -> HostResult<AppSink> {
    let sink = pipe
        .element(name)?
        .downcast::<AppSink>()
        .map_err(|_| io("sink type"))?;
    sink.set_max_buffers(2);
    sink.set_drop(false);
    sink.set_wait_on_eos(false);
    Ok(sink)
}

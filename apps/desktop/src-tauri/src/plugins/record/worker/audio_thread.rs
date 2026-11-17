use super::super::mix::Packet;
use crate::error::{HostError, HostResult};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    thread::JoinHandle,
    time::Duration,
};

// Native objects never cross the thread boundary, including during preparation and cleanup.
pub(super) trait Source: 'static {
    fn read(&mut self) -> HostResult<Vec<Packet>>;
    fn stop(self) -> HostResult<()>;
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
impl Source for super::super::audio::Capture {
    fn read(&mut self) -> HostResult<Vec<Packet>> {
        Self::read(self)
    }
    fn stop(self) -> HostResult<()> {
        Self::stop(self)
    }
}

fn native<T>(operation: impl FnOnce() -> T) -> T {
    #[cfg(target_os = "macos")]
    {
        objc2::rc::autoreleasepool(|_| operation())
    }
    #[cfg(not(target_os = "macos"))]
    {
        operation()
    }
}

#[derive(Default)]
struct State {
    ready: bool,
    armed: bool,
    stop: bool,
    error: Option<HostError>,
    packets: VecDeque<Packet>,
    frames: usize,
}
impl State {
    fn healthy(&self) -> HostResult<()> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if self.stop {
            return Err(HostError::new("CANCELLED", "音源准备已取消"));
        }
        Ok(())
    }
    fn push(&mut self, packets: Vec<Packet>) -> HostResult<()> {
        if !self.armed || self.stop {
            return Ok(());
        }
        let frames: usize = packets.iter().map(|packet| packet.samples.len() / 2).sum();
        if frames + self.frames > 48000 {
            return Err(HostError::new("QUOTA_EXCEEDED", "音源传输积压超过一秒"));
        }
        self.frames += frames;
        self.packets.extend(packets);
        Ok(())
    }
}

pub(super) struct Stream {
    state: Arc<Mutex<State>>,
    thread: Option<JoinHandle<HostResult<()>>>,
}
impl Stream {
    pub fn spawn<T: Source>(
        prepare: impl FnOnce() -> HostResult<T> + Send + 'static,
    ) -> HostResult<Self> {
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        let thread = std::thread::Builder::new()
            .name("sol-audio".into())
            .spawn(move || {
                let mut source = match native(prepare) {
                    Ok(source) => source,
                    Err(error) => {
                        shared
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .error = Some(error);
                        return Ok(());
                    }
                };
                shared
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .ready = true;
                let mut seen = false;
                loop {
                    if shared
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .stop
                    {
                        break;
                    }
                    let result = (|| {
                        let packets = native(|| source.read())?;
                        for packet in &packets {
                            if packet.discontinuity && seen {
                                return Err(HostError::new(
                                    "PROVIDER_ERROR",
                                    "音源采集发生间断，请重新开始录制",
                                ));
                            }
                            seen = true;
                        }
                        shared
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .push(packets)
                    })();
                    if let Err(error) = result {
                        shared
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .error = Some(error);
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                native(|| source.stop())
            })
            .map_err(|_| HostError::new("IO_ERROR", "无法创建音源采集线程"))?;
        Ok(Self {
            state,
            thread: Some(thread),
        })
    }
    pub fn ready(&self) -> HostResult<bool> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.healthy()?;
        if self.is_finished() {
            return Err(HostError::new("PROVIDER_ERROR", "音源采集线程已结束"));
        }
        Ok(state.ready)
    }
    pub fn arm(&self) -> HostResult<()> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.healthy()?;
        if !state.ready {
            return Err(HostError::new("PROVIDER_ERROR", "音源尚未准备完成"));
        }
        state.armed = true;
        Ok(())
    }
    pub fn read(&self, through: u64) -> HostResult<Vec<Packet>> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.healthy()?;
        if self.is_finished() {
            return Err(HostError::new("PROVIDER_ERROR", "音源采集线程已结束"));
        }
        let mut output = Vec::new();
        while state.packets.front().is_some_and(|packet| {
            packet
                .timestamp
                .saturating_add((packet.samples.len() / 2) as u64 * 10_000_000 / 48000)
                <= through
        }) {
            let packet = state.packets.pop_front().unwrap();
            state.frames -= packet.samples.len() / 2;
            output.push(packet);
        }
        Ok(output)
    }
    pub fn request_stop(&self) {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .stop = true;
    }
    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
    pub fn stop(mut self) -> HostResult<()> {
        self.request_stop();
        self.thread
            .take()
            .unwrap()
            .join()
            .map_err(|_| HostError::new("PROVIDER_ERROR", "音源采集线程异常结束"))?
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        self.request_stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{rc::Rc, sync::mpsc, time::Instant};
    struct Fake {
        // A deliberately non-Send native object proves that it stays on its creating thread.
        owner: Rc<std::thread::ThreadId>,
        stopped: mpsc::Sender<()>,
        fail_stop: bool,
    }
    impl Source for Fake {
        fn read(&mut self) -> HostResult<Vec<Packet>> {
            assert_eq!(*self.owner, std::thread::current().id());
            Ok(vec![])
        }
        fn stop(self) -> HostResult<()> {
            assert_eq!(*self.owner, std::thread::current().id());
            self.stopped.send(()).unwrap();
            if self.fail_stop {
                return Err(HostError::new("TIMEOUT", "stop"));
            }
            Ok(())
        }
    }
    #[test]
    fn slow_prepare_can_be_cancelled_and_cleanup_joins_the_native_owner() {
        let (release, blocked) = mpsc::channel();
        let (started, prepared) = mpsc::channel();
        let (stopped, done) = mpsc::channel();
        let stream = Stream::spawn(move || {
            started.send(()).unwrap();
            blocked.recv().unwrap();
            Ok(Fake {
                owner: Rc::new(std::thread::current().id()),
                stopped,
                fail_stop: false,
            })
        })
        .unwrap();
        prepared.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(!stream.ready().unwrap());
        stream.request_stop();
        assert_eq!(stream.ready().unwrap_err().code, "CANCELLED");
        release.send(()).unwrap();
        stream.stop().unwrap();
        done.try_recv().unwrap();
    }
    #[test]
    fn native_stop_failure_is_observed_after_the_thread_finishes() {
        let (stopped, done) = mpsc::channel();
        let stream = Stream::spawn(move || {
            Ok(Fake {
                owner: Rc::new(std::thread::current().id()),
                stopped,
                fail_stop: true,
            })
        })
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !stream.ready().unwrap() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        stream.arm().unwrap();
        assert!(stream.read(u64::MAX).unwrap().is_empty());
        assert_eq!(stream.stop().unwrap_err().code, "TIMEOUT");
        done.try_recv().unwrap();
    }
    #[test]
    fn uncommitted_audio_is_discarded_and_committed_queue_is_bounded() {
        let packet = || Packet {
            timestamp: 0,
            samples: vec![0.; 96000],
            discontinuity: false,
        };
        let mut state = State::default();
        for _ in 0..10 {
            state.push(vec![packet()]).unwrap();
        }
        assert_eq!(state.frames, 0);
        state.armed = true;
        state.push(vec![packet()]).unwrap();
        assert_eq!(
            state.push(vec![packet()]).unwrap_err().code,
            "QUOTA_EXCEEDED"
        );
        assert_eq!(state.frames, 48000);
        state.stop = true;
        state.push(vec![packet()]).unwrap();
        assert_eq!(state.frames, 48000);
    }
    #[test]
    fn transfers_only_complete_packets_that_fit_and_retains_the_remaining_pcm() {
        let (stopped, done) = mpsc::channel();
        let stream = Stream::spawn(move || {
            Ok(Fake {
                owner: Rc::new(std::thread::current().id()),
                stopped,
                fail_stop: false,
            })
        })
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !stream.ready().unwrap() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        stream.arm().unwrap();
        stream
            .state
            .lock()
            .unwrap()
            .push(vec![Packet {
                timestamp: 10_000_000,
                samples: vec![0.25; 9600],
                discontinuity: false,
            }])
            .unwrap();
        assert!(stream.read(10_999_999).unwrap().is_empty());
        assert_eq!(stream.state.lock().unwrap().frames, 4800);
        let packets = stream.read(11_000_000).unwrap();
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].samples, vec![0.25; 9600]);
        assert_eq!(stream.state.lock().unwrap().frames, 0);
        stream.stop().unwrap();
        done.try_recv().unwrap();
    }
    #[test]
    fn existing_audio_keeps_running_while_a_candidate_is_blocked_then_rejected() {
        struct Running {
            tick: mpsc::Sender<()>,
            frames: u64,
            owner: Rc<std::thread::ThreadId>,
        }
        impl Source for Running {
            fn read(&mut self) -> HostResult<Vec<Packet>> {
                assert_eq!(*self.owner, std::thread::current().id());
                self.tick.send(()).unwrap();
                let timestamp = self.frames * 10_000_000 / 48000;
                self.frames += 1;
                Ok(vec![Packet {
                    timestamp,
                    samples: vec![0.25, -0.25],
                    discontinuity: false,
                }])
            }
            fn stop(self) -> HostResult<()> {
                Ok(())
            }
        }
        let (tick, ticks) = mpsc::channel();
        let old = Stream::spawn(move || {
            Ok(Running {
                tick,
                frames: 0,
                owner: Rc::new(std::thread::current().id()),
            })
        })
        .unwrap();
        ticks.recv_timeout(Duration::from_secs(2)).unwrap();
        old.arm().unwrap();
        let (release, blocked) = mpsc::channel();
        let (started, preparing) = mpsc::channel();
        let candidate = Stream::spawn::<Fake>(move || {
            started.send(()).unwrap();
            blocked.recv().unwrap();
            Err(HostError::new("TARGET_UNAVAILABLE", "candidate"))
        })
        .unwrap();
        preparing.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(!candidate.ready().unwrap());
        for _ in 0..5 {
            ticks.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        assert!(!old.read(u64::MAX).unwrap().is_empty());
        release.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !candidate.is_finished() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(candidate.ready().unwrap_err().code, "TARGET_UNAVAILABLE");
        ticks.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(old.ready().unwrap());
        old.stop().unwrap();
        candidate.stop().unwrap();
    }
}

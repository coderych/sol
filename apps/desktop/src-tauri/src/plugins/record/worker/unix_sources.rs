use super::super::{
    audio::Capture,
    mix::{Mixer, Track as Kind},
};
use super::{Tracks, audio_thread::Stream};
use crate::error::{HostError, HostResult};

struct Prepared {
    streams: [Option<Stream>; 2],
    replace: [bool; 2],
    error: Option<HostError>,
}
impl Prepared {
    fn request_stop(&self) {
        for stream in self.streams.iter().flatten() {
            stream.request_stop();
        }
    }
}

pub(super) struct Sources {
    streams: [Option<Stream>; 2],
    preparing: Option<Prepared>,
    retiring: Vec<Stream>,
    pub healthy: bool,
}
impl Sources {
    pub fn authorize(tracks: &Tracks) -> HostResult<()> {
        #[cfg(target_os = "macos")]
        if tracks.microphone.enabled {
            super::super::audio::authorize_microphone()?;
        }
        #[cfg(target_os = "linux")]
        let _ = tracks;
        Ok(())
    }
    pub fn new(tracks: &Tracks, active: &impl Fn() -> HostResult<()>) -> HostResult<Self> {
        let mut sources = Self {
            streams: [None, None],
            preparing: None,
            retiring: Vec::new(),
            healthy: true,
        };
        sources.prepare(tracks, None);
        while !sources.ready()? {
            active()?;
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        active()?;
        sources.commit()?;
        Ok(sources)
    }
    pub fn prepare(&mut self, next: &Tracks, previous: Option<&Tracks>) {
        debug_assert!(self.preparing.is_none());
        let mut prepared = Prepared {
            streams: [None, None],
            replace: [false; 2],
            error: None,
        };
        for (index, (kind, track)) in [
            (Kind::System, &next.system_audio),
            (Kind::Microphone, &next.microphone),
        ]
        .into_iter()
        .enumerate()
        {
            let old = previous.map(|tracks| {
                if index == 0 {
                    &tracks.system_audio
                } else {
                    &tracks.microphone
                }
            });
            prepared.replace[index] = old
                .is_none_or(|old| old.enabled != track.enabled || old.device_id != track.device_id);
            if prepared.replace[index] && track.enabled {
                let id = track.device_id.clone();
                match Stream::spawn(move || Capture::new(kind, id.as_deref())) {
                    Ok(stream) => prepared.streams[index] = Some(stream),
                    Err(error) => {
                        prepared.error = Some(error);
                        break;
                    }
                }
            }
        }
        self.preparing = Some(prepared);
    }
    pub fn ready(&self) -> HostResult<bool> {
        let prepared = self.preparing.as_ref().unwrap();
        if let Some(error) = &prepared.error {
            return Err(error.clone());
        }
        let mut ready = true;
        for stream in prepared.streams.iter().flatten() {
            ready &= stream.ready()?;
        }
        Ok(ready)
    }
    pub fn commit(&mut self) -> HostResult<[bool; 2]> {
        if !self.ready()? {
            return Err(HostError::new("PROVIDER_ERROR", "音源尚未准备完成"));
        }
        // Recheck both candidates before touching an existing stream. Unarmed candidates
        // continuously validate and discard PCM while the other device is being opened.
        for stream in self.preparing.as_ref().unwrap().streams.iter().flatten() {
            stream.arm()?;
        }
        let mut prepared = self.preparing.take().unwrap();
        for index in 0..2 {
            if prepared.replace[index] {
                if let Some(old) = self.streams[index].take() {
                    old.request_stop();
                    self.retiring.push(old);
                }
                self.streams[index] = prepared.streams[index].take();
            }
        }
        Ok(prepared.replace)
    }
    pub fn abort(&mut self) {
        if let Some(mut prepared) = self.preparing.take() {
            prepared.request_stop();
            self.retiring
                .extend(prepared.streams.iter_mut().filter_map(Option::take));
        }
    }
    pub fn cleanup(&mut self) -> HostResult<()> {
        let mut index = 0;
        while index < self.retiring.len() {
            if self.retiring[index].is_finished() {
                if let Err(error) = self.retiring.swap_remove(index).stop() {
                    self.healthy = false;
                    return Err(error);
                }
            } else {
                index += 1;
            }
        }
        Ok(())
    }
    pub fn busy(&self) -> bool {
        !self.retiring.is_empty()
    }
    pub fn read(&mut self, mixer: &mut Mixer) -> HostResult<()> {
        self.cleanup()?;
        for (index, stream) in self.streams.iter().enumerate() {
            if let Some(stream) = stream {
                for packet in stream.read(mixer.limit())? {
                    mixer.push(
                        if index == 0 {
                            Kind::System
                        } else {
                            Kind::Microphone
                        },
                        packet,
                    )?;
                }
            }
        }
        Ok(())
    }
    pub fn stop(mut self) -> HostResult<()> {
        self.request_stop();
        self.abort();
        self.retiring
            .extend(self.streams.iter_mut().filter_map(Option::take));
        let mut error = None;
        for stream in self.retiring.drain(..) {
            if let Err(failed) = stream.stop() {
                error.get_or_insert(failed);
            }
        }
        error.map_or(Ok(()), Err)
    }
    fn request_stop(&self) {
        if let Some(prepared) = &self.preparing {
            prepared.request_stop();
        }
        for stream in self.streams.iter().flatten().chain(&self.retiring) {
            stream.request_stop();
        }
    }
}
impl Drop for Sources {
    fn drop(&mut self) {
        self.request_stop();
    }
}

use crate::error::{HostError, HostResult};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug)]
pub enum Track {
    System,
    Microphone,
}
impl Track {
    fn index(self) -> usize {
        match self {
            Self::System => 0,
            Self::Microphone => 1,
        }
    }
}
pub struct Packet {
    pub timestamp: u64,
    pub samples: Vec<f32>,
    pub discontinuity: bool,
}
struct Segment {
    start: u64,
    samples: Vec<f32>,
}
impl Segment {
    fn end(&self) -> u64 {
        self.start + self.samples.len() as u64 / 2
    }
}
pub struct Mixer {
    origin: u64,
    base: u64,
    cursor: u64,
    tracks: [VecDeque<Segment>; 2],
}
fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "音频时间轴、样本或音量无效")
}
impl Mixer {
    pub fn new(origin: u64) -> Self {
        Self {
            origin,
            base: 0,
            cursor: 0,
            tracks: Default::default(),
        }
    }
    pub fn reset(&mut self, origin: u64) {
        self.origin = origin;
        self.base = self.cursor;
        self.tracks = Default::default();
    }
    pub fn clear(&mut self, track: Track) {
        self.tracks[track.index()].clear();
    }
    #[cfg(any(target_os = "macos", target_os = "linux", test))]
    pub fn limit(&self) -> u64 {
        self.origin
            .saturating_add((self.cursor - self.base + 48000) * 10_000_000 / 48000)
    }
    pub fn push(&mut self, track: Track, packet: Packet) -> HostResult<()> {
        if packet.samples.is_empty()
            || !packet.samples.len().is_multiple_of(2)
            || packet.samples.len() > 96000
            || packet.samples.iter().any(|value| !value.is_finite())
        {
            return Err(invalid());
        }
        let position = (i128::from(packet.timestamp) - i128::from(self.origin)) * 48000
            / 10_000_000
            + i128::from(self.base);
        let count = packet.samples.len() / 2;
        if position + count as i128 <= i128::from(self.cursor) {
            return Ok(());
        }
        let retained = position.max(i128::from(self.cursor));
        let start = u64::try_from(retained).map_err(|_| invalid())?;
        let skip = usize::try_from(retained - position).map_err(|_| invalid())?;
        let queue = &mut self.tracks[track.index()];
        if queue.back().is_some_and(|previous| previous.start > start) {
            return Err(HostError::new("PROVIDER_ERROR", "音源时间戳倒退"));
        }
        let overlap = queue
            .back()
            .map_or(0, |previous| previous.end().saturating_sub(start))
            as usize;
        let skip = skip.saturating_add(overlap).min(count);
        if skip == count {
            return Ok(());
        }
        let start = start.checked_add(overlap as u64).ok_or_else(invalid)?;
        if start
            .saturating_add((count - skip) as u64)
            .saturating_sub(self.cursor)
            > 48000
        {
            return Err(HostError::new("QUOTA_EXCEEDED", "混音缓冲超过一秒"));
        }
        queue.push_back(Segment {
            start,
            samples: packet.samples[skip * 2..].to_vec(),
        });
        Ok(())
    }
    pub fn render(
        &mut self,
        until: u64,
        enabled: [bool; 2],
        volumes: [f32; 2],
    ) -> HostResult<Vec<f32>> {
        if until < self.cursor
            || until - self.cursor > 48000
            || volumes
                .iter()
                .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
        {
            return Err(invalid());
        }
        let mut output = Vec::with_capacity((until - self.cursor) as usize * 2);
        while self.cursor < until {
            let mut mixed = [0f32; 2];
            for (index, queue) in self.tracks.iter_mut().enumerate() {
                while queue
                    .front()
                    .is_some_and(|segment| segment.end() <= self.cursor)
                {
                    queue.pop_front();
                }
                if enabled[index]
                    && let Some(segment) =
                        queue.front().filter(|segment| segment.start <= self.cursor)
                {
                    let offset = (self.cursor - segment.start) as usize * 2;
                    for (channel, sample) in mixed.iter_mut().enumerate() {
                        *sample += segment.samples[offset + channel] * volumes[index];
                    }
                }
            }
            output.extend(mixed.map(|value| value.clamp(-1., 1.)));
            self.cursor += 1;
        }
        Ok(output)
    }
    pub fn position(&self) -> u64 {
        self.cursor
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer_limit_tracks_the_consumed_cursor_and_rebases_after_pause() {
        let mut mixer = Mixer::new(50_000_000);
        assert_eq!(mixer.limit(), 60_000_000);
        mixer.render(43200, [false; 2], [1.; 2]).unwrap();
        assert_eq!(mixer.limit(), 69_000_000);
        mixer.reset(90_000_000);
        assert_eq!(mixer.limit(), 100_000_000);
    }
    fn packet(timestamp: u64, samples: &[f32]) -> Packet {
        Packet {
            timestamp,
            samples: samples.into(),
            discontinuity: false,
        }
    }
    #[test]
    fn qpc_alignment_independent_tracks_volume_and_clipping_keep_stereo_samples() {
        let mut mixer = Mixer::new(1_000_000);
        mixer
            .push(
                Track::System,
                packet(1_000_000, &[0.8, -0.8, 0.8, -0.8, 0.8, -0.8, 0.8, -0.8]),
            )
            .unwrap();
        mixer
            .push(
                Track::Microphone,
                packet(1_000_417, &[0.8, -0.8, 0.8, -0.8]),
            )
            .unwrap();
        assert_eq!(
            mixer.render(3, [true, true], [0.5, 1.]).unwrap(),
            vec![0.4, -0.4, 0.4, -0.4, 1., -1.]
        );
        assert_eq!(
            mixer.render(4, [false, true], [0.5, 0.25]).unwrap(),
            vec![0.2, -0.2]
        );
        assert_eq!(
            mixer.render(5, [true, true], [1., 1.]).unwrap(),
            vec![0., 0.]
        );
    }
    #[test]
    fn pause_rebases_capture_clock_without_inserting_audio_or_replaying_old_packets() {
        let mut mixer = Mixer::new(1_000_000);
        mixer
            .push(Track::System, packet(1_000_000, &[0.1, 0.2, 0.3, 0.4]))
            .unwrap();
        assert_eq!(
            mixer.render(1, [true, false], [1., 1.]).unwrap(),
            vec![0.1, 0.2]
        );
        mixer.reset(90_000_000);
        mixer
            .push(Track::Microphone, packet(90_000_000, &[0.5, 0.6]))
            .unwrap();
        assert_eq!(
            mixer.render(2, [true, true], [1., 1.]).unwrap(),
            vec![0.5, 0.6]
        );
        assert_eq!(mixer.position(), 2);
    }
    #[test]
    fn replacing_one_device_discards_its_future_samples_without_losing_the_other_track() {
        let mut mixer = Mixer::new(10_000);
        mixer
            .push(Track::System, packet(10_000, &[0.1, 0.2, 0.9, 0.9]))
            .unwrap();
        mixer
            .push(Track::Microphone, packet(10_000, &[0.3, 0.4, 0.5, 0.6]))
            .unwrap();
        mixer.render(1, [true, true], [1., 1.]).unwrap();
        mixer.clear(Track::System);
        mixer
            .push(Track::System, packet(10_209, &[0.1, 0.2]))
            .unwrap();
        assert_eq!(
            mixer.render(2, [true, true], [1., 1.]).unwrap(),
            vec![0.6, 0.8]
        );
    }
    #[test]
    fn packet_overlap_is_deduplicated_and_invalid_buffers_do_not_change_audio() {
        let mut mixer = Mixer::new(10_000);
        mixer
            .push(Track::System, packet(10_000, &[0.1, 0.2, 0.3, 0.4]))
            .unwrap();
        mixer
            .push(Track::System, packet(10_209, &[0.9, 0.9, 0.5, 0.6]))
            .unwrap();
        assert!(
            mixer
                .push(Track::System, packet(20_000_000, &[0.7, 0.8]))
                .is_err()
        );
        assert!(
            mixer
                .push(Track::Microphone, packet(10_000, &[f32::NAN, 0.]))
                .is_err()
        );
        assert_eq!(
            mixer.render(3, [true, false], [1., 1.]).unwrap(),
            vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6]
        );
    }
}

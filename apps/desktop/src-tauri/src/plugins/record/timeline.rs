use super::invalid;
use crate::error::{HostError, HostResult};

// 视频与音频都由同一个 QPC（100 ns）驱动，暂停后以已封装的视频末尾续接。
pub(super) struct Timeline {
    fps: u32,
    origin: u64,
    base: u64,
    frames: u64,
    audio: u64,
}
impl Timeline {
    pub fn new(fps: u32, origin: u64) -> HostResult<Self> {
        if !(1..=60).contains(&fps) {
            return Err(invalid());
        }
        Ok(Self {
            fps,
            origin,
            base: 0,
            frames: 0,
            audio: 0,
        })
    }
    pub fn end(&self) -> u64 {
        self.frames * 10_000_000 / u64::from(self.fps)
    }
    pub fn resume(&mut self, origin: u64) {
        self.origin = origin;
        self.base = self.end();
    }
    pub fn next(&self, now: u64) -> HostResult<Option<(u64, u64)>> {
        let elapsed = now
            .checked_sub(self.origin)
            .ok_or_else(|| HostError::new("PROVIDER_ERROR", "录制时钟倒退"))?;
        let end = (self.frames + 1)
            .checked_mul(10_000_000)
            .ok_or_else(invalid)?
            / u64::from(self.fps);
        if self.base.saturating_add(elapsed) < end {
            return Ok(None);
        }
        // Waiting for the next frame's deadline is not encoder backlog (notably at 1 fps).
        if self.base.saturating_add(elapsed).saturating_sub(end) > 10_000_000 {
            return Err(HostError::new("QUOTA_EXCEEDED", "视频编码积压超过一秒"));
        }
        Ok(Some((self.end(), end - self.end())))
    }
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn until_next(&self, now: u64) -> HostResult<Option<std::time::Duration>> {
        let elapsed = now
            .checked_sub(self.origin)
            .ok_or_else(|| HostError::new("PROVIDER_ERROR", "录制时钟倒退"))?;
        let end = (self.frames + 1)
            .checked_mul(10_000_000)
            .ok_or_else(invalid)?
            / u64::from(self.fps);
        let current = self.base.saturating_add(elapsed);
        if current >= end {
            Ok(None)
        } else {
            Ok(Some(std::time::Duration::from_nanos((end - current) * 100)))
        }
    }
    pub fn video_written(&mut self) {
        self.frames += 1;
    }
    pub fn audio_range(&self, drain: bool) -> (u64, u64) {
        let end = self.end().saturating_sub(if drain { 0 } else { 1_000_000 });
        (self.audio, (end * 48000 / 10_000_000).max(self.audio))
    }
    pub fn audio_written(&mut self, end: u64) {
        self.audio = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_fps_accepts_a_slightly_late_tick_but_bounds_overdue_encoding() {
        let mut clock = Timeline::new(1, 0).unwrap();
        assert_eq!(clock.next(9_999_999).unwrap(), None);
        assert_eq!(clock.next(10_020_000).unwrap(), Some((0, 10_000_000)));
        assert_eq!(clock.next(20_000_001).unwrap_err().code, "QUOTA_EXCEEDED");
        clock.video_written();
        assert_eq!(
            clock.next(20_020_000).unwrap(),
            Some((10_000_000, 10_000_000))
        );
    }
    #[test]
    fn rational_timestamps_do_not_drift_and_pause_does_not_add_samples() {
        let mut clock = Timeline::new(30, 50_000_000).unwrap();
        for index in 0..300 {
            let (start, duration) = clock
                .next(50_000_000 + (index + 1) * 10_000_000 / 30)
                .unwrap()
                .unwrap();
            assert_eq!(start, index * 10_000_000 / 30);
            assert_eq!(start + duration, (index + 1) * 10_000_000 / 30);
            clock.video_written();
            let (from, until) = clock.audio_range(false);
            assert!(until >= from);
            clock.audio_written(until);
        }
        assert_eq!(clock.end(), 100_000_000);
        assert_eq!(clock.audio_range(true).1, 480_000);
        clock.audio_written(480_000);
        clock.resume(900_000_000);
        assert_eq!(clock.next(900_000_000).unwrap(), None);
        assert_eq!(
            clock.next(900_333_333).unwrap(),
            Some((100_000_000, 333_333))
        );
        assert_eq!(clock.audio_range(true), (480_000, 480_000));
        assert_eq!(clock.next(899_999_999).unwrap_err().code, "PROVIDER_ERROR");
        assert_eq!(clock.next(920_000_000).unwrap_err().code, "QUOTA_EXCEEDED");
    }
}

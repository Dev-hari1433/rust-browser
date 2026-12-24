//! How smoothly pages are drawn. Process-wide, as there is only one engine.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// About four seconds at 120 Hz.
const RECENT_FRAMES: usize = 512;
/// A longer pause means that nothing was moving, not that a frame was late.
const PAUSE: Duration = Duration::from_millis(250);
const DEFAULT_REFRESH_MICROS: u32 = 16_667;

/// Times between frames that directly followed each other, as during scrolling. A page
/// that animates at a lower rate on purpose also counts as slow.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Performance {
    pub frames: u64,
    /// Frames that came at least half a screen refresh late.
    pub slow_frames: u64,
    pub median_frame_micros: u32,
    pub p95_frame_micros: u32,
    pub refresh_period_micros: u32,
    /// When the first frame was drawn, for measuring the start.
    pub first_frame: Option<Instant>,
}

pub(crate) struct Stats(Mutex<Frames>);

pub(crate) static STATS: Stats = Stats(Mutex::new(Frames::new()));

struct Frames {
    total: Performance,
    last: Option<Instant>,
    recent: [u32; RECENT_FRAMES],
    recorded: usize,
}

impl Frames {
    const fn new() -> Self {
        let total = Performance {
            frames: 0,
            slow_frames: 0,
            median_frame_micros: 0,
            p95_frame_micros: 0,
            refresh_period_micros: DEFAULT_REFRESH_MICROS,
            first_frame: None,
        };
        Self { total, last: None, recent: [0; RECENT_FRAMES], recorded: 0 }
    }

    fn drawn(&mut self, now: Instant) {
        self.total.frames += 1;
        self.total.first_frame.get_or_insert(now);
        let Some(last) = self.last.replace(now) else { return };
        let interval = now.saturating_duration_since(last);
        if interval > PAUSE {
            return;
        }
        let micros = interval.as_micros() as u32;
        if micros > self.total.refresh_period_micros * 3 / 2 {
            self.total.slow_frames += 1;
        }
        self.recent[self.recorded % RECENT_FRAMES] = micros;
        self.recorded += 1;
    }

    fn summary(&self) -> Performance {
        let mut recent = self.recent[..self.recorded.min(RECENT_FRAMES)].to_vec();
        recent.sort_unstable();
        let at = |percent: usize| recent.get(recent.len() * percent / 100).copied().unwrap_or(0);
        Performance { median_frame_micros: at(50), p95_frame_micros: at(95), ..self.total }
    }
}

impl Stats {
    fn with<T>(&self, action: impl FnOnce(&mut Frames) -> T) -> T {
        action(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn drawn(&self) {
        let now = Instant::now();
        self.with(|frames| frames.drawn(now));
    }

    /// The next frame starts something new and is not late.
    pub fn pause(&self) {
        self.with(|frames| frames.last = None);
    }

    #[cfg_attr(not(target_os = "android"), expect(dead_code))]
    pub fn set_refresh_period(&self, micros: u32) {
        self.with(|frames| frames.total.refresh_period_micros = micros);
    }

    pub fn summary(&self) -> Performance {
        self.with(|frames| frames.summary())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_frames_are_told_apart_from_pauses() {
        let mut frames = Frames::new();
        let mut now = Instant::now();
        let mut draw = |frames: &mut Frames, millis| {
            now += Duration::from_millis(millis);
            frames.drawn(now);
        };
        assert_eq!(frames.summary().first_frame, None);
        for _ in 0..95 {
            draw(&mut frames, 16);
        }
        for _ in 0..10 {
            draw(&mut frames, 40);
        }
        draw(&mut frames, 5_000);
        let summary = frames.summary();
        assert_eq!((summary.frames, summary.slow_frames), (106, 10));
        assert_eq!((summary.median_frame_micros, summary.p95_frame_micros), (16_000, 40_000));
    }
}

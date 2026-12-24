//! Application-level motion policy and clocks built on top of GPUI animation primitives.
//!
//! GPUI owns element animation and frame delivery. This module owns the shared
//! timing vocabulary and stateful clock behavior so independent surfaces do not
//! invent conflicting durations or motion policies.

use std::time::{Duration, Instant};

use gpui_kit::App;

pub(crate) const SHORT: Duration = Duration::from_millis(140);
pub(crate) const STANDARD: Duration = Duration::from_millis(160);
pub(crate) const MOVE: Duration = Duration::from_millis(300);
pub(crate) const FEEDBACK: Duration = Duration::from_millis(240);
pub(crate) const PANEL_IN: Duration = Duration::from_millis(220);
pub(crate) const FRAME: Duration = Duration::from_millis(16);

/// Whether application-managed transitions should run for this app context.
pub(crate) fn enabled(cx: &App) -> bool {
    !cx.reduce_motion()
}

/// A monotonic animation clock that can be reversed without jumping.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock {
    started: Instant,
    duration: Duration,
    reversed: bool,
}

impl Clock {
    pub(crate) fn new(duration: Duration) -> Self {
        Self {
            started: Instant::now(),
            duration,
            reversed: false,
        }
    }

    pub(crate) fn progress(self) -> f32 {
        self.progress_at(Instant::now())
    }

    pub(crate) fn progress_at(self, now: Instant) -> f32 {
        let linear = if self.duration.is_zero() {
            1.
        } else {
            now.saturating_duration_since(self.started).as_secs_f32() / self.duration.as_secs_f32()
        }
        .clamp(0., 1.);
        let eased = ease_out(linear);
        if self.reversed { 1. - eased } else { eased }
    }

    pub(crate) fn done(self) -> bool {
        self.done_at(Instant::now())
    }

    pub(crate) fn done_at(self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) >= self.duration
    }

    /// Reverse from the currently visible progress instead of restarting at an endpoint.
    pub fn reversed_at(self, now: Instant) -> Self {
        let current = self.progress_at(now);
        let reversed = !self.reversed;
        let linear = if reversed {
            ease_out_inverse(1. - current)
        } else {
            ease_out_inverse(current)
        };
        let elapsed = self.duration.mul_f32(linear);
        Self {
            started: now.checked_sub(elapsed).unwrap_or(now),
            duration: self.duration,
            reversed,
        }
    }
}

pub(crate) fn ease_out(progress: f32) -> f32 {
    1. - (1. - progress.clamp(0., 1.)).powi(3)
}

fn ease_out_inverse(progress: f32) -> f32 {
    1. - (1. - progress.clamp(0., 1.)).cbrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> Instant {
        Instant::now()
    }

    #[test]
    fn clock_starts_at_zero_and_ends_at_one() {
        let start = start();
        let clock = Clock {
            started: start,
            duration: Duration::from_millis(200),
            reversed: false,
        };
        assert_eq!(clock.progress_at(start), 0.);
        assert_eq!(clock.progress_at(start + Duration::from_millis(200)), 1.);
    }

    #[test]
    fn reversed_clock_preserves_visible_progress() {
        let start = start();
        let clock = Clock {
            started: start,
            duration: Duration::from_millis(200),
            reversed: false,
        };
        let now = start + Duration::from_millis(80);
        let before = clock.progress_at(now);
        let reversed = clock.reversed_at(now);
        let after = reversed.progress_at(now);
        assert!((before - after).abs() < 0.0001);
        assert!(reversed.progress_at(now + Duration::from_millis(200)) < before);
    }

    #[test]
    fn ease_out_is_monotonic_and_clamped() {
        let values = [
            ease_out(-1.),
            ease_out(0.),
            ease_out(0.5),
            ease_out(1.),
            ease_out(2.),
        ];
        assert_eq!(values[0], 0.);
        assert_eq!(values[4], 1.);
        assert!(values.windows(2).all(|pair| pair[0] <= pair[1]));
    }
}

use super::{NotificationPosition, PRIORITY, Popup, bottom};
#[cfg(windows)]
use crate::native::preview::NotificationMotion;
#[cfg(not(windows))]
use crate::native::window::NotificationMotion;
use crate::{design_system::MOTION_STANDARD, motion::SHORT};
use anyhow::Result;
use gpui_kit::{Context, Task, Window, base::ToastTransitionStatus};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

const SLIDE: Duration = SHORT;
const STEP: Duration = Duration::from_nanos(1_000_000_000 / 60);

pub(super) struct Surface {
    window: NotificationMotion,
    travel: (f32, f32),
    last_frame: Cell<Option<(i32, i32, u8)>>,
    pub native_frame: bool,
}

impl Surface {
    pub(super) fn new(
        handle: isize,
        position: NotificationPosition,
        scale: f32,
        native_frame: bool,
        reduced: bool,
    ) -> Result<Self> {
        use NotificationPosition::*;
        let distance = 36. * scale;
        let x = match position {
            TopLeft | BottomLeft => -distance,
            TopCenter | BottomCenter => 0.,
            TopRight | BottomRight => distance,
        };
        let y = if bottom(position) {
            distance
        } else {
            -distance
        };
        let surface = Self {
            window: NotificationMotion::new(handle)?,
            travel: (x, y),
            last_frame: Cell::new(None),
            native_frame,
        };
        if !reduced {
            surface.place(0.)?;
        }
        Ok(surface)
    }

    fn place(&self, opacity: f32) -> Result<()> {
        let offset = |travel: f32| (travel * (1. - opacity)).round() as i32;
        let frame = (
            offset(self.travel.0),
            offset(self.travel.1),
            (opacity.clamp(0., 1.) * 255.).round() as u8,
        );
        if self.last_frame.get() == Some(frame) {
            return Ok(());
        }
        self.window.apply(frame.0, frame.1, opacity)?;
        self.last_frame.set(Some(frame));
        Ok(())
    }
}

pub(super) struct Playback {
    pub surface: Rc<Surface>,
    pub generation: u64,
    clock: Clock,
    _task: Task<()>,
}

#[derive(Clone, Copy)]
struct Clock {
    started: Instant,
    duration: Duration,
    initial_opacity: f32,
    reduced: bool,
}

pub(super) struct Frame {
    pub status: ToastTransitionStatus,
    opacity: f32,
    pub remaining: f32,
}

impl Playback {
    pub(super) fn start(
        surface: Rc<Surface>,
        generation: u64,
        duration: Duration,
        initial_opacity: f32,
        window: &Window,
        cx: &mut Context<Popup>,
    ) -> Self {
        let clock = Clock {
            started: Instant::now(),
            duration,
            initial_opacity,
            reduced: cx.reduce_motion(),
        };
        let deadline = clock.started + duration;
        PRIORITY.set(PRIORITY.get().started(generation, deadline));
        let moving = surface.clone();
        // Native moves can synchronously dispatch window messages. Only perform
        // them on the foreground executor, outside any GPUI window borrow.
        let task = cx.spawn_in(window, async move |_, cx| {
            let mut previous = None;
            loop {
                let now = Instant::now();
                if now >= deadline {
                    let _ = cx.update(|window, _| window.remove_window());
                    break;
                }
                let frame = clock.at(now);
                if previous != Some(frame.opacity) {
                    if let Err(error) = moving.place(frame.opacity) {
                        tracing::warn!(%error, "Could not position desktop notification");
                        PRIORITY.set(PRIORITY.get().closed(generation));
                        let _ = cx.update(|window, _| window.remove_window());
                        break;
                    }
                    previous = Some(frame.opacity);
                }
                // Sleep through the stationary interval. Keep a real deadline
                // even when the compositor stops requesting animation frames.
                let wake = if clock.reduced {
                    let seconds = now.duration_since(clock.started).as_secs() + 1;
                    clock.started + Duration::from_secs(seconds)
                } else if frame.status == ToastTransitionStatus::Present {
                    deadline - SLIDE
                } else {
                    now + STEP
                };
                cx.background_executor()
                    .timer(wake.min(deadline).saturating_duration_since(Instant::now()))
                    .await;
                if clock.reduced
                    && wake < deadline
                    && cx.update(|window, _| window.refresh()).is_err()
                {
                    break;
                }
            }
        });
        Self {
            surface,
            generation,
            clock,
            _task: task,
        }
    }

    pub(super) fn renew(
        &mut self,
        generation: u64,
        duration: Duration,
        window: &Window,
        cx: &mut Context<Popup>,
    ) {
        // Continue from the current position, even when reversing a closing toast.
        let opacity = self.clock.at(Instant::now()).opacity;
        *self = Self::start(
            self.surface.clone(),
            generation,
            duration,
            opacity,
            window,
            cx,
        );
    }

    pub(super) fn sample(&self, window: &Window) -> Frame {
        let now = Instant::now();
        let mut frame = self.clock.at(now);
        if !self.clock.reduced && frame.remaining > 0. {
            // ProgressCircle requests frames while its value transition is
            // active. Request only the boundary frame for the next endpoint;
            // stationary notifications no longer redraw at 60 FPS.
            let elapsed = now.duration_since(self.clock.started);
            let steps = self.clock.duration.as_millis() / MOTION_STANDARD.as_millis();
            let target = if elapsed < STEP {
                0
            } else {
                1 + elapsed.as_millis() / MOTION_STANDARD.as_millis()
            };
            if frame.status != ToastTransitionStatus::Present || countdown_tick_due(elapsed, target)
            {
                window.request_animation_frame();
            }
            frame.remaining = steps.saturating_sub(target) as f32 / steps as f32;
        }
        frame
    }
}

impl Clock {
    fn at(self, now: Instant) -> Frame {
        use ToastTransitionStatus::{Ending, Present, Starting};
        let elapsed = now.duration_since(self.started);
        let left = self.duration.saturating_sub(elapsed);
        let ease = |time: Duration| (1. - time.as_secs_f32() / SLIDE.as_secs_f32()).powi(3);
        let (status, opacity) = if self.reduced {
            (Present, 1.)
        } else if left <= SLIDE {
            (Ending, ease(SLIDE - left))
        } else if elapsed < SLIDE && self.initial_opacity < 1. {
            (Starting, 1. - (1. - self.initial_opacity) * ease(elapsed))
        } else {
            (Present, 1.)
        };
        let remaining = if self.reduced {
            left.as_secs_f32().ceil()
        } else {
            left.as_secs_f32()
        } / self.duration.as_secs_f32();
        Frame {
            status,
            opacity,
            remaining,
        }
    }
}

fn countdown_tick_due(elapsed: Duration, target: u128) -> bool {
    let next_target = if target == 0 {
        STEP
    } else {
        MOTION_STANDARD.mul_f32(target as f32)
    };
    elapsed.saturating_add(STEP) >= next_target
}

#[cfg(test)]
mod tests {
    use super::{Clock, Duration, Instant, SLIDE};

    #[test]
    fn countdown_and_exit_share_the_deadline_even_after_a_skipped_frame() {
        let started = Instant::now();
        for seconds in [2, 3, 5] {
            let duration = Duration::from_secs(seconds);
            let clock = Clock {
                started,
                duration,
                initial_opacity: 0.,
                reduced: false,
            };
            let sample = |elapsed: Duration| clock.at(started + elapsed);
            assert_eq!(sample(Duration::ZERO).opacity, 0.);
            assert_eq!(sample(SLIDE).opacity, 1.);
            assert_eq!(sample(duration / 2).remaining, 0.5);
            let leaving = sample(duration - SLIDE / 2);
            assert!(leaving.opacity > 0. && leaving.opacity < 1.);
            let renewed = Clock {
                initial_opacity: leaving.opacity,
                ..clock
            }
            .at(started);
            assert_eq!(renewed.opacity, leaving.opacity);
            assert_eq!(renewed.remaining, 1.);
            let expired = sample(duration + SLIDE);
            assert_eq!((expired.opacity, expired.remaining), (0., 0.));
        }
    }

    #[test]
    fn reduced_motion_keeps_the_toast_still_and_counts_whole_seconds() {
        let started = Instant::now();
        let clock = Clock {
            started,
            duration: Duration::from_secs(2),
            initial_opacity: 0.,
            reduced: true,
        };
        let sample = |ms| clock.at(started + Duration::from_millis(ms));
        assert_eq!(sample(0).opacity, 1.);
        assert_eq!(sample(999).remaining, 1.);
        assert_eq!(sample(1000).remaining, 0.5);
        assert_eq!(sample(1999).opacity, 1.);
        assert_eq!(sample(2000).remaining, 0.);
    }

    #[test]
    fn stationary_countdown_requests_only_its_next_endpoint_frame() {
        assert!(!super::countdown_tick_due(Duration::from_millis(300), 2));
        assert!(super::countdown_tick_due(Duration::from_millis(390), 2));
        assert!(super::countdown_tick_due(Duration::from_millis(5), 0));
    }
}

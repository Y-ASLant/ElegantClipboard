use std::time::Instant;

use super::*;

const SMOOTHING_SECONDS: f32 = 0.11;
const SETTLE_DISTANCE: f32 = 0.5;
const MAX_FRAME_SECONDS: f32 = 0.1;
/// One wheel notch moves at most one viewport page, keeping a little overlap.
const PAGE_MIN_FRACTION: f32 = 0.875;
const PAGE_MAX_OVERLAP: f32 = 40.0;

#[derive(Clone, Copy)]
struct ScrollAnimation {
    target: Pixels,
    last_offset: Pixels,
    last_frame_at: Instant,
}

#[derive(Default)]
pub(super) struct SmoothScroll {
    animation: Option<ScrollAnimation>,
    frame_scheduled: bool,
    touch_gesture_active: bool,
}

impl SmoothScroll {
    pub(super) fn reset(&mut self) {
        self.animation = None;
        self.frame_scheduled = false;
    }

    pub(super) fn handle_wheel(
        &mut self,
        scroll: &ScrollHandle,
        event: &ScrollEvent,
        window: &Window,
        animations_enabled: bool,
    ) -> bool {
        self.track_touch_phase(event.touch_phase);
        let mut delta = vertical_wheel_delta(
            event.delta.pixel_delta(window.line_height()),
            event.modifiers.shift,
        );
        if delta.is_zero() {
            return false;
        }
        let touch_gesture = event.delta.precise() && self.touch_gesture_active;
        if !touch_gesture {
            let page = page_step(scroll.bounds().size.height);
            delta = delta.clamp(-page, page);
        }

        let current_offset = scroll.offset();
        let current = current_offset.y;
        let max_offset = scroll.max_offset().y;
        let should_smooth = animations_enabled && !touch_gesture;
        let target = if should_smooth {
            let target = self
                .animation
                .filter(|animation| animation.last_offset == current)
                .map(|animation| animation.target)
                .unwrap_or(current);
            (target + delta).clamp(-max_offset, px(0.))
        } else {
            (current + delta).clamp(-max_offset, px(0.))
        };

        if should_smooth {
            let last_frame_at = self
                .animation
                .filter(|animation| animation.last_offset == current)
                .map(|animation| animation.last_frame_at)
                .unwrap_or_else(Instant::now);
            self.animation = Some(ScrollAnimation {
                target,
                last_offset: current,
                last_frame_at,
            });
            self.schedule_next_frame(window);
        } else {
            scroll.set_offset(point(current_offset.x, target));
            self.animation = None;
        }
        true
    }

    pub(super) fn advance(&mut self, scroll: &ScrollHandle, window: &Window) {
        self.frame_scheduled = false;
        let Some(mut animation) = self.animation.take() else {
            return;
        };
        let current_offset = scroll.offset();
        let current = current_offset.y;
        if current != animation.last_offset {
            return;
        }

        let max_offset = scroll.max_offset().y;
        animation.target = animation.target.clamp(-max_offset, px(0.));
        let now = Instant::now();
        let elapsed = now
            .saturating_duration_since(animation.last_frame_at)
            .as_secs_f32()
            .min(MAX_FRAME_SECONDS);
        animation.last_frame_at = now;
        let distance = animation.target - current;
        if distance.abs() <= px(SETTLE_DISTANCE) {
            scroll.set_offset(point(current_offset.x, animation.target));
            return;
        }

        let progress = 1.0 - (-elapsed / SMOOTHING_SECONDS).exp();
        let offset = point(current_offset.x, current + distance * progress);
        animation.last_offset = offset.y;
        scroll.set_offset(offset);
        self.animation = Some(animation);
        self.schedule_next_frame(window);
    }

    fn track_touch_phase(&mut self, touch_phase: TouchPhase) {
        match touch_phase {
            TouchPhase::Started => self.touch_gesture_active = true,
            TouchPhase::Ended | TouchPhase::Cancelled => self.touch_gesture_active = false,
            TouchPhase::Moved => {}
        }
    }

    fn schedule_next_frame(&mut self, window: &Window) {
        if self.frame_scheduled {
            return;
        }
        self.frame_scheduled = true;
        // The wheel callback is not inside the view render stack.
        window.on_next_frame(|window, _| window.refresh());
    }
}

/// Shift turns a vertical wheel into a horizontal delta. Put it back on Y.
fn vertical_wheel_delta(delta: Point<Pixels>, shift: bool) -> Pixels {
    if shift && delta.y.is_zero() {
        delta.x
    } else {
        delta.y
    }
}

fn page_step(extent: Pixels) -> Pixels {
    (extent * PAGE_MIN_FRACTION)
        .max(extent - px(PAGE_MAX_OVERLAP))
        .max(px(0.))
}

impl ClipboardView {
    pub(super) fn handle_history_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .list_smooth_scroll
            .handle_wheel(&self.scroll, event, window, !cx.reduce_motion())
        {
            self.scroll_to_top_task = None;
            self.close_hover_preview("history_scrolled", cx);
            cx.stop_propagation();
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SmoothScroll, page_step, vertical_wheel_delta};
    use gpui_kit::{TouchPhase, point, px};

    #[test]
    fn vertical_scrolling_accepts_shift_converted_wheel() {
        let shifted = point(px(-40.), px(0.));
        assert_eq!(vertical_wheel_delta(shifted, true), px(-40.));
        assert_eq!(vertical_wheel_delta(shifted, false), px(0.));
    }

    #[test]
    fn only_touch_gestures_skip_smoothing() {
        let mut scroll = SmoothScroll::default();
        for (touch_phase, active) in [
            (TouchPhase::Moved, false),
            (TouchPhase::Started, true),
            (TouchPhase::Moved, true),
            (TouchPhase::Ended, false),
        ] {
            scroll.track_touch_phase(touch_phase);
            assert_eq!(scroll.touch_gesture_active, active);
        }
    }

    #[test]
    fn page_step_keeps_overlap() {
        assert_eq!(page_step(px(200.)), px(175.));
        assert_eq!(page_step(px(800.)), px(760.));
        assert_eq!(page_step(px(0.)), px(0.));
    }
}

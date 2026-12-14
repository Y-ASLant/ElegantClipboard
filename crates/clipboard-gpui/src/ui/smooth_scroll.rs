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

impl ScrollAnimation {
    fn step(&mut self, elapsed: f32, max_offset: Pixels) -> bool {
        self.target = self.target.clamp(-max_offset, px(0.));
        let distance = self.target - self.last_offset;
        if distance.abs() <= px(SETTLE_DISTANCE) {
            self.last_offset = self.target;
            return false;
        }

        self.last_offset += distance * step_progress(elapsed);
        true
    }
}

#[derive(Default)]
pub(super) struct SmoothScroll {
    animation: Option<ScrollAnimation>,
}

impl SmoothScroll {
    pub(super) fn reset(&mut self) {
        self.animation = None;
    }

    fn handle_wheel(
        &mut self,
        scroll: &ScrollHandle,
        event: &ScrollEvent,
        line_height: Pixels,
        animations_enabled: bool,
    ) -> bool {
        // Pixel scrolling can carry native inertia even without a Started packet.
        if event.source != ScrollSource::Pointer || event.delta.precise() {
            self.reset();
            return false;
        }
        let delta =
            vertical_wheel_delta(event.delta.pixel_delta(line_height), event.modifiers.shift);
        if delta.is_zero() {
            return false;
        }
        let max_offset = scroll.max_offset().y;
        if max_offset <= px(0.) {
            self.reset();
            return false;
        }
        let page = page_step(scroll.bounds().size.height);
        let delta = delta.clamp(-page, page);
        let current_offset = scroll.offset();
        let current = current_offset.y;
        if animations_enabled {
            let pending = self
                .animation
                .filter(|animation| animation.last_offset == current);
            let target = (pending.map_or(current, |animation| animation.target) + delta)
                .clamp(-max_offset, px(0.));
            self.animation = Some(ScrollAnimation {
                target,
                last_offset: current,
                last_frame_at: pending
                    .map_or_else(Instant::now, |animation| animation.last_frame_at),
            });
        } else {
            let target = (current + delta).clamp(-max_offset, px(0.));
            scroll.set_offset(point(current_offset.x, target));
            self.animation = None;
        }
        true
    }

    /// Advance before list layout. Returns whether the list needs another frame.
    pub(super) fn advance(&mut self, scroll: &ScrollHandle) -> bool {
        let Some(mut animation) = self.animation.take() else {
            return false;
        };
        let current_offset = scroll.offset();
        let current = current_offset.y;
        if current != animation.last_offset {
            return false;
        }

        let now = Instant::now();
        let elapsed = now
            .saturating_duration_since(animation.last_frame_at)
            .as_secs_f32();
        animation.last_frame_at = now;
        let active = animation.step(elapsed, scroll.max_offset().y);
        if animation.last_offset != current {
            scroll.set_offset(point(current_offset.x, animation.last_offset));
        }
        self.animation = active.then_some(animation);
        active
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

fn step_progress(elapsed: f32) -> f32 {
    let elapsed = elapsed.clamp(0.0, MAX_FRAME_SECONDS);
    1.0 - (-elapsed / SMOOTHING_SECONDS).exp()
}

impl ClipboardView {
    pub(super) fn list_viewport(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let viewport = self.drag_viewport.clone();
        let owner = cx.weak_entity();
        canvas(
            move |bounds, window, _| {
                viewport.set(Some(bounds));
                window.insert_hitbox(bounds, HitboxBehavior::Normal).id
            },
            move |_, hitbox, window, _| {
                // Capture before VirtualList applies the same wheel delta immediately.
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture
                        || event.modifiers.control
                        || !hitbox.should_handle_scroll(window)
                    {
                        return;
                    }
                    let _ = owner.update(cx, |view, cx| {
                        view.handle_list_scroll_wheel(event, window, cx);
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn list_scrollbar(&self, cx: &Context<Self>) -> Stateful<Div> {
        let (id, scroll) = if self.todos_open {
            ("todo-scrollbar-rail", &self.todo_scroll)
        } else {
            ("history-scrollbar-rail", &self.scroll)
        };
        div()
            .id(id)
            .absolute()
            .right_0()
            .top_0()
            .bottom_0()
            .w(px(visual::SCROLLBAR_RAIL_WIDTH))
            .when(scroll.max_offset().y > px(0.), |rail| {
                rail.block_mouse_except_scroll()
            })
            .when(!self.todos_open, |rail| {
                rail.capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, _| {
                    if event.button == MouseButton::Left {
                        this.scroll_to_top_task = None;
                    }
                }))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if *hovered && this.scroll.max_offset().y > px(0.) {
                        this.close_hover_preview("scrollbar_hovered", cx);
                    }
                }))
            })
            .vertical_scrollbar(scroll)
    }

    fn handle_list_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let scroll = if self.todos_open {
            // Expanded markdown owns its wheel events, including native touchpad inertia.
            if self
                .todo_layout
                .borrow()
                .expanded_body_bounds
                .is_some_and(|bounds| bounds.contains(&event.position))
            {
                self.list_smooth_scroll.reset();
                return;
            }
            &self.todo_scroll
        } else {
            // Precise touchpad input passes through to the virtual list too.
            self.scroll_to_top_task = None;
            &self.scroll
        };
        if self.list_smooth_scroll.handle_wheel(
            scroll,
            event,
            window.line_height(),
            !cx.reduce_motion(),
        ) {
            if !self.todos_open {
                self.close_hover_preview("history_scrolled", cx);
            }
            self.list_surface.update(cx, |_, cx| cx.notify());
            cx.stop_propagation();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_FRAME_SECONDS, ScrollAnimation, SmoothScroll, page_step, step_progress,
        vertical_wheel_delta,
    };
    use gpui_kit::{ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource, TouchPhase, point, px};
    use std::time::Instant;

    #[test]
    fn vertical_scrolling_accepts_shift_converted_wheel() {
        let shifted = point(px(-40.), px(0.));
        assert_eq!(vertical_wheel_delta(shifted, true), px(-40.));
        assert_eq!(vertical_wheel_delta(shifted, false), px(0.));
    }

    #[test]
    fn precise_scroll_passes_through_and_interrupts_wheel_animation() {
        let scroll = ScrollHandle::new();
        for touch_phase in [TouchPhase::Moved, TouchPhase::Ended] {
            let mut motion = SmoothScroll {
                animation: Some(ScrollAnimation {
                    target: px(-120.),
                    last_offset: px(0.),
                    last_frame_at: Instant::now(),
                }),
            };
            let event = ScrollEvent {
                delta: ScrollDelta::Pixels(point(px(0.), px(-12.))),
                touch_phase,
                source: ScrollSource::Pointer,
                ..ScrollEvent::default()
            };
            assert!(!motion.handle_wheel(&scroll, &event, px(20.), true));
            assert!(motion.animation.is_none());
            assert_eq!(scroll.offset().y, px(0.));
        }
    }

    #[test]
    fn page_step_keeps_overlap() {
        assert_eq!(page_step(px(200.)), px(175.));
        assert_eq!(page_step(px(800.)), px(760.));
        assert_eq!(page_step(px(0.)), px(0.));
    }

    #[test]
    fn scroll_keeps_fractional_offsets_until_half_a_logical_pixel_remains() {
        for direction in [-1., 1.] {
            let target = px(-20.25);
            let start = target + px(direction * 0.75);
            let mut motion = ScrollAnimation {
                target,
                last_offset: start,
                last_frame_at: Instant::now(),
            };
            let elapsed = 1. / 240.;
            assert!(motion.step(elapsed, px(200.)));
            assert_eq!(
                motion.last_offset,
                start + (target - start) * step_progress(elapsed)
            );

            motion.last_offset = target + px(direction * 0.5);
            assert!(!motion.step(elapsed, px(200.)));
            assert_eq!(motion.last_offset, target);
        }
    }

    #[test]
    fn scroll_settles_at_the_exact_fractional_bottom() {
        let bottom = px(-10.25);
        let mut motion = ScrollAnimation {
            target: px(-15.),
            last_offset: px(-9.875),
            last_frame_at: Instant::now(),
        };
        assert!(!motion.step(1. / 240., -bottom));
        assert_eq!(motion.last_offset, bottom);
    }

    #[test]
    fn longer_elapsed_moves_farther_and_a_stall_is_capped() {
        let frame_60 = step_progress(1.0 / 60.0);
        let frame_240 = step_progress(1.0 / 240.0);
        assert!(frame_240 < frame_60);
        assert_eq!(step_progress(1.0), step_progress(MAX_FRAME_SECONDS));
        let remain = 1.0 - step_progress(0.05);
        assert!((remain - (-0.05_f32 / 0.11).exp()).abs() < 1e-5);
    }
}

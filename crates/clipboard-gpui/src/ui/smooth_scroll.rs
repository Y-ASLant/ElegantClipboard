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
    // The viewport's row anchor can move between frames as content is measured.
    remaining: Pixels,
    last_frame_at: Instant,
}

impl ScrollAnimation {
    fn step(&mut self, elapsed: f32, current: Pixels, max_offset: Pixels) -> Pixels {
        let current = current.clamp(-max_offset, px(0.));
        let target = (current + self.remaining).clamp(-max_offset, px(0.));
        let distance = target - current;
        let next = if distance.abs() <= px(SETTLE_DISTANCE) {
            target
        } else {
            current + distance * step_progress(elapsed)
        };
        self.remaining = target - next;
        next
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
                .map_or(px(0.), |animation| animation.remaining);
            let target = (current + pending + delta).clamp(-max_offset, px(0.));
            self.animation = Some(ScrollAnimation {
                remaining: target - current,
                last_frame_at: self
                    .animation
                    .map_or_else(Instant::now, |animation| animation.last_frame_at),
            });
        } else {
            let target = (current + delta).clamp(-max_offset, px(0.));
            scroll.set_offset(point(current_offset.x, target));
            self.animation = None;
        }
        true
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
    pub(super) fn advance_list_scroll(&mut self) -> bool {
        let Some(mut animation) = self.list_smooth_scroll.animation.take() else {
            return false;
        };
        // The handle still reports the last frame's maximum until VirtualList prepaint.
        let (scroll, height) = if self.todos_open {
            (
                &self.todo_scroll,
                self.todo_layout.borrow().content_height(),
            )
        } else {
            (
                &self.scroll,
                self.row_offsets.last().copied().unwrap_or_default(),
            )
        };
        let max_offset = (height - scroll.bounds().size.height).max(px(0.));
        let now = Instant::now();
        let elapsed = now.duration_since(animation.last_frame_at).as_secs_f32();
        let current = scroll.offset();
        let next = animation.step(elapsed, current.y, max_offset);
        if next != current.y {
            // Accumulate time when a deep list's f32 offset rounds a small step away.
            animation.last_frame_at = now;
            scroll.set_offset(point(current.x, next));
        }
        let active = !animation.remaining.is_zero();
        self.list_smooth_scroll.animation = active.then_some(animation);
        active
    }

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
                        || hover_zoom_modifier(event.modifiers)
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
                    .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, _| {
                        if event.button == MouseButton::Left {
                            this.list_smooth_scroll.reset();
                            this.scroll_to_top_task = None;
                        }
                    }))
            })
            .when(!self.todos_open, |rail| {
                rail.on_hover(cx.listener(|this, hovered: &bool, _, cx| {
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
                    remaining: px(-120.),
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
                remaining: target - start,
                last_frame_at: Instant::now(),
            };
            let elapsed = 1. / 240.;
            let next = motion.step(elapsed, start, px(200.));
            assert!(next != target && next != start);
            assert_eq!(next + motion.remaining, target);

            let near = target + px(direction * 0.5);
            motion.remaining = target - near;
            assert_eq!(motion.step(elapsed, near, px(200.)), target);
            assert_eq!(motion.remaining, px(0.));
        }
    }

    #[test]
    fn scroll_settles_at_the_exact_fractional_bottom() {
        let bottom = px(-10.25);
        let mut motion = ScrollAnimation {
            remaining: px(-5.125),
            last_frame_at: Instant::now(),
        };
        assert_eq!(motion.step(1. / 240., px(-9.875), -bottom), bottom);
        assert_eq!(motion.remaining, px(0.));
    }

    #[test]
    fn measured_rows_shift_the_wheel_destination_without_consuming_travel() {
        for (travel, correction) in [(-96., -210.), (96., 160.)] {
            let start = px(-300.);
            let mut motion = ScrollAnimation {
                remaining: px(travel),
                last_frame_at: Instant::now(),
            };
            let first = motion.step(0.016, start, px(600.));
            let adjusted = first + px(correction);
            let mut y = motion.step(0.016, adjusted, px(800.));
            assert!((y - adjusted) * travel > px(0.));
            for _ in 0..12 {
                y = motion.step(0.1, y, px(800.));
            }
            assert!((y - (start + px(correction + travel))).abs() < px(0.01));
            assert_eq!(motion.remaining, px(0.));
        }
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

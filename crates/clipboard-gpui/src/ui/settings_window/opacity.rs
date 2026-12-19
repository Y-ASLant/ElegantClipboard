use super::*;
use gpui_kit::component::slider::{SliderEvent, SliderState};

/// Drag previews the window tint; release persists it.
pub(in crate::ui) struct OpacitySlider {
    state: Entity<SliderState>,
    _events: Subscription,
    last_value: i32,
    last_pending: bool,
}

impl OpacitySlider {
    pub(super) fn bind(
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
        initial: i32,
    ) -> Self {
        let min = i32::from(MIN_WINDOW_EFFECT_OPACITY);
        let max = i32::from(MAX_WINDOW_EFFECT_OPACITY);
        let initial = initial.clamp(min, max);
        let state = cx.new(|_| {
            SliderState::new()
                .min(min as f32)
                .max(max as f32)
                .step(1.0)
                .default_value(initial as f32)
        });
        let events = cx.subscribe_in(
            &state,
            window,
            move |this, state, event: &SliderEvent, window, cx| {
                let raw = state.read(cx).value().start().round() as i32;
                let opacity = raw.clamp(min, max) as u8;
                let Some(owner) = this.owner.upgrade() else {
                    return;
                };
                match event {
                    SliderEvent::Change(_) => {
                        if !owner.read(cx).window_effect.pending {
                            window_effect::preview_opacity(opacity, cx);
                            cx.refresh_windows();
                        }
                        cx.notify();
                    }
                    SliderEvent::Release(_) => {
                        owner.update(cx, |owner, cx| {
                            owner.save_window_effect(
                                WindowEffectPreference {
                                    opacity,
                                    ..owner.window_effect.value
                                },
                                cx,
                            );
                            let saved = owner.window_effect.value.opacity;
                            if !owner.window_effect.pending && opacity != saved {
                                state.update(cx, |slider, cx| {
                                    slider.set_value(f32::from(saved), window, cx);
                                });
                                window_effect::preview_opacity(saved, cx);
                                cx.refresh_windows();
                            }
                        });
                    }
                }
            },
        );
        Self {
            state,
            _events: events,
            last_value: initial,
            last_pending: false,
        }
    }

    pub(in crate::ui) fn state(&self) -> &Entity<SliderState> {
        &self.state
    }

    pub(in crate::ui) fn displayed(&self, cx: &App) -> i32 {
        self.state.read(cx).value().start().round() as i32
    }

    pub(super) fn sync(
        &mut self,
        confirmed: i32,
        pending: bool,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) {
        let refresh = confirmed != self.last_value || (self.last_pending && !pending);
        self.last_value = confirmed;
        self.last_pending = pending;
        if refresh && self.displayed(cx) != confirmed {
            self.state.update(cx, |state, cx| {
                state.set_value(confirmed as f32, window, cx);
            });
        }
    }
}

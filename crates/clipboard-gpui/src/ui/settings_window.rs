pub(super) mod opacity;
mod opening;
#[cfg(all(test, windows))]
mod opening_tests;

use super::*;
use gpui_kit::component::{
    input::NumberInput,
    setting::{RenderOptions, SelectIndex, SettingsState},
    slider::{Slider, SliderEvent, SliderState},
};
use opacity::OpacitySlider;

impl ClipboardView {
    pub(super) fn open_settings_window(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        // Queue one transaction even for reuse: settings observes this view, and
        // the tray callback can still be borrowing both the view and the main window.
        if self.settings_window_opening {
            return;
        }

        self.settings_window_opening = true;
        cx.spawn(async move |owner, cx| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            let result = opening::present(&owner, page, cx).await;
            owner.update(cx, |this, cx| {
                this.settings_window_opening = false;
                if let Err(error) = result {
                    this.set_feedback_message(format!(
                        "{}: {error:#}",
                        tr(this.language, "无法打开设置窗口", "Unable to open settings")
                    ));
                    this.is_error = true;
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl SettingsWindowView {
    pub(super) fn new(
        owner: WeakEntity<ClipboardView>,
        page: SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let entity = owner
            .upgrade()
            .expect("settings window requires its owner view");
        let language = entity.read(cx).language;
        let navigation = cx.new(|cx| {
            let mut navigation = SettingsState::new(window, cx);
            navigation.set_selected_index(
                SelectIndex {
                    page_ix: page as usize,
                    group_ix: None,
                },
                cx,
            );
            navigation
        });
        let navigation_subscription = cx.observe(&navigation, |this, navigation, cx| {
            if let Some(target) = this.shortcut_editing {
                let page = if target == ShortcutTarget::Translation {
                    SettingsPage::Translation
                } else {
                    SettingsPage::Shortcuts
                };
                if navigation.read(cx).selected_index().page_ix != page as usize {
                    this.cancel_shortcut_edit(cx);
                }
            }
            cx.notify();
        });
        let subscription = cx.observe_in(&entity, window, |this, owner, window, cx| {
            let owner = owner.read(cx);
            let fonts = owner.fonts.value.clone();
            let language = owner.language;
            let revision = owner.webdav.revision;
            let webdav = (revision != this.webdav.revision).then(|| owner.webdav.config.clone());
            let translation_revision = owner.translation.revision;
            let translation = (translation_revision != this.translation.revision)
                .then(|| owner.translation.config.clone());
            let display = owner.display;
            let effect = owner.window_effect;
            let hover = owner.hover_preference;
            let fonts_pending = owner.fonts.pending;
            let color = owner.theme_color;
            let color_pending = owner.theme_color_pending;
            let language_changed = language != this.language;
            this.language = language;
            if language_changed {
                window.set_window_title(tr(language, "设置", "Settings"));
                this.webdav.sync_language(language, window, cx);
            }
            this.preview_lines.sync(
                i32::from(display.value.card_max_lines),
                display.pending,
                window,
                cx,
            );
            this.window_opacity
                .sync(i32::from(effect.value.opacity), effect.pending, window, cx);
            this.hover_delay
                .sync(i32::from(hover.value.delay_ms), hover.pending, window, cx);
            this.hover_zoom
                .sync(i32::from(hover.value.zoom_step), hover.pending, window, cx);
            this.ui_font_size
                .sync(i32::from(fonts.ui_font_size), fonts_pending, window, cx);
            this.card_font_size
                .sync(i32::from(fonts.card_font_size), fonts_pending, window, cx);
            this.preview_font_size.sync(
                i32::from(fonts.preview_font_size),
                fonts_pending,
                window,
                cx,
            );
            this.accent.sync(color, color_pending, window, cx);
            this.hover_choices.sync(window, cx);
            this.shortcut_tables.sync(window, cx);
            this.filter_controls.sync(window, cx);
            this.sync_font_selects(&fonts, language, language_changed, window, cx);
            if let Some(config) = webdav {
                this.webdav.sync_saved(&config, revision, window, cx);
            }
            if let Some(config) = translation {
                this.translation
                    .sync_saved(&config, translation_revision, window, cx);
            }
            this.translation
                .sync_selects(language, language_changed, window, cx);
            cx.notify();
        });
        let release_subscription = cx.observe_release(&entity, |this, owner, cx| {
            this.language = owner.language;
            cx.notify();
        });
        window_lifecycle::bind_satellite_release(owner.clone(), window, cx);
        let app_filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("*browser*"));
        let capture_format_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("CF_UNICODETEXT"));
        let app_filter_input_subscription =
            cx.subscribe_in(&app_filter_input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add_app_filter_rule(window, cx);
                }
            });
        let capture_format_input_subscription = cx.subscribe_in(
            &capture_format_input,
            window,
            |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add_capture_format(window, cx);
                }
            },
        );
        let retention = entity.read(cx).retention.value;
        let retention_days_input =
            cx.new(|cx| InputState::new(window, cx).default_value(retention.days.to_string()));
        let retention_count_input =
            cx.new(|cx| InputState::new(window, cx).default_value(retention.max_count.to_string()));
        let effect = entity.read(cx).window_effect.value;
        let hover = entity.read(cx).hover_preference.value;
        let window_opacity = OpacitySlider::bind(window, cx, i32::from(effect.opacity));
        let hover_delay = NumberSlider::bind(
            window,
            cx,
            i32::from(hover.delay_ms),
            NumberSpec {
                min: i32::from(MIN_HOVER_DELAY_MS),
                max: i32::from(MAX_HOVER_DELAY_MS),
                saved: |owner| {
                    (
                        i32::from(owner.hover_preference.value.delay_ms),
                        owner.hover_preference.pending,
                    )
                },
                commit: |owner, value, cx| {
                    owner.save_hover_preference(
                        HoverPreviewPreference {
                            delay_ms: value as u16,
                            ..owner.hover_preference.value
                        },
                        cx,
                    );
                },
            },
        );
        let hover_zoom = NumberSlider::bind(
            window,
            cx,
            i32::from(hover.zoom_step),
            NumberSpec {
                min: i32::from(MIN_HOVER_ZOOM_STEP),
                max: i32::from(MAX_HOVER_ZOOM_STEP),
                saved: |owner| {
                    (
                        i32::from(owner.hover_preference.value.zoom_step),
                        owner.hover_preference.pending,
                    )
                },
                commit: |owner, value, cx| {
                    owner.save_hover_preference(
                        HoverPreviewPreference {
                            zoom_step: value as u8,
                            ..owner.hover_preference.value
                        },
                        cx,
                    );
                },
            },
        );
        let preview_lines = NumberSlider::bind(
            window,
            cx,
            i32::from(entity.read(cx).display.value.card_max_lines),
            NumberSpec {
                min: 1,
                max: 10,
                saved: |owner| {
                    (
                        i32::from(owner.display.value.card_max_lines),
                        owner.display.pending,
                    )
                },
                commit: |owner, value, cx| {
                    owner.save_display(
                        DisplayPreference {
                            card_max_lines: value as u8,
                            ..owner.display.value
                        },
                        cx,
                    );
                },
            },
        );
        let fonts = entity.read(cx).fonts.value.clone();
        let (ui_font_size, card_font_size, preview_font_size) =
            Self::bind_font_size_inputs(window, cx, &fonts);
        let (ui_font_select, ui_font_select_subscription) = Self::bind_font_select(
            &owner,
            &fonts,
            language,
            settings_fonts::FontPickerTarget::Ui,
            window,
            cx,
        );
        let (card_font_select, card_font_select_subscription) = Self::bind_font_select(
            &owner,
            &fonts,
            language,
            settings_fonts::FontPickerTarget::Card,
            window,
            cx,
        );
        let (preview_font_select, preview_font_select_subscription) = Self::bind_font_select(
            &owner,
            &fonts,
            language,
            settings_fonts::FontPickerTarget::Preview,
            window,
            cx,
        );
        let state = &entity.read(cx).webdav;
        let revision = state.revision;
        let config = state.config.clone();
        let webdav = settings_webdav::WebDavForm::new(&config, revision, language, window, cx);
        let state = &entity.read(cx).translation;
        let revision = state.revision;
        let config = state.config.clone();
        let translation =
            settings_translation::TranslationForm::new(&config, revision, language, window, cx);
        Self {
            accent: theme_color::AccentPicker::new(entity.read(cx).theme_color, window, cx),
            hover_choices: settings_hover::HoverChoices::new(&entity, window, cx),
            shortcut_tables: settings_shortcuts::ShortcutTables::new(&entity, window, cx),
            filter_controls: settings_app_filter::FilterControls::new(&entity, window, cx),
            owner,
            _owner_subscription: subscription,
            _owner_release_subscription: release_subscription,
            language,
            navigation,
            _navigation_subscription: navigation_subscription,
            webdav,
            translation,
            shortcut_input: None,
            shortcut_editing: None,
            shortcut_edit_focus: None,
            shortcut_capture_focus: cx.focus_handle(),
            shortcut_recording: false,
            shortcut_capture_error: None,
            app_filter_input,
            _app_filter_input_subscription: app_filter_input_subscription,
            retention_days_input,
            retention_count_input,
            retention_error: None,
            preview_lines,
            window_opacity,
            ui_font_size,
            card_font_size,
            preview_font_size,
            ui_font_select,
            card_font_select,
            preview_font_select,
            _font_select_subscriptions: (
                ui_font_select_subscription,
                card_font_select_subscription,
                preview_font_select_subscription,
            ),
            hover_delay,
            hover_zoom,
            app_filter_error: false,
            capture_format_input,
            _capture_format_input_subscription: capture_format_input_subscription,
            capture_format_error: None,
            link_error: None,
        }
    }

    pub(super) fn add_app_filter_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rule = self.app_filter_input.read(cx).value().trim().to_owned();
        if rule.is_empty() {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let accepted = owner.update(cx, |owner, cx| {
            let Some(next) = owner.app_filter.value.clone().with_rule(&rule) else {
                owner.set_feedback_message(
                    tr(
                        owner.language,
                        "规则无效或已达到上限",
                        "Invalid rule or rule limit reached",
                    )
                    .into(),
                );
                owner.is_error = true;
                cx.notify();
                return false;
            };
            if next == owner.app_filter.value {
                return true;
            }
            // 上一轮还在保存时，pending 本来就是 true，不能当成这次已经收下。
            let idle = !owner.app_filter.pending;
            owner.save_app_filter(next, cx);
            idle && owner.app_filter.pending
        });
        if accepted {
            self.app_filter_error = false;
            self.app_filter_input
                .update(cx, |input, cx| input.set_value(String::new(), window, cx));
            cx.notify();
        } else {
            self.app_filter_error = true;
            cx.notify();
        }
    }

    fn commit_bounded(
        &mut self,
        input: &Entity<InputState>,
        spec: NumberSpec,
        step: Option<StepAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let (current, pending) = (spec.saved)(owner.read(cx));
        if pending {
            return;
        }
        let parsed = input.read(cx).value().parse::<i32>().ok();
        let base = parsed.unwrap_or(current);
        let value = match step {
            Some(StepAction::Increment) => base.saturating_add(1),
            Some(StepAction::Decrement) => base.saturating_sub(1),
            None => base,
        }
        .clamp(spec.min, spec.max);
        if parsed != Some(value) || (step.is_some() && base != value) {
            input.update(cx, |input, cx| {
                input.set_value(value.to_string(), window, cx)
            });
        }
        owner.update(cx, |owner, cx| (spec.commit)(owner, value, cx));
    }
}

#[derive(Clone, Copy)]
struct NumberSpec {
    min: i32,
    max: i32,
    saved: fn(&ClipboardView) -> (i32, bool),
    commit: fn(&mut ClipboardView, i32, &mut Context<ClipboardView>),
}

pub(super) struct BoundedNumberInput {
    pub(super) input: Entity<InputState>,
    _edits: Subscription,
    _steps: Subscription,
    last_value: i32,
    last_pending: bool,
}

impl BoundedNumberInput {
    fn bind(
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
        initial: i32,
        spec: NumberSpec,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial.to_string()));
        // Button presses emit Step events; typed values commit on blur or Enter.
        input.update(cx, |input, cx| input.set_step(None, window, cx));
        let edits = cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
            if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                return;
            }
            this.commit_bounded(input, spec, None, window, cx);
        });
        let steps = cx.subscribe_in(
            &input,
            window,
            move |this, input, event: &NumberInputEvent, window, cx| {
                let NumberInputEvent::Step(action) = event;
                this.commit_bounded(input, spec, Some(*action), window, cx);
            },
        );
        Self {
            input,
            _edits: edits,
            _steps: steps,
            last_value: initial,
            last_pending: false,
        }
    }

    fn sync(
        &mut self,
        confirmed: i32,
        pending: bool,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> bool {
        let refresh = confirmed != self.last_value || (self.last_pending && !pending);
        self.last_value = confirmed;
        self.last_pending = pending;
        if refresh {
            let text = confirmed.to_string();
            if self.input.read(cx).value() != text {
                self.input
                    .update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
        refresh
    }
}

pub(super) struct NumberSlider {
    number: BoundedNumberInput,
    slider: Entity<SliderState>,
    _drag: Subscription,
}

impl NumberSlider {
    fn bind(
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
        initial: i32,
        spec: NumberSpec,
    ) -> Self {
        let number = BoundedNumberInput::bind(window, cx, initial, spec);
        let slider = cx.new(|_| {
            SliderState::new()
                .min(spec.min as f32)
                .max(spec.max as f32)
                .step(1.)
                .default_value(initial as f32)
        });
        let preview = number.input.clone();
        let drag = cx.subscribe_in(
            &slider,
            window,
            move |this, slider, event: &SliderEvent, window, cx| {
                let value = slider.read(cx).value().start().round() as i32;
                if matches!(event, SliderEvent::Change(_)) {
                    if preview.read(cx).value().parse::<i32>().ok() != Some(value) {
                        preview.update(cx, |input, cx| {
                            input.set_value(value.to_string(), window, cx)
                        });
                        cx.notify();
                    }
                } else {
                    this.commit_bounded(&preview, spec, None, window, cx);
                }
            },
        );
        Self {
            number,
            slider,
            _drag: drag,
        }
    }

    pub(super) fn control(&self) -> impl Fn(&RenderOptions, &'static str) -> Div + use<> {
        let slider = self.slider.clone();
        let input = self.number.input.clone();
        move |options, label| {
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_3()
                .child(
                    Slider::new(&slider)
                        .flex_1()
                        .min_w(rems(5.))
                        .disabled(options.is_disabled())
                        .accessibility_label(label),
                )
                .child(
                    settings_common::form_control(NumberInput::new(&input), options.size())
                        .w(rems(8.))
                        .flex_none()
                        .disabled(options.is_disabled())
                        .accessibility_label(label),
                )
        }
    }

    fn sync(
        &mut self,
        confirmed: i32,
        pending: bool,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) {
        if self.number.sync(confirmed, pending, window, cx)
            && self.slider.read(cx).value().start().round() as i32 != confirmed
        {
            self.slider.update(cx, |slider, cx| {
                slider.set_value(confirmed as f32, window, cx)
            });
        }
    }
}

impl SettingsWindowView {
    fn bind_font_size_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
        fonts: &FontPreference,
    ) -> (BoundedNumberInput, BoundedNumberInput, BoundedNumberInput) {
        use clipboard_core::preferences::{
            MAX_CARD_FONT_SIZE, MAX_PREVIEW_FONT_SIZE, MAX_UI_FONT_SIZE, MIN_CARD_FONT_SIZE,
            MIN_PREVIEW_FONT_SIZE, MIN_UI_FONT_SIZE,
        };
        let ui_font_size = BoundedNumberInput::bind(
            window,
            cx,
            i32::from(fonts.ui_font_size),
            NumberSpec {
                min: i32::from(MIN_UI_FONT_SIZE),
                max: i32::from(MAX_UI_FONT_SIZE),
                saved: |owner| {
                    (
                        i32::from(owner.fonts.value.ui_font_size),
                        owner.fonts.pending,
                    )
                },
                commit: |owner, value, cx| {
                    owner.save_fonts(
                        FontPreference {
                            ui_font_size: value as u8,
                            ..owner.fonts.value.clone()
                        },
                        cx,
                    );
                },
            },
        );
        let card_font_size = BoundedNumberInput::bind(
            window,
            cx,
            i32::from(fonts.card_font_size),
            NumberSpec {
                min: i32::from(MIN_CARD_FONT_SIZE),
                max: i32::from(MAX_CARD_FONT_SIZE),
                saved: |owner| {
                    (
                        i32::from(owner.fonts.value.card_font_size),
                        owner.fonts.pending,
                    )
                },
                commit: |owner, value, cx| {
                    owner.save_fonts(
                        FontPreference {
                            card_font_size: value as u8,
                            ..owner.fonts.value.clone()
                        },
                        cx,
                    );
                },
            },
        );
        let preview_font_size = BoundedNumberInput::bind(
            window,
            cx,
            i32::from(fonts.preview_font_size),
            NumberSpec {
                min: i32::from(MIN_PREVIEW_FONT_SIZE),
                max: i32::from(MAX_PREVIEW_FONT_SIZE),
                saved: |owner| {
                    (
                        i32::from(owner.fonts.value.preview_font_size),
                        owner.fonts.pending,
                    )
                },
                commit: |owner, value, cx| {
                    owner.save_fonts(
                        FontPreference {
                            preview_font_size: value as u8,
                            ..owner.fonts.value.clone()
                        },
                        cx,
                    );
                },
            },
        );
        (ui_font_size, card_font_size, preview_font_size)
    }
}

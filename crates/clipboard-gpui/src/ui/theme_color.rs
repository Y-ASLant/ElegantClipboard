use super::*;
use crate::design_system::{accent_rgb, accent_swatch};
use gpui_kit::base::ColorSwatch;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::setting::SettingItem;
use gpui_kit::component::tooltip::Tooltip;

mod preview;

pub(super) const COLORS: [ThemeColor; 4] = [
    ThemeColor::VibrantOrange,
    ThemeColor::Cyan,
    ThemeColor::GoogleBlue,
    ThemeColor::Rouge,
];

pub(super) fn color_name(language: LanguagePreference, color: ThemeColor) -> &'static str {
    match color {
        ThemeColor::VibrantOrange => tr(language, "赭石", "Ochre"),
        ThemeColor::Cyan => tr(language, "鸭青", "Mallard"),
        ThemeColor::GoogleBlue => tr(language, "群青", "Ultramarine"),
        ThemeColor::Rouge => tr(language, "胭脂", "Rouge"),
        ThemeColor::Custom(_) => tr(language, "自定义", "Custom"),
    }
}

fn picked_color(value: Hsla) -> ThemeColor {
    let rgb = accent_rgb(value);
    COLORS
        .into_iter()
        .find(|&color| accent_rgb(accent_swatch(color)) == rgb)
        .unwrap_or(ThemeColor::Custom(rgb))
}

pub(super) struct AccentPicker {
    state: Entity<ColorPickerState>,
    confirmed: ThemeColor,
    pending: bool,
    open: bool,
    _observation: Subscription,
}

impl AccentPicker {
    pub(super) fn new(
        initial_color: ThemeColor,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> Self {
        let state = cx.new(|cx| {
            ColorPickerState::new(window, cx).default_value(accent_swatch(initial_color))
        });
        let observation = cx.observe_in(&state, window, |this, state, window, cx| {
            let open = state.read(cx).is_open();
            if std::mem::replace(&mut this.accent.open, open) && !open {
                // Kit commits a palette click or Enter when closing. Its sliders
                // commit every tick: save their final value once, on dismissal.
                // Hover and unfinished hex edits only change preview(), never value().
                let confirmed = this.accent.confirmed;
                let saved = accent_swatch(confirmed);
                let value = state.read(cx).value().unwrap_or(saved);
                let mut display = saved;
                if accent_rgb(value) != accent_rgb(saved) {
                    let color = picked_color(value);
                    let _ = this.owner.update(cx, |owner, cx| {
                        owner.save_theme_color(color, cx);
                        if owner.theme_color_pending {
                            display = accent_swatch(color);
                        }
                    });
                }
                // Also discard partial hex edits and the picker's alpha channel.
                state.update(cx, |picker, cx| picker.set_value(display, window, cx));
            }
            cx.notify();
        });
        Self {
            state,
            confirmed: initial_color,
            pending: false,
            open: false,
            _observation: observation,
        }
    }

    pub(super) fn sync(
        &mut self,
        color: ThemeColor,
        pending: bool,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) {
        let changed = color != self.confirmed || (self.pending && !pending);
        self.confirmed = color;
        self.pending = pending;
        if changed {
            self.state.update(cx, |picker, cx| {
                picker.set_value(accent_swatch(color), window, cx);
            });
        }
    }
}

impl SettingsWindowView {
    pub(super) fn settings_accent_item(&self, cx: &App) -> SettingItem {
        let language = self.language;
        let owner = self.owner.clone();
        let picker = self.accent.state.clone();
        let disabled =
            settings_common::owner_state(&owner, cx).is_none_or(|owner| owner.theme_color_pending);
        SettingItem::render(move |options, window, cx| {
            let Some(owner_view) = settings_common::owner_state(&owner, cx) else {
                return div();
            };
            let selected = owner_view.theme_color;
            let display = owner_view.display.value;
            let font_size = owner_view.fonts.value.card_font_size;
            let disabled = options.is_disabled();
            let label = tr(language, "主题色", "Theme color");
            let custom = tr(language, "自定义", "Custom");
            let current = accent_swatch(selected);
            let name: SharedString = match selected {
                ThemeColor::Custom(_) => current.to_hex().into(),
                _ => color_name(language, selected).into(),
            };
            let preview = picker
                .read(cx)
                .displayed_color()
                .filter(|&value| value != current)
                .map(picked_color);
            let presets = COLORS.into_iter().enumerate().map(|(index, color)| {
                let fill = accent_swatch(color);
                let title = color_name(language, color);
                let owner = owner.clone();
                let picker = picker.clone();
                ColorSwatch::new(("accent-preset", index), fill)
                    .selected(color == selected)
                    .accessibility_label(format!("{label}: {title}"))
                    .disabled(disabled)
                    .size(px(26.))
                    .rounded_full()
                    .border_2()
                    .border_color(transparent_black())
                    .focus_visible(|style| style.border_color(cx.theme().foreground))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(fill)
                    .when(!disabled, |swatch| swatch.cursor_pointer())
                    .when(color == selected, |swatch| {
                        swatch.child(Icon::new(IconName::Check).small().text_color(Hsla::white()))
                    })
                    .tooltip(move |window, cx| Tooltip::new(title).build(window, cx))
                    .on_hover(move |fill, entered, window, cx| {
                        picker.update(cx, |picker, cx| {
                            if !picker.is_open() {
                                if entered {
                                    picker.preview_color(fill, window, cx);
                                } else {
                                    picker.clear_preview(window, cx);
                                }
                            }
                        });
                    })
                    .on_click(move |_, _, _, cx| {
                        let _ = owner.update(cx, |owner, cx| owner.save_theme_color(color, cx));
                    })
            });
            let controls = h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(div().flex_none().child(label))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(name),
                )
                .children(presets)
                .child(h_flex().ml_1().gap_2().when_else(
                    disabled,
                    |row| {
                        // Kit's ColorPicker has no disabled builder. Omit its focus
                        // target as well as the pointer trigger during a save.
                        row.child(Icon::new(IconName::Palette).small())
                            .child(custom)
                    },
                    |row| {
                        row.cursor_pointer().child(
                            ColorPicker::new(&picker)
                                .small()
                                .label(custom)
                                .accessibility_label(format!("{label}: {custom}"))
                                .featured_colors(COLORS.map(accent_swatch).into())
                                .when(!matches!(selected, ThemeColor::Custom(_)), |picker| {
                                    picker.icon(Icon::new(IconName::Palette).small())
                                }),
                        )
                    },
                ));
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(controls)
                .child(preview::card(
                    language, display, font_size, preview, disabled, window, cx,
                ))
        })
        .disabled(disabled)
        .keywords([
            "主题色",
            "Theme color",
            "强调色",
            "Accent",
            "自定义",
            "Custom",
            "RGB",
            "HEX",
            "赭石",
            "Ochre",
            "鸭青",
            "Mallard",
            "群青",
            "Ultramarine",
            "胭脂",
            "Rouge",
            "外观预览",
            "Appearance preview",
        ])
    }
}

impl ClipboardView {
    fn theme_color_tabs(
        &self,
        id: &'static str,
        owner: &WeakEntity<Self>,
        disabled: bool,
        cx: &App,
    ) -> TabBar {
        let language = self.language;
        settings_common::choice_tabs(
            id,
            owner,
            COLORS,
            COLORS.map(|color| color_name(language, color)),
            self.theme_color,
            disabled || self.theme_color_pending,
            |owner| owner.theme_color,
            Self::save_theme_color,
            cx,
        )
    }

    pub(super) fn onboarding_theme_color(
        &self,
        available: Pixels,
        window: &Window,
        pending: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let language = self.language;
        let owner = cx.weak_entity();
        // A large Kit segmented rail adds 8px of insets, 2px gaps, and
        // 16px on both sides of each label.
        let chrome = px(8. + 2. * (COLORS.len() - 1) as f32 + 32. * COLORS.len() as f32);
        let required = COLORS.iter().fold(chrome, |width, &color| {
            width
                + visual::toolbar_text_width(
                    color_name(language, color).into(),
                    px(visual::TEXT_BODY),
                    window,
                    cx,
                )
        });
        // The segmented rail defaults to its first choice when none match.
        // A saved custom color instead needs the menu's unselected state.
        if required <= available && COLORS.contains(&self.theme_color) {
            return self
                .theme_color_tabs("onboarding-theme-color", &owner, pending, cx)
                .large()
                .h(px(visual::CONTROL_HEIGHT_LARGE))
                .into_any_element();
        }

        let selected = self.theme_color;
        let name = color_name(language, selected);
        let label = tr(language, "主题色", "Theme color");
        Button::new("onboarding-theme-color-menu")
            .outline()
            .w_full()
            .h(px(visual::CONTROL_HEIGHT_LARGE))
            .disabled(pending || self.theme_color_pending)
            .dropdown_caret(true)
            .accessibility_label(format!("{label}: {name}"))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu.min_w(available).max_w(available);
                for color in COLORS {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(color_name(language, color))
                            .checked(color == selected)
                            .on_click(move |_, _, cx| {
                                let _ =
                                    owner.update(cx, |view, cx| view.save_theme_color(color, cx));
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    pub(super) fn save_theme_color(&mut self, color: ThemeColor, cx: &mut Context<Self>) {
        if self.theme_color != color
            && !self.theme_color_pending
            && self.send(Command::SetThemeColor(color), cx)
        {
            self.theme_color_pending = true;
            cx.notify();
        }
    }

    pub(super) fn apply_theme_color_saved(
        &mut self,
        result: Result<ThemeColor, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.theme_color_pending = false;
        match result {
            Ok(color) => {
                self.close_hover_preview("theme_color_changed", cx);
                self.theme_color = color;
                crate::design_system::set_theme_color(color, cx);
                self.is_error = false;
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "主题色保存失败",
                        "Failed to save theme color"
                    )
                ));
                self.is_error = true;
            }
        }
        true
    }
}

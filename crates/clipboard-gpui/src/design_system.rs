//! Chakra 风格的原生主题：语义颜色与动效统一投影到 GPUI Kit。

use crate::fonts::ResolvedFonts;
use clipboard_core::preferences::{
    CornerRadiusPreference, FontPreference, ThemeColor as AccentColor, WindowEffect,
};
use gpui_kit::{
    App, AppContext, BorrowAppContext, Global, Hsla, Pixels, Rgba, SharedString,
    base::{Easing, Spring},
    component::{ActiveTheme, Theme, ThemeColor as KitThemeColor},
    px, rgb,
};
use std::{
    sync::LazyLock,
    time::{Duration, Instant},
};

mod accent;
mod colors;
use accent::accent_palette;
use colors::apply_colors;

impl Global for ResolvedFonts {}

pub fn set_fonts(preference: &FontPreference, cx: &mut App) {
    cx.set_global(ResolvedFonts::from(preference));
    apply(cx);
}

pub fn active_fonts(cx: &App) -> &ResolvedFonts {
    static DEFAULT: LazyLock<ResolvedFonts> =
        LazyLock::new(|| ResolvedFonts::from(&FontPreference::default()));
    cx.try_global::<ResolvedFonts>().unwrap_or_else(|| &DEFAULT)
}

pub fn ui_font_family(cx: &App) -> SharedString {
    active_fonts(cx).ui.family.clone()
}

#[derive(Clone, Copy)]
struct CornerRadius(CornerRadiusPreference);
impl Global for CornerRadius {}

#[derive(Clone, Copy)]
struct ThemeCornerDefaults {
    radius: Pixels,
    large: Pixels,
}
impl Global for ThemeCornerDefaults {}

/// Regular and large Kit radii before the application's global override.
pub(crate) fn system_corner_radii(cx: &App) -> (Pixels, Pixels) {
    let theme = cx.theme();
    let defaults = cx.global::<ThemeCornerDefaults>();
    let configuration = if theme.is_dark() {
        &theme.dark_theme
    } else {
        &theme.light_theme
    };
    (
        configuration
            .radius
            .map_or(defaults.radius, |value| px(value as f32)),
        configuration
            .radius_lg
            .map_or(defaults.large, |value| px(value as f32)),
    )
}

pub fn set_corner_radius(preference: CornerRadiusPreference, cx: &mut App) {
    cx.set_global(CornerRadius(preference));
    apply(cx);
}

#[derive(Clone, Copy)]
struct AccentChoice(AccentColor);
impl Global for AccentChoice {}

pub fn set_theme_color(color: AccentColor, cx: &mut App) {
    cx.set_global(AccentChoice(color));
    apply(cx);
}
pub const MOTION_STANDARD: Duration = crate::motion::STANDARD;
pub const MOTION_MOVE: Duration = crate::motion::MOVE;
pub const MOTION_FEEDBACK: Duration = crate::motion::FEEDBACK;
const MOTION_FRAME: Duration = crate::motion::FRAME;

/// The app keeps motion semantic and short: system reduce-motion is the only
/// global switch; individual surfaces add motion only when state continuity
/// benefits from it.
pub fn motion_enabled(cx: &App) -> bool {
    crate::motion::enabled(cx)
}

#[derive(Clone, Copy)]
struct ThemeTransition {
    from: KitThemeColor,
    to: KitThemeColor,
    clock: crate::motion::Clock,
}

#[derive(Default)]
struct ThemeTransitionState {
    generation: u64,
    active: Option<ThemeTransition>,
}
impl Global for ThemeTransitionState {}

pub fn transition_theme(from: KitThemeColor, to: KitThemeColor, cx: &mut App) {
    if from == to || !motion_enabled(cx) {
        return;
    }
    let now = Instant::now();
    let (generation, transition) =
        cx.update_default_global::<ThemeTransitionState, _>(|state, _| {
            state.generation = state.generation.wrapping_add(1);
            let transition = state
                .active
                .take()
                .map(|active| {
                    if to == active.from {
                        ThemeTransition {
                            from: active.from,
                            to: active.to,
                            clock: active.clock.reversed_at(now),
                        }
                    } else {
                        let progress = gpui_kit::ease_in_out(active.clock.progress_at(now));
                        ThemeTransition {
                            from: interpolate_theme_colors(active.from, active.to, progress),
                            to,
                            clock: crate::motion::Clock::new(MOTION_STANDARD),
                        }
                    }
                })
                .unwrap_or(ThemeTransition {
                    from,
                    to,
                    clock: crate::motion::Clock::new(MOTION_STANDARD),
                });
            state.active = Some(transition);
            (state.generation, transition)
        });
    cx.spawn(async move |cx| {
        loop {
            let progress = transition.clock.progress();
            let current = cx.update(|cx| {
                let current = cx.read_global::<ThemeTransitionState, _>(|state, _| {
                    state.generation == generation
                });
                if !current {
                    return false;
                }
                let colors = interpolate_theme_colors(transition.from, transition.to, progress);
                Theme::update(cx, |theme| {
                    theme.colors = colors;
                    theme.tokens = colors.into();
                });
                cx.refresh_windows();
                true
            });
            if !current || transition.clock.done() {
                cx.update(|cx| {
                    cx.update_default_global::<ThemeTransitionState, _>(|state, _| {
                        if state.generation == generation {
                            state.active = None;
                        }
                    });
                });
                break;
            }
            cx.background_executor().timer(MOTION_FRAME).await;
        }
    })
    .detach();
}

fn interpolate_theme_colors(
    from: KitThemeColor,
    to: KitThemeColor,
    progress: f32,
) -> KitThemeColor {
    let mut colors = to;
    macro_rules! mix {
        ($($field:ident),+ $(,)?) => {
            $(
                colors.$field = mix_color(from.$field, to.$field, progress);
            )+
        };
    }
    mix!(
        accent,
        accent_foreground,
        background,
        border,
        button,
        button_active,
        button_foreground,
        button_hover,
        foreground,
        group_box,
        group_box_foreground,
        input,
        list,
        list_active,
        list_active_border,
        list_even,
        list_head,
        list_hover,
        muted,
        muted_foreground,
        popover,
        popover_foreground,
        primary,
        primary_active,
        primary_foreground,
        primary_hover,
        ring,
        scrollbar,
        scrollbar_thumb,
        scrollbar_thumb_hover,
        secondary,
        secondary_active,
        secondary_foreground,
        selection,
        sidebar,
        sidebar_accent,
        sidebar_accent_foreground,
        sidebar_border,
        sidebar_foreground,
        sidebar_primary,
        sidebar_primary_foreground,
        skeleton,
        tab,
        tab_active,
        tab_active_foreground,
        tab_bar,
        tab_bar_segmented,
        tab_foreground,
        title_bar,
        title_bar_border,
        status_bar,
        status_bar_border,
        overlay,
        link,
        link_active,
        link_hover,
    );
    colors
}

fn mix_color(from: Hsla, to: Hsla, progress: f32) -> Hsla {
    let from: Rgba = from.into();
    let to: Rgba = to.into();
    Rgba {
        r: from.r + (to.r - from.r) * progress,
        g: from.g + (to.g - from.g) * progress,
        b: from.b + (to.b - from.b) * progress,
        a: from.a + (to.a - from.a) * progress,
    }
    .into()
}

/// 在明暗主题切换后应用；Theme::update 同步控件、语义 token 与底层绘制。
pub fn apply(cx: &mut App) {
    #[cfg(windows)]
    match crate::native::input::client_area_animations_enabled() {
        Ok(enabled) => cx.set_reduce_motion(!enabled),
        Err(error) => tracing::warn!(%error, "failed to read system animation preference"),
    }
    let dark = cx.theme().is_dark();
    // Capture Kit's unmodified defaults once, before applying any saved preference.
    // Later System selections must not reuse the last user-selected pixel radius.
    if !cx.has_global::<ThemeCornerDefaults>() {
        cx.set_global(ThemeCornerDefaults {
            radius: cx.theme().radius,
            large: cx.theme().radius_lg,
        });
    }
    let (radius, large) = match cx
        .try_global::<CornerRadius>()
        .map_or_else(CornerRadiusPreference::default, |value| value.0)
    {
        CornerRadiusPreference::System => system_corner_radii(cx),
        CornerRadiusPreference::Fixed(value) => (px(f32::from(value)), px(f32::from(value))),
    };
    let material = crate::window_effect::active(cx);
    let accent = cx
        .try_global::<AccentChoice>()
        .map_or(AccentColor::GoogleBlue, |value| value.0);
    let font = active_fonts(cx).ui.clone();
    Theme::update(cx, |theme| {
        apply_colors(
            &mut theme.colors,
            dark,
            material.effect,
            accent,
            material.opacity,
        );
        // Kit's segmented selection always paints a raised shadow beneath its
        // background token. Keep that small elevated fill solid so its own
        // shadow cannot bleed through; inputs still use the translucent color.
        theme.tokens.background = theme.colors.background.into();
        if material.effect != WindowEffect::Opaque {
            theme.tokens.background.background =
                color(if dark { 0x414752 } else { 0xf2f3f5 }).into();
        }
        theme.font_family = font.family;
        theme.font_size = font.size;
        theme.radius = radius;
        theme.radius_lg = large;
        theme.shadow = false;
        theme.focus_ring = false;
        theme.motion.duration_fast = MOTION_STANDARD;
        theme.motion.duration_normal = MOTION_STANDARD;
        theme.motion.duration_slow = MOTION_MOVE;
        theme.motion.easing_enter =
            Easing::cubic_bezier(0., 0., 0.58, 1.).expect("valid Chakra ease-out curve");
        theme.motion.easing_exit =
            Easing::cubic_bezier(0.42, 0., 1., 1.).expect("valid Chakra ease-in curve");
        theme.motion.easing_move =
            Easing::cubic_bezier(0.42, 0., 0.58, 1.).expect("valid Chakra ease-in-out curve");
        theme.motion.spring_control = Spring::new(MOTION_STANDARD);
        theme.motion.spring_move = Spring::new(MOTION_MOVE).with_damping(1.).with_epsilon(0.1);
    });
    apply_scrollbar(cx);
}

fn apply_scrollbar(cx: &mut App) {
    // Refine the official Base scrollbar after Kit projects its colors and
    // system visibility mode. The 12px hit rail fits the history card gutter.
    let theme = gpui_kit::base::Theme::global_mut(cx);
    let scrollbar = std::mem::take(&mut theme.scrollbar);
    let rail_width = px(crate::visual::SCROLLBAR_RAIL_WIDTH);
    let styles = scrollbar
        .styles()
        .clone()
        .track(|style| style.width(rail_width))
        .track_hover(|style| style.width(rail_width))
        .track_active(|style| {
            style
                .width(rail_width)
                .border_color(gpui_kit::transparent_black())
        })
        .thumb(|style| {
            style
                .width(px(3.))
                .inset(px(2.))
                .radius(px(4.))
                .min_length(px(24.))
        })
        .thumb_hover(|style| style.width(px(6.)).inset(px(2.)).radius(px(4.)))
        .thumb_active(|style| style.width(px(8.)).inset(px(2.)).radius(px(4.)));
    theme.scrollbar = scrollbar.with_styles(styles).with_motion(
        gpui_kit::base::ScrollbarMotion::default()
            .with_idle(Duration::from_millis(900))
            .with_enter(MOTION_STANDARD)
            .with_exit(MOTION_STANDARD)
            .with_expand(MOTION_STANDARD),
    );
}

fn color(value: u32) -> Hsla {
    rgb(value).into()
}

/// The canvas is separate from the opaque surface used by menus and dialogs.
pub fn canvas_background(cx: &App) -> Hsla {
    crate::window_effect::shell_background(
        color(if cx.theme().is_dark() {
            0x15171b
        } else {
            0xffffff
        }),
        crate::window_effect::active(cx),
    )
}

/// Hairline for cards and inset outlines; same token in Opaque and material modes (`apply_colors` tones alpha).
pub fn container_border(cx: &App) -> Hsla {
    cx.theme().border
}

/// Show the picked RGB, not the contrast-adjusted control fill.
pub fn accent_swatch(accent: AccentColor) -> Hsla {
    match accent {
        AccentColor::Custom([r, g, b]) => color(u32::from_be_bytes([0, r, g, b])),
        _ => color(accent_palette(accent, false).primary),
    }
}

pub(crate) fn swatch_foreground(fill: Hsla) -> Hsla {
    // Black and white have equal contrast at relative luminance ~0.179.
    if accent::luminance(fill) > 0.179 {
        Hsla::black()
    } else {
        Hsla::white()
    }
}

/// Convert Kit's floating-point channels back to the bytes the user picked.
/// GPUI's packed u32 conversion truncates and can lose one step per round trip.
pub(crate) fn accent_rgb(value: Hsla) -> [u8; 3] {
    let rgb = value.to_rgb();
    [rgb.r, rgb.g, rgb.b].map(|v| (v * 255.).round() as u8)
}

pub(crate) fn preview_selection(accent: AccentColor, dark: bool) -> (Hsla, Hsla) {
    accent_palette(accent, dark).selection(dark)
}

#[cfg(test)]
mod contrast {
    use super::colors::apply_colors;
    use super::{accent_palette, color};
    use clipboard_core::preferences::{ThemeColor as AccentColor, WindowEffect};
    use gpui_kit::Rgba;
    use gpui_kit::component::ThemeColor;

    fn lin(channel: f32) -> f32 {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }
    fn lin_to(channel: f32) -> f32 {
        if channel <= 0.0031308 {
            12.92 * channel
        } else {
            1.055 * channel.powf(1. / 2.4) - 0.055
        }
    }
    fn lum(color: Rgba) -> f32 {
        0.2126 * lin(color.r) + 0.7152 * lin(color.g) + 0.0722 * lin(color.b)
    }
    fn ratio(a: Rgba, b: Rgba) -> f32 {
        let left = lum(a);
        let right = lum(b);
        (left.max(right) + 0.05) / (left.min(right) + 0.05)
    }
    /// Linear-light `src` over `dst`, matching what the shell renders.
    fn over(src: Rgba, dst: Rgba) -> Rgba {
        let mix = |s: f32, d: f32| lin_to(src.a * lin(s) + (1. - src.a) * lin(d));
        Rgba {
            r: mix(src.r, dst.r),
            g: mix(src.g, dst.g),
            b: mix(src.b, dst.b),
            a: 1.,
        }
    }
    /// The DWM Mica window tone before app layers (Windows theme-matching base).
    fn material_base(dark: bool) -> Rgba {
        color(if dark { 0x202020 } else { 0xf3f3f3 }).into()
    }
    fn material_shell_tint(dark: bool, opacity: u8) -> Rgba {
        use clipboard_core::preferences::WindowEffectPreference;
        let preference = WindowEffectPreference {
            effect: WindowEffect::Mica,
            opacity,
        };
        crate::window_effect::shell_background(
            color(if dark { 0x15171b } else { 0xffffff }),
            preference,
        )
        .into()
    }
    fn material_shell(dark: bool, opacity: u8) -> Rgba {
        over(material_shell_tint(dark, opacity), material_base(dark))
    }

    #[test]
    fn light_selection_stroke_clears_three_to_one() {
        for (accent, wash) in [
            (AccentColor::Cyan, 0xe3f0ee),
            (AccentColor::VibrantOrange, 0xffedd5),
            (AccentColor::GoogleBlue, 0xe8f0fe),
            (AccentColor::Rouge, 0xfee4e3),
        ] {
            let stroke: Rgba = color(accent_palette(accent, false).ring_light).into();
            assert!(ratio(stroke, color(0xffffff).into()) >= 3.0);
            assert!(ratio(stroke, color(wash).into()) >= 3.0);
        }
    }

    #[test]
    fn custom_accents_keep_controls_and_selected_rows_readable() {
        for rgb in [
            [0, 0, 0],
            [255, 255, 255],
            [128, 128, 128],
            [0, 0, 255],
            [255, 255, 0],
            [0, 255, 0],
            [255, 0, 0],
            [1, 35, 171],
        ] {
            let accent = AccentColor::Custom(rgb);
            let swatch = super::accent_swatch(accent);
            assert_eq!(super::accent_rgb(swatch), rgb);
            assert!(ratio(super::swatch_foreground(swatch).into(), swatch.into()) >= 4.5);
            for dark in [false, true] {
                let mut colors = ThemeColor::default();
                apply_colors(&mut colors, dark, WindowEffect::Opaque, accent, 72);
                for fill in [colors.primary, colors.primary_hover, colors.primary_active] {
                    assert!(ratio(fill.into(), colors.primary_foreground.into()) >= 4.5);
                }
                for text in [colors.accent_foreground, colors.link, colors.primary] {
                    assert!(ratio(text.into(), colors.list_active.into()) >= 4.5);
                }
                assert!(ratio(colors.ring.into(), colors.list_active.into()) >= 3.);

                // Material selections are a translucent wash over content and the
                // Material backdrop; the same controls must remain readable there.
                for opacity in [0u8, 72, 100] {
                    apply_colors(&mut colors, dark, WindowEffect::Mica, accent, opacity);
                    let content = over(colors.list.into(), material_shell(dark, opacity));
                    let active = over(colors.list_active.into(), content);
                    for text in [colors.accent_foreground, colors.link, colors.primary] {
                        assert!(
                            ratio(text.into(), active) >= 4.5,
                            "dark={dark} opacity={opacity} rgb={rgb:?}"
                        );
                    }
                    assert!(
                        ratio(colors.ring.into(), active) >= 3.,
                        "dark={dark} opacity={opacity} rgb={rgb:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn light_success_fill_clears_white_label() {
        let mut colors = ThemeColor::default();
        apply_colors(
            &mut colors,
            false,
            WindowEffect::Opaque,
            AccentColor::Cyan,
            72,
        );
        let fill: Rgba = colors.success.into();
        assert!(ratio(color(0xffffff).into(), fill) >= 4.5);
    }
    #[test]
    fn material_layers_keep_mica_visible_and_text_readable() {
        for effect in [WindowEffect::Frosted, WindowEffect::Mica] {
            for (dark, body, secondary) in [(false, 0x18181b, 0x52525b), (true, 0xf1f3f5, 0xb5becb)]
            {
                let mut colors = ThemeColor::default();
                for opacity in [0u8, 72, 100] {
                    for accent in [
                        AccentColor::Cyan,
                        AccentColor::VibrantOrange,
                        AccentColor::Rouge,
                        AccentColor::GoogleBlue,
                    ] {
                        apply_colors(&mut colors, dark, effect, accent, opacity);
                        let content = over(colors.list.into(), material_shell(dark, opacity));
                        let selected = over(colors.list_active.into(), content);
                        for text in [colors.accent_foreground, colors.link] {
                            assert!(
                                ratio(text.into(), selected) >= 4.5,
                                "dark={dark} effect={effect:?} opacity={opacity} accent={accent:?}"
                            );
                        }
                        assert!(
                            ratio(colors.ring.into(), selected) >= 3.,
                            "dark={dark} effect={effect:?} opacity={opacity} accent={accent:?}"
                        );
                    }
                }
                for opacity in [0u8, 72, 100] {
                    apply_colors(&mut colors, dark, effect, AccentColor::Cyan, opacity);
                    let shell = material_shell(dark, opacity);
                    let content = over(colors.list.into(), shell);
                    for text in [body, secondary] {
                        assert!(
                            ratio(color(text).into(), content) >= 4.5,
                            "dark={dark} effect={effect:?} opacity={opacity}"
                        );
                    }

                    // App layers must not pin the swapchain opaque: the material
                    // backdrop still changes the visible surface.
                    let tint = material_shell_tint(dark, opacity);
                    let on_black = over(colors.list.into(), over(tint, color(0).into()));
                    let on_white = over(colors.list.into(), over(tint, color(0xffffff).into()));
                    assert!(
                        lum(on_white) - lum(on_black) >= 0.2,
                        "material surface hid the backdrop (dark={dark}, effect={effect:?}, opacity={opacity})"
                    );

                    let hover: Rgba = colors.list_hover.into();
                    let active: Rgba = colors.list_active.into();
                    assert!(hover.a < 0.2 && active.a < 0.5, "dark={dark}");
                    let selected = over(active, content);
                    for text in [body, secondary] {
                        assert!(
                            ratio(color(text).into(), selected) >= 4.5,
                            "dark={dark} opacity={opacity}"
                        );
                    }
                }

                // Density 0 clears the veil so only the system backdrop shows;
                // the default keeps the Fluent low-alpha layer and 100 adds density.
                let mut clear = ThemeColor::default();
                let mut standard = ThemeColor::default();
                let mut dense = ThemeColor::default();
                apply_colors(&mut clear, dark, effect, AccentColor::Cyan, 0);
                apply_colors(&mut standard, dark, effect, AccentColor::Cyan, 72);
                apply_colors(&mut dense, dark, effect, AccentColor::Cyan, 100);
                assert_eq!(Rgba::from(clear.list).a, 0., "dark={dark}");
                let standard_alpha = Rgba::from(standard.list).a;
                let dense_alpha = Rgba::from(dense.list).a;
                assert!(standard_alpha > 0., "dark={dark}");
                assert!(dense_alpha > standard_alpha, "dark={dark}");
            }
        }
    }
}

//! Chakra 风格的原生主题：语义颜色与动效统一投影到 GPUI Kit。

use crate::fonts::ResolvedFonts;
use clipboard_core::preferences::{
    CornerRadiusPreference, FontPreference, ThemeColor as AccentColor, WindowEffect,
};
use gpui_kit::{
    App, Global, Hsla, Pixels, SharedString,
    base::{Easing, Spring},
    component::{ActiveTheme, Theme, ThemeColor},
    px, rgb,
};
use std::{sync::LazyLock, time::Duration};

mod accent;
use accent::accent_palette;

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
pub const FAST: Duration = Duration::from_millis(150);
pub const NORMAL: Duration = Duration::from_millis(200);
pub const SLOW: Duration = Duration::from_millis(300);
pub const PREVIEW_REVEAL: Duration = Duration::from_millis(190);

/// Theme-surface scrim on Frosted/Mica. Linear-light alpha of the opaque
/// surface over black (light) or white (dark) keeps body and secondary text
/// at or above 4.5:1 even when the shell opacity is 0.
const MATERIAL_CONTENT_ALPHA_LIGHT: f32 = 0.62;
const MATERIAL_CONTENT_ALPHA_DARK: f32 = 0.96;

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
        apply_colors(&mut theme.colors, dark, material.effect, accent);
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
        theme.motion.duration_fast = FAST;
        theme.motion.duration_normal = NORMAL;
        theme.motion.duration_slow = SLOW;
        theme.motion.easing_enter =
            Easing::cubic_bezier(0., 0., 0.58, 1.).expect("valid Chakra ease-out curve");
        theme.motion.easing_exit =
            Easing::cubic_bezier(0.42, 0., 1., 1.).expect("valid Chakra ease-in curve");
        theme.motion.easing_move =
            Easing::cubic_bezier(0.42, 0., 0.58, 1.).expect("valid Chakra ease-in-out curve");
        theme.motion.spring_control = Spring::new(NORMAL);
        theme.motion.spring_move = Spring::new(SLOW).with_damping(1.).with_epsilon(0.1);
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
            .with_enter(FAST)
            .with_exit(NORMAL)
            .with_expand(Duration::from_millis(180)),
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

fn apply_colors(colors: &mut ThemeColor, dark: bool, effect: WindowEffect, accent: AccentColor) {
    let surface = color(if dark { 0x22252b } else { 0xffffff });
    let foreground = color(if dark { 0xf1f3f5 } else { 0x18181b });
    let subtle = color(if dark { 0x1b1e23 } else { 0xfafafa });
    let muted = color(if dark { 0x2d3138 } else { 0xf4f4f5 });
    let border = color(if dark { 0x3a4049 } else { 0xe4e4e7 });
    let emphasized = color(if dark { 0x515b69 } else { 0xd4d4d8 });
    let secondary_text = color(if dark { 0xb5becb } else { 0x52525b });
    let has_material = effect != WindowEffect::Opaque;
    let control_strength = 0.60;
    let ink = color(if dark { 0xffffff } else { 0x000000 });
    let tint = |opaque: Hsla, ink: Hsla, coverage: f32| {
        if has_material {
            ink.opacity(control_strength * coverage)
        } else {
            opaque
        }
    };
    let content = if has_material {
        surface.opacity(if dark {
            MATERIAL_CONTENT_ALPHA_DARK
        } else {
            MATERIAL_CONTENT_ALPHA_LIGHT
        })
    } else {
        surface
    };
    let control = tint(surface, surface, 0.20);
    let control_muted = tint(muted, ink, 0.16);
    let control_hover = tint(muted, ink, 0.28);
    let control_pressed = tint(border, ink, 0.42);
    let control_selected = tint(surface, color(0xffffff), 0.55);
    let content_hover = tint(subtle, ink, 0.28);
    // Nested row/cell strokes only (`table_row_border`); window chrome and separators use `hairline` → `colors.border`.
    let content_border = if has_material {
        border.opacity(0.)
    } else {
        border
    };
    // `colors.border` drives both the canvas-shared separators (sidebar edge,
    // page-header rule, window frame, resize handle) and control outlines.
    // Solid paint makes those separators read as hard bars cut across the
    // system backdrop. Dropping alpha keeps them tonal while control outlines
    // stay legible; controls needing a hard edge use `emphasized`/`input`.
    let hairline = if has_material {
        border.opacity(0.55)
    } else {
        border
    };
    let palette = accent_palette(accent, dark);
    let primary = color(palette.primary);
    // Light text reuses the button hover step. Primary itself is too light for
    // text on the frosted selection wash (orange 4.18:1, 鸭青 4.06:1).
    let primary_text = color(if dark {
        palette.text_dark
    } else {
        palette.hover
    });
    let (accent_subtle, stroke) = palette.selection(dark);
    let white = color(0xffffff);
    // Foreground on bright semantic fills in dark mode (meets contrast vs. light fills).
    let status_on_bright = color(0x18181b);
    let status_fill_foreground = if dark { status_on_bright } else { white };
    // A custom palette also adapts its fill to the current surface. Keep
    // selection contrast independent of the desktop behind a material window.
    let custom = matches!(accent, AccentColor::Custom(_));
    let on_primary = if custom {
        status_fill_foreground
    } else {
        white
    };
    let selection_surface = if custom {
        accent_subtle
    } else {
        tint(accent_subtle, color(palette.ring), 0.45)
    };

    // Kit inputs (including Settings' internal search) use this surface.
    // Dialogs, menus, notifications and passive previews use popover instead.
    colors.background = control;
    colors.foreground = foreground;
    colors.border = hairline;
    colors.input = if has_material && dark {
        // Kit derives dark input fill from 70% of its input-border color.
        // Keep its fill and outline stable when only shell opacity changes.
        foreground.opacity(control_strength * 0.40)
    } else {
        emphasized
    };
    colors.accent = selection_surface;
    colors.accent_foreground = primary_text;
    colors.primary = primary;
    colors.primary_foreground = on_primary;
    colors.primary_hover = color(palette.hover);
    colors.primary_active = color(palette.active);
    colors.button_primary = colors.primary;
    colors.button_primary_foreground = on_primary;
    colors.button_primary_hover = colors.primary_hover;
    colors.button_primary_active = colors.primary_active;
    colors.secondary = control_muted;
    colors.secondary_foreground = foreground;
    colors.secondary_hover = tint(border, ink, 0.28);
    colors.secondary_active = tint(emphasized, ink, 0.42);
    colors.button_secondary = colors.secondary;
    colors.button_secondary_foreground = foreground;
    colors.button_secondary_hover = colors.secondary_hover;
    colors.button_secondary_active = colors.secondary_active;
    colors.button = control;
    colors.button_foreground = foreground;
    colors.button_hover = control_hover;
    colors.button_active = control_pressed;
    colors.muted = control_muted;
    colors.muted_foreground = secondary_text;
    colors.ring = stroke;
    colors.caret = primary_text;
    colors.selection = stroke.opacity(if dark { 0.35 } else { 0.2 });
    colors.group_box = content;
    colors.group_box_foreground = foreground;
    colors.accordion = content;
    colors.popover = surface;
    colors.popover_foreground = foreground;
    colors.sidebar = if has_material {
        surface.opacity(0.)
    } else {
        subtle
    };
    colors.sidebar_foreground = secondary_text;
    colors.sidebar_border = content_border;
    colors.sidebar_accent = selection_surface;
    colors.sidebar_accent_foreground = primary_text;
    colors.sidebar_primary = primary;
    colors.sidebar_primary_foreground = on_primary;
    colors.tab = control;
    colors.tab_foreground = secondary_text;
    colors.tab_active = control_selected;
    colors.tab_active_foreground = primary_text;
    // Disabled segmented tabs use this token for their outer background.
    // Keep it clear so they do not cover the shared track and selection indicator.
    colors.tab_bar = surface.opacity(0.);
    colors.tab_bar_segmented = control_muted;
    colors.list = content;
    colors.list_head = tint(subtle, ink, 0.16);
    colors.list_even = content;
    // Material hover/selection must not replace the scrim with a thin ink wash.
    colors.list_hover = if has_material { subtle } else { content_hover };
    colors.list_active = if has_material {
        accent_subtle
    } else {
        selection_surface
    };
    colors.list_active_border = stroke;
    colors.table = content;
    colors.table_head = tint(subtle, ink, 0.16);
    colors.table_head_foreground = secondary_text;
    colors.table_even = tint(subtle, ink, 0.08);
    colors.table_hover = if has_material { subtle } else { control_hover };
    colors.table_active = if has_material {
        accent_subtle
    } else {
        selection_surface
    };
    colors.table_active_border = stroke;
    colors.table_row_border = content_border;
    colors.table_foot = tint(subtle, ink, 0.16);
    colors.table_foot_foreground = secondary_text;
    colors.title_bar = if has_material {
        surface.opacity(0.)
    } else {
        subtle
    };
    colors.title_bar_border = content_border;
    colors.status_bar = if has_material {
        surface.opacity(0.)
    } else {
        subtle
    };
    colors.status_bar_border = content_border;
    colors.scrollbar = surface.opacity(0.);
    colors.scrollbar_thumb = secondary_text.opacity(0.45);
    colors.scrollbar_thumb_hover = secondary_text;
    colors.switch = if custom && dark {
        // The dark thumb must also stand out when the switch is off.
        color(0x71717a)
    } else {
        tint(emphasized, ink, 0.55)
    };
    colors.switch_thumb = on_primary;
    // Kit paints the remaining track at 20% of the filled bar color.
    colors.slider_bar = if dark { primary_text } else { primary };
    colors.slider_thumb = colors.slider_bar;
    colors.progress_bar = primary;
    colors.drag_border = primary;
    colors.drop_target = selection_surface;
    colors.link = primary_text;
    colors.link_hover = color(if dark {
        palette.text_dark
    } else {
        palette.active
    });
    colors.link_active = primary_text;
    colors.description_list_label = tint(subtle, ink, 0.16);
    colors.description_list_label_foreground = secondary_text;
    colors.skeleton = control_muted;
    colors.overlay = color(0x09090b).opacity(if dark { 0.7 } else { 0.45 });
    colors.window_border = border;

    colors.danger = color(if dark { 0xf87171 } else { 0xdc2626 });
    colors.danger_foreground = status_fill_foreground;
    colors.danger_hover = color(0xb91c1c);
    colors.danger_active = color(0x991b1b);
    colors.button_danger = color(0xb91c1c);
    colors.button_danger_foreground = white;
    colors.button_danger_hover = color(0x991b1b);
    colors.button_danger_active = color(0x7f1d1d);
    // `#16a34a` with a white label is 3.30:1. Match the success button so the
    // light fill clears 4.5:1, and keep a darker hover than that fill.
    colors.success = color(if dark { 0x4ade80 } else { 0x15803d });
    colors.success_foreground = status_fill_foreground;
    colors.success_hover = color(if dark { 0x15803d } else { 0x166534 });
    colors.success_active = color(if dark { 0x166534 } else { 0x14532d });
    colors.button_success = color(0x15803d);
    colors.button_success_foreground = white;
    colors.button_success_hover = color(0x166534);
    colors.button_success_active = color(0x14532d);
    colors.warning = color(if dark { 0xfbbf24 } else { 0xb45309 });
    colors.warning_foreground = status_fill_foreground;
    colors.warning_hover = color(0x92400e);
    colors.warning_active = color(0x78350f);
    colors.button_warning = color(0xb45309);
    colors.button_warning_foreground = white;
    colors.button_warning_hover = colors.warning_hover;
    colors.button_warning_active = colors.warning_active;
    colors.info = primary_text;
    colors.info_foreground = on_primary;
    colors.info_hover = colors.primary_hover;
    colors.info_active = colors.primary_active;
    colors.button_info = primary;
    colors.button_info_foreground = on_primary;
    colors.button_info_hover = colors.primary_hover;
    colors.button_info_active = colors.primary_active;
    colors.blue = primary_text;
    colors.blue_light = selection_surface;
    colors.red = colors.danger;
    colors.red_light = tint(
        color(if dark { 0x300c0c } else { 0xfef2f2 }),
        colors.danger,
        0.35,
    );
    colors.green = colors.success;
    colors.green_light = tint(
        color(if dark { 0x052e16 } else { 0xf0fdf4 }),
        colors.success,
        0.35,
    );
    colors.yellow = colors.warning;
    colors.yellow_light = tint(
        color(if dark { 0x2d1800 } else { 0xfffbeb }),
        colors.warning,
        0.35,
    );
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
    use super::{accent_palette, apply_colors, color};
    use clipboard_core::preferences::{ThemeColor as AccentColor, WindowEffect};
    use gpui_kit::Rgba;
    use gpui_kit::component::ThemeColor;

    fn ratio(a: Rgba, b: Rgba) -> f32 {
        fn lin(channel: f32) -> f32 {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        }
        let lum =
            |color: Rgba| 0.2126 * lin(color.r) + 0.7152 * lin(color.g) + 0.0722 * lin(color.b);
        let left = lum(a);
        let right = lum(b);
        (left.max(right) + 0.05) / (left.min(right) + 0.05)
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
                apply_colors(&mut colors, dark, WindowEffect::Frosted, accent);
                for fill in [colors.primary, colors.primary_hover, colors.primary_active] {
                    assert!(ratio(fill.into(), colors.primary_foreground.into()) >= 4.5);
                }
                for text in [colors.accent_foreground, colors.link, colors.primary] {
                    assert!(ratio(text.into(), colors.list_active.into()) >= 4.5);
                }
                assert!(ratio(colors.ring.into(), colors.list_active.into()) >= 3.);
            }
        }
    }

    #[test]
    fn light_success_fill_clears_white_label() {
        let mut colors = ThemeColor::default();
        apply_colors(&mut colors, false, WindowEffect::Opaque, AccentColor::Cyan);
        let fill: Rgba = colors.success.into();
        assert!(ratio(color(0xffffff).into(), fill) >= 4.5);
    }
    #[test]
    fn material_content_scrim_clears_text_on_an_opposing_backdrop() {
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
        fn over(src: Rgba, dst: Rgba) -> Rgba {
            let mix = |s: f32, d: f32| lin_to(src.a * lin(s) + (1. - src.a) * lin(d));
            Rgba {
                r: mix(src.r, dst.r),
                g: mix(src.g, dst.g),
                b: mix(src.b, dst.b),
                a: 1.,
            }
        }
        for (dark, worst, body, secondary) in [
            (false, 0x000000, 0x18181b, 0x52525b),
            (true, 0xffffff, 0xf1f3f5, 0xb5becb),
        ] {
            let mut colors = ThemeColor::default();
            apply_colors(&mut colors, dark, WindowEffect::Frosted, AccentColor::Cyan);
            let backdrop = over(colors.list.into(), color(worst).into());
            for text in [body, secondary] {
                let left = lum(color(text).into());
                let right = lum(backdrop);
                assert!(
                    (left.max(right) + 0.05) / (left.min(right) + 0.05) >= 4.5,
                    "dark={dark}"
                );
            }
            let hover: Rgba = colors.list_hover.into();
            let active: Rgba = colors.list_active.into();
            assert!(hover.a >= 1.0 - f32::EPSILON);
            assert!(active.a >= 1.0 - f32::EPSILON);
        }
    }
}

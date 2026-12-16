//! Semantic color projection for the active light/dark and window-material mode.

use clipboard_core::preferences::{ThemeColor as AccentColor, WindowEffect};
use gpui_kit::Hsla;
use gpui_kit::component::ThemeColor;

use super::accent::accent_palette;
use super::color;

/// Material surfaces stay close to the DWM backdrop, as Fluent Mica apps do.
/// Light mode keeps more white so cards read over the light wallpaper tint;
/// dark mode uses a hairline white veil so Mica remains visible.
const MATERIAL_CONTENT_INK_DARK: f32 = 0.035;
const MATERIAL_CONTENT_ALPHA_LIGHT: f32 = 0.34;
const MATERIAL_HOVER_INK_DARK: f32 = 0.045;
const MATERIAL_HOVER_INK_LIGHT: f32 = 0.04;
/// Pre-mixed accent subtle tone over the backdrop: keeps the wash visible
/// while leaving most of Mica/Acrylic uncovered.
const MATERIAL_SELECTION_ALPHA: f32 = 0.35;
/// Translucent white control faces (Fluent `--control`): 6% dark, 72% light.
/// Opaque mode keeps the zinc ladder instead.
const MATERIAL_CONTROL_ALPHA_DARK: f32 = 0.06;
const MATERIAL_CONTROL_ALPHA_LIGHT: f32 = 0.72;
/// Saved default of the density slider. Material veils are calibrated at this
/// value so existing preferences keep the low-alpha Fluent look; dragging to 0
/// removes the content veil for a pure system backdrop, while 100 adds density.
const MATERIAL_DEFAULT_DENSITY: f32 = 72.;

pub(super) fn apply_colors(
    colors: &mut ThemeColor,
    dark: bool,
    effect: WindowEffect,
    accent: AccentColor,
    opacity: u8,
) {
    let surface = color(if dark { 0x22252b } else { 0xffffff });
    let foreground = color(if dark { 0xf1f3f5 } else { 0x18181b });
    let subtle = color(if dark { 0x1b1e23 } else { 0xfafafa });
    let muted = color(if dark { 0x2d3138 } else { 0xf4f4f5 });
    let border = color(if dark { 0x3a4049 } else { 0xe4e4e7 });
    let emphasized = color(if dark { 0x515b69 } else { 0xd4d4d8 });
    let secondary_text = color(if dark { 0xb5becb } else { 0x52525b });
    let has_material = effect != WindowEffect::Opaque;
    let density = if has_material {
        (f32::from(opacity) / MATERIAL_DEFAULT_DENSITY).clamp(0., 1.4)
    } else {
        1.
    };
    let control_strength = 0.60;
    let ink = color(if dark { 0xffffff } else { 0x000000 });
    let tint = |opaque: Hsla, ink: Hsla, coverage: f32| {
        if has_material {
            ink.opacity(control_strength * coverage)
        } else {
            opaque
        }
    };
    let white = color(0xffffff);
    let content = if has_material {
        if dark {
            ink.opacity(MATERIAL_CONTENT_INK_DARK * density)
        } else {
            white.opacity(MATERIAL_CONTENT_ALPHA_LIGHT * density)
        }
    } else {
        surface
    };
    let material_hover = ink.opacity(if dark {
        MATERIAL_HOVER_INK_DARK
    } else {
        MATERIAL_HOVER_INK_LIGHT
    });
    let control = if has_material {
        white.opacity(if dark {
            MATERIAL_CONTROL_ALPHA_DARK
        } else {
            MATERIAL_CONTROL_ALPHA_LIGHT
        })
    } else {
        tint(surface, surface, 0.20)
    };
    let control_muted = tint(muted, ink, 0.16);
    let control_hover = tint(muted, ink, 0.28);
    let control_pressed = tint(border, ink, 0.42);
    let control_selected = tint(surface, white, 0.55);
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
    // Over a translucent material wash the muted stroke ring is too close to
    // the selected row tone; use the accent text step for outlines there.
    let ring = if has_material { primary_text } else { stroke };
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
    // Material selections are a translucent subtle accent wash over the
    // backdrop, not an opaque block that punches a hole in Mica/Acrylic.
    let selection_surface = if has_material {
        accent_subtle.opacity(MATERIAL_SELECTION_ALPHA)
    } else if custom {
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
    colors.ring = ring;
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
    // Material hover/selection is another low-alpha layer, never an opaque
    // replacement for the surface.
    colors.list_hover = if has_material {
        material_hover
    } else {
        content_hover
    };
    colors.list_active = selection_surface;
    colors.list_active_border = ring;
    colors.table = content;
    colors.table_head = tint(subtle, ink, 0.16);
    colors.table_head_foreground = secondary_text;
    colors.table_even = tint(subtle, ink, 0.08);
    colors.table_hover = if has_material {
        material_hover
    } else {
        control_hover
    };
    colors.table_active = selection_surface;
    colors.table_active_border = ring;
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

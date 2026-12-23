//! Shared spacing, control sizing and motion for the native UI.
pub(crate) mod segmented;

use clipboard_core::preferences::CardDensity;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
// Logical-pixel scale shared by application layouts and official Kit controls.
pub const SPACE_1: f32 = 4.;
pub const SPACE_2: f32 = 8.;
pub const SPACE_3: f32 = 12.;
pub const SPACE_4: f32 = 16.;
pub const SPACE_6: f32 = 24.;
pub const CONTROL_HEIGHT: f32 = 32.;
pub const CONTROL_HEIGHT_LARGE: f32 = 36.;
pub const CONTROL_HEIGHT_COMPACT: f32 = 28.;
pub const DROPDOWN_ROW_GAP: f32 = 2.;

pub const TEXT_SMALL: f32 = 12.;
pub const TEXT_BODY: f32 = 14.;
pub const TEXT_DIALOG: f32 = 16.;
pub const ICON_SMALL: f32 = 14.;
pub const ICON_SIZE: f32 = 16.;
pub const BORDER_WIDTH: f32 = 1.;
pub const SCROLLBAR_RAIL_WIDTH: f32 = 12.;
pub const CHOICE_MAX_WIDTH: f32 = 640.;
pub const TOGGLE_PADDING_Y: f32 = 6.;
pub const DIALOG_WIDTH_COMPACT: f32 = 400.;
pub const DIALOG_WIDTH: f32 = 448.;
pub const COPY_LINE_HEIGHT: f32 = 1.6;

pub fn popover_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(2.), hsla(0., 0., 0., 0.2)).blur_radius(px(12.))]
}

/// A soft downward shadow and a tighter edge for custom-radius surfaces.
/// Leave three blur radii to the native boundary to avoid a rectangular cutoff.
pub fn notification_shadow(dark: bool) -> Vec<BoxShadow> {
    let ambient = if dark { 0.32 } else { 0.16 };
    vec![
        BoxShadow::new(px(0.), px(8.), hsla(0., 0., 0., ambient)).blur_radius(px(5.)),
        BoxShadow::new(px(0.), px(2.), hsla(0., 0., 0., 0.13)).blur_radius(px(4.)),
    ]
}

pub fn control_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(1.), hsla(0., 0., 0., 0.12)).blur_radius(px(3.))]
}

pub const PAGE_PADDING: f32 = 10.;
pub const LIST_CHROME_GAP: f32 = PAGE_PADDING - 2.;
pub fn card_padding(density: CardDensity) -> f32 {
    match density {
        CardDensity::Compact => SPACE_2,
        CardDensity::Standard => 10.,
        CardDensity::Spacious => SPACE_3,
    }
}
/// Card and hover plain-text previews: match `TEXT_BODY` with a unitless body line height.
pub const PREVIEW_LINE_HEIGHT: f32 = TEXT_BODY * COPY_LINE_HEIGHT;
pub const HOVER_LINE_HEIGHT: f32 = 22.4;
pub const METADATA_ROW_HEIGHT: f32 = 20.;
pub const FILE_THUMBNAIL_WIDTH: f32 = 48.;
pub const FILE_THUMBNAIL_HEIGHT: f32 = 36.;
/// Height of the 7-day history bar chart on the Data settings page.
pub const DAILY_CHART_HEIGHT: f32 = 152.;

pub fn history_body_width(viewport: Pixels, density: CardDensity) -> Pixels {
    history_card_body_width((viewport - px(2. * PAGE_PADDING)).max(px(1.)), density)
}

pub fn history_card_body_width(card_width: Pixels, density: CardDensity) -> Pixels {
    (card_width - px(2. * (BORDER_WIDTH + card_padding(density)))).max(px(1.))
}

pub fn row_height_for_body(density: CardDensity, body_height: f32) -> f32 {
    let spacing = card_spacing(density);
    // Row padding, card padding and border, the gap above metadata, then the metadata row.
    spacing * 2.
        + card_padding(density) * 2.
        + BORDER_WIDTH * 2.
        + body_height
        + spacing
        + METADATA_ROW_HEIGHT
}

pub fn row_height(density: CardDensity, preview_lines: u8) -> f32 {
    row_height_for_body(
        density,
        PREVIEW_LINE_HEIGHT * f32::from(preview_lines.max(1)),
    )
}

/// One-sided inset around a card inside its row.
pub fn card_spacing(density: CardDensity) -> f32 {
    match density {
        CardDensity::Compact => 2.,
        CardDensity::Standard => 4.,
        CardDensity::Spacious => 6.,
    }
}

/// Extra height the last row carries so its bottom inset is PAGE_PADDING
/// instead of the usual card_spacing. Row height, padding, and the virtual
/// list's trailing offset all derive from this single delta.
pub fn last_row_extra(density: CardDensity) -> f32 {
    PAGE_PADDING - card_spacing(density)
}

pub fn thumbnail_size(density: CardDensity) -> (f32, f32) {
    match density {
        CardDensity::Compact => (96., 56.),
        CardDensity::Standard => (120., 68.),
        CardDensity::Spacious => (140., 88.),
    }
}

/// GPUI Kit's medium segmented tabs use `text_sm` (0.875 rem).
pub(crate) const FILTER_LABEL_SIZE: Rems = rems(0.875);

/// GPUI Kit 1.0 sizes segmented rails, gaps and label padding in rem.
pub(crate) const SEGMENTED_RAIL_INSET: Rems = rems(0.25);
pub(crate) const SEGMENTED_TAB_GAP: Rems = rems(0.125);
pub(crate) const SEGMENTED_MEDIUM_PADDING: Rems = rems(0.75);
pub(crate) const SEGMENTED_LARGE_PADDING: Rems = rems(1.);

pub(crate) fn segmented_rail_chrome(tabs: usize, rem: Pixels) -> Pixels {
    (SEGMENTED_RAIL_INSET * 2. + SEGMENTED_TAB_GAP * tabs.saturating_sub(1) as f32).to_pixels(rem)
}

pub(crate) fn segmented_label_padding(padding_x: Rems, rem: Pixels) -> Pixels {
    (padding_x * 2.).to_pixels(rem)
}

pub(crate) fn toolbar_text_width(
    text: SharedString,
    font_size: Pixels,
    window: &Window,
    cx: &App,
) -> Pixels {
    let mut style = window.text_style();
    style.font_family = cx.theme().font_family.clone();
    let run = style.to_run(text.len());
    window
        .text_system()
        .shape_line(text, font_size, &[run], None)
        .width
}

/// Outline padding, dropdown caret, and the gap in front of the caret.
pub const GROUP_SELECT_CHROME: f32 = 52.;

/// Size the trigger for the current group, without taking over the category rail.
pub fn group_select_width(viewport: f32, label_width: f32) -> f32 {
    (label_width + GROUP_SELECT_CHROME).min((viewport * 0.4).min(160.))
}
pub const DRAG_MOTION_DURATION: Duration = crate::design_system::MOTION_MOVE;
pub const DRAG_EDGE_ZONE: f32 = 32.;
pub const DRAG_SCROLL_INTERVAL: Duration = Duration::from_millis(60);
pub const HISTORY_DRAG_SCROLL_TICKS: usize = 2;
pub const MOTION_DURATION: Duration = crate::design_system::MOTION_STANDARD;

/// Interpolate painted channels, not HSL hue: neutral-to-blue must not pass
/// through green. Premultiplication also excludes invisible endpoint colors.
#[derive(Clone, Copy, PartialEq)]
struct TransitionColor(Rgba);

impl TransitionColor {
    fn new(color: Hsla) -> Self {
        let color: Rgba = color.into();
        Self(Rgba {
            r: color.r * color.a,
            g: color.g * color.a,
            b: color.b * color.a,
            a: color.a,
        })
    }

    fn color(self) -> Hsla {
        let color = self.0;
        if color.a == 0. {
            return transparent_black();
        }
        Rgba {
            r: color.r / color.a,
            g: color.g / color.a,
            b: color.b / color.a,
            a: color.a,
        }
        .into()
    }
}

impl gpui_kit::base::motion::Interpolate for TransitionColor {
    fn interpolate(&self, target: &Self, progress: f32) -> Self {
        let progress = progress.clamp(0., 1.);
        let mix = |from: f32, to: f32| from + (to - from) * progress;
        Self(Rgba {
            r: mix(self.0.r, target.0.r),
            g: mix(self.0.g, target.0.g),
            b: mix(self.0.b, target.0.b),
            a: mix(self.0.a, target.0.a),
        })
    }
}

pub fn transition_color(
    id: impl Into<ElementId>,
    target: Hsla,
    transition: gpui_kit::base::motion::Transition,
    window: &mut Window,
    cx: &mut App,
) -> Hsla {
    gpui_kit::base::motion::transition(
        id.into(),
        TransitionColor::new(target),
        transition,
        window,
        cx,
    )
    .color()
}

fn motion(cx: &App) -> Animation {
    let easing = cx.theme().motion.easing_enter.clone();
    Animation::new(MOTION_DURATION).with_easing(move |progress| easing.sample(progress))
}

pub fn reveal(element: Div, id: impl Into<ElementId>, cx: &App) -> AnyElement {
    if cx.reduce_motion() {
        return element.into_any_element();
    }
    element
        .relative()
        .with_animation(id, motion(cx), |element, progress| {
            element.top(px(SPACE_1 * (1. - progress))).opacity(progress)
        })
        .into_any_element()
}

pub fn reflow(
    element: impl IntoElement,
    offset: f32,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnyElement {
    if cx.reduce_motion() {
        return element.into_any_element();
    }
    let easing = cx.theme().motion.easing_move.clone();
    RowTranslation::new(element.into_any_element())
        .with_animation(
            id,
            Animation::new(DRAG_MOTION_DURATION)
                .with_easing(move |progress| easing.sample(progress)),
            move |mut element, progress| {
                element.from = point(offset * (1. - progress), 0.);
                element.to = element.from;
                element
            },
        )
        .into_any_element()
}

pub fn reflow_2d(
    element: impl IntoElement,
    offset: Point<f32>,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnyElement {
    if cx.reduce_motion() {
        return element.into_any_element();
    }
    let easing = cx.theme().motion.easing_move.clone();
    RowTranslation::new(element.into_any_element())
        .with_animation(
            id,
            Animation::new(DRAG_MOTION_DURATION)
                .with_easing(move |progress| easing.sample(progress)),
            move |mut element, progress| {
                let remaining = 1. - progress;
                element.from = point(offset.x * remaining, offset.y * remaining);
                element.to = element.from;
                element
            },
        )
        .into_any_element()
}

pub fn reflow_to_2d(
    element: impl IntoElement,
    from: Point<f32>,
    to: Point<f32>,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnyElement {
    if cx.reduce_motion() {
        return element.into_any_element();
    }
    let easing = cx.theme().motion.easing_move.clone();
    RowTranslation::new(element.into_any_element())
        .with_animation(
            id,
            Animation::new(DRAG_MOTION_DURATION)
                .with_easing(move |progress| easing.sample(progress)),
            move |mut element, progress| {
                element.from = point(
                    from.x + (to.x - from.x) * progress,
                    from.y + (to.y - from.y) * progress,
                );
                element.to = element.from;
                element
            },
        )
        .into_any_element()
}

#[derive(Default)]
pub struct DragProgress {
    painted: Cell<f32>,
    frame: Cell<Option<f32>>,
}

impl DragProgress {
    pub fn get(&self) -> f32 {
        self.painted.get()
    }

    pub fn reset(&self) {
        self.painted.set(0.);
        self.frame.set(None);
    }

    #[cfg(test)]
    pub fn set(&self, progress: f32) {
        self.painted.set(progress);
    }
}

pub fn drag_yield(
    element: Div,
    from: f32,
    to: f32,
    started: Option<Instant>,
    progress: Rc<DragProgress>,
    cx: &App,
) -> AnyElement {
    let mut translated = RowTranslation::new(element);
    translated.from = point(0., from);
    translated.to = point(0., to);
    translated.started = started;
    translated.progress = Some(progress);
    if !crate::design_system::motion_enabled(cx) {
        translated.started = None;
    }
    translated.into_any_element()
}

// The virtual list owns the row's layout origin. Translate only its child during
// prepaint so drawing and hitboxes move together without changing Taffy geometry.
struct RowTranslation {
    child: AnyElement,
    from: Point<f32>,
    to: Point<f32>,
    started: Option<Instant>,
    progress: Option<Rc<DragProgress>>,
}

impl RowTranslation {
    fn new(child: impl IntoElement) -> Self {
        Self {
            child: child.into_any_element(),
            from: point(0., 0.),
            to: point(0., 0.),
            started: None,
            progress: None,
        }
    }
}

impl Element for RowTranslation {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let sample = || {
            self.started.map_or(1., |started| {
                cx.theme().motion.easing_move.sample(
                    (started.elapsed().as_secs_f32() / DRAG_MOTION_DURATION.as_secs_f32()).min(1.),
                )
            })
        };
        let progress = if let Some(shared) = &self.progress {
            if let Some(progress) = shared.frame.get() {
                progress
            } else {
                let progress = sample();
                shared.frame.set(Some(progress));
                shared.painted.set(progress);
                let shared = shared.clone();
                window.on_next_frame(move |_, _| shared.frame.set(None));
                progress
            }
        } else {
            sample()
        };
        let offset = point(
            self.from.x + (self.to.x - self.from.x) * progress,
            self.from.y + (self.to.y - self.from.y) * progress,
        );
        window.with_element_offset(point(px(offset.x), px(offset.y)), |window| {
            self.child.prepaint(window, cx);
        });
        if progress < 1. && self.from != self.to {
            window.request_animation_frame();
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

#[cfg(test)]
mod color_transition_tests {
    use super::TransitionColor;
    use gpui_kit::base::motion::Interpolate as _;
    use gpui_kit::{Hsla, Rgba, rgb};

    fn assert_channels_between(color: Hsla, from: Hsla, to: Hsla) {
        let color: Rgba = color.into();
        let from: Rgba = from.into();
        let to: Rgba = to.into();
        for (value, start, end) in [
            (color.r, from.r, to.r),
            (color.g, from.g, to.g),
            (color.b, from.b, to.b),
        ] {
            assert!(value >= start.min(end) - 0.00001);
            assert!(value <= start.max(end) + 0.00001);
        }
    }

    #[test]
    fn neutral_blue_hover_never_introduces_green_on_entry_exit_or_retarget() {
        for (neutral, blue) in [(0xffffff, 0xeff6ff), (0x252525, 0x284d80)] {
            let neutral: Hsla = rgb(neutral).into();
            let blue: Hsla = rgb(blue).into();
            let start = TransitionColor::new(neutral);
            let target = TransitionColor::new(blue);
            for step in 0..=20 {
                let progress = step as f32 / 20.;
                let entering = start.interpolate(&target, progress);
                assert_channels_between(entering.color(), neutral, blue);
                let interrupted = start.interpolate(&target, 0.37);
                let leaving = interrupted.interpolate(&start, progress);
                assert_channels_between(leaving.color(), neutral, blue);
                let reentered = leaving.interpolate(&target, 0.43);
                assert_channels_between(reentered.color(), neutral, blue);
            }
        }
    }

    #[test]
    fn transparent_endpoint_rgb_cannot_tint_a_fading_surface() {
        let invisible = TransitionColor::new(
            Rgba {
                r: 1.,
                g: 0.,
                b: 0.,
                a: 0.,
            }
            .into(),
        );
        let blue = TransitionColor::new(
            Rgba {
                r: 0.,
                g: 0.,
                b: 1.,
                a: 0.6,
            }
            .into(),
        );
        for step in 1..=10 {
            let progress = step as f32 / 10.;
            let color: Rgba = invisible.interpolate(&blue, progress).color().into();
            assert!(color.r.abs() < 0.00001);
            assert!(color.g.abs() < 0.00001);
            assert!((color.b - 1.).abs() < 0.00001);
            assert!((color.a - 0.6 * progress).abs() < 0.00001);
        }
        let hidden: Rgba = blue.interpolate(&invisible, 1.).color().into();
        assert_eq!((hidden.r, hidden.g, hidden.b, hidden.a), (0., 0., 0., 0.));
    }
}

#[cfg(test)]
mod card_height_tests {
    use super::{
        CardDensity, FILE_THUMBNAIL_HEIGHT, PAGE_PADDING, history_body_width,
        history_card_body_width, px, row_height, row_height_for_body,
    };

    #[test]
    fn unused_preview_lines_do_not_stretch_the_card() {
        let density = CardDensity::Standard;
        assert!(row_height(density, 1) < row_height(density, 2));
        assert!(row_height(density, 2) < row_height(density, 3));
        assert!(row_height_for_body(density, FILE_THUMBNAIL_HEIGHT) < row_height(density, 3));
    }
    #[test]
    fn viewport_and_card_body_widths_share_the_same_surface_chrome() {
        let density = CardDensity::Standard;
        let card_width = px(320.);
        assert_eq!(
            history_body_width(card_width + px(2. * PAGE_PADDING), density),
            history_card_body_width(card_width, density)
        );
    }
}

#[cfg(test)]
mod group_select_width_tests {
    use super::group_select_width;

    #[test]
    fn long_group_names_leave_room_for_categories_without_widening_short_names() {
        assert_eq!(group_select_width(420., 56.), group_select_width(320., 56.));
        assert_eq!(group_select_width(320., 400.), 128.);
        assert_eq!(group_select_width(560., 400.), 160.);
    }
}

#[cfg(test)]
mod segmented_metrics_tests {
    use super::{
        SEGMENTED_LARGE_PADDING, SEGMENTED_MEDIUM_PADDING, segmented_label_padding,
        segmented_rail_chrome,
    };
    use gpui_kit::px;

    #[test]
    fn segmented_rail_chrome_tracks_rem_size() {
        for (rem, tabs, expected) in [
            (12., 6, 13.5),
            (12., 4, 10.5),
            (14., 6, 15.75),
            (14., 4, 12.25),
            (18., 6, 20.25),
            (18., 4, 15.75),
        ] {
            assert_eq!(
                segmented_rail_chrome(tabs, px(rem)),
                px(expected),
                "rem={rem}, tabs={tabs}"
            );
        }
    }

    #[test]
    fn segmented_label_padding_tracks_rem_size() {
        for (rem, padding, expected) in [
            (12., SEGMENTED_MEDIUM_PADDING, 18.),
            (12., SEGMENTED_LARGE_PADDING, 24.),
            (14., SEGMENTED_MEDIUM_PADDING, 21.),
            (14., SEGMENTED_LARGE_PADDING, 28.),
            (18., SEGMENTED_MEDIUM_PADDING, 27.),
            (18., SEGMENTED_LARGE_PADDING, 36.),
        ] {
            assert_eq!(
                segmented_label_padding(padding, px(rem)),
                px(expected),
                "rem={rem}, padding={padding:?}"
            );
        }
    }
}

use super::*;
use gpui_kit::component::{
    accordion::Accordion,
    checkbox::Checkbox,
    setting::{RenderOptions, SettingItem},
};

/// Equal-track grid for dense setting tiles. Tiles stretch to the tallest
/// cell of their row, so a page of tiles stays compact instead of leaving a
/// tall single column beside empty space.
pub(super) fn settings_grid(columns: u16) -> Div {
    div().w_full().min_w_0().grid().grid_cols(columns).gap_2()
}

/// Search opens the details without changing how the unfiltered page was left.
pub(super) fn details(
    id: &'static str,
    title: impl IntoElement,
    expanded: bool,
    options: &RenderOptions,
    window: &mut Window,
    cx: &mut App,
    content: impl FnOnce(&App) -> Div,
) -> Accordion {
    let state = window.use_keyed_state((id, usize::from(expanded)), cx, |_, _| expanded);
    let open = *state.read(cx);
    Accordion::new(id)
        .bordered(false)
        .disabled(options.is_disabled())
        .with_size(options.size())
        .w_full()
        .h_auto()
        .item(|item| {
            item.open(open)
                .title(title)
                .title_style(StyleRefinement::default().px_0())
                .content_style(StyleRefinement::default().px_0())
                .child(content(cx))
        })
        .on_toggle_click(move |indices, _, cx| {
            let expanded = indices.contains(&0);
            if open != expanded {
                state.update(cx, |value, cx| {
                    *value = expanded;
                    cx.notify();
                });
            }
        })
}

fn tile_frame(cx: &App) -> Div {
    div()
        .w_full()
        .min_w_0()
        .h_full()
        .p_3()
        .rounded(cx.theme().radius)
        .bg(cx.theme().muted.opacity(0.5))
}

pub(super) fn settings_checkbox(id: impl Into<ElementId>, label: &'static str) -> Checkbox {
    // Kit 0.13 offsets the medium indicator for first-line alignment. Match
    // that inset on the label and balance the row for wrapped labels too.
    let inset = rems(0.125);
    Checkbox::new(id)
        .items_center()
        .pb(inset)
        .accessibility_label(label)
        .child(div().pt(inset).whitespace_normal().child(label))
}

/// Read-only metric tile: a caption, the value, and an optional hint.
pub(super) fn stat_tile(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    hint: Option<SharedString>,
    cx: &App,
) -> Div {
    tile_frame(cx)
        .v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .whitespace_normal()
                .child(label.into()),
        )
        .child(
            div()
                .text_lg()
                .font_semibold()
                .whitespace_normal()
                .child(value.into()),
        )
        .when_some(hint, |tile, hint| {
            tile.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(hint),
            )
        })
}

/// Wrap a tile grid (or any full-width layout) as one searchable setting item.
pub(super) fn tiles_item<F, E>(keywords: &[&'static str], render: F) -> SettingItem
where
    E: IntoElement,
    F: Fn(&RenderOptions, &mut Window, &mut App) -> E + 'static,
{
    SettingItem::render(render).keywords(keywords.iter().copied())
}

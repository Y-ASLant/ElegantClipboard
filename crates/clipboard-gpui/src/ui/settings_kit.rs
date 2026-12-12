use super::*;
use gpui_kit::component::{
    Size,
    checkbox::Checkbox,
    radio::Radio,
    setting::{RenderOptions, SettingItem},
    switch::Switch,
};

/// Equal-track grid for dense setting tiles. Tiles stretch to the tallest
/// cell of their row, so a page of tiles stays compact instead of leaving a
/// tall single column beside empty space.
pub(super) fn settings_grid(columns: u16) -> Div {
    div().w_full().min_w_0().grid().grid_cols(columns).gap_2()
}

pub(super) fn tile_frame(cx: &App) -> Div {
    div()
        .w_full()
        .min_w_0()
        .h_full()
        .p_3()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
}

pub(super) fn switch_tile(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    size: Size,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let title: SharedString = title.into();
    tile_frame(cx)
        .h_flex()
        .items_center()
        .gap_3()
        .py_2()
        .when(disabled, |tile| tile.opacity(0.5))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .whitespace_normal()
                .child(title.clone()),
        )
        .child(
            Switch::new(id)
                .flex_shrink_0()
                .checked(checked)
                .disabled(disabled)
                .with_size(size)
                .accessibility_label(title)
                .on_change(on_change),
        )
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

pub(super) fn checkbox_tile(
    id: impl Into<ElementId>,
    title: &'static str,
    checked: bool,
    disabled: bool,
    size: Size,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    tile_frame(cx)
        .h_flex()
        .items_center()
        .py_2()
        .when(disabled, |tile| tile.opacity(0.5))
        .child(
            settings_checkbox(id, title)
                .w_full()
                .checked(checked)
                .disabled(disabled)
                .with_size(size)
                .on_change(on_change),
        )
}

pub(super) fn choice_card(
    title: &'static str,
    selected: bool,
    disabled: bool,
    size: Size,
    cx: &App,
) -> Radio {
    let primary = cx.theme().primary;
    Radio::new(title)
        .label(title)
        .with_size(size)
        .disabled(disabled)
        .flex_1()
        .flex_basis(rems(10.))
        .self_stretch()
        .min_w_0()
        .px_3()
        .py_2()
        .font_medium()
        .whitespace_normal()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(if selected { primary } else { cx.theme().border })
        .when(selected, |radio| radio.bg(cx.theme().accent))
        .when(!disabled, |radio| {
            radio.hover(move |style| style.border_color(primary))
        })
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

/// Sub-heading inside a group of tiles, so related tiles read as one block.
pub(super) fn tiles_heading(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .w_full()
        .pt_1()
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

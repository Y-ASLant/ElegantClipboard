use super::*;
use gpui_kit::component::{
    Size,
    checkbox::Checkbox,
    setting::{RenderOptions, SettingItem},
    switch::Switch,
};

/// Equal-track grid for dense setting tiles. Tiles stretch to the tallest
/// cell of their row, so a page of tiles stays compact instead of leaving a
/// tall single column beside empty space.
pub(super) fn settings_grid(columns: u16) -> Div {
    div().w_full().min_w_0().grid().grid_cols(columns).gap_2()
}

/// Bordered tile surface. Selected tiles take the accent tint and the
/// primary border so the current choice reads without a separate legend.
pub(super) fn tile_frame(selected: bool, cx: &App) -> Div {
    div()
        .w_full()
        .min_w_0()
        .h_full()
        .p_3()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(if selected {
            cx.theme().primary
        } else {
            cx.theme().border
        })
        .when(selected, |frame| frame.bg(cx.theme().accent))
}

fn tile_text(title: SharedString, description: Option<SharedString>, cx: &App) -> Div {
    v_flex()
        .min_w_0()
        .flex_1()
        .gap_1()
        .child(
            div()
                .text_sm()
                .font_medium()
                .whitespace_normal()
                .child(title),
        )
        .when_some(description, |column, description| {
            column.child(
                div()
                    .text_xs()
                    .line_height(relative(1.4))
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(description),
            )
        })
}

/// Switch tile: title and description on the left, the switch on the right.
#[allow(clippy::too_many_arguments)]
pub(super) fn switch_tile(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    checked: bool,
    disabled: bool,
    size: Size,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let title: SharedString = title.into();
    tile_frame(false, cx)
        .h_flex()
        .items_start()
        .gap_3()
        .when(disabled, |tile| tile.opacity(0.5))
        .child(tile_text(title.clone(), description, cx))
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

/// Checkbox tile: the checkbox carries the label so the row is one click
/// target for the control itself.
#[allow(clippy::too_many_arguments)]
pub(super) fn checkbox_tile(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    checked: bool,
    disabled: bool,
    size: Size,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    tile_frame(false, cx)
        .v_flex()
        .gap_1()
        .when(disabled, |tile| tile.opacity(0.5))
        .child(
            Checkbox::new(id)
                .w_full()
                .label(title.into())
                .checked(checked)
                .disabled(disabled)
                .with_size(size)
                .on_change(on_change),
        )
        .when_some(description, |tile, description| {
            tile.child(
                div()
                    .text_xs()
                    .line_height(relative(1.4))
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(description),
            )
        })
}

/// Selectable card for mutually exclusive choices. The whole card is the
/// click target, and the selected card shows a check mark.
#[allow(clippy::too_many_arguments)]
pub(super) fn choice_tile(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    selected: bool,
    disabled: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let primary = cx.theme().primary;
    let title: SharedString = title.into();
    tile_frame(selected, cx)
        .id(id)
        .v_flex()
        .gap_2()
        .when(disabled, |tile| tile.opacity(0.5).cursor_not_allowed())
        .when(!disabled, |tile| {
            tile.cursor_pointer()
                .hover(move |hover| hover.border_color(primary))
        })
        .on_click(move |_, window, cx| {
            if !disabled {
                on_click(window, cx);
            }
        })
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(Icon::new(icon).small().flex_shrink_0())
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_sm()
                        .font_medium()
                        .whitespace_normal()
                        .child(title),
                )
                .when(selected, |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_color(primary)
                            .child(Icon::new(IconName::Check).small()),
                    )
                }),
        )
        .when_some(description, |tile, description| {
            tile.child(
                div()
                    .text_xs()
                    .line_height(relative(1.4))
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(description),
            )
        })
}

/// Read-only metric tile: a caption, the value, and an optional hint.
pub(super) fn stat_tile(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    hint: Option<SharedString>,
    cx: &App,
) -> Div {
    tile_frame(false, cx)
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

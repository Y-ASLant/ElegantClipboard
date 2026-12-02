use super::*;
use gpui_kit::{EntityInputHandler, TextAlign};
use markdown_editor::BlockKind;

/// Reserve this left inset on the block editor even when there is no cue.
pub(super) fn gutter(cx: &App) -> Pixels {
    cx.theme().font_size * 1.5 + px(visual::SPACE_2)
}

/// Wrap the scroll surface, not its content: the canvas stays viewport-sized and
/// is painted after the native editor has published this frame's leaf geometry.
pub(super) fn viewport(
    input: &Entity<BlockEditorState>,
    editable: bool,
    surface: impl IntoElement,
) -> AnyElement {
    div()
        .relative()
        .size_full()
        .overflow_hidden()
        .child(surface)
        .when(editable, |view| {
            let input = input.clone();
            view.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        let state = input.read(cx);
                        if !window.is_window_active()
                            || !state.focus_handle(cx).is_focused(window)
                            || state.is_readonly()
                            // During composition IME geometry belongs to the marked leaf,
                            // not necessarily the selection head.
                            || state.is_composing()
                        {
                            return;
                        }
                        let Some(BlockKind::Heading {
                            level: level @ 1..=6,
                        }) = state.block_kind_at_caret()
                        else {
                            return;
                        };
                        let Some(first) = input.update(cx, |state, cx| {
                            state.bounds_for_range(0..0, bounds, window, cx)
                        }) else {
                            return;
                        };
                        if !bounds.intersects(&first) {
                            return;
                        }

                        let theme = cx.theme();
                        let mut style = window.text_style();
                        style.font_family = theme.font_family.clone();
                        style.font_weight = FontWeight::SEMIBOLD;
                        style.color = theme.muted_foreground;
                        let label = HEADING_LABELS[usize::from(level - 1)];
                        let line = window.text_system().shape_line(
                            label.into(),
                            theme.font_size * 0.8,
                            &[style.to_run(label.len())],
                            None,
                        );
                        // Keep the cue outside nested list markers and quote rules too.
                        let x = bounds.left() + gutter(cx) - px(visual::SPACE_1) - line.width;
                        let _ = line.paint(
                            point(x, first.top()),
                            first.size.height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    },
                )
                .absolute()
                .inset_0(),
            )
        })
        .into_any_element()
}

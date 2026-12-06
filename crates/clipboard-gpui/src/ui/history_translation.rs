use super::translation_events::{InlineTranslation, translation_error};
use super::*;
use clipboard_platform::TranslationSource;

impl InlineTranslation {
    pub(super) fn height(&self) -> Pixels {
        px(if matches!(self, Self::Ready(_)) {
            92.
        } else {
            40.
        })
    }
}

impl ClipboardView {
    pub(super) fn inline_translation_panel(
        &self,
        id: i64,
        last: bool,
        state: &InlineTranslation,
        cx: &Context<Self>,
    ) -> AnyElement {
        let trailing = if last {
            px(visual::last_row_extra(self.display.value.card_density))
        } else {
            px(0.)
        };
        let radius = crate::card_radius::card_radius(cx);
        let frame = match state {
            InlineTranslation::Loading => h_flex()
                .size_full()
                .items_center()
                .px(px(visual::SPACE_2))
                .rounded(radius)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().muted)
                .text_size(px(visual::TEXT_SMALL))
                .text_color(cx.theme().muted_foreground)
                .child(tr(self.language, "正在翻译…", "Translating…"))
                .into_any_element(),
            InlineTranslation::Ready(text) => self
                .inline_translation_result(id, text, cx)
                .into_any_element(),
            InlineTranslation::Failed(error) => {
                let retry = tr(self.language, "重试", "Retry");
                h_flex()
                    .size_full()
                    .items_center()
                    .gap(px(visual::SPACE_2))
                    .child(
                        Alert::error(
                            ("history-translation-error", id as usize),
                            translation_error(self.language, *error),
                        )
                        .banner()
                        .xsmall()
                        .h_full()
                        .flex_1()
                        .min_w_0()
                        .px(px(visual::SPACE_2))
                        .py(px(3.))
                        .rounded(radius)
                        .whitespace_normal(),
                    )
                    .child(
                        Button::new(("history-translation-retry", id as usize))
                            .ghost()
                            .xsmall()
                            .flex_none()
                            .disabled(self.translation.busy())
                            .label(retry)
                            .accessibility_label(retry)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.start_translation(TranslationSource::History(id), cx);
                            })),
                    )
                    .into_any_element()
            }
        };
        div()
            .id(("history-translation", id as usize))
            .occlude()
            .w_full()
            .h(state.height() + trailing)
            .px(px(PAGE_PADDING))
            .pb(trailing)
            .child(frame)
            .into_any_element()
    }

    fn inline_translation_result(&self, id: i64, text: &SharedString, cx: &Context<Self>) -> Div {
        let copy = tr(self.language, "复制译文", "Copy translation");
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(visual::SPACE_1))
            .p(px(visual::SPACE_2))
            .overflow_hidden()
            .rounded(crate::card_radius::card_radius(cx))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
            .text_color(cx.theme().foreground)
            .child(
                div().flex().flex_none().justify_end().child(
                    Button::new(("history-translation-copy", id as usize))
                        .xsmall()
                        .outline()
                        .label(copy)
                        .tooltip(copy)
                        .accessibility_label(copy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.copy_inline_translation(id, cx);
                        })),
                ),
            )
            .child(
                div()
                    .id(("history-translation-body", id as usize))
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .text_sm()
                    .whitespace_normal()
                    .child(gpui_kit::base::SelectableText::new(
                        ("history-translation-text", id as usize),
                        text.clone(),
                    )),
            )
    }
}

use super::translation_events::{InlineTranslation, translation_error};
use super::*;
use clipboard_platform::TranslationSource;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::{spinner::Spinner, tooltip::Tooltip};

impl InlineTranslation {
    pub(super) fn height(&self, font_size: u8) -> Pixels {
        let Self::Ready(text) = self else {
            return px(44.);
        };
        let size = f32::from(font_size);
        let lines = super::history_geometry::card_text_lines(text, 3, size, 0.);
        let header = visual::SPACE_6 + 2. * visual::SPACE_1 + visual::BORDER_WIDTH;
        px(header + f32::from(lines) * size * visual::COPY_LINE_HEIGHT)
    }
}

impl ClipboardView {
    pub(super) fn inline_translation_panel(
        &self,
        id: i64,
        state: &InlineTranslation,
        border: Hsla,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let language = self.language;
        let theme = cx.theme();
        let header = h_flex()
            .w_full()
            .items_center()
            .gap(px(visual::SPACE_1))
            .text_size(px(visual::TEXT_SMALL))
            .text_color(theme.muted_foreground);
        let header = match state {
            InlineTranslation::Loading => header
                .child(Spinner::new().small().color(theme.primary))
                .child(
                    div()
                        .flex_1()
                        .child(tr(language, "正在翻译…", "Translating…")),
                ),
            InlineTranslation::Failed(error) => {
                let message = SharedString::from(translation_error(language, *error));
                let retry = tr(language, "重试", "Retry");
                header
                    .child(
                        div()
                            .id(("translation-error-detail", id as usize))
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(
                                Alert::error(
                                    ("history-translation-error", id as usize),
                                    message.clone(),
                                )
                                .banner()
                                .icon(
                                    Icon::new(IconName::TriangleAlert)
                                        .small()
                                        .text_color(theme.warning),
                                )
                                .xsmall()
                                .p_0()
                                .border_0()
                                .bg(transparent_black())
                                .text_color(theme.foreground)
                                .whitespace_normal(),
                            )
                            .tooltip(move |window, cx| {
                                Tooltip::new(message.clone()).build(window, cx)
                            }),
                    )
                    .child(
                        self.action_button(
                            "history-translation-retry",
                            id,
                            IconName::RotateCw,
                            retry,
                            self.translation.busy()
                                || self.history.loading
                                || self.batch_mode
                                || self.batch_pending,
                            false,
                            cx,
                            move |this, _, _, cx| {
                                this.start_translation(TranslationSource::History(id), cx)
                            },
                        )
                        .label(retry),
                    )
            }
            InlineTranslation::Ready(_) => header
                .child(
                    Icon::new(AssetIcon::Languages)
                        .small()
                        .text_color(theme.primary),
                )
                .child(div().flex_1().child(tr(language, "译文", "Translation")))
                .child(self.action_button(
                    "history-translation-copy",
                    id,
                    IconName::Copy,
                    tr(language, "复制译文", "Copy translation"),
                    false,
                    false,
                    cx,
                    move |this, _, _, cx| this.copy_inline_translation(id, cx),
                )),
        };
        let header = header.child(self.action_button(
            "history-translation-collapse",
            id,
            IconName::ChevronUp,
            tr(language, "收起译文", "Hide translation"),
            false,
            false,
            cx,
            move |this, _, _, cx| this.toggle_inline_translation(id, cx),
        ));
        v_flex()
            .id(("history-translation", id as usize))
            .occlude()
            .h(state.height(self.fonts.value.card_font_size))
            .mx(px(PAGE_PADDING))
            .px(px(visual::card_padding(self.display.value.card_density)))
            .py(px(visual::SPACE_1))
            .justify_center()
            .rounded_b(crate::card_radius::card_radius(cx))
            .border_1()
            .border_t(px(0.))
            .border_color(border)
            .bg(theme.colors.list)
            .overflow_hidden()
            .child(header.flex_none())
            .map(|panel| match state {
                InlineTranslation::Ready(text) => panel.child(
                    div()
                        .id(("history-translation-body", id as usize))
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .font_family(crate::design_system::active_fonts(cx).card.family.clone())
                        .text_size(px(f32::from(self.fonts.value.card_font_size)))
                        .line_height(relative(visual::COPY_LINE_HEIGHT))
                        .text_color(theme.foreground)
                        .whitespace_normal()
                        .child(gpui_kit::base::SelectableText::new(
                            ("history-translation-text", id as usize),
                            text.clone(),
                        ))
                        .overflow_y_scrollbar(),
                ),
                _ => panel,
            })
    }
}

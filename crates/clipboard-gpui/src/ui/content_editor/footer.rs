use super::*;

impl ContentEditorWindow {
    pub(super) fn plain_text_footer(
        &self,
        editable: bool,
        pending: bool,
        cx: &Context<Self>,
    ) -> Div {
        let language = self.language;
        div()
            .flex()
            .justify_end()
            .gap(px(visual::SPACE_2))
            .items_center()
            .flex_shrink_0()
            .px(px(visual::SPACE_4))
            .py(px(visual::SPACE_3))
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("editor-cancel")
                    .outline()
                    .label(tr(language, "取消", "Cancel"))
                    .disabled(pending)
                    .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
            )
            .child(
                Button::new("editor-save")
                    .primary()
                    .label(if pending {
                        tr(language, "保存中", "Saving")
                    } else {
                        tr(language, "保存", "Save")
                    })
                    .disabled(!editable)
                    .tooltip(save_shortcut_label())
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }
}

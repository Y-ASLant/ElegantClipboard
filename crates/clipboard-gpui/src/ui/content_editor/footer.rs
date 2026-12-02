use super::*;

impl ContentEditorWindow {
    pub(super) fn footer(
        &self,
        status: Option<TabBar>,
        editable: bool,
        pending: bool,
        todo_busy: bool,
        cx: &Context<Self>,
    ) -> Div {
        let language = self.language;
        let importing = self.editor.read(cx).importing();
        div()
            .flex()
            .gap(px(visual::SPACE_3))
            .items_center()
            .flex_shrink_0()
            .px(px(visual::SPACE_4))
            .py(px(visual::SPACE_3))
            .border_t_1()
            .border_color(cx.theme().border)
            .when(self.todo.is_some(), |bar| {
                let label = tr(language, "插入图片", "Insert image");
                bar.child(
                    Button::new("note-insert-image")
                        .ghost()
                        .icon(gpui_kit::assets::IconName::Image)
                        .tooltip(label)
                        .accessibility_label(label)
                        .disabled(!self.loaded || importing || pending || todo_busy)
                        .on_click(cx.listener(|this, _, window, cx| this.pick_images(window, cx))),
                )
            })
            .children(status)
            .child(
                div()
                    .ml_auto()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(visual::SPACE_2))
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
                            .label(if importing {
                                tr(language, "正在插入图片", "Inserting images…")
                            } else if pending && self.todo.is_none() {
                                tr(language, "保存中", "Saving")
                            } else {
                                tr(language, "保存", "Save")
                            })
                            .disabled(!editable || todo_busy)
                            .tooltip(save_shortcut_label())
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }

    fn pick_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let EditorDocument::Markdown { input, .. } = self.editor.read(cx) else {
            return;
        };
        let input = input.clone();
        let state = input.read(cx);
        let target = (state.revision(), state.selection().clone());
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr(self.language, "选择图片", "Select images").into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let picked = picker.await;
            let _ = view.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    let state = input.read(cx);
                    if state.revision() != target.0 || state.selection() != &target.1 {
                        ClipboardView::show_desktop_notice(
                            tr(
                                this.language,
                                "编辑位置已变化，请重新选择图片",
                                "The editing position changed; select the images again",
                            ),
                            cx,
                        );
                        return;
                    }
                    this.drop_files(&ExternalPaths(paths.into_iter().collect()), window, cx);
                }
                Ok(Ok(None)) => {}
                Ok(Err(error)) => ClipboardView::show_desktop_notice(
                    format!(
                        "{}: {error}",
                        tr(this.language, "无法选择图片", "Could not select images")
                    ),
                    cx,
                ),
                Err(_) => ClipboardView::show_desktop_notice(
                    tr(
                        this.language,
                        "图片选择已中断",
                        "Image picker was interrupted",
                    ),
                    cx,
                ),
            });
        })
        .detach();
    }
}

use super::editor_window::{
    CONTEXT, CancelContentEditor, SaveContentEditor, editor_title, markdown_preview_source,
    request_standalone_editor_close, save_shortcut_label,
};
use super::todo_editor::{TodoDraft, TodoEditorSaved, TodoEditorSource};
use super::*;
use gpui_kit::component::input::{Editor, EditorState, Escape as EditorEscape, InputContent};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;

#[path = "todo_editor_form.rs"]
mod todo_editor_form;
use todo_editor_form::{TodoForm, todo_save_status};

pub(super) struct ContentEditorWindow {
    owner: WeakEntity<ClipboardView>,
    editor: Entity<EditorState>,
    language: LanguagePreference,
    /// 全文只在第一次到达时写入，避免后续刷新覆盖用户正在改的内容。
    loaded: bool,
    pinned: bool,
    markdown_preview: bool,
    todo: Option<TodoForm>,
    _owner_subscription: Subscription,
    _owner_release_subscription: Subscription,
    _editor_subscription: Subscription,
    _todo_saved_subscription: Option<Subscription>,
    _activation: Subscription,
}

impl ContentEditorWindow {
    pub(super) fn new(
        owner: WeakEntity<ClipboardView>,
        todo_source: Option<TodoEditorSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let entity = owner
            .upgrade()
            .expect("content editor requires its owner view");
        let language = entity.read(cx).language;
        let subscription = cx.observe_in(&entity, window, |this, owner, window, cx| {
            let (language, todo_draft, pending) = {
                let view = owner.read(cx);
                (
                    view.language,
                    view.todo_draft,
                    view.editor_pending() || view.todo_edit_saving,
                )
            };
            if language != this.language {
                this.language = language;
                window.set_window_title(editor_title(language, todo_draft));
            }
            this.set_readonly(pending, cx);
            cx.notify();
        });
        let todo_saved_subscription = todo_source.is_some().then(|| {
            cx.subscribe_in(
                &entity,
                window,
                |this, owner, &TodoEditorSaved(id), window, cx| {
                    if let Some(form) = &mut this.todo {
                        form.mark_saved();
                        let language = owner.read(cx).language;
                        window.set_window_title(editor_title(language, Some(TodoDraft::Edit(id))));
                    }
                },
            )
        });
        let release_subscription = cx.observe_release(&entity, |_, _, cx| cx.notify());
        let editor = cx.new(|cx| EditorState::new(window, cx).line_number(true));
        let editor_subscription = cx.observe(&editor, |_, _, cx| cx.notify());
        // The panel can be summoned above another app while this editor is
        // minimized. Yield the panel again if the user restores the editor.
        let activation = cx.observe_window_activation(window, |this, editor, cx| {
            if !editor.is_window_active() || native_window::is_window_minimized(editor) {
                return;
            }
            let _ = this.owner.update(cx, |view, cx| {
                if view.editor_main_level.is_none()
                    && view.editor_window == Some(editor.window_handle())
                {
                    let _ = view.main_window.update(cx, |_, main, _| {
                        if native_window::is_window_shown(main)
                            && !native_window::is_window_minimized(main)
                        {
                            view.lower_main_for_editor(main);
                        }
                    });
                    if view.editor_main_level.is_some() {
                        // Removing TOPMOST can put the panel first in the normal band.
                        native_window::raise_front(editor);
                    }
                }
            });
        });
        window_lifecycle::bind_satellite_release(owner.clone(), window, cx);
        let mut editor_window = Self {
            owner,
            editor,
            language,
            loaded: false,
            pinned: false,
            markdown_preview: false,
            todo: None,
            _owner_subscription: subscription,
            _owner_release_subscription: release_subscription,
            _editor_subscription: editor_subscription,
            _todo_saved_subscription: todo_saved_subscription,
            _activation: activation,
        };
        if let Some(source) = todo_source {
            editor_window.todo = Some(TodoForm::new(source.title, source.reminder_at, window, cx));
            editor_window.load_text(source.text, window, cx);
        }
        editor_window
    }

    fn load_text(
        &mut self,
        text: impl Into<InputContent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let original = self.editor.update(cx, |editor, cx| {
            editor.set_value(text, window, cx);
            editor.text().clone()
        });
        let title_input = self.todo.as_ref().map(|form| {
            let title = form.title.clone();
            let original = title.read(cx).text().clone();
            (title, original)
        });
        let input = self.editor.clone();
        let _ = self.owner.update(cx, |owner, _| {
            owner.editor_input = Some((input, original));
            owner.todo_title_input = title_input;
        });
        cx.defer_in(window, |this, window, cx| {
            if let Some(form) = &this.todo {
                form.title.update(cx, |input, cx| input.focus(window, cx));
            } else {
                this.editor
                    .update(cx, |editor, cx| editor.focus(window, cx));
            }
        });
    }

    fn set_readonly(&self, readonly: bool, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.set_readonly(readonly, cx));
        if let Some(form) = &self.todo {
            form.title
                .update(cx, |input, cx| input.set_readonly(readonly, cx));
        }
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        request_standalone_editor_close(&self.owner, window, cx);
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let view = owner.read(cx);
        if !self.loaded
            || view.editor_pending()
            || view.todo_edit_saving
            || view.editor_discard_open
            || (self.todo.is_some() && (view.todos_pending || view.todo_reorder_pending))
        {
            return;
        }
        let saving = if let Some(todo) = &self.todo {
            let Some(reminder_at) = todo.reminder_at() else {
                cx.notify();
                return;
            };
            let title = todo.title.read(cx).text().to_string();
            let text = self.editor.read(cx).text().to_string();
            let saving = owner.update(cx, |owner, cx| {
                owner.save_todo_editor(title, text, reminder_at, cx);
                owner.todo_edit_saving
            });
            if saving {
                todo.close_reminder_picker(window, cx);
            }
            saving
        } else {
            let text = self.editor.read(cx).text().to_string();
            owner.update(cx, |owner, cx| {
                owner.save_content_editor(text, cx);
                owner.editor_pending()
            })
        };
        if saving {
            self.set_readonly(true, cx);
        }
    }

    fn title_bar(
        &self,
        language: LanguagePreference,
        todo: Option<TodoDraft>,
        save_status: Option<Tag>,
        cx: &mut Context<Self>,
    ) -> TitleBar {
        let pinned = self.pinned;
        let preview = self.markdown_preview;
        let close_owner = self.owner.clone();
        let title_bar =
            TitleBar::new()
                .bg(cx.theme().sidebar)
                .on_close_window(move |_, window, cx| {
                    request_standalone_editor_close(&close_owner, window, cx);
                });
        title_bar.child(
            div()
                .w_full()
                .flex()
                .flex_1()
                .items_center()
                .justify_between()
                .min_w_0()
                .child(
                    h_flex()
                        .min_w_0()
                        .gap(px(visual::SPACE_2))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(cx.theme().font_size)
                                .font_family(cx.theme().font_family.clone())
                                .font_medium()
                                .child(editor_title(language, todo)),
                        )
                        .children(save_status),
                )
                .child(
                    div()
                        .h_full()
                        .flex_none()
                        .flex()
                        .items_center()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(editor_title_button(
                            "editor-pin",
                            gpui_kit::assets::IconName::Pin,
                            if pinned {
                                tr(language, "取消置顶", "Unpin window")
                            } else {
                                tr(language, "置顶窗口", "Pin window")
                            },
                            pinned,
                            cx.listener(|this, _, window, cx| {
                                this.pinned = !this.pinned;
                                native_window::set_above(window, this.pinned);
                                if this.pinned {
                                    native_window::raise_front(window);
                                }
                                cx.notify();
                            }),
                        ))
                        .child(editor_title_button(
                            "editor-preview",
                            IconName::Eye,
                            if preview {
                                tr(language, "隐藏预览", "Hide preview")
                            } else {
                                tr(language, "Markdown 预览", "Markdown preview")
                            },
                            preview,
                            cx.listener(|this, _, _, cx| {
                                this.markdown_preview = !this.markdown_preview;
                                cx.notify();
                            }),
                        )),
                ),
        )
    }
}

impl Render for ContentEditorWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return unavailable_editor(self.language, cx);
        };
        let view = owner.read(cx);
        let language = view.language;
        let todo = view.todo_draft;
        let save_status = todo.map(|draft| todo_save_status(view, draft, cx));
        let (pending, todo_busy, ready, loading, rich, error, initial_text) = {
            let initial_text = match view.editor.result.as_ref() {
                Some(Ok(PreviewContent::Text(text) | PreviewContent::RichText(text)))
                    if !self.loaded =>
                {
                    Some(text.clone())
                }
                _ => None,
            };
            let error = view.editor_error.clone().or_else(|| {
                view.editor
                    .result
                    .as_ref()
                    .and_then(|result| result.as_ref().err().cloned())
            });
            (
                view.editor_pending() || view.todo_edit_saving,
                todo.is_some()
                    && (view.todos_pending
                        || view.todo_reorder_pending
                        || view.editor_discard_open),
                todo.is_some()
                    || matches!(
                        view.editor.result,
                        Some(Ok(PreviewContent::Text(_) | PreviewContent::RichText(_)))
                    ),
                todo.is_none() && view.editor.result.is_none(),
                matches!(view.editor.result, Some(Ok(PreviewContent::RichText(_)))),
                error,
                initial_text,
            )
        };
        if let Some(text) = initial_text {
            self.load_text(text, window, cx);
        }
        let editable = self.loaded && ready && !pending;
        let error = self
            .todo
            .as_ref()
            .and_then(|form| form.error(language))
            .map(SharedString::from)
            .or_else(|| error.map(SharedString::from));
        let this = cx.weak_entity();
        let cancel = this.clone();
        let save = this.clone();
        window_shell(cx)
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &CancelContentEditor, window, cx| {
                this.cancel(window, cx);
            }))
            // 编辑器先用 Esc 关掉查找和多余光标；没有这些时才把 Esc 传上来取消编辑。
            .on_action(cx.listener(|this, _: &EditorEscape, window, cx| {
                this.cancel(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveContentEditor, window, cx| {
                this.save(window, cx);
            }))
            .child(self.title_bar(language, todo, save_status, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .when_some(self.todo.as_ref(), |body, form| {
                        body.child(form.render_heading(language, !editable || todo_busy, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .when(todo.is_none(), |area| area.min_h(px(120.)))
                            .when(!self.markdown_preview, |area| {
                                area.child(
                                    Editor::new(&self.editor)
                                        .appearance(false)
                                        .bordered(false)
                                        .h_full()
                                        .font_family(cx.theme().font_family.clone())
                                        .text_size(cx.theme().font_size)
                                        .readonly(!editable)
                                        .aria_label(if todo.is_some() {
                                            tr(
                                                language,
                                                "待办内容（Markdown）",
                                                "TODO content (Markdown)",
                                            )
                                        } else {
                                            tr(language, "编辑文本", "Edit text")
                                        }),
                                )
                            })
                            .when(self.markdown_preview, |area| {
                                let source = self.editor.read(cx).value();
                                let preview = if todo.is_some() {
                                    source
                                } else {
                                    markdown_preview_source(source.as_ref()).into()
                                };
                                area.child(
                                    div().size_full().overflow_y_scrollbar().child(
                                        div()
                                            .px(px(visual::SPACE_4))
                                            .py(px(visual::SPACE_3))
                                            .child(
                                                TextView::markdown("editor-markdown-preview", preview)
                                                    .selectable(false)
                                                    .scrollable(false),
                                            ),
                                    ),
                                )
                            }),
                    )
                    .when(loading || rich || error.is_some(), |body| {
                        body.child(
                            div()
                                .px(px(visual::SPACE_4))
                                .py(px(visual::SPACE_2))
                                .flex()
                                .flex_col()
                                .gap(px(visual::SPACE_2))
                                .when(loading, |status| {
                                    status.child(
                                        div()
                                            .text_size(px(visual::TEXT_SMALL))
                                            .text_color(cx.theme().muted_foreground)
                                            .child(tr(language, "正在加载", "Loading")),
                                    )
                                })
                                .when(rich, |status| {
                                    status.child(
                                        div()
                                            .text_size(px(visual::TEXT_SMALL))
                                            .text_color(cx.theme().muted_foreground)
                                            .child(tr(
                                                language,
                                                "保存后将变为纯文本，原富文本格式不会保留",
                                                "Saving converts this to plain text and removes rich-text formatting.",
                                            )),
                                    )
                                })
                                .when_some(error, |status, error| {
                                    status.child(
                                        Alert::error("editor-error", error)
                                            .small()
                                            .min_w_0()
                                            .whitespace_normal(),
                                    )
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(visual::SPACE_3))
                    .items_center()
                    .flex_shrink_0()
                    .px(px(visual::SPACE_4))
                    .py(px(visual::SPACE_3))
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .when_some(self.todo.as_ref(), |footer, form| {
                        footer.child(form.render_reminder(language, pending || todo_busy))
                    })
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
                                    .on_click(move |_, window, cx| {
                                        let _ = cancel.update(cx, |view, cx| view.cancel(window, cx));
                                    }),
                            )
                            .child(
                                Button::new("editor-save")
                                    .primary()
                                    .label(if pending && todo.is_none() {
                                        tr(language, "保存中", "Saving")
                                    } else {
                                        tr(language, "保存", "Save")
                                    })
                                    .disabled(!editable || todo_busy)
                                    .tooltip(save_shortcut_label())
                                    .on_click(move |_, window, cx| {
                                        let _ = save.update(cx, |view, cx| view.save(window, cx));
                                    }),
                            ),
                    ),
            )
    }
}

fn editor_title_bar(language: LanguagePreference, cx: &App) -> TitleBar {
    TitleBar::new().bg(cx.theme().sidebar).child(
        div()
            .text_size(cx.theme().font_size)
            .font_family(cx.theme().font_family.clone())
            .font_medium()
            .child(editor_title(language, None)),
    )
}

fn editor_title_button(
    id: &'static str,
    icon: impl Into<Icon>,
    label: impl Into<SharedString>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let label = label.into();
    Button::new(id)
        .ghost()
        .w(px(34.))
        .h(px(34.))
        .p_0()
        .rounded(px(0.))
        .selected(selected)
        .icon(icon.into().small())
        .tooltip(label.clone())
        .accessibility_label(label)
        .on_click(on_click)
}

fn unavailable_editor(language: LanguagePreference, cx: &mut App) -> Div {
    window_shell(cx)
        .child(editor_title_bar(language, cx))
        .child(
            div().p(px(visual::SPACE_3)).child(
                Alert::error(
                    "editor-owner-unavailable",
                    tr(
                        language,
                        "主窗口已关闭，无法保存编辑。请关闭此窗口。",
                        "The main window is no longer available. Close this window; changes were not saved.",
                    ),
                )
                .small()
                .min_w_0()
                .whitespace_normal(),
            ),
        )
}

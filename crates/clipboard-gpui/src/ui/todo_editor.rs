use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TodoDraft {
    New,
    Edit(i64),
}

pub(super) struct TodoEditorSaved(pub(super) i64);

impl gpui_kit::EventEmitter<TodoEditorSaved> for ClipboardView {}

#[derive(Clone, Default)]
pub(super) struct TodoEditorSource {
    pub(super) title: SharedString,
    pub(super) text: SharedString,
    pub(super) reminder_at: Option<i64>,
}

impl TodoEditorSource {
    pub(super) fn markdown(self) -> SharedString {
        if self.title.is_empty() {
            return self.text;
        }
        // Stored titles were plain text, not Markdown.
        let mut body = String::with_capacity(self.title.len() + self.text.len() + 4);
        body.push_str("# ");
        for ch in self.title.chars() {
            if ch.is_ascii_punctuation() {
                body.push('\\');
            }
            body.push(ch);
        }
        if !self.text.is_empty() {
            body.push_str("\n\n");
            body.push_str(&self.text);
        }
        body.into()
    }
}

impl ClipboardView {
    pub(super) fn todo_editor_unavailable(&self) -> bool {
        self.editor_pending()
            || self.todo_edit_saving
            || self.editor.id.is_some()
            || self.editor_window.is_some()
            || self.todo_draft.is_some()
            || matches!(self.update_controller.state, UpdateCheck::Installing)
    }

    pub(super) fn open_todo_editor(
        &mut self,
        id: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.todos_open || !self.can_open_todo_editor(window, cx) {
            return;
        }
        let (draft, source) = if let Some(id) = id {
            self.sync_todo_layout(window, cx);
            let layout = self.todo_layout.borrow();
            let Some(index) = layout.selected_index(Some(id)) else {
                return;
            };
            let todo = &self.todos[layout.sources[index]];
            self.selected_todo = Some(id);
            if self.edit_open_todo_desk_note(id, cx) {
                return;
            }
            (
                TodoDraft::Edit(id),
                TodoEditorSource {
                    title: todo.title.as_str().into(),
                    text: todo.text.as_str().into(),
                    reminder_at: todo.reminder_at,
                },
            )
        } else {
            (TodoDraft::New, TodoEditorSource::default())
        };
        self.start_todo_editor(draft, source, window, cx);
    }

    pub(super) fn can_open_todo_editor(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.todo_mutation_pending() || self.card_drag_active(cx) || window.has_active_dialog(cx)
        {
            return false;
        }
        if self.todo_editor_unavailable() {
            if let Some(message) = self.editor_draft_blocker(cx) {
                self.reveal_editor(message, cx);
            }
            return false;
        }
        true
    }

    fn start_todo_editor(
        &mut self,
        draft: TodoDraft,
        source: TodoEditorSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_history_menu(cx);
        self.todo_draft = Some(draft);
        self.todo_details_dirty = false;
        self.editor_error = None;
        self.open_editor_window(window, cx, Some(source));
        cx.notify();
    }

    pub(super) fn save_todo_editor(
        &mut self,
        text: String,
        reminder_at: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        if self.todos_pending
            || self.todo_reorder_pending
            || self.todo_edit_saving
            || self.editor_discard_open
        {
            return;
        }
        let Some(draft) = self.todo_draft else {
            return;
        };
        if text.trim().is_empty() {
            self.editor_error =
                Some(tr(self.language, "请填写待办内容", "Enter TODO content").into());
            cx.notify();
            return;
        }
        let command = match draft {
            TodoDraft::New => Command::AddTodo {
                title: String::new(),
                text,
                reminder_at,
            },
            TodoDraft::Edit(id) => Command::UpdateTodo {
                id,
                title: String::new(),
                text,
                reminder_at,
            },
        };
        if self.send(command, cx) {
            self.todos_pending = true;
            self.todo_edit_saving = true;
            self.editor_error = None;
        } else {
            self.editor_error = Some(self.message.clone());
        }
        cx.notify();
    }

    pub(super) fn apply_todo_saved(&mut self, id: i64, cx: &mut Context<Self>) -> bool {
        if !std::mem::take(&mut self.todo_edit_saving) {
            return false;
        }
        if self.editor_window.is_none() {
            self.release_editor_session();
            return true;
        }
        self.todo_draft = Some(TodoDraft::Edit(id));
        self.todo_details_dirty = false;
        if let Some(document) = &self.editor_input {
            document.update(cx, |document, cx| document.mark_todo_saved(cx));
        }
        cx.emit(TodoEditorSaved(id));
        true
    }
}

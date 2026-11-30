use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TodoDraft {
    New,
    Edit(i64),
}

pub(super) struct TodoEditorSaved(pub(super) i64);

impl gpui_kit::EventEmitter<TodoEditorSaved> for ClipboardView {}

#[derive(Default)]
pub(super) struct TodoEditorSource {
    pub(super) title: SharedString,
    pub(super) text: SharedString,
    pub(super) reminder_at: Option<i64>,
}

impl ClipboardView {
    pub(super) fn todo_editor_unavailable(&self) -> bool {
        self.editor_pending()
            || self.todo_edit_saving
            || self.editor.id.is_some()
            || self.editor_window.is_some()
            || self.todo_draft.is_some()
            || matches!(self.update_check, UpdateCheck::Installing)
    }

    pub(super) fn open_todo_editor(
        &mut self,
        id: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.todos_open
            || self.todos_pending
            || self.todo_reorder_pending
            || self.card_drag_active(cx)
            || window.has_active_dialog(cx)
        {
            return;
        }
        if self.todo_editor_unavailable() {
            if let Some(message) = self.editor_draft_blocker(cx) {
                self.reveal_editor(message, cx);
            }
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
        self.close_history_menu(cx);
        self.todo_draft = Some(draft);
        self.todo_details_dirty = false;
        self.editor_error = None;
        self.open_editor_window(window, cx, Some(source));
        cx.notify();
    }

    pub(super) fn save_todo_editor(
        &mut self,
        title: String,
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
        let command = match draft {
            TodoDraft::New => Command::AddTodo {
                title,
                text,
                reminder_at,
            },
            TodoDraft::Edit(id) => Command::UpdateTodo {
                id,
                title,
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
        if let Some((editor, original)) = &mut self.editor_input {
            *original = editor.read(cx).text().clone();
        }
        if let Some((title, original)) = &mut self.todo_title_input {
            *original = title.read(cx).text().clone();
        }
        cx.emit(TodoEditorSaved(id));
        true
    }
}

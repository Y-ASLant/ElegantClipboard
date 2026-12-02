use super::{Event, Worker};
use anyhow::Result;

impl Worker {
    pub(super) fn emit_todos(&self) -> Result<()> {
        self.send_event(Event::Todos(self.history.list_todos()?))
    }

    pub(super) fn emit_todo_desk_notes(&self, placed: Option<i64>) -> Result<()> {
        self.send_event(Event::TodoDeskNotes {
            notes: self.history.list_todo_desk_notes()?,
            placed,
        })
    }
}

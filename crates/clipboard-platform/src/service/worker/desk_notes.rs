use super::{Event, Worker};
use anyhow::Result;

impl Worker {
    pub(in crate::service::worker) fn emit_todo_desk_notes(&mut self) -> Result<()> {
        self.send_event(Event::TodoDeskNotes(self.history.list_todo_desk_notes()?))
    }
}

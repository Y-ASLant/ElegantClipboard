use crate::History;
use anyhow::{Result, bail};
use rusqlite::{TransactionBehavior, params};

/// 待办完成状态。数值用于数据库存储。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum TodoStatus {
    #[default]
    Pending = 0,
    Done = 2,
}

impl TodoStatus {
    pub fn from_i64(value: i64) -> Option<Self> {
        match value {
            0 => Some(Self::Pending),
            2 => Some(Self::Done),
            _ => None,
        }
    }

    pub fn as_i64(self) -> i64 {
        self as i64
    }

    pub fn is_finished(self) -> bool {
        self == Self::Done
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TodoReminder {
    pub id: i64,
    pub text: String,
}

/// A TODO shown in a detached window at the saved screen origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TodoDeskNote {
    pub todo_id: i64,
    pub x: i32,
    pub y: i32,
    pub title: String,
    pub text: String,
    pub status: TodoStatus,
    /// Reminder time in UTC Unix seconds.
    pub reminder_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Todo {
    pub id: i64,
    pub title: String,
    pub text: String,
    pub status: TodoStatus,
    pub pinned: bool,
    /// Reminder time in UTC Unix seconds.
    pub reminder_at: Option<i64>,
    pub created_at: String,
    pub updated_at: String,
}

impl History {
    pub fn list_todos(&self) -> Result<Vec<Todo>> {
        let connection = self.db.read_connection();
        let connection = connection.lock();
        let mut query = connection.prepare(
            "SELECT id, text, status, pinned, COALESCE(created_at, ''),
                    COALESCE(updated_at, created_at, ''), reminder_at, title
             FROM todos ORDER BY sort_order DESC, id DESC",
        )?;
        let mut rows = query.query([])?;
        let mut todos = Vec::new();
        while let Some(row) = rows.next()? {
            todos.push(Todo {
                id: row.get(0)?,
                title: row.get(7)?,
                text: row.get(1)?,
                status: TodoStatus::from_i64(row.get(2)?).unwrap_or(TodoStatus::Pending),
                pinned: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
                reminder_at: row.get(6)?,
            });
        }
        Ok(todos)
    }

    pub fn add_todo(&self, title: &str, text: &str, reminder_at: Option<i64>) -> Result<i64> {
        let (title, text) = checked_content(title, text)?;
        check_reminder_at(reminder_at)?;
        let connection = self.db.write_connection();
        let connection = connection.lock();
        connection.execute(
            "INSERT INTO todos (title, text, reminder_at, sort_order, created_at, updated_at)
             SELECT ?1, ?2, ?3, COALESCE(MAX(sort_order), 0) + 1,
                    datetime('now', 'localtime'), datetime('now', 'localtime')
             FROM todos",
            params![title, text, reminder_at],
        )?;
        Ok(connection.last_insert_rowid())
    }

    pub fn set_todo_status(&self, id: i64, status: TodoStatus) -> Result<()> {
        let connection = self.db.write_connection();
        let connection = connection.lock();
        let changed = connection.execute(
            "UPDATE todos SET status = ?1, updated_at = datetime('now', 'localtime') WHERE id = ?2",
            params![status.as_i64(), id],
        )?;
        check_row_changed(changed)
    }

    pub fn delete_todo(&self, id: i64) -> Result<()> {
        let connection = self.db.write_connection();
        let connection = connection.lock();
        let changed = connection.execute("DELETE FROM todos WHERE id = ?1", [id])?;
        check_row_changed(changed)
    }

    pub fn list_todo_desk_notes(&self) -> Result<Vec<TodoDeskNote>> {
        let connection = self.db.read_connection();
        let connection = connection.lock();
        let mut query = connection.prepare(
            "SELECT n.todo_id, n.x, n.y, t.title, t.text, t.reminder_at, t.status
             FROM todo_desk_notes n
             JOIN todos t ON t.id = n.todo_id
             ORDER BY n.todo_id",
        )?;
        let notes = query
            .query_map([], |row| {
                Ok(TodoDeskNote {
                    todo_id: row.get(0)?,
                    x: row.get(1)?,
                    y: row.get(2)?,
                    title: row.get(3)?,
                    text: row.get(4)?,
                    reminder_at: row.get(5)?,
                    status: TodoStatus::from_i64(row.get(6)?).unwrap_or_default(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(notes)
    }

    pub fn place_todo_desk_note(&self, id: i64, x: i32, y: i32) -> Result<()> {
        let connection = self.db.write_connection();
        let connection = connection.lock();
        let changed = connection.execute(
            "INSERT INTO todo_desk_notes (todo_id, x, y)
             SELECT id, ?2, ?3 FROM todos WHERE id = ?1
             ON CONFLICT(todo_id) DO UPDATE SET x = excluded.x, y = excluded.y",
            params![id, x, y],
        )?;
        check_row_changed(changed)
    }

    /// Record a move only while the desk note still exists. A delayed move must not reopen it.
    pub fn move_todo_desk_note(&self, id: i64, x: i32, y: i32) -> Result<()> {
        self.db.write_connection().lock().execute(
            "UPDATE todo_desk_notes SET x = ?2, y = ?3 WHERE todo_id = ?1",
            params![id, x, y],
        )?;
        Ok(())
    }

    pub fn remove_todo_desk_note(&self, id: i64) -> Result<()> {
        let connection = self.db.write_connection();
        connection
            .lock()
            .execute("DELETE FROM todo_desk_notes WHERE todo_id = ?1", [id])?;
        Ok(())
    }

    pub fn update_todo(
        &self,
        id: i64,
        title: &str,
        text: &str,
        reminder_at: Option<i64>,
    ) -> Result<()> {
        let (title, text) = checked_content(title, text)?;
        check_reminder_at(reminder_at)?;
        let connection = self.db.write_connection();
        let changed = connection.lock().execute(
            "UPDATE todos SET title = ?1, text = ?2, reminder_at = ?3,
                    reminder_claimed = CASE WHEN reminder_at IS ?3 THEN reminder_claimed ELSE 0 END,
                    updated_at = datetime('now', 'localtime')
             WHERE id = ?4",
            params![title, text, reminder_at, id],
        )?;
        check_row_changed(changed)
    }

    pub fn set_todo_pinned(&self, id: i64, pinned: bool) -> Result<()> {
        let connection = self.db.write_connection();
        let changed = connection.lock().execute(
            "UPDATE todos SET pinned = ?1, updated_at = datetime('now', 'localtime') WHERE id = ?2",
            params![pinned, id],
        )?;
        check_row_changed(changed)
    }

    pub fn next_todo_reminder_at(&self) -> Result<Option<i64>> {
        let connection = self.db.read_connection();
        let next = connection.lock().query_row(
            "SELECT MIN(reminder_at) FROM todos
             WHERE status = 0 AND reminder_claimed = 0",
            [],
            |row| row.get(0),
        )?;
        Ok(next)
    }

    /// Persist each claim before returning it to the caller for notification.
    pub fn claim_due_todo_reminders(&self, now: i64) -> Result<Vec<TodoReminder>> {
        let connection = self.db.write_connection();
        let mut connection = connection.lock();
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let reminders = {
            let mut query = tx.prepare(
                "UPDATE todos SET reminder_claimed = 1
                 WHERE status = 0 AND reminder_claimed = 0
                   AND reminder_at <= ?1
                 RETURNING id, COALESCE(NULLIF(title, ''), text)",
            )?;
            query
                .query_map([now], |row| {
                    Ok(TodoReminder {
                        id: row.get(0)?,
                        text: row.get(1)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        tx.commit()?;
        Ok(reminders)
    }

    pub fn reorder_todo(&self, from: i64, to: i64, after: bool) -> Result<()> {
        if from == to {
            return Ok(());
        }
        let connection = self.db.write_connection();
        let mut connection = connection.lock();
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut ids: Vec<i64> = {
            let mut query = tx.prepare("SELECT id FROM todos ORDER BY sort_order DESC, id DESC")?;
            query
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        let source = ids
            .iter()
            .position(|&id| id == from)
            .ok_or_else(|| anyhow::anyhow!("待办已不存在"))?;
        let target = ids
            .iter()
            .position(|&id| id == to)
            .ok_or_else(|| anyhow::anyhow!("目标待办已不存在"))?;
        let destination = target - usize::from(source < target) + usize::from(after);
        if source < destination {
            ids[source..=destination].rotate_left(1);
        } else if destination < source {
            ids[destination..=source].rotate_right(1);
        } else {
            return Ok(());
        }
        {
            let mut update =
                tx.prepare("UPDATE todos SET sort_order = ?1 WHERE id = ?2 AND sort_order != ?1")?;
            let count = i64::try_from(ids.len())?;
            for (order, id) in (1..=count).rev().zip(ids) {
                update.execute(params![order, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

fn checked_content<'a>(title: &'a str, text: &'a str) -> Result<(&'a str, &'a str)> {
    let title = title.trim();
    let text = text.trim();
    if title.is_empty() && text.is_empty() {
        bail!("请填写待办标题或正文");
    }
    if title.contains(['\r', '\n']) {
        bail!("待办标题只能填写一行");
    }
    Ok((title, text))
}

fn check_reminder_at(reminder_at: Option<i64>) -> Result<()> {
    // Keep the old earliest due date minus the maximum advance editable after migration.
    const EARLIEST: i64 = -62_135_596_800 - u32::MAX as i64 * 60;
    if reminder_at.is_some_and(|at| !(EARLIEST..=253_402_300_799).contains(&at)) {
        bail!("待办提醒时间无效");
    }
    Ok(())
}

fn check_row_changed(changed: usize) -> Result<()> {
    if changed == 0 {
        bail!("待办已不存在");
    }
    Ok(())
}

#[cfg(test)]
mod tests;

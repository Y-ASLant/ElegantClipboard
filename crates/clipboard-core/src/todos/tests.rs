use super::*;
use rusqlite::Connection;
use std::path::Path;

fn seed_legacy_todos(path: &Path, fixture: &str) -> Result<()> {
    let connection = Connection::open(path)?;
    connection.execute_batch(fixture)?;
    connection.execute_batch(crate::database::SCHEMA_SQL)?;
    Ok(())
}

fn ids(history: &History) -> Result<Vec<i64>> {
    Ok(history
        .list_todos()?
        .into_iter()
        .map(|todo| todo.id)
        .collect())
}

#[test]
fn todo_order_is_global_and_status_edits_do_not_move_tasks() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let history = History::open(dir.path().join("history.db"))?;
    let a = history.add_todo("", "first", None)?;
    let b = history.add_todo("", "second", None)?;
    let c = history.add_todo("", "third", None)?;
    assert_eq!(ids(&history)?, [c, b, a]);
    history.set_todo_status(a, TodoStatus::Done)?;
    history.set_todo_status(b, TodoStatus::Done)?;
    history.set_todo_pinned(a, true)?;
    assert_eq!(ids(&history)?, [c, b, a]);
    history.reorder_todo(a, b, false)?;
    assert_eq!(ids(&history)?, [c, a, b]);
    history.reorder_todo(c, b, true)?;
    assert_eq!(ids(&history)?, [a, b, c]);
    history.update_todo(b, "", " **bold**\n- item ", None)?;
    history.set_todo_status(b, TodoStatus::Pending)?;
    history.set_todo_status(c, TodoStatus::Done)?;
    let todos = history.list_todos()?;
    assert_eq!(
        todos.iter().map(|todo| todo.id).collect::<Vec<_>>(),
        [a, b, c]
    );
    assert_eq!(todos[0].status, TodoStatus::Done);
    assert!(todos[0].pinned);
    assert_eq!(todos[1].status, TodoStatus::Pending);
    assert_eq!(todos[1].text, " **bold**\n- item ");
    assert_eq!(todos[2].status, TodoStatus::Done);
    history.delete_todo(a)?;
    assert_eq!(ids(&history)?, [b, c]);
    Ok(())
}

#[test]
fn old_notes_keep_metadata_and_order_as_tasks() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("history.db");
    seed_legacy_todos(
        &path,
        "CREATE TABLE todos (
            id INTEGER PRIMARY KEY AUTOINCREMENT, text TEXT NOT NULL,
            completed INTEGER NOT NULL DEFAULT 0, status INTEGER NOT NULL DEFAULT 0,
            created_at TEXT DEFAULT (datetime('now', 'localtime')),
            updated_at TEXT DEFAULT (datetime('now', 'localtime')),
            sort_order INTEGER NOT NULL DEFAULT 0, kind INTEGER NOT NULL DEFAULT 0
         );
         INSERT INTO todos (id, text, completed, status, kind, created_at, updated_at, sort_order)
         VALUES (10, '  note **content**  ', 0, 2, 1, '2025-02-01 09:30:00', '2025-02-02 12:00:00', 12),
                (20, 'existing task', 1, 1, 0, '2025-01-01 08:30:00', '2025-01-15 16:00:00', 6);",
    )?;
    let history = History::open(path.clone())?;
    let todos = history.list_todos()?;
    assert_eq!(
        todos,
        [
            Todo {
                id: 10,
                title: String::new(),
                text: "  note **content**  ".into(),
                status: TodoStatus::Done,
                pinned: false,
                reminder_at: None,
                created_at: "2025-02-01 09:30:00".into(),
                updated_at: "2025-02-02 12:00:00".into(),
            },
            Todo {
                id: 20,
                title: String::new(),
                text: "existing task".into(),
                status: TodoStatus::Pending,
                pinned: false,
                reminder_at: None,
                created_at: "2025-01-01 08:30:00".into(),
                updated_at: "2025-01-15 16:00:00".into(),
            },
        ]
    );
    drop(history);
    let history = History::open(path)?;
    assert_eq!(history.list_todos()?, todos);
    let new = history.add_todo("new task", "", None)?;
    assert!(new > 20);
    assert_eq!(ids(&history)?, [new, 10, 20]);
    Ok(())
}

#[test]
fn legacy_completed_column_maps_into_status() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("history.db");
    seed_legacy_todos(
        &path,
        "CREATE TABLE todos (
            id INTEGER PRIMARY KEY AUTOINCREMENT, text TEXT NOT NULL,
            completed INTEGER NOT NULL DEFAULT 0,
            created_at TEXT DEFAULT (datetime('now', 'localtime'))
         );
         INSERT INTO todos (text, completed, created_at)
         VALUES ('open', 0, '2024-01-01 12:00:00'), ('done', 1, '2024-02-02 12:00:00');",
    )?;
    let history = History::open(path)?;
    let todos = history.list_todos()?;
    assert_eq!(todos.len(), 2);
    assert_eq!(todos[0].id, 2);
    assert_eq!(todos[0].text, "done");
    assert_eq!(todos[0].status, TodoStatus::Done);
    assert_eq!(todos[0].updated_at, "2024-02-02 12:00:00");
    assert_eq!(todos[1].id, 1);
    assert_eq!(todos[1].text, "open");
    assert_eq!(todos[1].status, TodoStatus::Pending);
    assert_eq!(todos[1].updated_at, "2024-01-01 12:00:00");
    Ok(())
}

#[test]
fn legacy_details_migrate_once_without_changing_the_reminder_schedule() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("history.db");
    seed_legacy_todos(
        &path,
        r#"CREATE TABLE todos (
            id INTEGER PRIMARY KEY AUTOINCREMENT, text TEXT NOT NULL,
            status INTEGER NOT NULL DEFAULT 0,
            created_at TEXT, updated_at TEXT, sort_order INTEGER NOT NULL DEFAULT 0,
            pinned INTEGER NOT NULL DEFAULT 0,
            due_at INTEGER, reminder_minutes INTEGER,
            reminder_claimed INTEGER NOT NULL DEFAULT 0, subtasks TEXT NOT NULL DEFAULT '[]'
         );
         INSERT INTO todos
             (text, status, created_at, updated_at, sort_order, pinned, due_at, reminder_minutes,
              reminder_claimed, subtasks)
         VALUES ('**Pack bag**', 1, '2025-02-01 09:30:00', '2025-02-02 12:00:00', 4, 1,
                 2000000000, 15, 0,
                 '[{"id":18446744073709551615,"text":"find keys","done":false},
                   {"id":1,"text":"take notes\nand bring them","done":true}]'),
                ('already claimed', 0, NULL, NULL, 3, 0, 2000000100, 5, 1, '[]'),
                ('reminder off', 0, NULL, NULL, 2, 0, 2000000200, NULL, 0, '[]'),
                ('at the deadline', 0, NULL, NULL, 1, 0, 2000000300, 0, 0, '[]'),
                ('closed', 3, NULL, NULL, 0, 0, 2000000200, 0, 0, '[]');"#,
    )?;
    let history = History::open(path.clone())?;
    let connection = Connection::open(&path)?;
    let deadline = |at: i64| {
        connection.query_row(
            "SELECT datetime(?1, 'unixepoch', 'localtime') || ' ('
                    || datetime(?1, 'unixepoch') || ' UTC)'",
            [at],
            |row| row.get::<_, String>(0),
        )
    };
    let todos = history.list_todos()?;
    assert_eq!(todos.len(), 5);
    assert_eq!(
        todos[0],
        Todo {
            id: 1,
            title: String::new(),
            text: format!(
                "**Pack bag**\n\n- [ ] find keys\n- [x] take notes\n  and bring them\n\nOriginal deadline: {}",
                deadline(2_000_000_000)?
            ),
            status: TodoStatus::Pending,
            pinned: true,
            reminder_at: Some(1_999_999_100),
            created_at: "2025-02-01 09:30:00".into(),
            updated_at: "2025-02-02 12:00:00".into(),
        }
    );
    assert_eq!(todos[1].reminder_at, Some(1_999_999_800));
    assert_eq!(
        todos[1].text,
        format!(
            "already claimed\n\nOriginal deadline: {}",
            deadline(2_000_000_100)?
        )
    );
    assert_eq!(todos[2].reminder_at, None);
    assert_eq!(
        todos[2].text,
        format!(
            "reminder off\n\nOriginal deadline: {}",
            deadline(2_000_000_200)?
        )
    );
    assert_eq!(todos[3].reminder_at, Some(2_000_000_300));
    assert_eq!(todos[3].text, "at the deadline");
    assert_eq!(todos[4].status, TodoStatus::Pending);
    assert_eq!(todos[4].reminder_at, Some(2_000_000_200));
    let old_columns: i64 = connection.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('todos')
         WHERE name IN ('due_at', 'reminder_minutes', 'subtasks')",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(old_columns, 0);
    assert_eq!(history.next_todo_reminder_at()?, Some(1_999_999_100));
    assert!(history.claim_due_todo_reminders(1_999_999_099)?.is_empty());
    assert_eq!(
        history.claim_due_todo_reminders(1_999_999_100)?,
        [TodoReminder {
            id: todos[0].id,
            text: todos[0].text.clone(),
        }]
    );
    assert_eq!(history.next_todo_reminder_at()?, Some(2_000_000_300));
    drop(history);

    let history = History::open(path)?;
    assert_eq!(history.list_todos()?, todos);
    assert_eq!(
        history.claim_due_todo_reminders(2_000_000_300)?,
        [TodoReminder {
            id: todos[3].id,
            text: "at the deadline".into(),
        }]
    );
    assert_eq!(history.next_todo_reminder_at()?, None);
    Ok(())
}

#[test]
fn todo_title_markdown_and_reminder_survive_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("history.db");
    let text = "pack bag\n\n- [x] find keys\n- [ ] take notes";
    let reminder_at = Some(2_000_000_000);
    let history = History::open(path.clone())?;
    let id = history.add_todo("Get ready", "", reminder_at)?;
    assert_eq!(history.list_todos()?[0].title, "Get ready");
    history.update_todo(id, "  Prepare for travel  ", text, reminder_at)?;
    history.set_todo_pinned(id, true)?;
    history.set_todo_status(id, TodoStatus::Done)?;
    drop(history);

    let history = History::open(path)?;
    let todos = history.list_todos()?;
    assert_eq!(todos[0].text, text);
    assert_eq!(todos[0].title, "Prepare for travel");
    assert_eq!(todos[0].reminder_at, reminder_at);
    assert!(todos[0].pinned);
    assert_eq!(todos[0].status, TodoStatus::Done);
    Ok(())
}

#[test]
fn markdown_whitespace_survives_creation_and_reminder_only_edits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let history = History::open(dir.path().join("history.db"))?;
    let markdown = "    indented code\r\n\r\nhard break  \r\nnext line  \r\n\r\n";
    let id = history.add_todo("", markdown, None)?;
    let todo = history.list_todos()?.remove(0);
    assert_eq!(todo.text, markdown);
    let reminder = Some(2_000_000_000);
    history.update_todo(id, &todo.title, &todo.text, reminder)?;
    let edited = history.list_todos()?.remove(0);
    assert_eq!(edited.reminder_at, reminder);
    assert_eq!(edited.text, markdown);
    Ok(())
}

#[test]
fn invalid_todo_fields_are_rejected_without_saving_partial_changes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let history = History::open(dir.path().join("history.db"))?;
    assert!(history.add_todo(" ", "   ", None).is_err());
    let id = history.add_todo("Keep title", "unchanged", None)?;
    let before = history.list_todos()?;
    assert!(
        history
            .update_todo(id, "", " ", Some(2_000_000_000))
            .is_err()
    );
    assert!(
        history
            .update_todo(id, "Two\nlines", "should not save", None)
            .is_err()
    );
    for invalid in [Some(i64::MAX), Some(i64::MIN)] {
        assert!(history.add_todo("", "invalid", invalid).is_err());
        assert!(
            history
                .update_todo(id, "should not save", "", invalid)
                .is_err()
        );
    }
    assert_eq!(history.list_todos()?, before);
    Ok(())
}

#[test]
fn reminders_are_claimed_once_until_the_timestamp_changes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("history.db");
    let history = History::open(path.clone())?;
    let at = 2_000_000_000;
    let id = history.add_todo("", "catch a train", Some(at))?;
    let finished = history.add_todo("", "finished", Some(at))?;
    history.set_todo_status(finished, TodoStatus::Done)?;
    history.add_todo("", "no reminder", None)?;
    assert_eq!(history.next_todo_reminder_at()?, Some(at));
    assert!(history.claim_due_todo_reminders(at - 1)?.is_empty());
    assert_eq!(
        history.claim_due_todo_reminders(at)?,
        [TodoReminder {
            id,
            text: "catch a train".into(),
        }]
    );
    assert_eq!(history.next_todo_reminder_at()?, None);
    history.set_todo_pinned(id, true)?;
    let text = "catch the later train\n\n- [x] pack a bag";
    history.update_todo(id, "", text, Some(at))?;
    drop(history);

    let history = History::open(path)?;
    assert!(history.claim_due_todo_reminders(at)?.is_empty());
    let later = at + 600;
    history.update_todo(id, "", text, Some(later))?;
    assert_eq!(history.next_todo_reminder_at()?, Some(later));
    assert_eq!(
        history.claim_due_todo_reminders(later)?,
        [TodoReminder {
            id,
            text: text.into(),
        }]
    );
    history.update_todo(id, "", text, None)?;
    assert_eq!(history.next_todo_reminder_at()?, None);
    assert!(history.claim_due_todo_reminders(later)?.is_empty());
    history.update_todo(id, "", text, Some(later))?;
    assert_eq!(history.next_todo_reminder_at()?, Some(later));
    assert_eq!(history.claim_due_todo_reminders(later)?[0].id, id);
    assert!(history.claim_due_todo_reminders(later)?.is_empty());

    history.set_todo_status(finished, TodoStatus::Pending)?;
    assert_eq!(history.next_todo_reminder_at()?, Some(at));
    assert_eq!(
        history.claim_due_todo_reminders(at)?,
        [TodoReminder {
            id: finished,
            text: "finished".into(),
        }]
    );
    Ok(())
}

#[test]
fn reminder_can_be_claimed_by_only_one_database_handle() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("history.db");
    let history = History::open(path.clone())?;
    let other_history = History::open(path)?;
    let at = 2_000_000_000;
    let id = history.add_todo("", "share once", Some(at))?;

    let gate = std::sync::Barrier::new(2);
    let (first, second) = std::thread::scope(|scope| {
        let other_gate = &gate;
        let concurrent = scope.spawn(move || {
            other_gate.wait();
            other_history.claim_due_todo_reminders(at)
        });
        gate.wait();
        (
            history.claim_due_todo_reminders(at),
            concurrent.join().unwrap(),
        )
    });
    let mut reminders = first?;
    reminders.extend(second?);
    assert_eq!(
        reminders,
        [TodoReminder {
            id,
            text: "share once".into(),
        }]
    );
    Ok(())
}

#[test]
fn desk_note_survives_status_changes_until_the_todo_is_deleted() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("history.db");
    let history = History::open(path.clone())?;
    let reminder_at = Some(2_000_000_000);
    let id = history.add_todo("Call", "bring the notes", reminder_at)?;
    assert!(history.place_todo_desk_note(id + 10, 1, 2).is_err());
    history.place_todo_desk_note(id, -40, 80)?;
    history.place_todo_desk_note(id, 12, 24)?;
    let mut expected = TodoDeskNote {
        todo_id: id,
        x: 12,
        y: 24,
        title: "Call".into(),
        text: "bring the notes".into(),
        reminder_at,
    };
    assert_eq!(
        history.list_todo_desk_notes()?.as_slice(),
        std::slice::from_ref(&expected)
    );
    history.set_todo_status(id, TodoStatus::Done)?;
    assert_eq!(history.list_todos()?[0].status, TodoStatus::Done);
    assert_eq!(
        history.list_todo_desk_notes()?.as_slice(),
        std::slice::from_ref(&expected)
    );
    history.move_todo_desk_note(id, 3, 4)?;
    history.set_todo_status(id, TodoStatus::Pending)?;
    expected.x = 3;
    expected.y = 4;
    assert_eq!(history.list_todos()?[0].status, TodoStatus::Pending);
    assert_eq!(history.list_todo_desk_notes()?, [expected]);
    history.delete_todo(id)?;
    let placement_remains: bool = Connection::open(path)?.query_row(
        "SELECT EXISTS(SELECT 1 FROM todo_desk_notes WHERE todo_id = ?1)",
        [id],
        |row| row.get(0),
    )?;
    assert!(!placement_remains);
    Ok(())
}

#[test]
fn a_late_move_does_not_reopen_a_closed_desk_note() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let history = History::open(dir.path().join("history.db"))?;
    let id = history.add_todo("", "a note that stays closed", None)?;
    history.place_todo_desk_note(id, 20, 40)?;
    history.remove_todo_desk_note(id)?;

    history.move_todo_desk_note(id, 60, 80)?;

    assert!(history.list_todo_desk_notes()?.is_empty());
    Ok(())
}

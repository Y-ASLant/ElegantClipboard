use super::*;
use clipboard_core::preferences::TodoPreference;

#[test]
fn updating_todo_reminder_wakes_the_scheduler() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    service.send(Command::SetTodoPreference(TodoPreference {
        enabled: true,
        ..TodoPreference::default()
    }))?;
    let title = "Send the release notes";
    let text = "- [ ] Include upgrade instructions";
    service.send(Command::AddTodo {
        title: title.into(),
        text: text.into(),
        reminder_at: None,
    })?;
    let id = wait_for(
        &events,
        Duration::from_secs(4),
        "add TODO did not acknowledge the saved record",
        |event| match event {
            Event::TodoSaved(id) => Some(id),
            Event::CommandFailed { message, .. } => panic!("{message}"),
            _ => None,
        },
    );
    let added = wait_for(
        &events,
        Duration::from_secs(4),
        "add TODO did not finish",
        |event| match event {
            Event::Todos(mut todos) if todos.len() == 1 => todos.pop(),
            Event::CommandFailed { message, .. } => panic!("{message}"),
            _ => None,
        },
    );
    assert_eq!(
        (added.id, added.title.as_str(), added.text.as_str()),
        (id, title, text)
    );
    let title = "Publish the release notes";
    service.send(Command::UpdateTodo {
        id,
        title: title.into(),
        text: text.into(),
        reminder_at: Some(chrono::Utc::now().timestamp() - 15),
    })?;
    let edited = wait_for(
        &events,
        Duration::from_secs(4),
        "update TODO did not acknowledge the saved record",
        |event| match event {
            Event::TodoSaved(id) => Some(id),
            Event::CommandFailed { message, .. } => panic!("{message}"),
            _ => None,
        },
    );
    assert_eq!(edited, id);
    let due = wait_for(
        &events,
        Duration::from_secs(4),
        "no reminder scheduled after edit",
        |event| match event {
            Event::TodoReminders(reminders) => Some(reminders),
            Event::CommandFailed { message, .. } => panic!("{message}"),
            _ => None,
        },
    );
    assert_eq!(due.len(), 1);
    assert_eq!((due[0].id, due[0].text.as_str()), (id, title));
    Ok(())
}

use super::*;

pub(super) fn handle(worker: &mut Worker, command: Command) -> Result<()> {
    match command {
        Command::SetNote { id, note } => {
            let result = worker
                .history
                .set_note(id, &note)
                .map(|_| id)
                .map_err(|error| error.to_string());
            if result.is_ok() {
                worker.snapshot()?;
            }
            worker.send_event(Event::NoteSaved(result))?;
            Ok(())
        }
        Command::ListTodos => worker.emit_todos(),
        Command::AddTodo {
            title,
            text,
            reminder_at,
        } => {
            let id = worker.history.add_todo(&title, &text, reminder_at)?;
            worker.send_event(Event::TodoSaved(id))?;
            worker.emit_todos()
        }
        Command::SetTodoStatus { id, status } => {
            worker.history.set_todo_status(id, status)?;
            worker.emit_todos()
        }
        Command::UpdateTodo {
            id,
            title,
            text,
            reminder_at,
        } => {
            worker.history.update_todo(id, &title, &text, reminder_at)?;
            worker.send_event(Event::TodoSaved(id))?;
            worker.emit_todos()
        }
        Command::SetTodoPinned { id, pinned } => {
            worker.history.set_todo_pinned(id, pinned)?;
            worker.emit_todos()
        }
        Command::DeleteTodo(id) => {
            worker.history.delete_todo(id)?;
            worker.emit_todos()?;
            worker.emit_todo_desk_notes(None)
        }
        Command::ListTodoDeskNotes => worker.emit_todo_desk_notes(None),
        Command::PlaceTodoDeskNote { id, x, y } => {
            worker.history.place_todo_desk_note(id, x, y)?;
            worker.emit_todo_desk_notes(Some(id))
        }
        Command::MoveTodoDeskNote { id, x, y } => worker.history.move_todo_desk_note(id, x, y),
        Command::RemoveTodoDeskNote(id) => {
            worker.history.remove_todo_desk_note(id)?;
            worker.emit_todo_desk_notes(None)
        }
        Command::ReorderTodo { from, to, after } => {
            worker.history.reorder_todo(from, to, after)?;
            worker.emit_todos()
        }
        Command::ListRunningApps => {
            let apps = source_app::running_apps(&worker.icons_dir);
            worker.send_event(Event::RunningApps(apps))?;
            Ok(())
        }
        Command::CompleteOnboarding => {
            let result = worker
                .preferences
                .set_onboarding_completed()
                .map_err(|error| error.to_string());
            worker.send_event(Event::OnboardingCompleted(result))?;
            Ok(())
        }
        Command::CompleteLegacyMigration => {
            let result = worker
                .history
                .complete_legacy_migration(&worker.data_dir)
                .map_err(|error| error.to_string());
            worker.send_event(Event::LegacyMigrationCompleted(result))?;
            worker.snapshot()?;
            Ok(())
        }
        Command::SetAutostart(enabled) => {
            let result = autostart::set_enabled(&worker.data_dir, enabled)
                .map(|_| enabled)
                .map_err(|error| error.to_string());
            worker.send_event(Event::AutostartSaved(result))?;
            Ok(())
        }
        Command::QueryDataSize => {
            let result = data_size_info(&worker.data_dir, &worker.images_dir, &worker.staged_dir)
                .map_err(|error| error.to_string());
            worker.send_event(Event::DataSize(result))?;
            Ok(())
        }
        Command::QueryDailyCounts(start_date) => {
            let result = worker
                .history
                .daily_counts(&start_date)
                .map_err(|error| error.to_string());
            worker.send_event(Event::DailyCounts(result))?;
            Ok(())
        }
        Command::OptimizeDatabase => {
            worker.history.optimize_storage()?;
            let size = data_size_info(&worker.data_dir, &worker.images_dir, &worker.staged_dir)
                .context("数据库已整理，但刷新数据占用失败")?;
            let legacy = LegacyInstallation::find(&worker.data_dir)
                .map_err(|error| format!("数据库已整理，但检查安装目录失败：{error:#}"));
            worker.send_event(Event::DatabaseOptimized(size, legacy))
        }
        Command::CleanLegacyInstallation(legacy) => {
            legacy
                .cleanup(&worker.data_dir)
                .map_err(|error| anyhow::anyhow!("清理旧版数据失败：{error:#}"))?;
            worker.send_event(Event::LegacyInstallationCleaned)
        }
        Command::ResetApplication(scope) => worker.handle_reset_application(scope),
        Command::OpenDataDirectory => {
            open_data_directory(&worker.data_dir)?;
            worker.send_event(Event::Status("已打开数据目录".into()))?;
            Ok(())
        }
        Command::ExportBackup(destination) => {
            worker.send_event(Event::BackupExported(
                worker
                    .history
                    .export_backup(&destination)
                    .map_err(|error| error.to_string()),
            ))?;
            Ok(())
        }
        Command::ConfigureWebDav(config) => worker.configure_webdav(config),
        Command::RunWebDav(action) => worker.start_webdav(action, false),
        Command::Translation(command) => worker.handle_translation(command),
        Command::Pause(paused) => worker.handle_pause(paused),
        _ => unreachable!("maintenance command routed incorrectly"),
    }
}

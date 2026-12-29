use super::super::{
    LegacyInstallation,
    data::data_size_info,
    file_actions::{item_paths_for_action, open_data_directory, reveal_in_explorer, save_item_as},
};
use super::{Command, Event, SnapshotReason, Worker};
use crate::{autostart, source_app};
use anyhow::{Context, Result};
use clipboard_core::{HistoryScope, preferences::Preferences};
use std::path::Path;

mod history;
mod maintenance;
mod settings;

pub(in crate::service) fn handle(worker: &mut Worker, command: Command) -> Result<()> {
    match &command {
        Command::Query { .. }
        | Command::LocateInTimeline { .. }
        | Command::HistorySources { .. }
        | Command::Capture(_)
        | Command::CaptureRich { .. }
        | Command::CaptureFiles(_)
        | Command::CaptureImage { .. }
        | Command::ObservedCapture { .. }
        | Command::Merge { .. }
        | Command::RevealInExplorer(_)
        | Command::SaveAs { .. }
        | Command::PrepareExternalDrag { .. }
        | Command::Copy { .. }
        | Command::RestoreStashedClipboard { .. }
        | Command::CancelPaste { .. }
        | Command::Preview { .. }
        | Command::HoverPreview { .. }
        | Command::EditContent { .. }
        | Command::EditText { .. }
        | Command::Delete(_)
        | Command::DeleteBatch { .. }
        | Command::ClearHistory { .. }
        | Command::ClearAllHistory
        | Command::ToggleFavorite(_)
        | Command::SetFavorite { .. }
        | Command::TogglePin { .. }
        | Command::BumpToTop(_)
        | Command::ResolveQuickPaste { .. }
        | Command::Reorder { .. }
        | Command::CreateGroup(_)
        | Command::ReorderGroup { .. }
        | Command::RenameGroup { .. }
        | Command::DeleteGroup { .. }
        | Command::MoveToGroup { .. } => history::handle(worker, command),
        Command::SetTheme(_)
        | Command::SetThemeColor(_)
        | Command::SetCornerRadius(_)
        | Command::SetCardCorner(_)
        | Command::SetFonts(_)
        | Command::SetLanguage(_)
        | Command::SetGlobalShortcutsEnabled(_)
        | Command::SetHotkey(_)
        | Command::SetWindowSize(_)
        | Command::SetPersistWindowSize(_)
        | Command::SetAutoResetState(_)
        | Command::SetDragAutoHide(_)
        | Command::SetSearchAutoFocus(_)
        | Command::SetSearchAutoClear(_)
        | Command::SetPanelKeyboardCapture(_)
        | Command::SetPasteCloseWindow(_)
        | Command::SetPasteKey(_)
        | Command::SetPlainTextPaste(_)
        | Command::SetPasteDeliveryMode(_)
        | Command::SetPasteMoveToTop(_)
        | Command::SetQuickPasteEnabled(_)
        | Command::SetPasteShortcuts(_)
        | Command::SetWindowPosition(_)
        | Command::SetHoverPreview(_)
        | Command::SetDisplay(_)
        | Command::SetRetention { .. }
        | Command::SetAudio(_)
        | Command::SetNotifications(_)
        | Command::SetTodoPreference(_)
        | Command::SetMonitorTypes(_)
        | Command::SetCaptureFormats(_)
        | Command::SetDiagnosticsEnabled(_)
        | Command::SetRunAsAdmin(_)
        | Command::SetAutoCheckUpdate(_)
        | Command::CheckUpdate
        | Command::DownloadUpdate(_)
        | Command::InstallUpdate(_)
        | Command::SetAppFilter(_)
        | Command::SetWindowEffect(_)
        | Command::SetDedupStrategy(_)
        | Command::SetRestoreClipboard(_)
        | Command::SetSequenceHotkey(_)
        | Command::SetBatchHotkey(_) => settings::handle(worker, command),
        _ => maintenance::handle(worker, command),
    }
}

impl Worker {
    pub(in crate::service) fn handle(&mut self, command: Command) -> Result<()> {
        handle(self, command)
    }
}

impl Worker {
    fn handle_preview(&mut self, id: i64, generation: u64, hover: bool) -> Result<()> {
        let result = self
            .history
            .preview_content(id)
            .map_err(|error| error.to_string());
        let event = if hover {
            Event::HoverPreview {
                id,
                generation,
                result,
            }
        } else {
            Event::Preview {
                id,
                generation,
                result,
            }
        };
        self.send_event(event)
    }
}

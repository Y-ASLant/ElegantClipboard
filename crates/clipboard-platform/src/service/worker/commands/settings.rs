use super::*;

pub(super) fn handle(worker: &mut Worker, command: Command) -> Result<()> {
    match command {
        Command::SetTheme(theme) => {
            worker.save_setting(theme, Preferences::set_theme, Event::ThemeSaved)
        }
        Command::SetThemeColor(color) => {
            worker.save_setting(color, Preferences::set_theme_color, Event::ThemeColorSaved)
        }
        Command::SetCornerRadius(radius) => worker.save_setting(
            radius,
            Preferences::set_corner_radius,
            Event::CornerRadiusSaved,
        ),
        Command::SetCardCorner(corner) => {
            worker.save_setting(corner, Preferences::set_card_corner, Event::CardCornerSaved)
        }
        Command::SetFonts(fonts) => worker.handle_set_fonts(fonts),
        Command::SetLanguage(language) => {
            worker.save_setting(language, Preferences::set_language, Event::LanguageSaved)
        }
        Command::SetGlobalShortcutsEnabled(enabled) => worker.save_setting(
            enabled,
            Preferences::set_global_shortcuts_enabled,
            Event::GlobalShortcutsEnabledSaved,
        ),
        Command::SetHotkey(hotkey) => worker.handle_set_hotkey(hotkey),
        Command::SetWindowSize(size) => {
            worker.save_setting(size, Preferences::set_window_size, Event::WindowSizeSaved)
        }
        Command::SetPersistWindowSize(enabled) => worker.save_setting(
            enabled,
            Preferences::set_persist_window_size,
            Event::PersistWindowSizeSaved,
        ),
        Command::SetAutoResetState(enabled) => worker.save_setting(
            enabled,
            Preferences::set_auto_reset_state,
            Event::AutoResetStateSaved,
        ),
        Command::SetDragAutoHide(enabled) => worker.save_setting(
            enabled,
            Preferences::set_drag_auto_hide,
            Event::DragAutoHideSaved,
        ),
        Command::SetSearchAutoFocus(enabled) => worker.save_setting(
            enabled,
            Preferences::set_search_auto_focus,
            Event::SearchAutoFocusSaved,
        ),
        Command::SetSearchAutoClear(enabled) => worker.save_setting(
            enabled,
            Preferences::set_search_auto_clear,
            Event::SearchAutoClearSaved,
        ),
        Command::SetPanelKeyboardCapture(enabled) => worker.save_setting(
            enabled,
            Preferences::set_panel_keyboard_capture,
            Event::PanelKeyboardCaptureSaved,
        ),
        Command::SetPasteCloseWindow(enabled) => worker.save_setting(
            enabled,
            Preferences::set_paste_close_window,
            Event::PasteCloseWindowSaved,
        ),
        Command::SetPasteKey(key) => {
            worker.save_setting(key, Preferences::set_paste_key, Event::PasteKeySaved)
        }
        Command::SetPlainTextPaste(enabled) => worker.save_setting(
            enabled,
            Preferences::set_plain_text_paste,
            Event::PlainTextPasteSaved,
        ),
        Command::SetPasteDeliveryMode(mode) => worker.save_setting(
            mode,
            Preferences::set_paste_delivery_mode,
            Event::PasteDeliveryModeSaved,
        ),
        Command::SetPasteMoveToTop(enabled) => worker.save_setting(
            enabled,
            Preferences::set_paste_move_to_top,
            Event::PasteMoveToTopSaved,
        ),
        Command::SetQuickPasteEnabled(enabled) => worker.save_setting(
            enabled,
            Preferences::set_quick_paste_enabled,
            Event::QuickPasteEnabledSaved,
        ),
        Command::SetPasteShortcuts(shortcuts) => worker.handle_set_paste_shortcuts(shortcuts),
        Command::SetWindowPosition(position) => worker.save_setting(
            position,
            Preferences::set_window_position,
            Event::WindowPositionSaved,
        ),
        Command::SetHoverPreview(preference) => worker.save_setting(
            preference,
            Preferences::set_hover_preview,
            Event::HoverPreviewSaved,
        ),
        Command::SetDisplay(preference) => {
            worker.save_setting(preference, Preferences::set_display, Event::DisplaySaved)
        }
        Command::SetRetention { policy, confirmed } => {
            worker.handle_set_retention(policy, confirmed)
        }
        Command::SetAudio(preference) => {
            worker.save_setting(preference, Preferences::set_audio, Event::AudioSaved)
        }
        Command::SetNotifications(preference) => worker.handle_set_notifications(preference),
        Command::SetTodoPreference(preference) => worker.save_setting(
            preference,
            Preferences::set_todo_preference,
            Event::TodoPreferenceSaved,
        ),
        Command::SetMonitorTypes(preference) => worker.handle_set_monitor_types(preference),
        Command::SetCaptureFormats(preference) => worker.handle_set_capture_formats(preference),
        Command::SetDiagnosticsEnabled(enabled) => worker.save_setting(
            enabled,
            Preferences::set_diagnostics_enabled,
            Event::DiagnosticsEnabledSaved,
        ),
        Command::SetRunAsAdmin(enabled) => worker.save_setting(
            enabled,
            Preferences::set_run_as_admin,
            Event::RunAsAdminSaved,
        ),
        Command::SetAutoCheckUpdate(enabled) => worker.handle_set_auto_check_update(enabled),
        Command::CheckUpdate => worker.handle_check_update(),
        Command::DownloadUpdate(task) => worker.handle_download_update(task),
        Command::InstallUpdate(setup) => worker.handle_install_update(setup),
        Command::SetAppFilter(preference) => worker.handle_set_app_filter(preference),
        Command::SetWindowEffect(preference) => worker.save_setting(
            preference,
            Preferences::set_window_effect,
            Event::WindowEffectSaved,
        ),
        Command::SetDedupStrategy(strategy) => worker.save_setting(
            strategy,
            Preferences::set_dedup_strategy,
            Event::DedupStrategySaved,
        ),
        Command::SetRestoreClipboard(enabled) => worker.handle_set_restore_clipboard(enabled),
        Command::SetSequenceHotkey(shortcut) => worker.handle_set_sequence_hotkey(shortcut),
        Command::SetBatchHotkey(shortcut) => worker.handle_set_batch_hotkey(shortcut),
        _ => unreachable!("settings command routed incorrectly"),
    }
}

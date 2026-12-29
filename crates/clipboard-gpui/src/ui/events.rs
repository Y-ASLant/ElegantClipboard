use super::shortcut_registration::ShortcutChangeKind;
use super::*;

impl ClipboardView {
    pub(super) fn send(&mut self, command: Command, cx: &mut Context<Self>) -> bool {
        if matches!(
            &command,
            Command::Delete(_)
                | Command::DeleteBatch { .. }
                | Command::DeleteGroup { .. }
                | Command::ClearAllHistory
        ) {
            self.cancel_sequence(cx);
        }
        let replacement = self.paste_state.replace(&command);
        let replacing_clipboard = replacement.is_some();
        let resolving_quick = matches!(&command, Command::ResolveQuickPaste { .. });
        if let Some(interrupted) = replacement {
            self.apply_paste_interruption(interrupted);
        }
        if let Err(error) = self.service.send(command) {
            tracing::error!(%error, "Sending backend command failed");
            self.set_feedback_message(error.to_string());
            self.is_error = true;
            cx.notify();
            return false;
        }
        if replacing_clipboard
            && !resolving_quick
            && sound::enabled(self.audio.value, Sound::Copy, SoundTiming::Immediate)
        {
            sound::play(Sound::Copy);
        }
        true
    }
    pub(super) fn apply_event(
        &mut self,
        event: Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handled: bool = match event {
            Event::ShowWindow => {
                self.paste_state.set_target(None);
                self.show_window(window, cx);
                true
            }
            Event::Groups(groups) => self.apply_groups(groups, cx),
            Event::HistorySources { generation, result } => {
                self.source_picker.apply(generation, result, window, cx)
            }
            Event::GroupReordered { result, .. } => self.apply_group_reordered(result),
            Event::GroupCreated(result) => self.apply_group_created(result, window, cx),
            Event::GroupRenamed(result) => self.apply_group_renamed(result, window, cx),
            Event::GroupDeleted(result) => self.apply_group_deleted(result, window, cx),
            Event::ItemDeleted { id, outcome } => self.apply_item_deleted(id, outcome, cx),
            Event::HistoryCleared(result) => self.apply_history_cleared(result, window, cx),
            Event::AllHistoryCleared(result) => self.apply_all_history_cleared(result, window, cx),
            Event::BatchDeleted(result) => self.apply_batch_deleted(result, window, cx),
            Event::ItemMoved { result, .. } => self.apply_item_moved(result),
            Event::Snapshot {
                items,
                total,
                offset,
                structural,
                all_page,
                generation,
            } => self.apply_snapshot(
                history_events::HistorySnapshot {
                    items,
                    total,
                    offset: usize::try_from(offset).unwrap_or(0),
                    structural,
                    generation,
                    all_page,
                },
                cx,
            ),
            Event::Preview {
                id,
                generation,
                result,
            } => self.apply_editor_content(id, generation, result, window, cx),
            Event::HoverPreview {
                id,
                generation,
                result,
            } => self.apply_hover_preview_result(id, generation, result, window, cx),
            Event::HoverPreviewSaved(result) => self.apply_hover_preview_saved(result, cx),
            Event::RetentionSaved(result) => self.apply_retention_saved(result, cx),
            Event::TextEdited {
                id,
                generation,
                result,
            } => self.apply_text_edited(id, generation, result, window, cx),
            Event::SavedAs { id, result } => self.apply_saved_as(id, result, cx),
            Event::ExternalDragPrepared { token, result } => {
                self.apply_external_drag_prepared(token, result)
            }
            Event::Reordered {
                from,
                generation,
                result,
            } => self.apply_reordered(from, generation, result, cx),
            Event::Status(message) => match status_feedback(&message) {
                None => false,
                Some(is_error) => {
                    self.set_feedback_message(localize_service_message(self.language, message));
                    self.is_error = is_error;
                    true
                }
            },
            Event::FavoriteChanged(favorite) => {
                let message = if favorite {
                    tr(self.language, "已添加到收藏", "Added to favorites")
                } else {
                    tr(self.language, "已取消收藏", "Removed from favorites")
                };
                Notice::Activity.show_desktop_notice(message, cx);
                false
            }
            Event::AlreadyFavorite => {
                Notice::Activity
                    .show_desktop_notice(tr(self.language, "已收藏", "Already in favorites"), cx);
                false
            }
            Event::PinChanged {
                pinned,
                favorite_only,
            } => {
                let (zh, en) = match (favorite_only, pinned) {
                    (false, true) => ("已在「全部」中置顶", "Pinned in All"),
                    (false, false) => ("已在「全部」中取消置顶", "Unpinned in All"),
                    (true, true) => ("已在「收藏」中置顶", "Pinned in Favorites"),
                    (true, false) => ("已在「收藏」中取消置顶", "Unpinned in Favorites"),
                };
                Notice::Activity.show_desktop_notice(tr(self.language, zh, en), cx);
                false
            }
            Event::ClipboardCaptured => {
                Notice::Copy.show_desktop_notice(
                    tr(
                        self.language,
                        "已复制并保存到历史记录",
                        "Copied and saved to history",
                    ),
                    cx,
                );
                false
            }
            Event::Copied {
                id,
                purpose,
                clipboard_sequence,
                warning,
            } => self.apply_copied(id, purpose, clipboard_sequence, warning, window, cx),
            Event::Merged {
                purpose,
                clipboard_sequence,
                item_count,
            } => self.apply_merged(purpose, clipboard_sequence, item_count, window, cx),
            Event::ThemeSaved(result) => self.apply_theme_saved(result, window, cx),
            Event::ThemeColorSaved(result) => self.apply_theme_color_saved(result, cx),
            Event::CornerRadiusSaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.corner_radius,
                    ("圆角保存失败", "Failed to save corner radius"),
                );
                crate::design_system::set_corner_radius(self.corner_radius.value, cx);
                true
            }
            Event::CardCornerSaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.card_corner,
                    ("卡片圆角保存失败", "Failed to save card corners"),
                );
                crate::card_radius::set_card_corner(self.card_corner.value, cx);
                cx.refresh_windows();
                true
            }
            Event::FontsSaved(result) => self.apply_fonts_saved(result, window, cx),
            Event::WindowEffectSaved(result) => self.apply_window_effect_saved(result, window, cx),
            Event::LanguageSaved(result) => self.apply_language_saved(result, window, cx),
            Event::GlobalShortcutsEnabledSaved(result) => {
                self.apply_global_shortcuts_saved(result, cx)
            }
            Event::HotkeySaved(result) => {
                self.finish_shortcut_change(ShortcutChangeKind::Main, result.err())
            }
            Event::WindowSizeSaved(result) => self.apply_window_size_saved(result),
            Event::PersistWindowSizeSaved(result) => {
                self.apply_persist_window_size_saved(result, window, cx)
            }
            Event::AutoResetStateSaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.auto_reset_state,
                    ("保存隐藏设置失败", "Failed to save hide setting"),
                );
                true
            }
            Event::DragAutoHideSaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.drag_auto_hide,
                    (
                        "保存拖出时自动隐藏设置失败",
                        "Failed to save drag auto-hide setting",
                    ),
                );
                true
            }
            Event::SearchAutoFocusSaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.search_auto_focus,
                    ("保存搜索焦点失败", "Failed to save search focus"),
                );
                true
            }
            Event::SearchAutoClearSaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.search_auto_clear,
                    ("保存搜索清空失败", "Failed to save search clearing"),
                );
                true
            }
            Event::PanelKeyboardCaptureSaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.panel_keyboard_capture,
                    (
                        "保存键盘接管设置失败",
                        "Failed to save keyboard capture setting",
                    ),
                );
                #[cfg(any(windows, target_os = "linux"))]
                self.sync_panel_keyboard_scope(window, cx);
                true
            }
            Event::PasteCloseWindowSaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.paste_close_window,
                    (
                        "保存粘贴后窗口行为失败",
                        "Failed to save paste window behavior",
                    ),
                );
                true
            }
            Event::PasteKeySaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.paste_key,
                    ("保存粘贴按键失败", "Failed to save paste key"),
                );
                true
            }
            Event::PlainTextPasteSaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.plain_text_paste,
                    ("保存文本粘贴设置失败", "Failed to save text paste settings"),
                );
                true
            }
            Event::PasteDeliveryModeSaved(result) => {
                let refresh = result.is_ok();
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.paste_delivery_mode,
                    ("保存粘贴投递模式失败", "Failed to save paste delivery mode"),
                );
                if refresh && let Some(warning) = self.refresh_paste_hotkey_registration() {
                    self.set_feedback_message(warning);
                    self.is_error = true;
                }
                true
            }
            Event::PasteMoveToTopSaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.paste_move_to_top,
                    (
                        "保存粘贴后排序设置失败",
                        "Failed to save paste sorting setting",
                    ),
                );
                true
            }
            Event::DedupStrategySaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.dedup_strategy,
                    ("保存去重策略失败", "Failed to save dedup strategy"),
                );
                true
            }
            Event::RestoreClipboardSaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.restore_clipboard,
                    (
                        "保存恢复剪贴板设置失败",
                        "Failed to save clipboard restore setting",
                    ),
                );
                true
            }
            Event::SequenceHotkeySaved(result) => {
                self.finish_shortcut_change(ShortcutChangeKind::Sequence, result.err())
            }
            Event::BatchHotkeySaved(result) => {
                SettingsController::acknowledge_save(
                    self,
                    result,
                    |this| &mut this.batch_hotkey,
                    ("保存多选快捷键失败", "Failed to save multi-select shortcut"),
                );
                true
            }
            Event::NoteSaved(result) => self.apply_note_saved(result, window, cx),
            Event::ClipboardRestored(result) => match result {
                // 没有快照（偏好关闭或读取失败）不打扰用户；失败要提示。
                Ok(_) => false,
                Err(error) => {
                    self.set_feedback_message(format!(
                        "{}: {error}",
                        tr(
                            self.language,
                            "恢复原剪贴板失败",
                            "Failed to restore clipboard"
                        )
                    ));
                    self.is_error = true;
                    true
                }
            },
            Event::QuickPasteEnabledSaved(result) => {
                self.finish_shortcut_change(ShortcutChangeKind::Quick, result.err())
            }
            Event::PasteShortcutsSaved(result) => {
                self.finish_shortcut_change(ShortcutChangeKind::Slots, result.err())
            }
            Event::QuickPasteResolved { request_id, result } => {
                self.apply_quick_paste_resolved(request_id, result, window, cx)
            }
            Event::DisplaySaved(result) => self.apply_display_saved(result, window, cx),
            Event::AudioSaved(result) => self.apply_audio_saved(result),
            Event::NotificationsSaved(result) => self.apply_notifications_saved(result, cx),
            Event::TodoPreferenceSaved(result) => {
                self.apply_todo_preference_saved(result, window, cx)
            }
            Event::DiagnosticsEnabledSaved(result) => self.apply_diagnostics_enabled_saved(result),
            Event::RunAsAdminSaved(result) => self.apply_run_as_admin_saved(result),
            Event::AutoCheckUpdateSaved(result) => self.apply_auto_check_update_saved(result),
            Event::UpdateChecked(result) => self.apply_update_checked(result, cx),
            Event::UpdateDownload(task, event) => self.apply_update_download(&task, event, cx),
            Event::UpdateInstallStarted(result) => self.apply_update_install_started(result, cx),
            Event::MonitorTypesSaved(result) => self.apply_monitor_types_saved(result),
            Event::CaptureFormatsSaved(result) => self.apply_capture_formats_saved(result),
            Event::AppFilterSaved(result) => self.apply_app_filter_saved(result),
            Event::Todos(todos) => self.apply_todos(todos, window, cx),
            Event::TodoDeskNotes { notes, placed } => self.apply_todo_desk_notes(notes, placed, cx),
            Event::TodoSaved(id) => self.apply_todo_saved(id, cx),
            Event::TodoDayChanged => {
                if self.todos_open {
                    self.sync_todo_layout(window, cx);
                }
                self.todos_open
            }
            Event::TodoReminders(reminders) => {
                super::todo_notice::show_due_reminders(reminders, self.language, cx);
                false
            }
            Event::RunningApps(apps) => {
                self.running_apps_pending = false;
                self.running_apps = apps;
                true
            }
            Event::OnboardingCompleted(result) => {
                self.apply_onboarding_completed(result, window, cx)
            }
            Event::LegacyMigrationCompleted(result) => {
                self.apply_legacy_migration_completed(result, window, cx)
            }
            Event::WindowPositionSaved(result) => self.apply_window_position_saved(result),
            Event::AutostartSaved(result) => self.apply_autostart_saved(result),
            Event::DataSize(result) => self.apply_data_size(result),
            Event::DailyCounts(result) => self.apply_daily_counts(result),
            Event::WebDavConfigured(result) => self.apply_webdav_configured(result, cx),
            Event::WebDavRejected {
                action,
                automatic,
                message,
            } => self.webdav.failed(action, automatic, message),
            Event::WebDavStarted { action, automatic } => self.webdav.started(action, automatic),
            Event::WebDavFinished {
                action,
                automatic,
                last_sync,
                result,
            } => self.apply_webdav_finished(action, automatic, last_sync, result, cx),
            Event::Translation(event) => self.apply_translation_event(event, window, cx),
            Event::DatabaseOptimized(size, legacy) => {
                self.database_maintenance_pending = false;
                self.data_size = Some(size);
                self.is_error = legacy.is_err();
                match legacy {
                    Ok(Some(legacy)) => self.confirm_legacy_cleanup(legacy, cx),
                    Ok(None) => {}
                    Err(message) => self.set_feedback_message(message),
                }
                true
            }
            Event::LegacyInstallationCleaned => {
                self.database_maintenance_pending = false;
                self.is_error = false;
                Notice::Deletion.show_desktop_notice(
                    tr(
                        self.language,
                        "已清理安装目录中的旧版文件",
                        "Legacy files removed",
                    ),
                    cx,
                );
                true
            }
            Event::ApplicationSettingsReset(result) => {
                self.reset_settings_pending = false;
                match result {
                    Ok(scope) => {
                        self.reset_settings_error = None;
                        if scope.needs_restart() {
                            // 可能已排队迁回默认目录：勿再绑定旧 DATA_DIR。
                            if self.prepare_app_exit(cx) {
                                self.close_editor(window, cx);
                                self.restart_into_data_dir(Some(false), cx);
                            }
                        } else {
                            window.close_dialog(cx);
                            self.refresh_data_size(cx);
                            self.set_feedback_message(
                                tr(
                                    self.language,
                                    "已按所选范围重置",
                                    "Reset completed for the selected items",
                                )
                                .into(),
                            );
                            self.is_error = false;
                        }
                    }
                    Err(error) => {
                        self.reset_settings_error = Some(error.clone());
                        self.set_feedback_message(format!(
                            "{}: {error}",
                            tr(self.language, "重置失败", "Reset failed")
                        ));
                        self.is_error = true;
                    }
                }
                true
            }
            Event::Paused(paused) => {
                if self.paused != paused {
                    let message = if paused {
                        tr(self.language, "已暂停采集", "Capture paused")
                    } else {
                        tr(self.language, "已恢复采集", "Capture resumed")
                    };
                    Notice::Capture.show_desktop_notice(message, cx);
                }
                self.paused = paused;
                self.pause_pending = false;
                self.is_error = false;
                let _ = self.refresh_tray_menu();
                true
            }
            Event::BackupExported(result) => self.apply_backup_exported(result, cx),
            Event::CommandFailed { kind, message } => {
                tracing::error!(?kind, "Backend command failed; details shown in UI");
                self.apply_command_failed(kind, message, window, cx)
            }
            Event::Error(message) => {
                tracing::error!("Backend error received; details shown in UI");
                self.set_feedback_message(message);
                self.is_error = true;
                self.history.loading = false;
                true
            }
            Event::BackgroundError(message) => {
                tracing::error!("Backend background error received; details shown in UI");
                self.set_feedback_message(message);
                self.is_error = true;
                true
            }
        };
        if !handled {
            return;
        }
        self.sync_confirmation_dialog(window, cx);
        if self.confirmation.is_some() {
            window.refresh();
        }
        cx.notify();
    }
    pub(super) fn apply_command_failed(
        &mut self,
        kind: FailureKind,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let orphaned_editor_failed = self.editor_window.is_none()
            && match kind {
                FailureKind::EditText { .. } => self.editor_save_pending.is_some(),
                FailureKind::Todo => self.todo_edit_saving,
                _ => false,
            };
        if let FailureKind::Query(generation) = kind
            && !self.history.fail_query(generation)
        {
            return false;
        }
        if let FailureKind::EditText { id, generation } = kind
            && (self.editor.id != Some(id) || self.editor.generation != generation)
        {
            return false;
        }
        match kind {
            FailureKind::Query(_) => {}
            FailureKind::Paste(request_id) => {
                let Some(interrupted) = self.paste_state.fail(request_id) else {
                    return false;
                };
                self.apply_paste_interruption(interrupted);
            }
            FailureKind::QuickPaste(request_id) => {
                if self.paste_state.resolve_quick(request_id).is_none() {
                    return false;
                }
            }
            FailureKind::Merge => {
                self.batch_pending = false;
                self.paste_state.finish_merge();
            }
            FailureKind::GroupSave => {
                self.group_save_pending = false;
                self.group_edit_error = Some(message.clone());
                window.refresh();
            }
            FailureKind::GroupDelete => {
                self.group_delete_pending = false;
                if matches!(self.confirmation, Some(HistoryConfirmation::Group(_))) {
                    self.close_history_confirmation(window, cx);
                }
            }
            FailureKind::GroupMove => self.group_move_pending = false,
            FailureKind::ClearHistory => {}
            FailureKind::ClearAllHistory => {
                self.clear_all_pending = false;
                self.clear_all_error = Some(message.clone());
                cx.refresh_windows();
            }
            FailureKind::BatchDelete => {
                self.batch_pending = false;
                if self.confirmation == Some(HistoryConfirmation::Selection) {
                    self.close_history_confirmation(window, cx);
                }
            }
            FailureKind::EditText { .. } => {
                self.editor_save_pending = None;
                self.editor_error = Some(message.clone());
                window.refresh();
            }
            FailureKind::Todo => {
                self.todos_pending = false;
                if std::mem::take(&mut self.todo_reorder_pending) {
                    self.drag_motion = DragMotionState::default();
                    self.todo_drop_target = None;
                }
                if std::mem::take(&mut self.todo_edit_saving) {
                    self.editor_error = Some(message.clone());
                    window.refresh();
                }
            }
            FailureKind::SaveAs(id) if self.save_as_pending == Some(id) => {
                self.save_as_pending = None;
            }
            FailureKind::DataSize => self.data_size_pending = false,
            FailureKind::DatabaseMaintenance => {
                self.database_maintenance_pending = false;
            }
            FailureKind::ResetSettings => {
                self.reset_settings_pending = false;
                self.reset_settings_error = Some(message.clone());
            }
            FailureKind::Pause => self.pause_pending = false,
            FailureKind::Update => self.update_controller.fail(message.clone()),
            FailureKind::Other if self.note_save_pending.is_some() => {
                self.note_save_pending = None;
                self.editor_error = Some(message.clone());
                window.refresh();
            }
            FailureKind::TodoDeskNote | FailureKind::Other | FailureKind::SaveAs(_) => {}
        }
        if orphaned_editor_failed {
            self.abandon_orphaned_editor(window, cx);
        }
        self.set_feedback_message(message);
        self.is_error = true;
        true
    }
}

fn visible_completion(message: &str) -> bool {
    message == "已打开数据目录"
        || message == "已在资源管理器中定位"
        || message.starts_with("已在资源管理器中定位第一项，共")
}

/// `None`：界面已经能看到结果，不发通知。`Some(true)`：只完成一部分，按失败通知。
fn status_feedback(message: &str) -> Option<bool> {
    if visible_completion(message) {
        None
    } else if message.starts_with("部分原生格式") {
        Some(true)
    } else {
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::status_feedback;

    #[test]
    fn partial_format_status_notifies_as_an_error_and_opening_a_folder_stays_quiet() {
        assert_eq!(
            status_feedback("部分原生格式未保存：Foo（太大）"),
            Some(true)
        );
        assert_eq!(status_feedback("已打开数据目录"), None);
        assert_eq!(status_feedback("其他状态"), Some(false));
    }
}

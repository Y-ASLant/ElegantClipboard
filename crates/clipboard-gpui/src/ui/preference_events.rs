use super::*;

impl<T> PendingPref<T> {
    pub(super) fn new(value: T) -> Self {
        Self {
            value,
            pending: false,
        }
    }

    pub(super) fn acknowledge(&mut self, result: Result<T, String>) -> Result<(), String> {
        self.pending = false;
        self.value = result?;
        Ok(())
    }
}

impl ClipboardView {
    pub(super) fn save_fonts(&mut self, fonts: FontPreference, cx: &mut Context<Self>) {
        SettingsController::save_pending(
            self,
            |this| &mut this.fonts,
            fonts.valid(),
            fonts,
            Command::SetFonts,
            cx,
        );
    }

    pub(super) fn apply_fonts_saved(
        &mut self,
        result: Result<FontPreference, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        SettingsController::acknowledge_save(
            self,
            result,
            |this| &mut this.fonts,
            ("字体保存失败", "Failed to save fonts"),
        );
        crate::design_system::set_fonts(&self.fonts.value, cx);
        apply_theme(self.theme, window, cx);
        cx.refresh_windows();
        true
    }

    pub(super) fn save_display(&mut self, display: DisplayPreference, cx: &mut Context<Self>) {
        SettingsController::save_pending(
            self,
            |this| &mut this.display,
            true,
            display.with_locked_category_tabs(),
            Command::SetDisplay,
            cx,
        );
    }

    pub(super) fn save_todo_preference(
        &mut self,
        preference: TodoPreference,
        cx: &mut Context<Self>,
    ) {
        SettingsController::save_pending(
            self,
            |this| &mut this.todo_preference,
            true,
            preference,
            Command::SetTodoPreference,
            cx,
        );
    }

    pub(super) fn save_audio(&mut self, audio: AudioPreference, cx: &mut Context<Self>) {
        SettingsController::save_pending(
            self,
            |this| &mut this.audio,
            true,
            audio,
            Command::SetAudio,
            cx,
        );
    }

    pub(super) fn save_monitor_types(
        &mut self,
        monitor_types: MonitorTypesPreference,
        cx: &mut Context<Self>,
    ) {
        SettingsController::save_pending(
            self,
            |this| &mut this.monitor_types,
            monitor_types.valid(),
            monitor_types,
            Command::SetMonitorTypes,
            cx,
        );
    }

    pub(super) fn save_capture_formats(
        &mut self,
        preference: CaptureFormatPreference,
        cx: &mut Context<Self>,
    ) {
        let preference = preference.normalized();
        SettingsController::save_pending(
            self,
            |this| &mut this.capture_formats,
            preference.valid(),
            preference,
            Command::SetCaptureFormats,
            cx,
        );
    }

    pub(super) fn save_app_filter(
        &mut self,
        preference: AppFilterPreference,
        cx: &mut Context<Self>,
    ) {
        SettingsController::save_pending(
            self,
            |this| &mut this.app_filter,
            preference.valid(),
            preference,
            |preference| Command::SetAppFilter(Box::new(preference)),
            cx,
        );
    }

    pub(super) fn save_window_effect(
        &mut self,
        preference: WindowEffectPreference,
        cx: &mut Context<Self>,
    ) {
        SettingsController::save_pending(
            self,
            |this| &mut this.window_effect,
            preference.valid(),
            preference,
            Command::SetWindowEffect,
            cx,
        );
    }

    pub(super) fn load_running_apps(&mut self, cx: &mut Context<Self>) {
        if !self.running_apps_pending && self.send(Command::ListRunningApps, cx) {
            self.running_apps_pending = true;
            cx.notify();
        }
    }
    pub(super) fn apply_theme_saved(
        &mut self,
        result: Result<ThemePreference, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.theme_pending = false;
        match result {
            Ok(theme) => {
                self.close_hover_preview("theme_changed", cx);
                self.theme = theme;
                apply_theme(theme, window, cx);
                self.refresh_todo_desk(cx);
                self.is_error = false;
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(self.language, "外观保存失败", "Failed to save appearance")
                ));
                self.is_error = true;
            }
        }
        true
    }

    pub(super) fn apply_language_saved(
        &mut self,
        result: Result<LanguagePreference, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.language_pending = false;
        match result {
            Ok(language) => {
                self.close_hover_preview("language_changed", cx);
                self.language = language;
                super::startup::apply_component_locale(language);
                self.refresh_todo_desk(cx);
                self.sync_search_prompt(window, cx);
                self.group_name_input.update(cx, |input, cx| {
                    input.set_placeholder(tr(language, "分组名称", "Group name"), window, cx);
                });
                match self.refresh_tray_menu() {
                    Ok(()) => self.is_error = false,
                    Err(error) => {
                        self.set_feedback_message(format!(
                            "{}: {error}",
                            tr(
                                language,
                                "语言已保存，但托盘菜单更新失败",
                                "Language saved, but the tray menu could not be updated"
                            )
                        ));
                        self.is_error = true;
                    }
                }
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(self.language, "语言保存失败", "Failed to save language")
                ));
                self.is_error = true;
            }
        }
        true
    }
    pub(super) fn apply_window_size_saved(
        &mut self,
        result: Result<WindowSizePreference, String>,
    ) -> bool {
        match result {
            Ok(size) => self.last_window_size = Some(size),
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "保存窗口大小失败",
                        "Failed to save window size"
                    )
                ));
                self.is_error = true;
            }
        }
        true
    }

    pub(super) fn apply_persist_window_size_saved(
        &mut self,
        result: Result<bool, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.persist_window_size_pending = false;
        match result {
            Ok(enabled) => {
                self.persist_window_size = enabled;
                self.last_window_size = None;
                if enabled {
                    self.window_bounds_changed(window, cx);
                }
                self.is_error = false;
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "保存窗口大小设置失败",
                        "Failed to save window size setting"
                    )
                ));
                self.is_error = true;
            }
        }
        true
    }
    pub(super) fn apply_display_saved(
        &mut self,
        result: Result<DisplayPreference, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.display.pending = false;
        match result {
            Ok(display) => {
                let previous = self.display.value;
                self.display.value = display;
                if previous.groups_enabled && !display.groups_enabled {
                    self.close_history_menu(cx);
                    self.group_move_id = None;
                    if self.history.group_id().is_some() {
                        self.select_group(None, window, cx);
                    }
                }
                if previous.layout_mode != display.layout_mode
                    || previous.masonry_columns != display.masonry_columns
                    || previous.large_image != display.large_image
                    || previous.show_image_filename != display.show_image_filename
                    || previous.show_content_type != display.show_content_type
                {
                    self.close_hover_preview("history_layout_changed", cx);
                    self.scroll_to_top_task = None;
                    if !self.todos_open {
                        self.list_smooth_scroll.reset();
                    }
                    self.masonry_reorder_before.clear();
                    self.masonry_drag_motion = history_masonry::DragMotion::default();
                }
                self.sync_history_layout(window, cx);
                if !self.active_category_tab_visible() {
                    self.select_category(Some(ContentCategory::All), window, cx);
                }
                self.is_error = false;
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "保存显示设置失败",
                        "Failed to save display settings"
                    )
                ));
                self.is_error = true;
            }
        }
        true
    }

    pub(super) fn apply_todo_preference_saved(
        &mut self,
        result: Result<TodoPreference, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        SettingsController::acknowledge_save(
            self,
            result,
            |this| &mut this.todo_preference,
            ("保存待办设置失败", "Failed to save TODO settings"),
        );
        if !self.todo_preference.value.enabled && self.todos_open {
            let filter = if self.history.favorite_only() {
                None
            } else {
                Some(self.history.category())
            };
            self.select_category(filter, window, cx);
        } else if self.todos_open {
            self.sync_todo_layout(window, cx);
        }
        true
    }

    pub(super) fn apply_notifications_saved(
        &mut self,
        result: Result<clipboard_core::preferences::NotificationPreference, String>,
        cx: &mut App,
    ) -> bool {
        self.notification_error = match self.notifications.acknowledge(result) {
            Ok(()) => {
                desktop_popup::dismiss(cx);
                cx.set_global(desktop_notice::DesktopNotices::new(
                    self.notifications.value,
                    self.language,
                ));
                None
            }
            // Save failures must remain visible even if notifications are off.
            Err(error) => Some(format!(
                "{}: {error}",
                tr(
                    self.language,
                    "保存通知设置失败",
                    "Failed to save notification settings"
                )
            )),
        };
        true
    }

    pub(super) fn apply_audio_saved(&mut self, result: Result<AudioPreference, String>) -> bool {
        SettingsController::acknowledge_save(
            self,
            result,
            |this| &mut this.audio,
            ("保存音效设置失败", "Failed to save audio settings"),
        );
        true
    }

    pub(super) fn apply_monitor_types_saved(
        &mut self,
        result: Result<MonitorTypesPreference, String>,
    ) -> bool {
        SettingsController::acknowledge_save(
            self,
            result,
            |this| &mut this.monitor_types,
            ("保存监听类型失败", "Failed to save capture types"),
        );
        true
    }

    pub(super) fn apply_capture_formats_saved(
        &mut self,
        result: Result<CaptureFormatPreference, String>,
    ) -> bool {
        SettingsController::acknowledge_save(
            self,
            result,
            |this| &mut this.capture_formats,
            ("保存采集格式失败", "Failed to save capture formats"),
        );
        true
    }

    pub(super) fn apply_app_filter_saved(
        &mut self,
        result: Result<Box<AppFilterPreference>, String>,
    ) -> bool {
        SettingsController::acknowledge_save(
            self,
            result.map(|preference| *preference),
            |this| &mut this.app_filter,
            ("保存应用过滤失败", "Failed to save app filter"),
        );
        true
    }

    pub(super) fn apply_window_effect_saved(
        &mut self,
        result: Result<WindowEffectPreference, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.window_effect.pending = false;
        match result {
            Ok(preference) => {
                if preference != self.window_effect.value {
                    let actual = if preference.effect != self.window_effect.value.effect {
                        self.close_hover_preview("window_material_changed", cx);
                        let effect = acrylic::apply_to_open_windows(preference.effect, window, cx);
                        acrylic::suppress_system_caption(window);
                        effect
                    } else {
                        window_effect::active(cx).effect
                    };
                    self.window_effect.value = preference;
                    window_effect::record(preference, actual, cx);
                    cx.refresh_windows();
                }
                self.is_error = false;
                cx.notify();
            }
            Err(error) => {
                window_effect::preview_opacity(self.window_effect.value.opacity, cx);
                cx.refresh_windows();
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "背景材质保存失败",
                        "Failed to save background material"
                    )
                ));
                self.is_error = true;
            }
        }
        true
    }

    pub(super) fn apply_onboarding_completed(
        &mut self,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.onboarding_pending = false;
        match result {
            Ok(()) => {
                self.is_error = false;
                self.leave_onboarding(window, cx);
            }
            Err(error) => {
                self.onboarding_error = Some(error.clone());
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "保存引导状态失败",
                        "Failed to save onboarding state"
                    )
                ));
                self.is_error = true;
            }
        }
        true
    }

    pub(super) fn apply_window_position_saved(
        &mut self,
        result: Result<WindowPositionPreference, String>,
    ) -> bool {
        SettingsController::acknowledge_save(
            self,
            result,
            |this| &mut this.window_position,
            ("保存窗口位置失败", "Failed to save window position"),
        );
        true
    }

    pub(super) fn apply_autostart_saved(&mut self, result: Result<bool, String>) -> bool {
        SettingsController::acknowledge_save(
            self,
            result,
            |this| &mut this.autostart,
            ("开机启动设置失败", "Failed to update startup"),
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::PendingPref;

    #[test]
    fn failed_preference_save_keeps_effective_value_and_allows_retry() {
        let mut preference = PendingPref {
            value: String::from("saved"),
            pending: true,
        };
        let error = String::from("storage unavailable");
        assert_eq!(preference.acknowledge(Err(error.clone())), Err(error));
        assert_eq!(preference.value, "saved");
        assert!(!preference.pending);

        preference.pending = true;
        assert_eq!(preference.acknowledge(Ok(String::from("retried"))), Ok(()));
        assert_eq!(preference.value, "retried");
        assert!(!preference.pending);
    }
}

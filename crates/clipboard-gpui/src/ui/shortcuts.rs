use super::shortcut_registration::ShortcutEdit;
use super::*;

impl ClipboardView {
    pub(super) fn global_shortcuts_active(&self) -> bool {
        self.global_shortcuts.value
            && crate::capabilities::global_shortcut_unavailable_reason(self.language).is_none()
    }

    pub(super) fn can_toggle_global_shortcuts(&self) -> bool {
        !self.shortcut_change_pending()
            && !self.translation.saving
            && crate::capabilities::supports_shortcut_listening(self.language)
    }

    pub(super) fn set_global_shortcuts_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        SettingsController::save_pending(
            self,
            |this| &mut this.global_shortcuts,
            self.can_toggle_global_shortcuts(),
            enabled,
            Command::SetGlobalShortcutsEnabled,
            cx,
        );
        // The native check item flips before dispatch, even when the save was rejected.
        if !self.global_shortcuts.pending {
            let _ = self.refresh_tray_menu();
        }
    }

    pub(super) fn apply_global_shortcuts_saved(
        &mut self,
        result: Result<bool, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let previous = self.global_shortcuts.value;
        SettingsController::acknowledge_save(
            self,
            result,
            |this| &mut this.global_shortcuts,
            (
                "保存快捷键监听设置失败",
                "Failed to save global shortcut setting",
            ),
        );
        if previous != self.global_shortcuts.value {
            if !self.global_shortcuts.value {
                self.cancel_sequence(cx);
                self.paste_state.cancel_quick();
                self.onboarding_hotkey_used = false;
            }
            let mut errors = Vec::new();
            self.refresh_global_shortcuts(&mut errors);
            if !errors.is_empty() {
                self.set_feedback_message(errors.join("；"));
                self.is_error = true;
            } else {
                let message = if self.global_shortcuts.value {
                    tr(
                        self.language,
                        "已开启快捷键监听",
                        "Global shortcuts enabled",
                    )
                } else {
                    tr(
                        self.language,
                        "已关闭快捷键监听",
                        "Global shortcuts disabled",
                    )
                };
                Notice::Shortcuts.show_desktop_notice(message, cx);
            }
        }
        if let Err(error) = self.refresh_tray_menu() {
            tracing::warn!(%error, "Could not update tray shortcuts");
        }
        true
    }

    // Startup and resume register the same keys. Dropping the handles releases
    // the system registrations without clearing any of the saved bindings.
    pub(super) fn refresh_global_shortcuts(&mut self, errors: &mut Vec<String>) {
        if let Err(error) = self.refresh_main_hotkey() {
            errors.push(error.to_string());
        }
        errors.extend(self.refresh_paste_hotkey_registration());
        if let Err(error) = self
            .translation
            .set_shortcut_listening(self.global_shortcuts.value)
        {
            errors.push(error.to_string());
        }
    }

    pub(super) fn select_paste_delivery_mode(
        &mut self,
        mode: PasteDeliveryMode,
        cx: &mut Context<Self>,
    ) {
        if self.paste_delivery_mode.pending || self.paste_delivery_mode.value == mode {
            return;
        }
        if self.send(Command::SetPasteDeliveryMode(mode), cx) {
            self.paste_delivery_mode.pending = true;
            cx.notify();
        }
    }

    pub(super) fn replaces_win_v(&self) -> bool {
        #[cfg(windows)]
        {
            self.win_v_replacement
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub(super) fn active_hotkey_choice(&self) -> &HotkeyPreference {
        #[cfg(windows)]
        if self.win_v_replacement {
            return clipboard_platform::win_v::shortcut();
        }
        &self.shortcuts.main
    }

    pub(super) fn select_hotkey(&mut self, choice: HotkeyPreference, cx: &mut Context<Self>) {
        if self.replaces_win_v() {
            return;
        }
        self.begin_shortcut_change(ShortcutEdit::Main(choice), cx);
    }

    pub(super) fn select_sequence_hotkey(&mut self, shortcut: String, cx: &mut Context<Self>) {
        match normalize_paste_shortcut(&shortcut) {
            Ok(shortcut) => self.begin_shortcut_change(ShortcutEdit::Sequence(shortcut), cx),
            Err(error) => {
                self.set_feedback_message(error.to_string());
                self.is_error = true;
                cx.notify();
            }
        }
    }

    /// 进入多选快捷键：窗口内生效，不走全局注册，按普通偏好确认流保存。
    pub(super) fn select_batch_hotkey(&mut self, shortcut: String, cx: &mut Context<Self>) {
        match normalize_paste_shortcut(&shortcut) {
            Ok(shortcut) => {
                SettingsController::save_pending(
                    self,
                    |this| &mut this.batch_hotkey,
                    true,
                    shortcut,
                    Command::SetBatchHotkey,
                    cx,
                );
            }
            Err(error) => {
                self.set_feedback_message(error.to_string());
                self.is_error = true;
                cx.notify();
            }
        }
    }

    pub(super) fn select_quick_paste_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if !self.monitoring {
            return;
        }
        self.begin_shortcut_change(ShortcutEdit::Quick(enabled), cx);
    }

    pub(super) fn save_paste_shortcut(
        &mut self,
        favorite: bool,
        slot: u8,
        shortcut: &str,
        cx: &mut Context<Self>,
    ) {
        let next = (|| {
            let normalized = normalize_paste_shortcut(shortcut)?;
            let mut next = self.shortcuts.slots.clone();
            next.set_slot(favorite, slot, normalized)?;
            Ok::<_, anyhow::Error>(next)
        })();
        match next {
            Ok(next) => self.save_paste_shortcuts(next, cx),
            Err(error) => {
                self.set_feedback_message(error.to_string());
                self.is_error = true;
                self.paste_shortcut_status = Some((self.message.clone(), true));
                cx.notify();
            }
        }
    }

    fn save_paste_shortcuts(&mut self, slots: PasteShortcutConfig, cx: &mut Context<Self>) {
        if self.shortcut_change_pending() {
            return;
        }
        self.paste_shortcut_status = None;
        self.begin_shortcut_change(ShortcutEdit::Slots(Box::new(slots)), cx);
    }

    pub(super) fn disable_paste_shortcut_group(&mut self, favorite: bool, cx: &mut Context<Self>) {
        let mut next = self.shortcuts.slots.clone();
        let group = if favorite {
            &mut next.favorites
        } else {
            &mut next.recent
        };
        group.iter_mut().for_each(String::clear);
        self.save_paste_shortcuts(next, cx);
    }

    pub(super) fn handle_quick_hotkey(
        &mut self,
        event: PasteHotkeyEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.monitoring
            || self.onboarding_visible()
            || !self.shortcuts.quick
            || self.shortcut_change_pending()
            || self.paste_hotkeys.is_none()
            || self.paste_state.quick_pending()
            || self.paste_state.pending()
            || self.batch_pending
            || self.paste_state.merging()
            || !paste::is_external_target(window, event.target)
        {
            return;
        }
        // 槽位键是一次新的复制。进行中的投递由上面的 pending 守卫留着；
        // 两条之间的空档要明确取消队列，不能静默丢掉剩余条目。
        if self.paste_state.sequence_remaining().is_some() {
            self.cancel_sequence(cx);
        }
        let request_id = self
            .paste_state
            .begin_quick(event.target, event.slot, event.favorite);
        if !self.send(
            Command::ResolveQuickPaste {
                request_id,
                slot: event.slot,
                favorite: event.favorite,
                group_id: self.history.group_id(),
            },
            cx,
        ) {
            self.paste_state.cancel_quick();
        }
    }
}

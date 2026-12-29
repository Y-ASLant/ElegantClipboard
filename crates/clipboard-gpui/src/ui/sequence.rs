use super::*;

impl ClipboardView {
    pub(super) fn start_sequence_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.global_shortcuts_active()
            || self.shortcut_change_pending()
            || self.batch_pending
            || self.paste_state.pending()
            || self.paste_state.quick_pending()
            || self.paste_state.sequence_remaining().is_some()
        {
            return;
        }
        if self.shortcuts.sequence.trim().is_empty() {
            self.set_feedback_message(
                tr(
                    self.language,
                    "序列粘贴推进键已停用，请在设置 → 快捷键中启用",
                    "The sequence-paste advance key is disabled; enable it in Settings → Shortcuts",
                )
                .into(),
            );
            self.is_error = true;
            cx.notify();
            return;
        }
        let Some(target) = self
            .paste_state
            .target()
            .filter(|target| self._tray.is_some() && paste::is_external_target(window, *target))
        else {
            self.paste_state.set_target(None);
            self.set_feedback_message(tr(self.language,
                "请从目标应用按全局快捷键唤出，再使用序列粘贴",
                "Open the clipboard with the global shortcut from the target app before sequence pasting").into());
            self.is_error = true;
            cx.notify();
            return;
        };
        // Selection is reconciled after each snapshot; a reload can still leave the list empty.
        if self.history.items.is_empty() || self.selected_ids.len() < 2 {
            return;
        }
        let ids = self.selected_ids.iter().copied().collect();
        self.close_hover_preview("sequence_started", cx);
        let mode = self.default_paste_mode();
        if !self.paste_state.start_sequence(ids, target, mode) {
            return;
        }
        if self.confirmation == Some(HistoryConfirmation::Selection) {
            self.close_history_confirmation(window, cx);
        }
        if !self.advance_sequence(window, cx) {
            self.interrupt_paste_except(None);
        }
    }

    pub(super) fn advance_sequence(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.paste_state.pending() || self.paste_state.quick_pending() || self.batch_pending {
            return false;
        }
        let Some(target) = self.paste_state.sequence_target() else {
            return false;
        };
        if !paste::is_external_target(window, target) {
            return false;
        }
        let Some(command) = self
            .paste_state
            .advance_sequence(self.paste_wait_for_sequence())
        else {
            return false;
        };
        // 发送前记录请求归属，首条复制不会把自己的序列当作用户打断。
        if !self.send(command, cx) {
            self.interrupt_paste_except(None);
            return false;
        }
        cx.notify();
        true
    }

    pub(super) fn paste_delivered(&mut self, request_id: u64, cx: &App) {
        let finished = self.paste_state.complete_delivery(request_id);
        self.is_error = false;
        if let Some(total) = finished {
            self.reset_selection();
            Notice::Paste.show_desktop_notice(
                if self.language == LanguagePreference::English {
                    format!("Sequence paste finished: {total} items")
                } else {
                    format!("序列粘贴完成，共 {total} 条")
                },
                cx,
            );
        } else if let Some(remaining) = self.paste_state.sequence_remaining() {
            let message = if self.language == LanguagePreference::English {
                format!(
                    "Sequence paste: {remaining} left (advance with {})",
                    self.shortcuts.sequence
                )
            } else {
                format!(
                    "序列粘贴中：剩余 {remaining} 条（推进键 {}）",
                    self.shortcuts.sequence
                )
            };
            Notice::Paste.show_desktop_notice(message, cx);
        } else {
            Notice::Paste.show_desktop_notice(
                tr(self.language, "已发送粘贴快捷键", "Paste shortcut sent"),
                cx,
            );
        }
    }

    pub(super) fn cancel_sequence(&mut self, cx: &mut Context<Self>) {
        if self.paste_state.sequence_remaining().is_some() {
            self.interrupt_paste_except(None);
            Notice::Paste.show_desktop_notice(
                tr(self.language, "序列粘贴已取消", "Sequence paste cancelled"),
                cx,
            );
            self.is_error = false;
            cx.notify();
        }
    }

    pub(super) fn handle_sequence_advance(
        &mut self,
        target: (isize, u32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shortcut_change_pending()
            || self.paste_state.sequence_remaining().is_none()
            || self.paste_state.pending()
        {
            return;
        }
        if !self.paste_state.sequence_keeps_target(Some(target))
            || !paste::is_external_target(window, target)
        {
            self.cancel_sequence(cx);
            return;
        }
        if !self.advance_sequence(window, cx) {
            self.cancel_sequence(cx);
        }
    }
}

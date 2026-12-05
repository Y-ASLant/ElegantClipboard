use super::shortcut_registration::ShortcutChangeKind;
use super::*;

pub(super) struct PasteHotkeyChannels {
    pub(super) paste_sender: async_channel::Sender<PasteHotkeyEvent>,
    pub(super) paste_receiver: async_channel::Receiver<PasteHotkeyEvent>,
    pub(super) sequence_sender: async_channel::Sender<SequenceAdvanceEvent>,
    pub(super) sequence_receiver: async_channel::Receiver<SequenceAdvanceEvent>,
    pub(super) result: Result<Option<(PasteHotkeys, Vec<PasteRegistrationWarning>)>, anyhow::Error>,
}

impl ClipboardView {
    pub(super) fn refresh_paste_hotkey_registration(&mut self) {
        if !self.monitoring {
            self.paste_hotkeys = None;
            return;
        }
        self.paste_hotkeys = None;
        match PasteHotkeys::start(
            self.paste_hotkey_sender.clone(),
            self.sequence_hotkey_sender.clone(),
            &self.paste_shortcuts,
            &self.sequence_hotkey,
            self.quick_paste_enabled,
            self.paste_slots_allow_repeat(),
            &self.hotkey_choice,
        ) {
            Ok((hotkeys, warnings)) => {
                self.paste_hotkeys = Some(hotkeys);
                self.quick_paste_registration_warning =
                    paste_registration_summary(self.language, &warnings);
            }
            Err(error) => {
                self.quick_paste_registration_warning = Some(error.to_string());
                self.is_error = true;
            }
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

    pub(super) fn register_paste_hotkeys(
        monitoring: bool,
        slots_enabled: bool,
        allow_slot_repeat: bool,
        shortcuts: &PasteShortcutConfig,
        sequence_hotkey: &str,
        main_hotkey: &HotkeyPreference,
    ) -> PasteHotkeyChannels {
        let (paste_sender, paste_receiver) = async_channel::bounded(16);
        let (sequence_sender, sequence_receiver) = async_channel::bounded(4);
        let result = if monitoring {
            PasteHotkeys::start(
                paste_sender.clone(),
                sequence_sender.clone(),
                shortcuts,
                sequence_hotkey,
                slots_enabled,
                allow_slot_repeat,
                main_hotkey,
            )
            .map(Some)
        } else {
            Ok(None)
        };
        PasteHotkeyChannels {
            paste_sender,
            paste_receiver,
            sequence_sender,
            sequence_receiver,
            result,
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
        &self.hotkey_choice
    }

    pub(super) fn select_hotkey(&mut self, choice: HotkeyPreference, cx: &mut Context<Self>) {
        if self.replaces_win_v() {
            return;
        }
        if choice != self.hotkey_choice || self.hotkey.is_none() {
            self.onboarding_hotkey_used = false;
        }
        let mut next = self.shortcut_config();
        next.main = choice;
        self.begin_shortcut_change(ShortcutChangeKind::Main, next, cx);
    }

    pub(super) fn select_sequence_hotkey(&mut self, shortcut: String, cx: &mut Context<Self>) {
        match normalize_paste_shortcut(&shortcut) {
            Ok(shortcut) => {
                let mut next = self.shortcut_config();
                next.sequence = shortcut;
                self.begin_shortcut_change(ShortcutChangeKind::Sequence, next, cx);
            }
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
                self.save_pending(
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
        let mut next = self.shortcut_config();
        next.quick = enabled;
        self.begin_shortcut_change(ShortcutChangeKind::Quick, next, cx);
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
            let mut next = self.paste_shortcuts.clone();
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

    pub(super) fn save_paste_shortcuts(
        &mut self,
        slots: PasteShortcutConfig,
        cx: &mut Context<Self>,
    ) {
        if self.shortcut_change_pending() {
            return;
        }
        self.paste_shortcut_status = None;
        let mut next = self.shortcut_config();
        next.slots = slots;
        self.begin_shortcut_change(ShortcutChangeKind::Slots, next, cx);
    }

    pub(super) fn disable_paste_shortcut_group(&mut self, favorite: bool, cx: &mut Context<Self>) {
        let mut next = self.paste_shortcuts.clone();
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
            || !self.quick_paste_enabled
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

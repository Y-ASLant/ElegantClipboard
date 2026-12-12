use super::*;

#[cfg_attr(test, derive(Clone, Debug, PartialEq, Eq))]
pub(super) struct ShortcutConfig {
    pub(super) main: HotkeyPreference,
    pub(super) slots: PasteShortcutConfig,
    pub(super) sequence: String,
    pub(super) quick: bool,
}

impl ShortcutConfig {
    fn validate(&self) -> anyhow::Result<()> {
        validate_paste_shortcuts(&self.slots, &self.main)?;
        clipboard_platform::hotkey::validate_sequence_shortcut(
            &self.slots,
            &self.sequence,
            &self.main,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ShortcutChangeKind {
    Main,
    Slots,
    Sequence,
    Quick,
}

pub(super) enum ShortcutEdit {
    Main(HotkeyPreference),
    Slots(Box<PasteShortcutConfig>),
    Sequence(String),
    Quick(bool),
}

impl ShortcutEdit {
    fn kind(&self) -> ShortcutChangeKind {
        match self {
            Self::Main(_) => ShortcutChangeKind::Main,
            Self::Slots(_) => ShortcutChangeKind::Slots,
            Self::Sequence(_) => ShortcutChangeKind::Sequence,
            Self::Quick(_) => ShortcutChangeKind::Quick,
        }
    }

    // 交换后 edit 持有旧值；校验、注册或持久化失败时，只需换回这一项。
    fn swap_with(&mut self, config: &mut ShortcutConfig) -> bool {
        fn swap<T: PartialEq>(value: &mut T, other: &mut T) -> bool {
            if value == other {
                return false;
            }
            std::mem::swap(value, other);
            true
        }
        match self {
            Self::Main(key) => swap(key, &mut config.main),
            Self::Slots(slots) => swap(slots.as_mut(), &mut config.slots),
            Self::Sequence(key) => swap(key, &mut config.sequence),
            Self::Quick(enabled) => swap(enabled, &mut config.quick),
        }
    }
}

pub(super) struct ShortcutChange {
    previous: ShortcutEdit,
    warning: Option<String>,
}

impl ClipboardView {
    pub(super) fn shortcut_change_pending(&self) -> bool {
        #[cfg(windows)]
        if self.win_v_change.is_some() {
            return true;
        }
        self.global_shortcuts.pending || self.shortcut_change.is_some()
    }

    pub(super) fn main_hotkey_pending(&self) -> bool {
        self.shortcut_change
            .as_ref()
            .is_some_and(|change| matches!(change.previous, ShortcutEdit::Main(_)))
    }

    pub(super) fn refresh_main_hotkey(&mut self) -> anyhow::Result<()> {
        self.hotkey = None;
        let choice = self.active_hotkey_choice();
        if self.global_shortcuts_active() && *choice != HotkeyPreference::Disabled {
            self.hotkey = Some(Hotkey::start(choice, self.hotkey_sender.clone())?);
        }
        Ok(())
    }

    fn register_paste_hotkeys(
        &mut self,
        previous: Option<&ShortcutEdit>,
    ) -> anyhow::Result<Option<String>> {
        self.paste_hotkeys = None;
        if !self.monitoring || !self.global_shortcuts_active() {
            return Ok(None);
        }
        let config = &self.shortcuts;
        if !config.quick && config.sequence.is_empty() {
            return Ok(None);
        }
        let (hotkeys, warnings) = PasteHotkeys::start(
            self.paste_hotkey_sender.clone(),
            self.sequence_hotkey_sender.clone(),
            &config.slots,
            &config.sequence,
            config.quick,
            self.paste_slots_allow_repeat(),
            &config.main,
        )?;
        // 编辑时拒绝保存失败的推进键或改动的槽位；启动和回滚时保留其余可用注册。
        if let Some(previous) = previous {
            let failures: Vec<_> = warnings
                .iter()
                .filter(|warning| {
                    warning.slot == 0
                        || matches!(previous, ShortcutEdit::Slots(slots)
                            if config.slots.slot(warning.favorite, warning.slot)
                                != slots.slot(warning.favorite, warning.slot))
                })
                .map(|warning| warning.message.as_str())
                .collect();
            if !failures.is_empty() {
                anyhow::bail!(failures.join("; "));
            }
        }
        self.paste_hotkeys = Some(hotkeys);
        Ok(paste_registration_summary(self.language, &warnings))
    }

    pub(super) fn refresh_paste_hotkey_registration(&mut self) -> Option<String> {
        self.register_paste_hotkeys(None)
            .unwrap_or_else(|error| Some(error.to_string()))
    }

    fn restore_shortcut(&mut self, mut previous: ShortcutEdit) {
        previous.swap_with(&mut self.shortcuts);
        let warning = if matches!(previous, ShortcutEdit::Main(_)) {
            self.refresh_main_hotkey()
                .err()
                .map(|error| error.to_string())
        } else {
            self.refresh_paste_hotkey_registration()
        };
        if let Some(warning) = warning {
            self.message.push_str("; ");
            self.message.push_str(&warning);
        }
    }

    fn shortcut_error(&mut self, kind: ShortcutChangeKind) {
        self.is_error = true;
        if kind == ShortcutChangeKind::Slots {
            self.paste_shortcut_status = Some((self.message.clone(), true));
        }
    }

    pub(super) fn begin_shortcut_change(&mut self, mut edit: ShortcutEdit, cx: &mut Context<Self>) {
        if self.shortcut_change_pending() {
            return;
        }
        let kind = edit.kind();
        let retry_main = kind == ShortcutChangeKind::Main
            && self.global_shortcuts_active()
            && self.shortcuts.main != HotkeyPreference::Disabled
            && self.hotkey.is_none();
        if !edit.swap_with(&mut self.shortcuts) && !retry_main {
            return;
        }
        if let Err(error) = self.shortcuts.validate() {
            edit.swap_with(&mut self.shortcuts);
            self.set_feedback_message(error.to_string());
            self.shortcut_error(kind);
            cx.notify();
            return;
        }
        let registration = if kind == ShortcutChangeKind::Main {
            self.onboarding_hotkey_used = false;
            self.refresh_main_hotkey().map(|()| None)
        } else {
            if kind == ShortcutChangeKind::Sequence {
                self.cancel_sequence(cx);
            }
            self.register_paste_hotkeys(Some(&edit))
        };
        let warning = match registration {
            Ok(warning) => warning,
            Err(error) => {
                self.set_feedback_message(error.to_string());
                self.restore_shortcut(edit);
                self.shortcut_error(kind);
                cx.notify();
                return;
            }
        };
        let command = match kind {
            ShortcutChangeKind::Main => Command::SetHotkey(self.shortcuts.main.clone()),
            ShortcutChangeKind::Slots => {
                Command::SetPasteShortcuts(Box::new(self.shortcuts.slots.clone()))
            }
            ShortcutChangeKind::Sequence => {
                Command::SetSequenceHotkey(self.shortcuts.sequence.clone())
            }
            ShortcutChangeKind::Quick => Command::SetQuickPasteEnabled(self.shortcuts.quick),
        };
        if self.send(command, cx) {
            self.shortcut_change = Some(ShortcutChange {
                previous: edit,
                warning,
            });
        } else {
            self.restore_shortcut(edit);
            self.shortcut_error(kind);
        }
        cx.notify();
    }

    pub(super) fn finish_shortcut_change(
        &mut self,
        kind: ShortcutChangeKind,
        error: Option<String>,
    ) -> bool {
        let Some(change) = self
            .shortcut_change
            .take_if(|change| change.previous.kind() == kind)
        else {
            return false;
        };
        if let Some(error) = error {
            let failure = match kind {
                ShortcutChangeKind::Main => {
                    tr(self.language, "快捷键保存失败", "Failed to save shortcut")
                }
                ShortcutChangeKind::Sequence => tr(
                    self.language,
                    "保存序列粘贴推进键失败",
                    "Failed to save sequence paste advance key",
                ),
                ShortcutChangeKind::Quick => tr(
                    self.language,
                    "保存快速粘贴快捷键设置失败",
                    "Failed to save quick paste shortcuts setting",
                ),
                ShortcutChangeKind::Slots => tr(
                    self.language,
                    "保存快速粘贴槽位快捷键失败",
                    "Failed to save quick paste slot shortcut",
                ),
            };
            self.set_feedback_message(format!("{failure}: {error}"));
            self.restore_shortcut(change.previous);
            self.shortcut_error(kind);
        } else if let Some(warning) = change.warning {
            self.is_error = true;
            self.set_feedback_message(warning);
        } else {
            self.is_error = false;
            if kind == ShortcutChangeKind::Slots {
                self.paste_shortcut_status = None;
            } else if kind == ShortcutChangeKind::Main
                && self.shortcuts.main == HotkeyPreference::Disabled
            {
                self.set_feedback_message(
                    tr(
                        self.language,
                        "唤出快捷键已关闭，可从托盘唤出窗口",
                        "The open shortcut is disabled; open the window from the tray.",
                    )
                    .into(),
                );
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> ShortcutConfig {
        ShortcutConfig {
            main: HotkeyPreference::default(),
            slots: PasteShortcutConfig::default(),
            sequence: "Ctrl+Shift+G".into(),
            quick: false,
        }
    }

    #[::core::prelude::v1::test]
    fn quick_toggle_preserves_bindings_and_ignores_repeated_values() {
        let mut current = config();
        current.slots.set_slot(true, 3, "Alt+3".into()).unwrap();
        let original = current.clone();
        assert!(ShortcutEdit::Quick(true).swap_with(&mut current));
        assert!(current.quick);
        assert!(!ShortcutEdit::Quick(true).swap_with(&mut current));
        assert!(ShortcutEdit::Quick(false).swap_with(&mut current));
        assert_eq!(current, original);
    }

    #[::core::prelude::v1::test]
    fn failed_edits_restore_the_affected_binding_without_reverting_other_settings() {
        let mut original = config();
        original.slots.set_slot(false, 1, "Alt+1".into()).unwrap();
        let mut slots = original.slots.clone();
        slots.set_slot(false, 1, "Alt+9".into()).unwrap();
        for mut edit in [
            ShortcutEdit::Main(HotkeyPreference::Disabled),
            ShortcutEdit::Slots(Box::new(slots)),
            ShortcutEdit::Sequence("Ctrl+Alt+F8".into()),
        ] {
            let mut current = original.clone();
            assert!(edit.swap_with(&mut current));
            assert_ne!(current, original);
            current.quick = true;
            edit.swap_with(&mut current);
            assert_eq!(
                current,
                ShortcutConfig {
                    quick: true,
                    ..original.clone()
                }
            );
        }
    }

    #[::core::prelude::v1::test]
    fn every_direction_rejects_three_way_conflicts_even_when_quick_paste_is_disabled() {
        let mut next = config();
        next.main = HotkeyPreference::Shortcut(next.sequence.clone());
        assert!(next.validate().is_err());
        next = config();
        next.slots
            .set_slot(false, 1, next.sequence.clone())
            .unwrap();
        assert!(next.validate().is_err());
        next = config();
        next.slots.set_slot(false, 1, "Alt+1".into()).unwrap();
        next.sequence = next.slots.slot(false, 1).unwrap().into();
        assert!(next.validate().is_err());
        next = config();
        next.sequence = match next.main.clone() {
            HotkeyPreference::Shortcut(value) => value,
            HotkeyPreference::Disabled => unreachable!(),
        };
        assert!(next.validate().is_err());
        next.sequence.clear();
        assert!(next.validate().is_ok());
    }
}

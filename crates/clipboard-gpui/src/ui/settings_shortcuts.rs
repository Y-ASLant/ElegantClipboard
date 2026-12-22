mod slots;
mod table;

use super::settings_common::owner_state;
use super::*;
use gpui_kit::component::{
    input::{InputGroup, InputGroupAddon, InputGroupAddonAlignment, InputGroupButton},
    setting::SettingItem,
};
pub(super) use table::ShortcutTables;
use table::{GENERAL, render_table};

impl ShortcutTarget {
    fn label(self, language: LanguagePreference) -> SharedString {
        match self {
            Self::Main => tr(language, "唤出历史记录", "Open history").into(),
            Self::Sequence => tr(language, "序列粘贴推进", "Advance sequence").into(),
            Self::BatchMode => tr(language, "多选", "Multi-select").into(),
            Self::Paste(favorite, slot) => {
                let name = if favorite {
                    tr(language, "收藏", "Favorite")
                } else {
                    tr(language, "普通", "Recent")
                };
                format!("{name} {slot}").into()
            }
            Self::Translation => unreachable!("translation uses a draft"),
        }
    }

    fn binding(self, owner: &ClipboardView) -> &str {
        match self {
            Self::Main => match owner.active_hotkey_choice() {
                HotkeyPreference::Shortcut(value) => value,
                HotkeyPreference::Disabled => "",
            },
            Self::Paste(favorite, slot) => owner
                .shortcuts
                .slots
                .slot(favorite, slot)
                .unwrap_or_default(),
            Self::Sequence => &owner.shortcuts.sequence,
            Self::BatchMode => &owner.batch_hotkey.value,
            Self::Translation => unreachable!("translation uses a draft"),
        }
    }

    fn unset(self, language: LanguagePreference) -> &'static str {
        if matches!(self, Self::Paste(..)) {
            tr(language, "未设置", "Not set")
        } else {
            tr(language, "已停用", "Disabled")
        }
    }

    fn locked(self, owner: &ClipboardView) -> bool {
        match self {
            Self::Main => {
                owner.shortcut_change_pending()
                    || owner.replaces_win_v()
                    || crate::capabilities::global_shortcut_unavailable_reason(owner.language)
                        .is_some()
            }
            Self::Sequence => {
                owner.shortcut_change_pending()
                    || crate::capabilities::paste_unavailable_reason(owner.language).is_some()
            }
            Self::BatchMode => owner.batch_hotkey.pending,
            // Paste capability is checked once for the entire slot group.
            Self::Paste(..) => owner.shortcut_change_pending(),
            Self::Translation => unreachable!("translation uses a draft"),
        }
    }
}

impl SettingsWindowView {
    pub(super) fn begin_shortcut_edit(
        &mut self,
        target: ShortcutTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let state = owner.read(cx);
        let shortcut = if target == ShortcutTarget::Translation {
            self.translation.selection_shortcut.clone()
        } else {
            target.binding(state).to_owned()
        };
        let shortcut_input = self.shortcut_input.get_or_insert_with(|| {
            cx.new(|cx| {
                InputState::new(window, cx).placeholder(if cfg!(target_os = "macos") {
                    "Ctrl+Option+1"
                } else {
                    "Ctrl+Alt+1"
                })
            })
        });
        shortcut_input.update(cx, |input, cx| input.set_value(shortcut, window, cx));
        self.shortcut_edit_focus = window.focused(cx);
        self.shortcut_editing = Some(target);
        self.shortcut_tables.reveal_editor.set(true);
        self.shortcut_recording = false;
        self.shortcut_capture_error = None;
        shortcut_input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn save_shortcut_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.shortcut_editing else {
            return;
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let state = owner.read(cx);
        if target == ShortcutTarget::Translation
            || state.shortcut_change_pending()
            || target.locked(state)
            || (matches!(target, ShortcutTarget::Paste(..))
                && crate::capabilities::paste_unavailable_reason(self.language).is_some())
        {
            return;
        }
        let Some(shortcut_input) = &self.shortcut_input else {
            return;
        };
        let shortcut = shortcut_input.read(cx).value().to_string();
        let accepted = match target {
            ShortcutTarget::Main => {
                let normalized = clipboard_platform::hotkey::normalize_main_shortcut(&shortcut);
                match normalized {
                    Ok(value) => owner.update(cx, |owner, cx| {
                        owner.select_hotkey(HotkeyPreference::Shortcut(value), cx);
                        owner.main_hotkey_pending()
                    }),
                    Err(error) => {
                        self.shortcut_capture_error = Some(error.to_string());
                        cx.notify();
                        false
                    }
                }
            }
            ShortcutTarget::Paste(favorite, slot) => owner.update(cx, |owner, cx| {
                owner.save_paste_shortcut(favorite, slot, &shortcut, cx);
                owner.shortcut_change.is_some()
            }),
            ShortcutTarget::Sequence => owner.update(cx, |owner, cx| {
                owner.select_sequence_hotkey(shortcut, cx);
                owner.shortcut_change.is_some()
            }),
            ShortcutTarget::BatchMode => owner.update(cx, |owner, cx| {
                owner.select_batch_hotkey(shortcut, cx);
                owner.batch_hotkey.pending
            }),
            ShortcutTarget::Translation => false,
        };
        if accepted {
            self.finish_shortcut_edit(window, cx);
        } else if matches!(target, ShortcutTarget::Paste(..)) {
            self.shortcut_capture_error = owner
                .read(cx)
                .paste_shortcut_status
                .as_ref()
                .map(|(message, _)| message.clone());
            cx.notify();
        }
    }

    fn finish_shortcut_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.shortcut_edit_focus.take();
        self.cancel_shortcut_edit(cx);
        if let Some(focus) = focus {
            focus.focus(window, cx);
        }
    }

    pub(super) fn cancel_shortcut_edit(&mut self, cx: &mut Context<Self>) {
        self.shortcut_edit_focus = None;
        self.shortcut_editing = None;
        self.shortcut_tables.reveal_editor.set(false);
        self.shortcut_recording = false;
        self.shortcut_capture_error = None;
        cx.notify();
    }

    pub(super) fn start_shortcut_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcut_editing == Some(ShortcutTarget::Translation) {
            self.shortcut_edit_focus = window.focused(cx);
        } else {
            self.shortcut_tables.reveal_editor.set(true);
        }
        self.shortcut_recording = true;
        self.shortcut_capture_error = None;
        self.shortcut_capture_focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn capture_shortcut_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if !self.shortcut_recording || event.is_held {
            return;
        }
        if event.keystroke.key.eq_ignore_ascii_case("escape")
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !event.keystroke.modifiers.shift
            && !event.keystroke.modifiers.platform
        {
            if self.shortcut_editing == Some(ShortcutTarget::Translation) {
                self.finish_shortcut_edit(window, cx);
                return;
            }
            self.shortcut_recording = false;
            self.shortcut_capture_error = None;
            if let Some(input) = &self.shortcut_input {
                input.update(cx, |input, cx| input.focus(window, cx));
            }
            cx.notify();
            return;
        }
        let shift_down = event.keystroke.modifiers.shift || input::shift_pressed();
        let main = matches!(
            self.shortcut_editing,
            Some(ShortcutTarget::Main | ShortcutTarget::Sequence | ShortcutTarget::Translation)
        );
        match shortcut_from_keystroke(&event.keystroke, shift_down, main) {
            Ok(shortcut) => {
                if self.shortcut_editing == Some(ShortcutTarget::Translation) {
                    self.translation.selection_shortcut = shortcut;
                    self.finish_shortcut_edit(window, cx);
                    return;
                } else if let Some(input) = &self.shortcut_input {
                    input.update(cx, |input, cx| {
                        input.set_value(shortcut, window, cx);
                        input.focus(window, cx);
                    });
                }
                self.shortcut_recording = false;
                self.shortcut_capture_error = None;
            }
            Err(error) => self.shortcut_capture_error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn shortcut_listen_renderer(
        &self,
        id: &'static str,
        language: LanguagePreference,
        cx: &Context<Self>,
    ) -> impl Fn(&App) -> Stateful<Div> + use<> {
        let focus = self.shortcut_capture_focus.clone();
        let settings = cx.weak_entity();
        move |cx| {
            let settings = settings.clone();
            div()
                .id(id)
                .track_focus(&focus)
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().primary)
                .p_2()
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(tr(language, "请按组合键；按", "Press a shortcut; press"))
                        .children(shortcut_kbd("Esc"))
                        .child(tr(language, "取消录制", "to cancel recording")),
                )
                .on_key_down(move |event, window, cx| {
                    let _ = settings
                        .update(cx, |this, cx| this.capture_shortcut_key(event, window, cx));
                })
        }
    }

    fn shortcut_editor(
        &self,
        target: ShortcutTarget,
        pending: bool,
        cx: &Context<Self>,
    ) -> impl Fn(&mut Window, &mut App) -> Div + use<> {
        let language = self.language;
        let label = target.label(language);
        let reveal = self.shortcut_tables.reveal_editor.clone();
        let input = self.shortcut_input.clone();
        let recording = self.shortcut_recording;
        let error = self
            .shortcut_capture_error
            .as_deref()
            .map(SharedString::from);
        let listen = self.shortcut_listen_renderer("shortcut-recorder", language, cx);
        let settings = cx.weak_entity();
        move |window, cx| {
            let reveal = reveal.clone();
            let mut editor = v_flex()
                .relative()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(div().text_sm().font_medium().child(label.clone()));
            if let Some(input) = &input {
                let input = settings_common::draft_state(input, pending, window, cx);
                let action = |id: &'static str| {
                    InputGroupButton::new(id).h(px(visual::CONTROL_HEIGHT_COMPACT))
                };
                let record = settings.clone();
                let save = settings.clone();
                let cancel = settings.clone();
                editor = editor.child(
                    settings_common::form_control(
                        InputGroup::new("shortcut-input"),
                        gpui_kit::component::Size::Medium,
                    )
                    .w_full()
                    .invalid(error.is_some())
                    .input(
                        Styled::h_full(Input::new(&input))
                            .aria_label(tr(language, "快捷键组合", "Shortcut combination"))
                            .disabled(pending),
                    )
                    .addon(
                        InputGroupAddon::new("shortcut-actions")
                            .py_0()
                            .align(InputGroupAddonAlignment::InlineEnd)
                            .child(
                                action("record")
                                    .outline()
                                    .label(tr(language, "录制", "Record"))
                                    .disabled(pending || recording)
                                    .on_click(move |_, window, cx| {
                                        let _ = record.update(cx, |this, cx| {
                                            this.start_shortcut_recording(window, cx)
                                        });
                                    }),
                            )
                            .child(
                                action("save")
                                    .outline()
                                    .label(tr(language, "保存", "Save"))
                                    .disabled(pending || recording)
                                    .on_click(move |_, window, cx| {
                                        let _ = save.update(cx, |this, cx| {
                                            this.save_shortcut_edit(window, cx)
                                        });
                                    }),
                            )
                            .child(
                                action("cancel")
                                    .label(tr(language, "取消", "Cancel"))
                                    .on_click(move |_, window, cx| {
                                        let _ = cancel.update(cx, |this, cx| {
                                            this.finish_shortcut_edit(window, cx)
                                        });
                                    }),
                            ),
                    ),
                );
            }
            editor
                .when(recording, |editor| editor.child(listen(cx)))
                .when_some(error.clone(), |editor, error| {
                    editor.child(
                        Alert::error("shortcut-capture-error", error)
                            .small()
                            .whitespace_normal(),
                    )
                })
                .on_prepaint(move |bounds, window, _| {
                    if reveal.replace(false) {
                        window.request_autoscroll(bounds);
                    }
                })
        }
    }

    pub(super) fn settings_shortcut_items(&self, cx: &Context<Self>) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = self.language;
        let unavailable = crate::capabilities::global_shortcut_unavailable_reason(language);
        let table = self.shortcut_tables.general.clone();
        let editor = self
            .shortcut_editing
            .filter(|target| GENERAL.contains(target))
            .map(|target| {
                self.shortcut_editor(
                    target,
                    target.locked(state) || state.shortcut_change_pending(),
                    cx,
                )
            });
        let mut items = vec![
            self.setting(
                ("全局快捷键监听", "Global shortcuts"),
                self.owner_switch(
                    |owner| owner.global_shortcuts.value,
                    ClipboardView::set_global_shortcuts_enabled,
                ),
            )
            .disabled(!state.can_toggle_global_shortcuts()),
            SettingItem::render(move |options, window, cx| {
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .child(render_table(&table, options.is_disabled(), cx))
                    .when_some(editor.as_ref(), |body, render| {
                        body.child(render(window, cx))
                    })
            })
            .keywords(
                [
                    "唤出快捷键",
                    "唤出历史记录",
                    "Open history shortcut",
                    "序列粘贴推进键",
                    "Sequence paste advance key",
                    "Advance sequence",
                    "多选快捷键",
                    "Multi-select shortcut",
                    "快捷键组合",
                    "Shortcut combination",
                    "录制快捷键",
                    "Record shortcut",
                    "停用",
                    "Disable",
                ]
                .into_iter()
                .map(SharedString::from)
                .chain(
                    GENERAL
                        .into_iter()
                        .map(|target| target.binding(state))
                        .filter(|value| !value.is_empty())
                        .map(SharedString::from),
                ),
            ),
        ];
        #[cfg(windows)]
        items.push(self.win_v_setting(
            state,
            state.shortcut_change_pending() || unavailable.is_some(),
        ));
        #[cfg(any(windows, target_os = "linux"))]
        if cfg!(windows) || state.key_interceptor.is_some() {
            items.push(
                self.setting(
                    ("唤出时接管键盘", "Capture keyboard when shown"),
                    self.owner_switch(
                        |owner| owner.panel_keyboard_capture.value,
                        |owner, enabled, cx| {
                            SettingsController::save_pending(
                                owner,
                                |owner| &mut owner.panel_keyboard_capture,
                                true,
                                enabled,
                                Command::SetPanelKeyboardCapture,
                                cx,
                            )
                        },
                    ),
                )
                .disabled(state.panel_keyboard_capture.pending),
            );
        }
        if let Some(reason) = unavailable {
            items.push(
                SettingItem::render(move |_, _, _| {
                    Alert::warning("global-shortcut-capability", reason)
                        .small()
                        .whitespace_normal()
                })
                .keywords([
                    "全局快捷键",
                    "Global shortcuts",
                    "Wayland",
                    "X11",
                    reason,
                ]),
            );
        }
        items
    }
}

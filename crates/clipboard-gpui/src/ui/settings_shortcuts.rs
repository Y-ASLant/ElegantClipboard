use super::settings_common::owner_state;
use super::settings_fields::SettingLabel;
mod slots;
use super::*;
use gpui_kit::component::{
    input::{InputGroup, InputGroupAddon, InputGroupAddonAlignment, InputGroupButton},
    setting::{SettingField, SettingItem},
};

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
        let shortcut = match target {
            ShortcutTarget::Main => match &state.hotkey_choice {
                HotkeyPreference::Shortcut(value) => value.clone(),
                HotkeyPreference::Disabled => String::new(),
            },
            ShortcutTarget::Paste(favorite, slot) => state
                .paste_shortcuts
                .slot(favorite, slot)
                .unwrap_or_default()
                .to_owned(),
            ShortcutTarget::Sequence => state.sequence_hotkey.clone(),
            ShortcutTarget::BatchMode => state.batch_hotkey.value.clone(),
            ShortcutTarget::Translation => self.translation.selection_shortcut.clone(),
        };
        let shortcut_input = self.shortcut_input.get_or_insert_with(|| {
            cx.new(|cx| InputState::new(window, cx).placeholder("Ctrl+Alt+1"))
        });
        shortcut_input.update(cx, |input, cx| input.set_value(shortcut, window, cx));
        self.shortcut_edit_focus = window.focused(cx);
        self.shortcut_editing = Some(target);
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
        if owner.read(cx).shortcut_change_pending() {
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
                        owner.hotkey_pending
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
                owner.paste_shortcuts_pending.is_some()
            }),
            ShortcutTarget::Sequence => owner.update(cx, |owner, cx| {
                owner.select_sequence_hotkey(shortcut, cx);
                owner.sequence_hotkey_pending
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
        self.shortcut_recording = false;
        self.shortcut_capture_error = None;
        cx.notify();
    }

    pub(super) fn start_shortcut_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcut_editing == Some(ShortcutTarget::Translation) {
            self.shortcut_edit_focus = window.focused(cx);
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

    fn shortcut_editor(&self, pending: bool, cx: &Context<Self>) -> impl Fn(&App) -> Div + use<> {
        let language = self.language;
        let input = self.shortcut_input.clone();
        let recording = self.shortcut_recording;
        let error = self
            .shortcut_capture_error
            .as_deref()
            .map(SharedString::from);
        let listen = self.shortcut_listen_renderer("shortcut-recorder", language, cx);
        let settings = cx.weak_entity();
        move |cx| {
            let mut editor = v_flex().w_full().min_w_0().gap_2();
            if let Some(input) = &input {
                let record = settings.clone();
                let save = settings.clone();
                let cancel = settings.clone();
                editor = editor.child(
                    InputGroup::new("shortcut-input")
                        .w_full()
                        .invalid(error.is_some())
                        .input(
                            Input::new(input)
                                .aria_label(tr(language, "快捷键组合", "Shortcut combination"))
                                .disabled(pending),
                        )
                        .addon(
                            InputGroupAddon::new("shortcut-actions")
                                .align(InputGroupAddonAlignment::InlineEnd)
                                .child(
                                    InputGroupButton::new("record")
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
                                    InputGroupButton::new("save")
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
                                    InputGroupButton::new("cancel")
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
                    editor.child(Alert::error("shortcut-capture-error", error).small())
                })
        }
    }

    /// `compact` drops the button labels to an icon so a slot fits a half-width
    /// tile; the tooltip and accessible name keep the action discoverable.
    fn shortcut_controls(
        &self,
        target: ShortcutTarget,
        binding: SharedString,
        pending: bool,
        compact: bool,
        cx: &Context<Self>,
    ) -> impl Fn(Option<u8>, &App) -> Div + use<> {
        let language = self.language;
        let owner = self.owner.clone();
        let settings = cx.weak_entity();
        let editor =
            (self.shortcut_editing == Some(target)).then(|| self.shortcut_editor(pending, cx));
        let has_binding = !binding.is_empty();
        let kbd = shortcut_kbd(&binding);
        let action = match target {
            ShortcutTarget::Main => "main".to_string(),
            ShortcutTarget::Paste(favorite, slot) => format!("paste-{favorite}-{slot}"),
            ShortcutTarget::Sequence => "sequence".to_string(),
            ShortcutTarget::BatchMode => "batch".to_string(),
            ShortcutTarget::Translation => "translation".to_string(),
        };
        move |slot, cx| {
            let edit = settings.clone();
            let owner = owner.clone();
            let action = action.clone();
            let disable_label = if target == ShortcutTarget::Main {
                tr(language, "关闭", "Disable")
            } else {
                tr(language, "停用", "Disable")
            };
            let binding_element = if let Some(kbd) = &kbd {
                kbd.clone().into_any_element()
            } else if has_binding {
                binding.clone().into_any_element()
            } else {
                match target {
                    ShortcutTarget::Main => tr(language, "关闭", "Disabled"),
                    ShortcutTarget::Paste(..) => tr(language, "未设置", "Not set"),
                    _ => tr(language, "已停用", "Disabled"),
                }
                .into_any_element()
            };
            let edit_button = Button::new(SharedString::from(format!("shortcut-edit-{action}")))
                .outline()
                .small()
                .label(tr(language, "修改", "Edit"))
                .disabled(pending)
                .on_click(move |_, window, cx| {
                    let _ =
                        edit.update(cx, |this, cx| this.begin_shortcut_edit(target, window, cx));
                });
            let disable_button =
                Button::new(SharedString::from(format!("shortcut-disable-{action}")))
                    .ghost()
                    .small()
                    .disabled(pending || !has_binding)
                    .on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |owner, cx| match target {
                            ShortcutTarget::Main => {
                                owner.select_hotkey(HotkeyPreference::Disabled, cx)
                            }
                            ShortcutTarget::Paste(favorite, slot) => {
                                owner.save_paste_shortcut(favorite, slot, "", cx)
                            }
                            ShortcutTarget::Sequence => {
                                owner.select_sequence_hotkey(String::new(), cx)
                            }
                            ShortcutTarget::BatchMode => {
                                owner.select_batch_hotkey(String::new(), cx)
                            }
                            ShortcutTarget::Translation => {
                                unreachable!("translation shortcut is a draft")
                            }
                        });
                    });
            let row = h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_2()
                .when_some(slot, |row, slot| {
                    row.child(
                        div()
                            .w(px(if compact { 20. } else { 28. }))
                            .flex_none()
                            .text_right()
                            .text_color(cx.theme().muted_foreground)
                            .child(slot.to_string()),
                    )
                })
                .child(div().flex_none().min_w_0().child(binding_element))
                .child(div().flex_1())
                .child(if compact {
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .child(edit_button)
                        .child(
                            disable_button
                                .icon(IconName::Ban)
                                .tooltip(disable_label)
                                .accessibility_label(disable_label),
                        )
                        .into_any_element()
                } else {
                    ButtonGroup::new(SharedString::from(format!("shortcut-actions-{action}")))
                        .small()
                        .flex_none()
                        .child(edit_button)
                        .child(disable_button.label(disable_label))
                        .into_any_element()
                });
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(row)
                .when_some(editor.as_ref(), |column, render| column.child(render(cx)))
        }
    }

    pub(super) fn shortcut_setting(
        &self,
        label: SettingLabel,
        target: ShortcutTarget,
        binding: SharedString,
        pending: bool,
        cx: &Context<Self>,
    ) -> SettingItem {
        let render = self.shortcut_controls(target, binding, pending, false, cx);
        self.setting(
            label,
            SettingField::render(move |_, _, cx| render(None, cx)),
        )
        .layout(Axis::Vertical)
    }

    pub(super) fn settings_shortcut_items(&self, cx: &Context<Self>) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = self.language;
        let unavailable = crate::capabilities::global_shortcut_unavailable_reason(language);
        let pending = state.shortcut_change_pending() || unavailable.is_some();
        let binding = state.active_hotkey_choice();
        let mut items = vec![self.shortcut_setting(
            ("唤出快捷键", "Open history shortcut"),
            ShortcutTarget::Main,
            match binding {
                HotkeyPreference::Shortcut(value) => value.as_str().into(),
                HotkeyPreference::Disabled => SharedString::default(),
            },
            pending || state.replaces_win_v(),
            cx,
        )];
        #[cfg(windows)]
        items.push(self.win_v_setting(state, pending));
        #[cfg(any(windows, target_os = "linux"))]
        if cfg!(windows) || state.key_interceptor.is_some() {
            items.push(self.setting(
                ("唤出时接管键盘", "Capture keyboard when shown"),
                self.owner_switch(
                    |owner| owner.panel_keyboard_capture.value,
                    |owner, enabled, cx| owner.save_pending(
                        |owner| &mut owner.panel_keyboard_capture, true, enabled, Command::SetPanelKeyboardCapture, cx,
                    ),
                ),
            ).description(tr(
                language,
                "默认开启：直接打字即可搜索。关闭后，方向键、翻页键和 Esc 仍操作面板，未进入搜索框时文字留给原应用。两种模式都不主动抢焦点。",
                "On by default: type to search immediately. When off, arrows, Page Up/Down, and Esc still control the panel; typing stays in the original app until you focus search. Neither mode takes focus.",
            )).disabled(state.panel_keyboard_capture.pending));
        }
        if let Some(reason) = unavailable {
            items.push(SettingItem::render(move |_, _, _| {
                Alert::warning("global-shortcut-capability", reason).small()
            }));
        }
        items
    }
}

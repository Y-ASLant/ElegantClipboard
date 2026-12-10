use super::settings_common::owner_state;
use super::settings_fields::{choice_field, radio_field};
use super::*;
use gpui_kit::component::setting::SettingItem;

impl SettingsWindowView {
    pub(super) fn settings_quick_paste_items(&self, cx: &Context<Self>) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = self.language;
        let unavailable = crate::capabilities::paste_unavailable_reason(language);
        let pending = state.shortcut_change_pending() || unavailable.is_some();
        let paste_keys = [
            (
                PasteKeyPreference::CtrlV,
                crate::capabilities::paste_key_label(),
            ),
            (PasteKeyPreference::ShiftInsert, "Shift+Insert"),
        ];
        let mut items = vec![
            self.setting(
                ("启用快速粘贴快捷键", "Enable quick paste shortcuts"),
                self.owner_switch(
                    |owner| owner.quick_paste_enabled,
                    ClipboardView::select_quick_paste_enabled,
                ),
            )
            .description(tr(
                language,
                "数字键自动支持数字小键盘。",
                "Digit shortcuts also work on the numeric keypad.",
            ))
            .disabled(pending || !state.monitoring),
            self.setting(
                ("自动粘贴投递节奏", "Automatic paste delivery"),
                choice_field(
                    [
                        (PasteDeliveryMode::Controlled, tr(language, "受控（默认）", "Controlled (default)")),
                        (PasteDeliveryMode::Rapid, tr(language, "连贴（槽位）", "Rapid slots")),
                    ],
                    state.paste_delivery_mode.value,
                    self.update_owner(ClipboardView::select_paste_delivery_mode),
                ),
            )
            .description(tr(
                language,
                "受控：松齐修饰键后再粘贴，兼容面更广。连贴：按住 Alt 连按数字时允许槽位重复触发，并在槽位键松开后粘贴（部分应用可能需改回受控）。",
                "Controlled: wait until modifiers release—best compatibility. Rapid: repeat slot hotkeys while modifiers stay down and paste after the slot key releases (some apps may need Controlled).",
            ))
            .layout(Axis::Vertical)
            .disabled(state.paste_delivery_mode.pending),
            self.shortcut_setting(
                ("序列粘贴推进键", "Sequence paste advance key"),
                ShortcutTarget::Sequence,
                state.sequence_hotkey.as_str().into(),
                pending,
                cx,
            )
            .description(tr(
                language,
                "多选后在目标应用中逐条粘贴。",
                "Paste selected items one by one in the target app.",
            )),
            self.shortcut_setting(
                ("多选快捷键", "Multi-select shortcut"),
                ShortcutTarget::BatchMode,
                state.batch_hotkey.value.as_str().into(),
                state.batch_hotkey.pending,
                cx,
            )
            .description(if cfg!(target_os = "macos") {
                tr(language, "默认 Command+A。", "Default: Command+A.")
            } else {
                tr(language, "默认 Ctrl+A。", "Default: Ctrl+A.")
            }),
            self.setting(
                ("自动粘贴使用按键", "Key sent for automatic paste"),
                radio_field(
                    paste_keys.map(|(key, label)| {
                        (key, label, !crate::capabilities::paste_key_supported(key))
                    }),
                    state.paste_key.value,
                    self.update_owner(|owner, key, cx| {
                        owner.save_pending(
                            |owner| &mut owner.paste_key,
                            crate::capabilities::paste_key_supported(key),
                            key,
                            Command::SetPasteKey,
                            cx,
                        );
                    }),
                ),
            )
            .layout(Axis::Vertical)
            .disabled(state.paste_key.pending),
        ];
        #[cfg(target_os = "macos")]
        items.push(SettingItem::render(move |_, _, _| {
            Alert::info("mac-paste-key", tr(language,
                "macOS 自动粘贴使用 Command+V，不支持 Shift+Insert。请在系统设置中授予辅助功能权限。",
                "macOS uses Command+V; Shift+Insert is unavailable. Grant Accessibility permission in System Settings.",
            )).small()
        }));
        if let Some(reason) = unavailable {
            let message: SharedString = if crate::capabilities::wayland_session() {
                format!("{reason}\n{}", tr(
                    language,
                    "Wayland：支持文件和图片拖出、窗口内排序；不支持文字/富文本拖出。关闭窗口时使用最小化。",
                    "Wayland: file/image export and in-app reordering work; text/rich-text export is unavailable. Hide minimizes the window.",
                )).into()
            } else {
                reason.into()
            };
            items.insert(
                1,
                SettingItem::render(move |_, _, _| {
                    Alert::warning("paste-capability", message.clone())
                        .small()
                        .min_w_0()
                }),
            );
        }
        if let Some((message, is_error)) = &state.paste_shortcut_status {
            let message: SharedString = message.as_str().into();
            let is_error = *is_error;
            items.push(SettingItem::render(move |_, _, _| {
                if is_error {
                    Alert::error("paste-shortcut-status", message.clone()).small()
                } else {
                    Alert::info("paste-shortcut-status", message.clone()).small()
                }
            }));
        }
        items
    }
}

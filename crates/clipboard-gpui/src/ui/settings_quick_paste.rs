use super::settings_common::owner_state;
use super::settings_fields::{add_setting_keywords, choice_field, segment_field};
use super::*;
use gpui_kit::component::setting::SettingItem;

impl SettingsWindowView {
    pub(super) fn settings_plain_text_paste_items(&self, cx: &Context<Self>) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        vec![
            add_setting_keywords(
                self.setting(
                    ("默认粘贴方式", "Default paste mode"),
                    choice_field(
                        [
                            (false, tr(self.language, "保留原格式", "Original format")),
                            (true, tr(self.language, "始终纯文本", "Plain text")),
                        ],
                        state.plain_text_paste.value,
                        self.update_owner(|owner, enabled, cx| {
                            SettingsController::save_pending(
                                owner,
                                |owner| &mut owner.plain_text_paste,
                                true,
                                enabled,
                                Command::SetPlainTextPaste,
                                cx,
                            );
                        }),
                    ),
                ),
                &["保留原格式", "始终纯文本", "Original format", "Plain text"],
            )
            .disabled(state.plain_text_paste.pending),
        ]
    }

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
            add_setting_keywords(
                self.setting(
                    ("快速粘贴快捷键", "Quick paste shortcuts"),
                    self.owner_switch(
                        |owner| owner.shortcuts.quick,
                        ClipboardView::select_quick_paste_enabled,
                    ),
                ),
                &["启用快速粘贴快捷键", "Enable quick paste shortcuts"],
            )
            .disabled(pending || !state.monitoring),
            add_setting_keywords(
                self.setting(
                    ("投递节奏", "Delivery mode"),
                    choice_field(
                        [
                            (
                                PasteDeliveryMode::Controlled,
                                tr(language, "受控", "Controlled"),
                            ),
                            (
                                PasteDeliveryMode::Rapid,
                                tr(language, "槽位连贴", "Rapid slots"),
                            ),
                        ],
                        state.paste_delivery_mode.value,
                        self.update_owner(ClipboardView::select_paste_delivery_mode),
                    ),
                ),
                &[
                    "自动粘贴投递节奏",
                    "Automatic paste delivery",
                    "受控",
                    "Controlled",
                    "槽位连贴",
                    "Rapid slots",
                ],
            )
            .disabled(state.paste_delivery_mode.pending),
            add_setting_keywords(
                self.setting(
                    ("粘贴按键", "Paste key"),
                    segment_field(
                        paste_keys.map(|(key, label)| {
                            (key, label, !crate::capabilities::paste_key_supported(key))
                        }),
                        state.paste_key.value,
                        self.update_owner(|owner, key, cx| {
                            SettingsController::save_pending(
                                owner,
                                |owner| &mut owner.paste_key,
                                crate::capabilities::paste_key_supported(key),
                                key,
                                Command::SetPasteKey,
                                cx,
                            );
                        }),
                    ),
                ),
                &[
                    "自动粘贴使用按键",
                    "Key sent for automatic paste",
                    crate::capabilities::paste_key_label(),
                    "Shift+Insert",
                ],
            )
            .disabled(state.paste_key.pending),
        ];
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
                        .whitespace_normal()
                })
                .keywords([
                    "自动粘贴",
                    "Automatic paste",
                    "快速粘贴",
                    "Quick paste",
                    "辅助功能",
                    "Accessibility",
                    reason,
                ]),
            );
        }
        items
    }
}

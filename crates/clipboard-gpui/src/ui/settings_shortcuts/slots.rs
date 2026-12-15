use super::super::settings_common::form_control;
use super::*;

impl SettingsWindowView {
    pub(in crate::ui) fn settings_paste_slots_item(&self, cx: &Context<Self>) -> SettingItem {
        let Some(state) = owner_state(&self.owner, cx) else {
            return SettingItem::render(|_, _, _| div()).keywords(["粘贴槽位", "Paste slots"]);
        };
        let language = self.language;
        let pending = state.shortcut_change_pending()
            || crate::capabilities::paste_unavailable_reason(language).is_some();
        let table = self.shortcut_tables.slots.clone();
        let favorite = self.shortcut_tables.favorite(cx);
        let slots = &state.shortcuts.slots;
        let group = if favorite {
            &slots.favorites
        } else {
            &slots.recent
        };
        let empty = group.iter().all(String::is_empty);
        let settings = cx.weak_entity();
        let owner = self.owner.clone();
        let editor = self
            .shortcut_editing
            .filter(
                |target| matches!(target, ShortcutTarget::Paste(group, _) if *group == favorite),
            )
            .map(|target| self.shortcut_editor(target, pending, cx));
        let status = state
            .paste_shortcut_status
            .as_ref()
            .filter(|_| editor.is_none() || self.shortcut_capture_error.is_none())
            .map(|(message, error)| (SharedString::from(message.as_str()), *error));
        SettingItem::render(move |options, window, cx| {
            let settings = settings.clone();
            let owner = owner.clone();
            let disabled = pending || options.is_disabled();
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .justify_between()
                        .gap_2()
                        .child(
                            form_control(TabBar::new("settings-paste-slots-tabs"), options.size())
                                .flex_1()
                                .min_w_0()
                                .max_w(px(340.))
                                .selected_index(usize::from(favorite))
                                .on_click(move |index: &usize, _, cx| {
                                    let next = *index == 1;
                                    if next != favorite {
                                        let _ = settings.update(cx, |this, cx| {
                                            // Leave the draft intact for the return trip, but never
                                            // capture a key for an editor on the inactive tab.
                                            if matches!(
                                                this.shortcut_editing,
                                                Some(ShortcutTarget::Paste(..))
                                            ) {
                                                this.shortcut_recording = false;
                                            }
                                            this.shortcut_tables.show_slots(next, cx);
                                            cx.notify();
                                        });
                                    }
                                })
                                .children(
                                    [
                                        tr(language, "普通槽位", "Recent slots"),
                                        tr(language, "收藏槽位", "Favorite slots"),
                                    ]
                                    .map(|label| {
                                        Tab::new()
                                            .h(px(visual::CONTROL_HEIGHT))
                                            .flex_1()
                                            .aria_label(label)
                                            .child(visual::segmented::label(
                                                label,
                                                visual::FILTER_LABEL_SIZE
                                                    .to_pixels(cx.theme().font_size),
                                            ))
                                    }),
                                )
                                .map(visual::segmented::render),
                        )
                        .child(
                            form_control(Button::new("disable-all"), options.size())
                                .ghost()
                                .flex_shrink_0()
                                .label(tr(language, "停用本组", "Disable group"))
                                .disabled(disabled || empty)
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |owner, cx| {
                                        owner.disable_paste_shortcut_group(favorite, cx)
                                    });
                                }),
                        ),
                )
                .child(render_table(&table, disabled, cx))
                .when_some(editor.as_ref(), |body, render| {
                    body.child(render(window, cx))
                })
                .when_some(status.clone(), |body, (message, error)| {
                    let alert = if error {
                        Alert::error("paste-shortcut-status", message)
                    } else {
                        Alert::info("paste-shortcut-status", message)
                    };
                    body.child(alert.small().whitespace_normal())
                })
        })
        .keywords(
            [
                "普通槽位",
                "Recent slots",
                "收藏槽位",
                "Favorite slots",
                "快速粘贴",
                "Quick paste",
                "粘贴槽位",
                "Paste slots",
                "停用本组",
                "Disable group",
                "录制快捷键",
                "Record shortcut",
                "数字小键盘",
                "Numpad",
            ]
            .into_iter()
            .map(SharedString::from)
            .chain((1..=10).flat_map(|slot| {
                [
                    SharedString::from(format!("普通 {slot}")),
                    SharedString::from(format!("Recent {slot}")),
                    SharedString::from(format!("收藏 {slot}")),
                    SharedString::from(format!("Favorite {slot}")),
                ]
            }))
            .chain(
                slots
                    .recent
                    .iter()
                    .chain(&slots.favorites)
                    .filter(|binding| !binding.is_empty())
                    .map(|binding| SharedString::from(binding.as_str())),
            ),
        )
    }
}

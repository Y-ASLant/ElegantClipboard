use super::super::settings_common::owner_state;
use super::super::settings_fields::paired_columns;
use super::super::settings_kit::tile_frame;
use super::super::*;
use gpui_kit::component::setting::SettingItem;

impl SettingsWindowView {
    /// Recent and favorite paste slots behind one tab rail, so the page shows
    /// ten slots at a time instead of twenty stacked rows.
    pub(in crate::ui) fn settings_paste_slots_item(&self, cx: &Context<Self>) -> SettingItem {
        let Some(state) = owner_state(&self.owner, cx) else {
            return SettingItem::render(|_, _, _| div());
        };
        let language = self.language;
        let pending = state.shortcut_change_pending()
            || crate::capabilities::paste_unavailable_reason(language).is_some();
        let owner = self.owner.clone();
        let rows_for = |favorite: bool| {
            (1..=10)
                .map(|slot| {
                    let binding = state
                        .paste_shortcuts
                        .slot(favorite, slot)
                        .unwrap_or_default()
                        .to_owned();
                    let render = self.shortcut_controls(
                        ShortcutTarget::Paste(favorite, slot),
                        binding.into(),
                        pending,
                        true,
                        cx,
                    );
                    move |cx: &App| render(Some(slot), cx)
                })
                .collect::<Vec<_>>()
        };
        let recent = rows_for(false);
        let favorites = rows_for(true);
        let recent_empty = state.paste_shortcuts.recent.iter().all(String::is_empty);
        let favorite_empty = state.paste_shortcuts.favorites.iter().all(String::is_empty);
        SettingItem::render(move |options, window, cx| {
            let tab = window.use_keyed_state(
                SharedString::from("settings-paste-slots-tab"),
                cx,
                |_, _| false,
            );
            let favorite = *tab.read(cx);
            let rows = if favorite { &favorites } else { &recent };
            let disable_owner = owner.clone();
            let disabled = pending
                || options.is_disabled()
                || if favorite {
                    favorite_empty
                } else {
                    recent_empty
                };
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            TabBar::new("settings-paste-slots-tabs")
                                .flex_1()
                                .min_w_0()
                                .segmented()
                                .selected_index(usize::from(favorite))
                                .on_click({
                                    let tab = tab.clone();
                                    move |index: &usize, _, cx| {
                                        let favorite = *index == 1;
                                        tab.update(cx, |state, cx| {
                                            if *state != favorite {
                                                *state = favorite;
                                                cx.notify();
                                            }
                                        });
                                    }
                                })
                                .last_empty_space(div().w_0())
                                .children([
                                    Tab::new().flex_1().label(tr(
                                        language,
                                        "普通槽位",
                                        "Recent slots",
                                    )),
                                    Tab::new().flex_1().label(tr(
                                        language,
                                        "收藏槽位",
                                        "Favorite slots",
                                    )),
                                ]),
                        )
                        .child(
                            Button::new("disable-all")
                                .ghost()
                                .flex_shrink_0()
                                .with_size(options.size())
                                .label(tr(language, "停用本组", "Disable this group"))
                                .disabled(disabled)
                                .on_click(move |_, _, cx| {
                                    let _ = disable_owner.update(cx, |owner, cx| {
                                        owner.disable_paste_shortcut_group(favorite, cx)
                                    });
                                }),
                        ),
                )
                .child(paired_columns(
                    rows.iter().map(|render| tile_frame(cx).child(render(cx))),
                ))
        })
        .keywords(
            [
                "普通槽位",
                "Recent slots",
                "收藏槽位",
                "Favorite slots",
                "快速粘贴",
                "Quick paste",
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
            })),
        )
    }
}

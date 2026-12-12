use super::settings_common::owner_state;
use super::settings_fields::{choice_field, multi_toggle};
use super::*;
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::setting::SettingItem;

impl SettingsWindowView {
    pub(super) fn settings_todo_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let pending = state.todo_preference.pending;
        let preference = state.todo_preference.value;
        let owner = self.owner.clone();
        let fields = [
            (
                ("显示创建时间", "Show created time"),
                (|pref: &TodoPreference| pref.show_created) as fn(&TodoPreference) -> bool,
                (|pref: &mut TodoPreference, value| pref.show_created = value)
                    as fn(&mut TodoPreference, bool),
            ),
            (
                ("显示最后编辑时间", "Show last edited time"),
                |pref| pref.show_edited,
                |pref, value| pref.show_edited = value,
            ),
            (
                ("显示已完成", "Show completed"),
                |pref| pref.show_completed,
                |pref, value| pref.show_completed = value,
            ),
        ];
        let labels = [
            (KitIcon::Calendar, "创建时间", "Created"),
            (KitIcon::Pencil, "编辑时间", "Last edited"),
            (KitIcon::CircleCheck, "已完成", "Completed"),
        ];
        vec![
            self.setting(
                ("显示待办", "Show TODO"),
                self.owner_switch(
                    |owner| owner.todo_preference.value.enabled,
                    |owner, enabled, cx| {
                        owner.save_todo_preference(
                            TodoPreference {
                                enabled,
                                ..owner.todo_preference.value
                            },
                            cx,
                        )
                    },
                ),
            )
            .disabled(pending),
            SettingItem::render(move |options, _, _| {
                let owner = owner.clone();
                multi_toggle(
                    "settings-todo-field",
                    std::array::from_fn::<_, 3, _>(|i| {
                        let (icon, zh, en) = labels[i];
                        (
                            icon,
                            tr(language, zh, en),
                            fields[i].1(&preference),
                            options.is_disabled(),
                        )
                    }),
                    options.size(),
                    move |i, checked, cx| {
                        let _ = owner.update(cx, |owner, cx| {
                            let mut next = owner.todo_preference.value;
                            fields[i].2(&mut next, checked);
                            owner.save_todo_preference(next, cx);
                        });
                    },
                )
            })
            .disabled(pending)
            .keywords(fields.into_iter().flat_map(|((zh, en), ..)| [zh, en])),
        ]
    }

    /// TODO card density row.
    pub(super) fn settings_todo_density_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        vec![
            self.setting(
                ("卡片密度", "Card density"),
                choice_field(
                    [
                        (
                            TodoDensity::FollowDisplay,
                            tr(language, "跟随历史列表", "Match history"),
                        ),
                        (TodoDensity::Compact, tr(language, "紧凑", "Compact")),
                        (TodoDensity::Standard, tr(language, "标准", "Standard")),
                        (TodoDensity::Spacious, tr(language, "宽松", "Spacious")),
                    ],
                    state.todo_preference.value.density,
                    self.update_owner(|owner, density, cx| {
                        owner.save_todo_preference(
                            TodoPreference {
                                density,
                                ..owner.todo_preference.value
                            },
                            cx,
                        );
                    }),
                ),
            )
            .layout(Axis::Vertical)
            .disabled(state.todo_preference.pending),
        ]
    }
}

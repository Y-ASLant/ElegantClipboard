use super::settings_common::owner_state;
use super::settings_fields::choice_field;
use super::settings_kit::{checkbox_tile, settings_grid, switch_tile, tiles_item};
use super::*;
use gpui_kit::component::setting::SettingItem;

impl SettingsWindowView {
    /// TODO entry and card toggles as tiles.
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
        let values = fields.map(|(_, get, _)| get(&preference));
        vec![tiles_item(
            &["待办", "TODO", "显示", "Display"],
            move |options, _, cx| {
                settings_grid(2)
                    .child(switch_tile(
                        "settings-todo-enabled",
                        tr(language, "显示待办", "Show TODO"),
                        Some(SharedString::from(tr(
                            language,
                            "隐藏待办入口不会删除已有待办。",
                            "Hiding the TODO tab does not delete existing TODOs.",
                        ))),
                        preference.enabled,
                        pending || options.is_disabled(),
                        options.size(),
                        {
                            let owner = owner.clone();
                            move |enabled, _, cx| {
                                let enabled = *enabled;
                                let _ = owner.update(cx, |owner, cx| {
                                    owner.save_todo_preference(
                                        TodoPreference {
                                            enabled,
                                            ..owner.todo_preference.value
                                        },
                                        cx,
                                    );
                                });
                            }
                        },
                        cx,
                    ))
                    .children(fields.into_iter().zip(values).enumerate().map(
                        |(index, ((label, _, set), checked))| {
                            let owner = owner.clone();
                            checkbox_tile(
                                SharedString::from(format!("settings-todo-field-{index}")),
                                tr(language, label.0, label.1),
                                None,
                                checked,
                                pending || options.is_disabled(),
                                options.size(),
                                move |checked, _, cx| {
                                    let checked = *checked;
                                    let _ = owner.update(cx, |owner, cx| {
                                        let mut next = owner.todo_preference.value;
                                        set(&mut next, checked);
                                        owner.save_todo_preference(next, cx);
                                    });
                                },
                                cx,
                            )
                        },
                    ))
            },
        )]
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

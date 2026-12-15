mod picker;
mod rows;

use super::settings_common::{form_control, owner_state};
use super::settings_fields::segment_field;
use super::*;
use gpui_kit::assets::IconName as AppIcon;
use gpui_kit::component::{
    Size,
    list::ListState,
    setting::SettingItem,
    table::{DataTable, TableState},
};
use picker::RunningApps;
use rows::AppRows;

type AppTable = Entity<TableState<AppRows>>;

pub(super) struct FilterControls {
    rules: AppTable,
    picker: Entity<ListState<RunningApps>>,
    saved_rules: Vec<String>,
    language: LanguagePreference,
    loading: bool,
    pending: bool,
}

impl FilterControls {
    pub(super) fn new(
        owner: &Entity<ClipboardView>,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> Self {
        let rules = cx.new(|cx| {
            TableState::new(AppRows::new(owner.downgrade()), window, cx)
                .row_selectable(false)
                .col_selectable(false)
                .col_movable(false)
                .col_resizable(false)
        });
        let picker = cx.new(|cx| {
            ListState::new(RunningApps::new(owner.downgrade()), window, cx).searchable(true)
        });
        let state = owner.read(cx);
        Self {
            rules,
            picker,
            saved_rules: state.app_filter.value.rules.clone(),
            language: state.language,
            loading: state.running_apps_pending,
            pending: state.app_filter.pending,
        }
    }

    pub(super) fn sync(&mut self, window: &mut Window, cx: &mut Context<SettingsWindowView>) {
        let Some(owner) = owner_state(&self.rules.read(cx).delegate().owner, cx) else {
            return;
        };
        let changed = self.saved_rules != owner.app_filter.value.rules;
        let refreshed = self.loading && !owner.running_apps_pending;
        let translated = self.language != owner.language;
        if !changed
            && !translated
            && self.loading == owner.running_apps_pending
            && self.pending == owner.app_filter.pending
        {
            return;
        }
        if changed {
            self.saved_rules.clone_from(&owner.app_filter.value.rules);
        }
        self.language = owner.language;
        self.loading = owner.running_apps_pending;
        self.pending = owner.app_filter.pending;
        self.rules.update(cx, |table, cx| {
            if changed {
                table.delegate_mut().selected.clear();
            }
            if translated || changed || refreshed {
                table.refresh(cx);
            }
            cx.notify();
        });
        if window.has_active_dialog(cx) {
            self.picker.update(cx, |list, cx| {
                if refreshed || changed {
                    list.delegate_mut().sync(cx);
                    list.set_selected_index(None, window, cx);
                }
                cx.notify();
            });
            window.refresh();
        }
    }
}

impl SettingsWindowView {
    pub(super) fn add_app_filter_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rule = self.app_filter_input.read(cx).value().trim().to_owned();
        if rule.is_empty() {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let accepted = owner.update(cx, |owner, cx| {
            let Some(next) = owner.app_filter.value.clone().with_rule(&rule) else {
                owner.set_feedback_message(
                    tr(
                        owner.language,
                        "规则无效或已达到上限",
                        "Invalid rule or rule limit reached",
                    )
                    .into(),
                );
                owner.is_error = true;
                cx.notify();
                return false;
            };
            if next == owner.app_filter.value {
                return true;
            }
            // 上一轮还在保存时，pending 本来就是 true，不能当成这次已经收下。
            let idle = !owner.app_filter.pending;
            owner.save_app_filter(next, cx);
            idle && owner.app_filter.pending
        });
        self.app_filter_error = !accepted;
        if accepted {
            self.app_filter_input
                .update(cx, |input, cx| input.set_value(String::new(), window, cx));
        }
        cx.notify();
    }

    pub(super) fn settings_app_filter_items(&self, cx: &mut Context<Self>) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = owner.language;
        if let Some(reason) = crate::capabilities::source_app_unavailable_reason(language) {
            return vec![
                SettingItem::render(move |_, _, _| {
                    Alert::warning("source-app-capability", reason).small()
                })
                .keywords(["应用过滤", "App filter", "来源应用", "Source apps"]),
            ];
        }
        let pending = owner.app_filter.pending;
        let mode = owner.app_filter.value.mode;
        let error = self.app_filter_error;
        let input = self.app_filter_input.clone();
        let settings = cx.weak_entity();
        let rules = self.filter_controls.rules.clone();
        let picker = self.filter_controls.picker.clone();
        vec![
            self.setting(
                ("启用应用过滤", "Enable app filter"),
                self.owner_switch(
                    |owner| owner.app_filter.value.enabled,
                    |owner, enabled, cx| {
                        let mut next = owner.app_filter.value.clone();
                        next.enabled = enabled;
                        owner.save_app_filter(next, cx);
                    },
                ),
            )
            .disabled(pending),
            self.setting(
                ("过滤模式", "Filter mode"),
                segment_field(
                    [
                        (
                            AppFilterMode::Blacklist,
                            tr(language, "黑名单", "Blocklist"),
                            false,
                        ),
                        (
                            AppFilterMode::Whitelist,
                            tr(language, "白名单", "Allowlist"),
                            false,
                        ),
                    ],
                    mode,
                    self.update_owner(|owner, mode, cx| {
                        let mut next = owner.app_filter.value.clone();
                        next.mode = mode;
                        owner.save_app_filter(next, cx);
                    }),
                ),
            )
            .disabled(pending),
            SettingItem::render(move |options, window, cx| {
                let settings = settings.clone();
                let disabled = options.is_disabled();
                let input = settings_common::draft_state(&input, disabled, window, cx);
                let size = options.size();
                let picker = picker.clone();
                let table = rules.clone();
                let measured = rules.clone();
                let rows = table.read(cx).delegate();
                let count = rows.selected.len();
                let len = owner_state(&rows.owner, cx)
                    .map_or(0, |owner| owner.app_filter.value.rules.len());
                let title = tr(language, "过滤规则", "Filter rules");
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(
                                div().flex_1().min_w_0().child(
                                    form_control(Input::new(&input), size)
                                        .aria_label(tr(
                                            language,
                                            "进程名或规则",
                                            "Process name or pattern",
                                        ))
                                        .disabled(disabled)
                                        .w_full(),
                                ),
                            )
                            .child(
                                form_control(Button::new("app-filter-add-rule"), size)
                                    .outline()
                                    .label(tr(language, "添加", "Add"))
                                    .accessibility_label(tr(language, "添加规则", "Add rule"))
                                    .disabled(disabled)
                                    .on_click(move |_, window, cx| {
                                        let _ = settings.update(cx, |view, cx| {
                                            view.add_app_filter_rule(window, cx)
                                        });
                                    }),
                            )
                            .child(
                                form_control(Button::new("app-filter-running-apps"), size)
                                    .ghost()
                                    .icon(AppIcon::SquareTerminal)
                                    .label(tr(language, "运行中应用", "Running apps"))
                                    .disabled(disabled)
                                    .on_click(move |_, window, cx| {
                                        picker::open(&picker, window, cx)
                                    }),
                            ),
                    )
                    .when(error, |row| {
                        row.child(
                            Alert::error(
                                "app-filter-error",
                                tr(
                                    language,
                                    "规则无效、数量已达上限或保存尚未完成",
                                    "Invalid rule, rule limit reached, or save still in progress",
                                ),
                            )
                            .small(),
                        )
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .child(format!("{title} ({len})")),
                            )
                            .child(
                                Button::new("app-filter-remove")
                                    .ghost()
                                    .small()
                                    .icon(AppIcon::Trash)
                                    .label(format!("{} ({count})", tr(language, "移除", "Remove")))
                                    .disabled(disabled || count == 0)
                                    .on_click(move |_, _, cx| remove_selected(&table, cx)),
                            ),
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .min_w_0()
                            .flex_none()
                            .h(Size::Small.table_row_height() * (len.clamp(2, 5) + 1) as f32)
                            .child(
                                DataTable::new(&rules)
                                    .small()
                                    .bordered(false)
                                    .accessibility_label(title),
                            )
                            .on_prepaint(move |bounds, window, cx| {
                                let width = bounds.size.width.floor();
                                if width != measured.read(cx).delegate().width {
                                    window.on_next_frame(move |_, cx| {
                                        measured.update(cx, |table, cx| {
                                            table.delegate_mut().width = width;
                                            table.refresh(cx);
                                            cx.notify();
                                        });
                                    });
                                }
                            }),
                    )
            })
            .keywords([
                "过滤规则",
                "Filter rules",
                "进程名",
                "Process name",
                "通配符",
                "Pattern",
                "添加规则",
                "Add rule",
                "运行中应用",
                "Running apps",
                "移除",
                "Remove",
            ])
            .disabled(pending),
        ]
    }
}

fn remove_selected(table: &AppTable, cx: &mut App) {
    let owner = table.read(cx).delegate().owner.clone();
    let _ = owner.update(cx, |owner, cx| {
        let selected = &table.read(cx).delegate().selected;
        if owner.app_filter.pending || selected.is_empty() {
            return;
        }
        let mut next = owner.app_filter.value.clone();
        next.rules.retain(|rule| !selected.contains(rule));
        owner.save_app_filter(next, cx);
    });
}

fn with_apps(
    current: &AppFilterPreference,
    apps: &[RunningApp],
    selected: &HashSet<String>,
) -> Option<AppFilterPreference> {
    let mut next = current.clone();
    next.rules.extend(
        apps.iter()
            .filter(|app| selected.contains(&app.process))
            .map(|app| app.process.trim().to_owned()),
    );
    // Reject the whole edit if a process disappeared or any rule would be invalid.
    (next.rules.len() == current.rules.len() + selected.len() && next.valid()).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::{AppFilterPreference, HashSet, RunningApp, with_apps};

    #[test]
    fn batch_add_requires_live_apps_and_space_for_every_selection() {
        let apps = ["a.exe", "b.exe"].map(|process| RunningApp {
            process: process.into(),
            name: String::new(),
            icon: None,
        });
        let selected = HashSet::from(["a.exe".to_owned(), "b.exe".to_owned()]);
        let mut filter = AppFilterPreference {
            rules: (0..99).map(|i| format!("app{i}")).collect(),
            ..Default::default()
        };
        assert!(with_apps(&filter, &apps, &selected).is_none());
        filter.rules.pop();
        assert!(with_apps(&filter, &apps[..1], &selected).is_none());
        let saved = with_apps(&filter, &apps, &selected).unwrap();
        assert_eq!(&saved.rules[98..], ["a.exe", "b.exe"]);
    }
}

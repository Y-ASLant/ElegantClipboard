mod rows;

use super::settings_common::owner_state;
use super::settings_fields::segment_field;
use super::*;
use gpui_kit::assets::IconName as AppIcon;
use gpui_kit::component::{
    Size,
    setting::SettingItem,
    sheet::Sheet,
    table::{DataTable, TableState},
};
use rows::{AppRows, Source};

type AppTable = Entity<TableState<AppRows>>;

pub(super) struct AppTables {
    rules: AppTable,
    picker: AppTable,
    saved_rules: Vec<String>,
    language: LanguagePreference,
    loading: bool,
    pending: bool,
}

impl AppTables {
    pub(super) fn new(
        owner: &Entity<ClipboardView>,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> Self {
        let mut table = |source| {
            cx.new(|cx| {
                TableState::new(AppRows::new(owner.downgrade(), source), window, cx)
                    .row_selectable(false)
                    .col_selectable(false)
                    .col_movable(false)
                    .col_resizable(false)
            })
        };
        let rules = table(Source::Rules);
        let picker = table(Source::Running);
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
        for table in [&self.rules, &self.picker] {
            table.update(cx, |state, cx| {
                if changed {
                    state.delegate_mut().clear();
                } else if refreshed {
                    state.delegate_mut().retain_running(cx);
                }
                if translated || changed || refreshed {
                    state.refresh(cx);
                }
                cx.notify();
            });
        }
        // Sheet controls live on Kit's overlay layer, outside the settings view.
        if window.has_active_sheet(cx) {
            window.refresh();
        }
    }
}

impl SettingsWindowView {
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
        let rules = self.app_tables.rules.clone();
        let picker = self.app_tables.picker.clone();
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
            SettingItem::render(move |options, _, cx| {
                let settings = settings.clone();
                let disabled = options.is_disabled();
                let size = options.size();
                let picker = picker.clone();
                let table = rules.clone();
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
                                    Input::new(&input)
                                        .aria_label(tr(
                                            language,
                                            "进程名或规则",
                                            "Process name or pattern",
                                        ))
                                        .with_size(size)
                                        .disabled(disabled)
                                        .w_full(),
                                ),
                            )
                            .child(
                                Button::new("app-filter-add-rule")
                                    .outline()
                                    .with_size(size)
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
                                Button::new("app-filter-running-apps")
                                    .ghost()
                                    .with_size(size)
                                    .icon(AppIcon::SquareTerminal)
                                    .label(tr(language, "运行中应用", "Running apps"))
                                    .disabled(disabled)
                                    .on_click(move |_, window, cx| {
                                        open_picker(&picker, window, cx)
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
                            .w_full()
                            .flex_shrink_0()
                            .h(Size::Small.table_row_height() * (len.clamp(2, 5) + 1) as f32)
                            .child(
                                DataTable::new(&rules)
                                    .small()
                                    .bordered(false)
                                    .accessibility_label(title),
                            ),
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

fn open_picker(table: &AppTable, window: &mut Window, cx: &mut App) {
    table.update(cx, |state, cx| {
        state.delegate_mut().clear();
        state.scroll_to_row(0, cx);
    });
    refresh_apps(table, window, cx);
    let table = table.clone();
    window.open_sheet(cx, move |sheet, _, cx| picker_sheet(sheet, &table, cx));
}

fn refresh_apps(table: &AppTable, window: &mut Window, cx: &mut App) {
    let owner = table.read(cx).delegate().owner.clone();
    let _ = owner.update(cx, |owner, cx| {
        if !owner.app_filter.pending {
            owner.load_running_apps(cx);
            table.update(cx, |state, cx| {
                state.delegate_mut().refresh_failed = !owner.running_apps_pending;
                cx.notify();
            });
        }
    });
    window.refresh();
}

fn picker_sheet(sheet: Sheet, table: &AppTable, cx: &App) -> Sheet {
    let rows = table.read(cx).delegate();
    let Some(owner) = owner_state(&rows.owner, cx) else {
        return sheet;
    };
    let language = owner.language;
    let title = tr(language, "运行中应用", "Running apps");
    let count = rows.selected.len();
    let disabled = owner.app_filter.pending || owner.running_apps_pending;
    let refresh = table.clone();
    let add = table.clone();
    sheet
        .size(px(464.))
        .resizable(false)
        .title(title)
        .child(
            div().flex_1().min_h_0().w_full().overflow_hidden().child(
                DataTable::new(table)
                    .small()
                    .bordered(false)
                    .accessibility_label(title),
            ),
        )
        .when(rows.refresh_failed, |sheet| {
            sheet.child(
                Alert::error(
                    "app-refresh-error",
                    tr(
                        language,
                        "读取失败，请刷新重试",
                        "Could not load apps. Refresh to retry.",
                    ),
                )
                .small(),
            )
        })
        .when(rows.invalid, |sheet| {
            sheet.child(
                Alert::error(
                    "app-picker-error",
                    tr(
                        language,
                        "所选规则无效或已超过数量上限，请减少选择",
                        "Invalid rules or rule limit exceeded. Select fewer apps.",
                    ),
                )
                .small(),
            )
        })
        .footer(
            h_flex()
                .w_full()
                .gap_2()
                .child(
                    Button::new("app-filter-refresh-apps")
                        .ghost()
                        .small()
                        .icon(IconName::RotateCw)
                        .label(tr(language, "刷新", "Refresh"))
                        .loading(owner.running_apps_pending)
                        .disabled(disabled)
                        .on_click(move |_, window, cx| refresh_apps(&refresh, window, cx)),
                )
                .child(div().flex_1())
                .child(
                    Button::new("app-picker-cancel")
                        .ghost()
                        .small()
                        .label(tr(language, "取消", "Cancel"))
                        .on_click(|_, window, cx| window.close_sheet(cx)),
                )
                .child(
                    Button::new("app-picker-add")
                        .primary()
                        .small()
                        .label(format!("{} ({count})", tr(language, "添加", "Add")))
                        .disabled(disabled || count == 0 || rows.invalid || rows.refresh_failed)
                        .on_click(move |_, window, cx| add_selected(&add, window, cx)),
                ),
        )
}

fn add_selected(table: &AppTable, window: &mut Window, cx: &mut App) {
    let owner = table.read(cx).delegate().owner.clone();
    let _ = owner.update(cx, |owner, cx| {
        if owner.app_filter.pending || owner.running_apps_pending {
            return;
        }
        let selected = &table.read(cx).delegate().selected;
        if selected.is_empty() {
            return;
        }
        let Some(next) = with_apps(&owner.app_filter.value, &owner.running_apps, selected) else {
            table.update(cx, |state, _| state.delegate_mut().invalid = true);
            window.refresh();
            return;
        };
        owner.save_app_filter(next, cx);
        if owner.app_filter.pending {
            window.close_sheet(cx);
        }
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

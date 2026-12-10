use super::settings_capture_formats::removable_tag;
use super::settings_common::owner_state;
use super::settings_fields::radio_field;
use super::*;
use gpui_kit::component::{
    collapsible::Collapsible,
    empty::{Empty, EmptyDescription},
    list::{List, ListDelegate, ListItem, ListState},
    setting::{SettingField, SettingItem},
    spinner::Spinner,
};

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
        let tags_owner = self.owner.clone();
        let input = self.app_filter_input.clone();
        let settings = cx.weak_entity();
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
                radio_field(
                    [
                        (AppFilterMode::Blacklist, tr(language, "黑名单", "Blocklist"), false),
                        (AppFilterMode::Whitelist, tr(language, "白名单", "Allowlist"), false),
                    ],
                    mode,
                    self.update_owner(|owner, mode, cx| {
                        let mut next = owner.app_filter.value.clone();
                        next.mode = mode;
                        owner.save_app_filter(next, cx);
                    }),
                ),
            )
            .description(match mode {
                AppFilterMode::Blacklist => tr(
                    language,
                    "匹配规则的应用不记录；来源未知时继续记录",
                    "Matching apps are skipped; unknown sources are recorded",
                ),
                AppFilterMode::Whitelist => tr(
                    language,
                    "只记录匹配规则的应用；规则为空或来源未知时继续记录",
                    "Only matching apps are recorded; empty rules or unknown sources are recorded",
                ),
            })
            .layout(Axis::Vertical)
            .disabled(pending),
            self.setting(
                ("过滤规则", "Filter rules"),
                SettingField::render(move |options, _, cx| {
                    let Some(owner) = owner_state(&tags_owner, cx) else {
                        return div().into_any_element();
                    };
                    let rules = &owner.app_filter.value.rules;
                    if rules.is_empty() {
                        return Empty::new()
                            .p_0()
                            .items_start()
                            .text_left()
                            .child(EmptyDescription::new().child(tr(
                                language,
                                "尚无规则，可输入进程名或 *、? 通配符",
                                "No rules yet. Enter a process name or use * and ? wildcards",
                            )))
                            .into_any_element();
                    }
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .children(rules.iter().map(|rule| {
                            let owner = tags_owner.clone();
                            removable_tag(
                                "app-filter-remove",
                                rule,
                                language,
                                options.is_disabled(),
                                move |rule, cx| {
                                    let _ = owner.update(cx, |owner, cx| {
                                        let next = owner.app_filter.value.clone().without_rule(rule);
                                        owner.save_app_filter(next, cx);
                                    });
                                },
                            )
                        }))
                        .into_any_element()
                }),
            )
            .layout(Axis::Vertical)
            .disabled(pending),
            self.setting(
                ("进程名或规则", "Process name or pattern"),
                SettingField::render(move |options, _, _| {
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            Input::new(&input)
                                .aria_label(tr(language, "进程名或规则", "Process name or pattern"))
                                .with_size(options.size())
                                .disabled(options.is_disabled())
                                .w_full(),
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
                }),
            )
            .layout(Axis::Vertical),
            self.setting_action(("添加规则", "Add rule"), move |options, _, _| {
                let settings = settings.clone();
                Button::new("app-filter-add-rule")
                    .outline()
                    .with_size(options.size())
                    .label(tr(language, "添加", "Add"))
                    .accessibility_label(tr(language, "添加规则", "Add rule"))
                    .disabled(options.is_disabled())
                    .on_click(move |_, window, cx| {
                        let _ =
                            settings.update(cx, |view, cx| view.add_app_filter_rule(window, cx));
                    })
            })
            .disabled(pending),
            self.running_app_picker(cx),
        ]
    }

    fn running_app_picker(&self, cx: &mut Context<Self>) -> SettingItem {
        let language = self.language;
        let open = self.app_picker_open;
        let list = self.running_app_list.clone();
        let settings = cx.weak_entity();
        let owner = self.owner.clone();
        self.setting(
            ("运行中应用", "Running apps"),
            SettingField::render(move |options, _, cx| {
                let settings = settings.clone();
                let refresh_owner = owner.clone();
                let (loading, count) = owner_state(&owner, cx).map_or((false, 0), |owner| {
                    (owner.running_apps_pending, owner.running_apps.len())
                });
                let trigger = Button::new("app-filter-running-apps")
                    .ghost()
                    .with_size(options.size())
                    .icon(if open {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    })
                    .label(if open {
                        tr(language, "收起运行中应用", "Hide running apps")
                    } else {
                        tr(language, "选择运行中应用", "Choose a running app")
                    })
                    .disabled(options.is_disabled())
                    .on_click(move |_, _, cx| {
                        let _ = settings.update(cx, |view, cx| {
                            view.app_picker_open = !view.app_picker_open;
                            if view.app_picker_open {
                                let _ = view.owner.update(cx, ClipboardView::load_running_apps);
                            }
                            cx.notify();
                        });
                    });
                Collapsible::new()
                    .w_full()
                    .gap_2()
                    .open(open)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(trigger)
                            .when(open, |row| {
                                row.child(
                                    Button::new("app-filter-refresh-apps")
                                        .ghost()
                                        .with_size(options.size())
                                        .icon(IconName::RotateCw)
                                        .label(tr(language, "刷新", "Refresh"))
                                        .accessibility_label(tr(
                                            language,
                                            "刷新运行中应用",
                                            "Refresh running apps",
                                        ))
                                        .disabled(loading || options.is_disabled())
                                        .on_click(move |_, _, cx| {
                                            let _ = refresh_owner
                                                .update(cx, ClipboardView::load_running_apps);
                                        }),
                                )
                            }),
                    )
                    .content(if loading {
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Spinner::new().small())
                            .child(tr(language, "正在读取运行中应用", "Loading running apps"))
                            .into_any_element()
                    } else if count == 0 {
                        Empty::new()
                            .p_0()
                            .items_start()
                            .text_left()
                            .child(EmptyDescription::new().child(tr(
                                language,
                                "没有找到可选应用",
                                "No running apps found",
                            )))
                            .into_any_element()
                    } else {
                        List::new(&list)
                            .with_size(options.size())
                            .max_h_48()
                            .into_any_element()
                    })
            }),
        )
        .layout(Axis::Vertical)
    }
}

pub(super) struct RunningAppList {
    owner: WeakEntity<ClipboardView>,
}

impl RunningAppList {
    pub(super) fn new(owner: WeakEntity<ClipboardView>) -> Self {
        Self { owner }
    }
}

impl ListDelegate for RunningAppList {
    type Item = ListItem;

    fn items_count(&self, _: usize, cx: &App) -> usize {
        owner_state(&self.owner, cx).map_or(0, |owner| owner.running_apps.len())
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }

    fn render_item(
        &mut self,
        index: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let state = owner_state(&self.owner, cx)?;
        let app = state.running_apps.get(index.row)?;
        let language = state.language;
        let process: SharedString = app.process.clone().into();
        let disabled = state.app_filter.pending
            || state
                .app_filter
                .value
                .rules
                .iter()
                .any(|rule| rule.eq_ignore_ascii_case(&process));
        let owner = self.owner.clone();
        Some(
            ListItem::new(process.clone())
                .accessibility_label(process.clone())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .gap_2()
                        .when_some(app.icon.as_ref(), |row, path| {
                            row.child(
                                img(PathBuf::from(path.as_str()))
                                    .size_4()
                                    .flex_shrink_0()
                                    .object_fit(ObjectFit::Contain)
                                    .with_fallback(|| div().size_4().into_any_element()),
                            )
                        })
                        .child(div().min_w_0().truncate().child(process.clone())),
                )
                .suffix(move |_, _| {
                    let owner = owner.clone();
                    let process = process.clone();
                    Button::new("app-filter-pick")
                        .outline()
                        .small()
                        .tooltip(process.clone())
                        .label(tr(language, "添加", "Add"))
                        .accessibility_label(match language {
                            LanguagePreference::Chinese => format!("添加 {process}"),
                            LanguagePreference::English => format!("Add {process}"),
                        })
                        .disabled(disabled)
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |owner, cx| {
                                if let Some(next) =
                                    owner.app_filter.value.clone().with_rule(&process)
                                {
                                    owner.save_app_filter(next, cx);
                                }
                            });
                        })
                }),
        )
    }
}

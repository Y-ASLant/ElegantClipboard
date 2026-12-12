use super::settings_common::owner_state;
use super::settings_fields::{SettingLabel, add_setting_keywords, paired_columns};
use super::*;
#[cfg(windows)]
use gpui_kit::component::setting::SettingField;
use gpui_kit::component::{
    group_box::GroupBox, label::Label, setting::SettingItem, switch::Switch,
};

#[derive(Clone, Copy)]
struct BehaviorSwitch {
    id: &'static str,
    label: SettingLabel,
    description: Option<SettingLabel>,
    read: fn(&ClipboardView) -> (bool, bool),
    command: fn(bool) -> Command,
    on_sent: fn(&mut ClipboardView),
}

impl SettingsWindowView {
    pub(super) fn settings_behavior_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = self.language;
        let owner = self.owner.clone();
        let window = [
            BehaviorSwitch {
                id: "settings-remember-size",
                label: ("记住窗口大小", "Remember window size"),
                description: None,
                read: |state| (state.persist_window_size, state.persist_window_size_pending),
                command: Command::SetPersistWindowSize,
                on_sent: |owner| {
                    owner.persist_window_size_pending = true;
                    owner.window_size_task = None;
                },
            },
            BehaviorSwitch {
                id: "settings-close-after-paste",
                label: ("粘贴后关闭窗口", "Close after paste"),
                description: None,
                read: |state| {
                    (
                        state.paste_close_window.value,
                        state.paste_close_window.pending,
                    )
                },
                command: Command::SetPasteCloseWindow,
                on_sent: |owner| owner.paste_close_window.pending = true,
            },
            BehaviorSwitch {
                id: "settings-move-after-paste",
                label: ("粘贴后移到列表首位", "Move to top after paste"),
                description: None,
                read: |state| {
                    (
                        state.paste_move_to_top.value,
                        state.paste_move_to_top.pending,
                    )
                },
                command: Command::SetPasteMoveToTop,
                on_sent: |owner| owner.paste_move_to_top.pending = true,
            },
        ]
        .map(|setting| (setting, (setting.read)(state)));
        let search = [
            BehaviorSwitch {
                id: "settings-reset-search-on-hide",
                label: (
                    "隐藏时重置搜索、筛选和滚动",
                    "Reset search, filters and scroll on hide",
                ),
                description: Some((
                    "窗口隐藏时清空搜索词、分类筛选并滚回顶部。",
                    "Hiding clears the search, category filter and scroll position.",
                )),
                read: |state| (state.auto_reset_state.value, state.auto_reset_state.pending),
                command: Command::SetAutoResetState,
                on_sent: |owner| owner.auto_reset_state.pending = true,
            },
            BehaviorSwitch {
                id: "settings-clear-search-on-show",
                label: ("唤出时清空搜索", "Clear search when shown"),
                description: Some((
                    "只清空搜索词，不动筛选与滚动位置。",
                    "Clears only search text, leaving filters and scroll position.",
                )),
                read: |state| {
                    (
                        state.search_auto_clear.value,
                        state.search_auto_clear.pending,
                    )
                },
                command: Command::SetSearchAutoClear,
                on_sent: |owner| owner.search_auto_clear.pending = true,
            },
            #[cfg(not(windows))]
            BehaviorSwitch {
                id: "settings-focus-search-on-show",
                label: ("唤出时聚焦搜索", "Focus search when shown"),
                description: Some((
                    "唤出窗口时焦点落在搜索框；关闭则聚焦列表。",
                    "Showing the window focuses search; otherwise focus stays on the list.",
                )),
                read: |state| {
                    (
                        state.search_auto_focus.value,
                        state.search_auto_focus.pending,
                    )
                },
                command: Command::SetSearchAutoFocus,
                on_sent: |owner| owner.search_auto_focus.pending = true,
            },
        ]
        .map(|setting| (setting, (setting.read)(state)));
        vec![
            SettingItem::render(move |options, _, cx| {
                let group = |id, (zh, en), rows: &[(BehaviorSwitch, (bool, bool))]| {
                    GroupBox::new()
                        .id(id)
                        .title(tr(language, zh, en))
                        .gap_2()
                        .content_style(StyleRefinement::default().gap_2())
                        .children(rows.iter().copied().map(|(setting, (checked, pending))| {
                            let BehaviorSwitch {
                                id,
                                label,
                                description,
                                read,
                                command,
                                on_sent,
                            } = setting;
                            let owner = owner.clone();
                            let title = tr(language, label.0, label.1);
                            h_flex()
                                .id(id)
                                .min_w_0()
                                .items_start()
                                .gap_2()
                                .child(
                                    v_flex()
                                        .min_w_0()
                                        .flex_1()
                                        .gap_1()
                                        .child(Label::new(title).text_sm())
                                        .when_some(description, |text, (zh, en)| {
                                            text.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .whitespace_normal()
                                                    .child(tr(language, zh, en)),
                                            )
                                        }),
                                )
                                .child(
                                    Switch::new(id)
                                        .flex_shrink_0()
                                        .accessibility_label(title)
                                        .with_size(options.size())
                                        .checked(checked)
                                        .disabled(pending || options.is_disabled())
                                        .on_change(move |&enabled, _, cx| {
                                            let _ = owner.update(cx, |owner, cx| {
                                                let (current, pending) = read(owner);
                                                if !pending
                                                    && enabled != current
                                                    && owner.send(command(enabled), cx)
                                                {
                                                    on_sent(owner);
                                                    cx.notify();
                                                }
                                            });
                                        }),
                                )
                        }))
                };
                paired_columns([
                    group(
                        "window-and-paste",
                        ("窗口与粘贴", "Window and paste"),
                        &window,
                    ),
                    group("search-behavior", ("搜索", "Search"), &search),
                ])
            })
            .keywords(
                window
                    .into_iter()
                    .chain(search)
                    .flat_map(|(setting, _)| {
                        std::iter::once(setting.label).chain(setting.description)
                    })
                    .chain([("窗口与粘贴", "Window and paste"), ("搜索", "Search")])
                    .flat_map(|(zh, en)| [zh, en]),
            ),
        ]
    }

    pub(super) fn settings_diagnostics_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        vec![
            self.setting(
                ("记录诊断日志", "Enable diagnostic logs"),
                self.owner_switch(
                    |owner| owner.diagnostics_enabled.value,
                    |owner, enabled, cx| {
                        owner.save_pending(
                            |owner| &mut owner.diagnostics_enabled,
                            true,
                            enabled,
                            Command::SetDiagnosticsEnabled,
                            cx,
                        );
                    },
                ),
            )
            .description(tr(
                self.language,
                "记录应用运行与粘贴过程日志，便于排查问题。",
                "Log app and paste activity to help diagnose issues.",
            ))
            .disabled(state.diagnostics_enabled.pending),
        ]
    }

    pub(super) fn settings_startup_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let autostart = self
            .setting(
                ("开机自启", "Start on login"),
                self.owner_switch(
                    |owner| owner.autostart.value,
                    |owner, enabled, cx| {
                        owner.save_pending(
                            |owner| &mut owner.autostart,
                            true,
                            enabled,
                            Command::SetAutostart,
                            cx,
                        );
                    },
                ),
            )
            .disabled(state.autostart.pending);
        #[cfg(windows)]
        return vec![autostart, self.run_as_admin_item(state)];
        #[cfg(not(windows))]
        vec![autostart]
    }

    #[cfg(windows)]
    fn run_as_admin_item(&self, state: &ClipboardView) -> SettingItem {
        let language = self.language;
        let owner = self.owner.clone();
        let checked = state.run_as_admin.value;
        let is_admin = state.is_admin;
        let label = ("以管理员身份启动", "Run as administrator");
        let item = self.setting(
            label,
            SettingField::render(move |options, _, _| {
                let owner = owner.clone();
                // A window is needed to ask when escalation should take effect.
                Switch::new("settings-window-run-as-admin")
                    .with_size(options.size())
                    .accessibility_label(tr(language, label.0, label.1))
                    .checked(checked)
                    .disabled(options.is_disabled())
                    .on_change(move |&enabled, window, cx| {
                        if enabled && !is_admin {
                            confirm_admin_start(owner.clone(), language, window, cx);
                        } else {
                            save_admin_start(&owner, enabled, cx);
                        }
                    })
            }),
        );
        let item = add_setting_keywords(item, &[tr(language, label.1, label.0)]);
        item.description(tr(
            language,
            "监听并粘贴到以管理员身份运行的程序时需要。",
            "Needed to monitor and paste into apps running as administrator.",
        ))
        .disabled(state.run_as_admin.pending)
    }
}

#[cfg(windows)]
fn save_admin_start(owner: &WeakEntity<ClipboardView>, enabled: bool, cx: &mut App) {
    let _ = owner.update(cx, |owner, cx| {
        owner.save_pending(
            |owner| &mut owner.run_as_admin,
            true,
            enabled,
            Command::SetRunAsAdmin,
            cx,
        );
    });
}

#[cfg(windows)]
fn confirm_admin_start(
    owner: WeakEntity<ClipboardView>,
    language: LanguagePreference,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let later = owner.clone();
        let now = owner.clone();
        dialog_shell(dialog, cx)
            .title(dialog_title(tr(language, "以管理员身份启动", "Run as administrator"), cx))
            .child(dialog_copy().child(tr(
                language,
                "需要管理员权限才能监听并粘贴到以管理员身份运行的程序（如部分游戏、终端）。保存后立即重启为管理员，还是下次启动时生效？",
                "Administrator rights are required to monitor and paste into elevated apps (some games, terminals). Restart as administrator now, or apply on next launch?",
            )))
            .footer(
                dialog_footer(cx)
                    .child(Button::new("admin-cancel").outline()
                        .label(tr(language, "取消", "Cancel"))
                        .on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(Button::new("admin-later").outline()
                        .label(tr(language, "下次启动", "Next launch"))
                        .on_click(move |_, window, cx| {
                            save_admin_start(&later, true, cx);
                            window.close_dialog(cx);
                        }))
                    .child(Button::new("admin-now").primary()
                        .label(tr(language, "立即重启", "Restart now"))
                        .on_click(move |_, window, cx| {
                            let _ = now.update(cx, |owner, cx| owner.relaunch_as_admin(cx));
                            window.close_dialog(cx);
                        })),
            )
    });
}

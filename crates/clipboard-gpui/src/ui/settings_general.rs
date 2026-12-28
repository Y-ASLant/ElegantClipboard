use super::settings_common::owner_state;
use super::settings_fields::SettingLabel;
use super::*;
use gpui_kit::component::setting::SettingItem;
#[cfg(windows)]
use gpui_kit::component::{setting::SettingField, switch::Switch};

#[derive(Clone, Copy)]
struct BehaviorSwitch {
    label: SettingLabel,
    search_terms: Option<SettingLabel>,
    read: fn(&ClipboardView) -> (bool, bool),
    command: fn(bool) -> Command,
    on_sent: fn(&mut ClipboardView),
}

impl SettingsWindowView {
    pub(super) fn settings_behavior_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let window = [
            BehaviorSwitch {
                label: ("记住窗口大小", "Remember window size"),
                search_terms: None,
                read: |state| (state.persist_window_size, state.persist_window_size_pending),
                command: Command::SetPersistWindowSize,
                on_sent: |owner| {
                    owner.persist_window_size_pending = true;
                    owner.window_size_task = None;
                },
            },
            BehaviorSwitch {
                label: ("拖出时自动隐藏窗口", "Auto-hide window on drag out"),
                search_terms: None,
                read: |state| {
                    (
                        state.drag_auto_hide.value,
                        state.drag_auto_hide.pending || crate::capabilities::wayland_session(),
                    )
                },
                command: Command::SetDragAutoHide,
                on_sent: |owner| owner.drag_auto_hide.pending = true,
            },
            BehaviorSwitch {
                label: ("粘贴后关闭窗口", "Close after paste"),
                search_terms: None,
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
                label: ("粘贴后移到列表首位", "Move to top after paste"),
                search_terms: None,
                read: |state| {
                    (
                        state.paste_move_to_top.value,
                        state.paste_move_to_top.pending,
                    )
                },
                command: Command::SetPasteMoveToTop,
                on_sent: |owner| owner.paste_move_to_top.pending = true,
            },
        ];
        let search = [
            BehaviorSwitch {
                label: (
                    "隐藏时重置搜索、筛选和滚动",
                    "Reset search, filters and scroll on hide",
                ),
                search_terms: Some((
                    "窗口隐藏时清空搜索词、分类筛选并滚回顶部。",
                    "Hiding clears the search, category filter and scroll position.",
                )),
                read: |state| (state.auto_reset_state.value, state.auto_reset_state.pending),
                command: Command::SetAutoResetState,
                on_sent: |owner| owner.auto_reset_state.pending = true,
            },
            BehaviorSwitch {
                label: ("唤出时清空搜索", "Clear search when shown"),
                search_terms: Some((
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
                label: ("唤出时聚焦搜索", "Focus search when shown"),
                search_terms: Some((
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
        ];
        let switches = |setting: BehaviorSwitch, (zh, en): SettingLabel| {
            let BehaviorSwitch {
                label,
                read,
                command,
                on_sent,
                search_terms,
            } = setting;
            self.setting(
                label,
                self.owner_switch(
                    move |owner| read(owner).0,
                    move |owner, enabled, cx| {
                        let (current, pending) = read(owner);
                        if !pending && enabled != current && owner.send(command(enabled), cx) {
                            on_sent(owner);
                            cx.notify();
                        }
                    },
                ),
            )
            .disabled(read(state).1)
            .keywords(
                [zh, en, label.0, label.1]
                    .into_iter()
                    .chain(search_terms.into_iter().flat_map(|(zh, en)| [zh, en])),
            )
        };
        window
            .into_iter()
            .map(|item| switches(item, ("窗口与粘贴", "Window and paste")))
            .chain(
                search
                    .into_iter()
                    .map(|item| switches(item, ("搜索", "Search"))),
            )
            .collect()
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
                        SettingsController::save_pending(
                            owner,
                            |owner| &mut owner.diagnostics_enabled,
                            true,
                            enabled,
                            Command::SetDiagnosticsEnabled,
                            cx,
                        );
                    },
                ),
            )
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
                        SettingsController::save_pending(
                            owner,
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
        let auto_check_update = self
            .setting(
                ("启动后自动检查更新", "Check for updates on startup"),
                self.owner_switch(
                    |owner| owner.auto_check_update.value,
                    |owner, enabled, cx| {
                        SettingsController::save_pending(
                            owner,
                            |owner| &mut owner.auto_check_update,
                            true,
                            enabled,
                            Command::SetAutoCheckUpdate,
                            cx,
                        );
                    },
                ),
            )
            .disabled(state.auto_check_update.pending);
        #[cfg(windows)]
        return vec![autostart, auto_check_update, self.run_as_admin_item(state)];
        #[cfg(not(windows))]
        vec![autostart, auto_check_update]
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
        item.disabled(state.run_as_admin.pending)
    }
}

#[cfg(windows)]
fn save_admin_start(owner: &WeakEntity<ClipboardView>, enabled: bool, cx: &mut App) {
    let _ = owner.update(cx, |owner, cx| {
        SettingsController::save_pending(
            owner,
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
                "管理员权限可用于向高权限程序粘贴。首次授权后会创建计划任务，后续启动无需重复确认。请确保程序目录可信。立即重启还是下次启动时生效？",
                "Administrator rights allow pasting into elevated apps. After approval, a scheduled task allows future launches without repeated prompts. Use a trusted installation folder. Restart now or apply on next launch?",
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

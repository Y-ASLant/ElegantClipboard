use super::settings_common::{form_control, owner_state, settings_description};
use super::settings_fields::{SettingLabel, responsive_row, settings_actions};
use super::settings_kit::tiles_item;
mod usage;
use super::*;
use gpui_kit::component::{
    setting::{SettingField, SettingItem},
    spinner::Spinner,
    tooltip::Tooltip,
};
use usage::data_usage;

impl SettingsWindowView {
    /// Pair the usage breakdown with its total and refresh command.
    pub(super) fn settings_overview_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = owner.language;
        let data_size = owner.data_size;
        let pending = owner.data_size_pending || owner.database_maintenance_pending;
        let refresh_owner = self.owner.clone();
        vec![tiles_item(
            &[
                "数据占用",
                "Data usage",
                "数据库",
                "Database",
                "图片",
                "Images",
                "刷新占用",
                "Refresh usage",
            ],
            move |options, window, cx| {
                let refresh_owner = refresh_owner.clone();
                let label = tr(language, "刷新占用", "Refresh usage");
                // A fast query can finish before the next frame. Animate the click, not pending.
                let turns = window.use_state(cx, |_, _| 0usize);
                let turn = *turns.read(cx);
                let icon = Icon::new(IconName::RotateCw).small();
                let icon = if turn == 0 {
                    icon.into_any_element()
                } else {
                    icon.with_animation(
                        ("usage-refresh-turn", turn),
                        Animation::new(crate::design_system::MOTION_FEEDBACK)
                            .with_easing(ease_in_out),
                        |icon, progress| icon.rotate(percentage(progress)),
                    )
                    .into_any_element()
                };
                let refresh = Button::new("settings-window-refresh")
                    .ghost()
                    .small()
                    .size_6()
                    .p_0()
                    .child(icon)
                    .tooltip(label)
                    .accessibility_label(label)
                    .disabled(options.is_disabled() || pending)
                    .on_click(move |_, _, cx| {
                        turns.update(cx, |turn, cx| {
                            *turn = turn.wrapping_add(1);
                            cx.notify();
                        });
                        let _ = refresh_owner.update(cx, |owner, cx| {
                            owner.refresh_data_size(cx);
                            owner.refresh_daily_counts(cx);
                        });
                    });
                data_usage(language, data_size.as_ref(), refresh, cx)
            },
        )]
    }

    pub(super) fn settings_storage_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = owner.language;
        let data_size_pending = owner.data_size_pending;
        let maintenance_pending = owner.database_maintenance_pending;
        let export_pending = owner.export_pending;
        let webdav_busy = owner.webdav.busy();
        let clear_all_pending = owner.clear_all_pending;
        let path_owner = self.owner.clone();
        let path_busy = owner.data_import_phase.is_some()
            || clear_all_pending
            || export_pending
            || maintenance_pending
            || webdav_busy;
        let relocate_owner = self.owner.clone();
        let optimize_owner = self.owner.clone();
        let folder_owner = self.owner.clone();
        let export_owner = self.owner.clone();
        let delete_owner = self.owner.clone();
        vec![
            self.setting(
                ("保存位置", "Save location"),
                SettingField::render(move |_, _, cx| {
                    let Some(owner) = owner_state(&path_owner, cx) else {
                        return div().into_any_element();
                    };
                    let path: SharedString =
                        clipboard_platform::display_path(&owner.service.data_dir).into();
                    let tooltip_path = path.clone();
                    div()
                        .id("settings-data-path")
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .font_family("monospace")
                        .text_color(cx.theme().muted_foreground)
                        .child(path)
                        .tooltip(move |window, cx| {
                            Tooltip::new(tooltip_path.clone()).build(window, cx)
                        })
                        .into_any_element()
                }),
            )
            .layout(Axis::Vertical),
            SettingItem::render(move |options, window, cx| {
                let relocate = relocate_owner.clone();
                let optimize = optimize_owner.clone();
                let folder = folder_owner.clone();
                let export = export_owner.clone();
                let delete = delete_owner.clone();
                // Keep the destructive action explicit even when the sidebar is wide.
                let full_width = window.rem_size()
                    * match language {
                        LanguagePreference::Chinese => 33.,
                        LanguagePreference::English => 45.,
                    };
                let (actions, compact) = responsive_row(
                    "storage-actions",
                    settings_actions(),
                    full_width,
                    window,
                    cx,
                );
                let action = |id: &'static str, icon: Icon, label: &'static str| {
                    form_control(Button::new(id).outline(), options.size())
                        .icon(icon)
                        .accessibility_label(label)
                        .when(compact, |button| button.tooltip(label))
                        .when(!compact, |button| button.label(label))
                };
                actions
                    .child(
                        form_control(
                            Button::new("settings-change-data-dir").outline(),
                            options.size(),
                        )
                        .label(tr(language, "更改位置", "Change location"))
                        .disabled(options.is_disabled() || path_busy)
                        .on_click(move |_, window, cx| {
                            ClipboardView::start_change_data_directory(
                                relocate.clone(),
                                window,
                                cx,
                            );
                        }),
                    )
                    .child(
                        action(
                            "settings-window-optimize",
                            Icon::new(IconName::HardDrive),
                            tr(language, "整理", "Optimize"),
                        )
                        .accessibility_label(tr(language, "整理数据库", "Optimize database"))
                        .tooltip(tr(
                            language,
                            "整理数据库，并检查安装目录中的旧版文件",
                            "Optimize the database and check for legacy files in the installation folder",
                        ))
                        .disabled(
                            options.is_disabled()
                                || data_size_pending
                                || maintenance_pending
                                || webdav_busy,
                        )
                        .on_click(move |_, _, cx| {
                            let _ = optimize.update(cx, |owner, cx| {
                                if owner.webdav_blocks_local_data(cx) {
                                    return;
                                }
                                if owner.send(Command::OptimizeDatabase, cx) {
                                    owner.database_maintenance_pending = true;
                                    cx.notify();
                                }
                            });
                        }),
                    )
                    .child(
                        action(
                            "settings-window-folder",
                            Icon::new(IconName::FolderOpen),
                            tr(language, "打开目录", "Open folder"),
                        )
                        .accessibility_label(tr(language, "打开数据目录", "Open data folder"))
                        .disabled(options.is_disabled())
                        .on_click(move |_, _, cx| {
                            let _ = folder.update(cx, |owner, cx| {
                                owner.send(Command::OpenDataDirectory, cx);
                            });
                        }),
                    )
                    .child(
                        action(
                            "settings-window-export",
                            Icon::new(IconName::ExternalLink),
                            tr(language, "导出备份", "Export backup"),
                        )
                        .disabled(options.is_disabled() || export_pending || webdav_busy)
                        .on_click(move |_, _, cx| {
                            let _ = export.update(cx, ClipboardView::start_export);
                        }),
                    )
                    .child(
                        form_control(
                            Button::new("settings-window-clear-all").danger(),
                            options.size(),
                        )
                        .ml_auto()
                        .icon(IconName::Delete)
                        .label(tr(language, "删除全部历史", "Delete all history"))
                        .tooltip(tr(
                            language,
                            "永久删除全部剪贴板历史",
                            "Permanently delete all clipboard history",
                        ))
                        .disabled(options.is_disabled() || clear_all_pending || webdav_busy)
                        .on_click(move |_, window, cx| {
                            open_delete_history_alert(window, cx, delete.clone(), language);
                        }),
                    )
            })
            .keywords([
                "更改位置",
                "Change location",
                "整理",
                "Optimize",
                "打开目录",
                "Open folder",
                "导出备份",
                "Export backup",
            ]),
        ]
    }

    pub(super) fn settings_import_items(&self, cx: &App) -> Vec<SettingItem> {
        use data_import::ImportSource;
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = owner.language;
        let phase = owner.data_import_phase;
        let reset_pending = owner.reset_settings_pending;
        let busy = phase.is_some() || reset_pending || owner.webdav.busy();
        let choices: [(_, SettingLabel, _); 2] = [
            (
                "import-legacy-zip",
                ("导入旧版 ZIP", "Import legacy ZIP"),
                ImportSource::LegacyBackup,
            ),
            (
                "restore-backup",
                ("恢复备份", "Restore backup"),
                ImportSource::Backup,
            ),
        ];
        let reset_owner = self.owner.clone();
        let import_owner = self.owner.clone();
        let mut items = vec![SettingItem::render(move |options, _, _| {
            let reset_owner = reset_owner.clone();
            settings_actions()
                .children(choices.into_iter().map(|(id, label, source)| {
                    let owner = import_owner.clone();
                    form_control(Button::new(id).outline(), options.size())
                        .label(tr(language, label.0, label.1))
                        .disabled(options.is_disabled() || busy)
                        .on_click(move |_, window, cx| {
                            ClipboardView::start_data_import(owner.clone(), source, window, cx);
                        })
                }))
                .child(
                    form_control(Button::new("settings-reset-app").outline(), options.size())
                        .label(tr(language, "重置应用", "Reset app"))
                        .tooltip(tr(
                            language,
                            "按项恢复默认；默认可勾选设置与保存位置",
                            "Restore defaults by item; settings and save location are checked by default",
                        ))
                        .disabled(options.is_disabled() || reset_pending || phase.is_some())
                        .on_click(move |_, window, cx| {
                            open_reset_application_dialog(window, cx, reset_owner.clone(), language);
                        }),
                )
        })
        .keywords([
            "导入旧版 ZIP",
            "Import legacy ZIP",
            "恢复备份",
            "Restore backup",
            "重置应用",
            "Reset app",
        ])];
        let status_keywords = [
            "导入旧版 ZIP",
            "Import legacy ZIP",
            "恢复备份",
            "Restore backup",
        ];
        if let Some(phase) = phase {
            items.push(
                SettingItem::render(move |_, _, cx| {
                    render_data_import_progress(language, phase, cx)
                })
                .keywords(status_keywords),
            );
        } else if let Some(outcome) = &owner.data_import_result {
            let incomplete = outcome.is_incomplete();
            let mut description = outcome.description(language);
            if incomplete {
                description.push_str(tr(
                    language,
                    "。要找回缺失的附件，请将完整备份恢复到另一个空目录。",
                    ". To recover the missing attachments, restore a complete backup into another empty folder.",
                ));
            }
            let description: SharedString = description.into();
            items.push(
                SettingItem::render(move |_, _, cx| {
                    if incomplete {
                        Alert::warning("restore-incomplete", description.clone())
                            .title(tr(language, "恢复不完整", "Incomplete restore"))
                            .into_any_element()
                    } else {
                        settings_description(description.clone(), cx).into_any_element()
                    }
                })
                .keywords(status_keywords),
            );
        }
        items
    }
}

impl ClipboardView {
    pub(super) fn confirm_legacy_cleanup(
        &self,
        legacy: clipboard_platform::LegacyInstallation,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = self.settings_window else {
            return;
        };
        let owner = cx.weak_entity();
        let language = self.language;
        let path = clipboard_platform::display_path(legacy.directory());
        let message = if legacy.has_database() {
            tr(
                language,
                "当前数据库已整理。将永久删除旧版历史、图片、图标、文件副本、配置和日志。请先备份或导入需要保留的数据。",
                "The current database has been optimized. This permanently deletes the old history, images, icons, staged copies, settings and log. Back up or import anything you need first.",
            )
        } else {
            tr(
                language,
                "当前数据库已整理。仅删除下方列出的旧版程序，其他文件不受影响。",
                "The current database has been optimized. Only the old executable listed below will be deleted. Other files will be kept.",
            )
        };
        let folder = tr(language, "目录：", "Folder: ");
        let mut description = format!("{message}\n{folder}{path}");
        if let Some(name) = legacy.executable_name() {
            description.push_str(tr(language, "\n将删除旧版程序：", "\nOld app to delete: "));
            description.push_str(name);
        }
        let description = SharedString::from(description);
        let _ = settings.update(cx, |_, window, cx| {
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let owner = owner.clone();
                let legacy = legacy.clone();
                dialog
                    .confirm()
                    .title(tr(
                        language,
                        "清理安装目录中的旧版文件？",
                        "Delete legacy files?",
                    ))
                    .description(description.clone())
                    .cancel_text(tr(language, "保留", "Keep"))
                    .ok_text(tr(language, "删除旧版文件", "Delete legacy files"))
                    .ok_variant(ButtonVariant::Danger)
                    .on_ok(move |_, _, cx| {
                        let _ = owner.update(cx, |view, cx| {
                            if !view.database_maintenance_pending
                                && !view.webdav_blocks_local_data(cx)
                                && view.send(Command::CleanLegacyInstallation(legacy.clone()), cx)
                            {
                                view.database_maintenance_pending = true;
                                cx.notify();
                            }
                        });
                        true
                    })
            });
        });
    }
}

fn render_data_import_progress(
    language: LanguagePreference,
    phase: data_import::ImportPhase,
    cx: &App,
) -> Div {
    use data_import::{ImportPhase, ImportSource};
    let (title, detail) = match phase {
        ImportPhase::ChoosingPaths(ImportSource::LegacyBackup) => (
            tr(language, "选择旧版备份", "Choosing legacy backup"),
            tr(
                language,
                "选择 1.2.10 ZIP。确认后写入当前保存位置并重启（不含旧设置）。",
                "Pick a 1.2.10 ZIP. It writes into the current save location and restarts (no legacy settings).",
            ),
        ),
        ImportPhase::ChoosingPaths(ImportSource::Backup) => (
            tr(language, "选择 GPUI 备份", "Choosing GPUI backup"),
            tr(
                language,
                "选择 GPUI 备份。确认后完整恢复到当前保存位置并重启。",
                "Pick a GPUI backup. It fully restores into the current save location and restarts.",
            ),
        ),
        ImportPhase::Importing(ImportSource::LegacyBackup)
        | ImportPhase::Importing(ImportSource::Backup) => (
            tr(
                language,
                "正在准备导入并重启",
                "Preparing import and restart",
            ),
            tr(
                language,
                "即将重启并写入当前保存位置。",
                "The app will restart and write into the current save location.",
            ),
        ),
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Spinner::new().small().color(cx.theme().primary))
                .child(div().font_semibold().child(title)),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .whitespace_normal()
                .child(detail),
        )
}

fn open_delete_history_alert(
    window: &mut Window,
    cx: &mut App,
    owner: WeakEntity<ClipboardView>,
    language: LanguagePreference,
) {
    let _ = owner.update(cx, |view, cx| {
        view.clear_all_error = None;
        cx.notify();
    });
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let view = owner_state(&owner, cx);
        let pending = view.is_some_and(|view| view.clear_all_pending);
        let error = view.and_then(|view| view.clear_all_error.clone());
        let cancel_owner = owner.clone();
        let can_cancel = move |cx: &App| {
            owner_state(&cancel_owner, cx).is_none_or(|view| !view.clear_all_pending)
        };
        let submit_owner = owner.clone();
        let submit = move |window: &mut Window, cx: &mut App| {
            if owner_state(&submit_owner, cx).is_some_and(|view| !view.clear_all_pending) {
                let _ = submit_owner.update(cx, ClipboardView::clear_all_history);
                window.refresh();
            }
        };
        let cancel_key = can_cancel.clone();
        let submit_key = submit.clone();
        dialog
            .title(tr(language, "删除全部历史？", "Delete all history?"))
            .description(tr(
                language,
                "所有分组中的记录都会被删除，包括置顶和收藏。",
                "All history in every group is deleted, including pinned and favorite items.",
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(settings_description(
                        tr(
                            language,
                            "设置和自定义分组会保留；内容及受管媒体无法恢复，可先导出备份。",
                            "Settings and custom groups will be kept. Content and managed media cannot be recovered; export a backup first if needed.",
                        ),
                        cx,
                    ))
                    .when_some(error, |body, error| {
                        body.child(Alert::error("clear-all-error", error).small())
                    }),
            )
            .on_cancel(move |_, _, cx| cancel_key(cx))
            .on_ok(move |_, window, cx| {
                submit_key(window, cx);
                false
            })
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("clear-all-history-cancel")
                            .outline()
                            .label(tr(language, "取消", "Cancel"))
                            .disabled(pending)
                            .on_click(move |_, window, cx| {
                                if can_cancel(cx) {
                                    window.close_dialog(cx);
                                }
                            }),
                    )
                    .child(
                        Button::new("clear-all-history-confirm")
                            .danger()
                            .loading(pending)
                            .label(if pending {
                                tr(language, "正在删除", "Deleting")
                            } else {
                                tr(language, "删除", "Delete")
                            })
                            .on_click(move |_, window, cx| submit(window, cx)),
                    ),
            )
    });
}

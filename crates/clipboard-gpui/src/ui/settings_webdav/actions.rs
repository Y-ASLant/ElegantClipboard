use super::super::settings_common::settings_description;
use super::super::settings_fields::{settings_actions, settings_primary_button};
use super::*;

impl SettingsWindowView {
    pub(in crate::ui) fn settings_webdav_action_items(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let state = &owner.webdav;
        let language = self.language;
        let label = move |zh, en| tr(language, zh, en);
        let dirty = self.webdav.dirty(&state.config, cx);
        let busy = state.busy();
        let connection_disabled = dirty || !state.can_run(WebDavAction::Test);
        let sync_disabled = dirty || !state.can_run(WebDavAction::Upload);
        let status = if state.saving {
            Some(label("正在保存…", "Saving…"))
        } else if let Some(action) = state.operation() {
            Some(match action {
                WebDavAction::Test => label("正在测试连接…", "Testing connection…"),
                WebDavAction::Upload => label("正在上传…", "Uploading…"),
                WebDavAction::Download => label("正在下载…", "Downloading…"),
                WebDavAction::ImportLegacy => label("正在导入旧版数据…", "Importing legacy data…"),
                WebDavAction::CleanLegacy => label("正在清理旧版数据…", "Deleting legacy data…"),
            })
        } else {
            dirty.then(|| label("未保存", "Unsaved changes"))
        };
        let save_error = self.webdav.validation_error.map(str::to_owned).or_else(|| {
            state.save_error.as_ref().map(|error| {
                format!(
                    "{}: {error}",
                    label("无法保存 WebDAV 设置", "Unable to save WebDAV settings")
                )
            })
        });
        let manual_error = state.manual_error.as_ref().map(|(action, error)| {
            let title = match action {
                WebDavAction::Test => label("连接测试失败", "Connection test failed"),
                WebDavAction::Upload => label("上传失败", "Upload failed"),
                WebDavAction::Download => label("下载失败", "Download failed"),
                WebDavAction::ImportLegacy => label("旧版导入失败", "Legacy import failed"),
                WebDavAction::CleanLegacy => label("旧版清理失败", "Legacy cleanup failed"),
            };
            format!("{title}: {error}")
        });
        let automatic_error = state.automatic_error.as_ref().map(|error| {
            format!(
                "{}: {error}",
                label("自动上传失败", "Automatic upload failed")
            )
        });
        let restart_needed = state.restart_needed;
        let settings = cx.weak_entity();
        let owner = self.owner.clone();
        vec![
            SettingItem::render(move |options, _, cx| {
                let settings = settings.clone();
                let size = options.size();
                v_flex()
                    .w_full()
                    .gap_2()
                    .when_some(status, |body, status| {
                        body.child(settings_description(status, cx))
                    })
                    .when_some(save_error.clone(), |body, error| {
                        body.child(Alert::error("webdav-save-error", error).small().whitespace_normal())
                    })
                    .when_some(manual_error.clone(), |body, error| {
                        body.child(Alert::error("webdav-manual-error", error).small().whitespace_normal())
                    })
                    .when_some(automatic_error.clone(), |body, error| {
                        body.child(Alert::error("webdav-auto-error", error).small().whitespace_normal())
                    })
                    .when(restart_needed, |body| {
                        let owner = owner.clone();
                        body.child(
                            Alert::warning(
                                "webdav-restart-needed",
                                label(
                                    "已下载的可移植设置将在应用重启后生效。",
                                    "Downloaded portable settings will take effect after you restart the app.",
                                ),
                            )
                            .small()
                            .whitespace_normal(),
                        )
                        .child(
                            settings_actions().child(
                                Button::new("webdav-restart")
                                    .outline()
                                    .with_size(options.size())
                                    .label(label("立即重启", "Restart now"))
                                    .disabled(busy || dirty)
                                    .on_click(move |_, _, cx| {
                                        let _ = owner.update(cx, |view, cx| {
                                            if !view.webdav.busy() && view.prepare_app_exit(cx) {
                                                view.restart_into_data_dir(None, cx);
                                            }
                                        });
                                    }),
                            ),
                        )
                    })
                    .child(container_query(move |bounds, window, cx| {
                        let compact = bounds.width < window.rem_size() * match language {
                            LanguagePreference::Chinese => 43.,
                            LanguagePreference::English => 60.,
                        };
                        let action = |id, caption: &'static str, action| {
                            let settings = settings.clone();
                            Button::new(id)
                                .outline()
                                .with_size(size)
                                .accessibility_label(caption)
                                .disabled(match action {
                                    WebDavAction::Upload | WebDavAction::Download => sync_disabled,
                                    _ => connection_disabled,
                                })
                                .on_click(move |_, window, cx| {
                                    let _ = settings.update(cx, |view, cx| {
                                        view.request_webdav_action(action, window, cx);
                                    });
                                })
                        };
                        let sync = |id, caption, icon: KitIcon, kind| {
                            action(id, caption, kind)
                                .when(compact, |button| button.icon(icon).tooltip(caption))
                                .when(!compact, |button| button.label(caption))
                        };
                        let save = settings.clone();
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(sync(
                                "webdav-test",
                                label("测试连接", "Test connection"),
                                KitIcon::Activity,
                                WebDavAction::Test,
                            ))
                            .child(sync(
                                "webdav-upload",
                                label("上传并覆盖", "Upload and replace"),
                                KitIcon::CloudUpload,
                                WebDavAction::Upload,
                            ).tooltip(label(
                                "上传并覆盖服务器快照",
                                "Upload and replace the server snapshot",
                            )))
                            .child(sync(
                                "webdav-download",
                                label("立即下载", "Download now"),
                                KitIcon::CloudDownload,
                                WebDavAction::Download,
                            ))
                            .child(action(
                                "webdav-import-legacy",
                                label("导入旧版数据", "Import legacy data"),
                                WebDavAction::ImportLegacy,
                            )
                            .label(if compact {
                                label("导入旧版", "Import legacy")
                            } else {
                                label("导入旧版数据", "Import legacy data")
                            })
                            .tooltip(label(
                                "保存 HTTPS 连接后可导入旧版未加密数据，无需启用同步。",
                                "Save an HTTPS connection to import unencrypted legacy data. Sync can stay off.",
                            )))
                            .child(action(
                                "webdav-clean-legacy",
                                label("清理旧版数据", "Delete legacy data"),
                                WebDavAction::CleanLegacy,
                            )
                            .label(if compact {
                                label("清理旧版", "Delete legacy")
                            } else {
                                label("清理旧版数据", "Delete legacy data")
                            })
                            .tooltip(label(
                                "删除服务器上的旧版未加密数据，请先备份或导入。",
                                "Delete unencrypted legacy data from the server. Back up or import it first.",
                            )))
                            .child(
                                settings_primary_button("webdav-save", busy || !dirty, cx)
                                    .ml_auto()
                                    .with_size(size)
                                    .accessibility_label(label("保存 WebDAV 设置", "Save WebDAV settings"))
                                    .label(if compact {
                                        label("保存", "Save")
                                    } else {
                                        label("保存 WebDAV 设置", "Save WebDAV settings")
                                    })
                                    .on_click(move |_, _, cx| {
                                        let _ = save.update(cx, |view, cx| view.save_webdav_form(cx));
                                    }),
                            )
                    }).h_8())
            })
            .keywords([
                "保存 WebDAV 设置",
                "Save WebDAV settings",
                "测试连接",
                "Test connection",
                "立即上传",
                "Upload now",
                "上传并覆盖",
                "Upload and replace",
                "立即下载",
                "Download now",
                "导入旧版数据",
                "Import legacy data",
                "清理旧版数据",
                "Delete legacy data",
                "未加密",
                "Unencrypted",
            ]),
        ]
    }

    fn save_webdav_form(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let state = &owner.read(cx).webdav;
        if state.busy() || !self.webdav.dirty(&state.config, cx) {
            return;
        }
        let config = match self.webdav.config(&state.config, self.language, cx) {
            Ok(config) => config,
            Err(error) => {
                self.webdav.validation_error = Some(error);
                cx.notify();
                return;
            }
        };
        self.webdav.validation_error = None;
        owner.update(cx, |owner, cx| owner.configure_webdav(config, cx));
    }

    fn request_webdav_action(
        &mut self,
        action: WebDavAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let state = &owner.read(cx).webdav;
        if !state.can_run(action) || self.webdav.dirty(&state.config, cx) {
            return;
        }
        let revision = state.revision;
        let language = self.language;
        let label = move |zh, en| tr(language, zh, en);
        let (title, description, confirm) = match action {
            WebDavAction::Test | WebDavAction::Upload => {
                owner.update(cx, |owner, cx| owner.run_webdav(action, cx));
                return;
            }
            WebDavAction::Download => (
                label("下载并合并？", "Download and merge?"),
                label(
                    "加密快照会合并进本地历史，不会删除已有记录。选中同步的可移植设置将在重启后生效。",
                    "Merge the encrypted snapshot into local history without deleting existing items. Selected portable settings apply after a restart.",
                ),
                label("下载并合并", "Download and merge"),
            ),
            WebDavAction::ImportLegacy => (
                label("导入未加密的旧版数据？", "Import unencrypted legacy data?"),
                label(
                    "仅从可信服务器导入。旧版快照未经加密或身份验证，可能已被篡改。将合并历史记录和媒体，不导入设置，也不删除远程数据。",
                    "Only import from a trusted server. Legacy snapshots are unencrypted and unauthenticated and may have been tampered with. History and media will be merged without importing settings or deleting remote data.",
                ),
                label("导入并合并", "Import and merge"),
            ),
            WebDavAction::CleanLegacy => (
                label(
                    "删除服务器上的旧版数据？",
                    "Delete legacy data from the server?",
                ),
                label(
                    "无法撤销，请先备份或导入。只删除当前远程目录中的旧版 ZIP、索引及已知引用的旧版媒体。不会清除服务器版本历史或回收站。",
                    "This cannot be undone. Back up or import first. Only the legacy ZIP, index and known referenced legacy media in the saved remote directory will be deleted. Server version history and trash are not cleared.",
                ),
                label("永久删除旧版数据", "Delete legacy data"),
            ),
        };
        let settings = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let settings = settings.clone();
            let submit = move |cx: &mut App| {
                let _ = settings.update(cx, |view, cx| {
                    let Some(owner) = view.owner.upgrade() else {
                        return;
                    };
                    let state = &owner.read(cx).webdav;
                    if state.revision == revision && !view.webdav.dirty(&state.config, cx) {
                        owner.update(cx, |owner, cx| owner.run_webdav(action, cx));
                    }
                });
            };
            let submit_key = submit.clone();
            dialog
                .title(title)
                .description(description)
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("webdav-action-cancel")
                                .outline()
                                .label(label("取消", "Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("webdav-action-confirm")
                                .danger()
                                .label(confirm)
                                .on_click(move |_, window, cx| {
                                    submit(cx);
                                    window.close_dialog(cx);
                                }),
                        ),
                )
                .on_ok(move |_, _, cx| {
                    submit_key(cx);
                    true
                })
        });
    }
}

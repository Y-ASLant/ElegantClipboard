use super::super::settings_common::settings_description;
use super::super::settings_fields::settings_actions;
use super::*;
use chrono::{DateTime, Local};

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
        let enabled = state.config.enabled;
        let disabled = dirty || busy || state.config.connection.url.is_empty();
        let status = if state.saving {
            label("正在保存 WebDAV 设置…", "Saving WebDAV settings…")
        } else if let Some(action) = state.operation() {
            match action {
                WebDavAction::Test => label("正在测试连接…", "Testing connection…"),
                WebDavAction::Upload => label("正在上传…", "Uploading…"),
                WebDavAction::Download => label("正在下载…", "Downloading…"),
            }
        } else if dirty {
            label(
                "请先保存更改，再测试或同步。",
                "Save changes before testing or syncing.",
            )
        } else if !state.config.enabled {
            label(
                "同步已停用；仍可测试已保存的连接。",
                "Sync is off; you can still test the saved connection.",
            )
        } else {
            label("同步已启用。", "Sync is enabled.")
        };
        let last_sync = state.last_sync.as_deref().map_or_else(
            || label("从未同步", "Never").to_owned(),
            |time| {
                DateTime::parse_from_rfc3339(time).map_or_else(
                    |_| time.to_owned(),
                    |date| {
                        date.with_timezone(&Local)
                            .format("%Y-%m-%d %H:%M:%S")
                            .to_string()
                    },
                )
            },
        );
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
                let action = |id, caption, action| {
                    let settings = settings.clone();
                    Button::new(id)
                        .outline()
                        .with_size(options.size())
                        .label(caption)
                        .disabled(disabled || (action != WebDavAction::Test && !enabled))
                        .on_click(move |_, window, cx| {
                            let _ = settings.update(cx, |view, cx| {
                                if action == WebDavAction::Download {
                                    view.confirm_webdav_download(window, cx);
                                } else {
                                    view.run_webdav_action(action, cx);
                                }
                            });
                        })
                };
                let save = settings.clone();
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(settings_description(
                        label(
                            "手动或自动上传会覆盖服务器上的快照。下载会将快照合并到本地历史，不会替换本地历史。",
                            "Manual and automatic uploads replace the server snapshot. Downloads merge into local history without replacing it.",
                        ),
                        cx,
                    ))
                    .child(settings_description(status, cx))
                    .child(settings_description(
                        format!("{}: {last_sync}", label("上次成功同步", "Last successful sync")),
                        cx,
                    ))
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
                    .child(
                        settings_actions()
                            .child(action(
                                "webdav-test",
                                label("测试连接", "Test connection"),
                                WebDavAction::Test,
                            ))
                            .child(action(
                                "webdav-upload",
                                label("立即上传", "Upload now"),
                                WebDavAction::Upload,
                            ))
                            .child(action(
                                "webdav-download",
                                label("立即下载…", "Download now…"),
                                WebDavAction::Download,
                            ))
                            .child(
                                Button::new("webdav-save")
                                    .primary()
                                    .with_size(options.size())
                                    .label(label("保存 WebDAV 设置", "Save WebDAV settings"))
                                    .disabled(busy || !dirty)
                                    .on_click(move |_, _, cx| {
                                        let _ = save.update(cx, |view, cx| view.save_webdav_form(cx));
                                    }),
                            ),
                    )
            })
            .keywords([
                "保存 WebDAV 设置",
                "Save WebDAV settings",
                "测试连接",
                "Test connection",
                "立即上传",
                "Upload now",
                "立即下载",
                "Download now",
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
        let config = match self.webdav.config(self.language, cx) {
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

    fn confirm_webdav_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return;
        };
        let state = &owner.webdav;
        if state.busy()
            || !state.config.enabled
            || state.config.connection.url.is_empty()
            || self.webdav.dirty(&state.config, cx)
        {
            return;
        }
        let settings = cx.weak_entity();
        let language = self.language;
        window.open_dialog(cx, move |dialog, _, cx| {
            let submit = settings.clone();
            let keyboard = settings.clone();
            dialog_shell(dialog, cx)
                .title(dialog_title(
                    tr(language, "下载并合并？", "Download and merge?"),
                    cx,
                ))
                .child(dialog_copy().child(tr(
                    language,
                    "服务器快照会合并进本地历史，不会删除已有记录。快照里的设置要重启后才生效。",
                    "The server snapshot merges into local history and does not delete existing items. Settings in the snapshot apply after a restart.",
                )))
                .footer(
                    dialog_footer(cx)
                        .child(
                            Button::new("webdav-download-cancel")
                                .outline()
                                .label(tr(language, "取消", "Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("webdav-download-confirm")
                                .danger()
                                .label(tr(language, "下载并合并", "Download and merge"))
                                .on_click(move |_, window, cx| {
                                    let _ = submit.update(cx, |view, cx| {
                                        view.run_webdav_action(WebDavAction::Download, cx);
                                    });
                                    window.close_dialog(cx);
                                }),
                        ),
                )
                .on_ok(move |_, _, cx| {
                    let _ = keyboard.update(cx, |view, cx| {
                        view.run_webdav_action(WebDavAction::Download, cx);
                    });
                    true
                })
        });
    }

    fn run_webdav_action(&mut self, action: WebDavAction, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        if !self.webdav.dirty(&owner.read(cx).webdav.config, cx) {
            owner.update(cx, |owner, cx| owner.run_webdav(action, cx));
        }
    }
}

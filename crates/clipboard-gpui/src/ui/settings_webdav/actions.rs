use super::super::settings_common::settings_description;
use super::super::settings_fields::{responsive_row, settings_actions, settings_primary_button};
use super::*;

const SAVE: SettingLabel = ("保存 WebDAV 设置", "Save WebDAV settings");
const ACTIONS: [(WebDavAction, &str, SettingLabel); 5] = [
    (
        WebDavAction::Test,
        "webdav-test",
        ("测试连接", "Test connection"),
    ),
    (
        WebDavAction::Upload,
        "webdav-upload",
        ("上传并覆盖", "Upload and replace"),
    ),
    (
        WebDavAction::Download,
        "webdav-download",
        ("立即下载", "Download now"),
    ),
    (
        WebDavAction::ImportLegacy,
        "webdav-import-legacy",
        ("导入旧版数据", "Import legacy data"),
    ),
    (
        WebDavAction::CleanLegacy,
        "webdav-clean-legacy",
        ("清理旧版数据", "Delete legacy data"),
    ),
];

fn action_button(
    id: &'static str,
    action: WebDavAction,
    caption: &'static str,
    language: LanguagePreference,
    compact: bool,
) -> Button {
    let label = |zh, en| tr(language, zh, en);
    let button = Button::new(id).outline().accessibility_label(caption);
    let button = if compact {
        match action {
            WebDavAction::Test => button.icon(KitIcon::Activity).tooltip(caption),
            WebDavAction::Upload => button.icon(KitIcon::CloudUpload),
            WebDavAction::Download => button.icon(KitIcon::CloudDownload).tooltip(caption),
            WebDavAction::ImportLegacy => button.label(label("导入旧版", "Import legacy")),
            WebDavAction::CleanLegacy => button.label(label("清理旧版", "Delete legacy")),
        }
    } else {
        button.label(caption)
    };
    match action {
        WebDavAction::Test | WebDavAction::Download => button,
        WebDavAction::Upload => button.tooltip(label(
            "上传并覆盖服务器快照",
            "Upload and replace the server snapshot",
        )),
        WebDavAction::ImportLegacy => button.tooltip(label(
            "保存连接后可导入旧版未加密数据，无需启用同步。建议使用 HTTPS。",
            "Save the connection to import unencrypted legacy data. Sync can stay off. HTTPS is recommended.",
        )),
        WebDavAction::CleanLegacy => button.tooltip(label(
            "删除服务器上的旧版未加密数据，请先备份或导入。",
            "Delete unencrypted legacy data from the server. Back up or import it first.",
        )),
    }
}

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
        let buttons = ACTIONS.map(|(action, id, (zh, en))| {
            (action, id, label(zh, en), dirty || !state.can_run(action))
        });
        let save_label = label(SAVE.0, SAVE.1);
        let save_focus = self.webdav.save_focus.clone();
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
            SettingItem::render(move |options, window, cx| {
                let size = options.size();
                let full_width = window.rem_size() * match language {
                    LanguagePreference::Chinese => 43.,
                    LanguagePreference::English => 60.,
                };
                let (actions, compact) =
                    responsive_row("webdav-actions", settings_actions(), full_width, window, cx);
                let save = settings.clone();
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
                                form_control(Button::new("webdav-restart").outline(), size)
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
                        actions
                            .children(buttons.map(|(action, id, caption, disabled)| {
                                let settings = settings.clone();
                                form_control(action_button(id, action, caption, language, compact), size)
                                    .disabled(disabled)
                                    .on_click(move |_, window, cx| {
                                        let _ = settings.update(cx, |view, cx| {
                                            view.request_webdav_action(action, window, cx);
                                        });
                                    })
                            }))
                            .child(
                                form_control(settings_primary_button("webdav-save", busy || !dirty, cx), size)
                                    .track_focus(&save_focus)
                                    .ml_auto()
                                    .accessibility_label(save_label)
                                    .label(if compact { label("保存", "Save") } else { save_label })
                                    .on_click(move |_, window, cx| {
                                        let _ = save.update(cx, |view, cx| view.save_webdav_form(None, window, cx));
                                    }),
                            )
                    )
            })
            .keywords(
                ACTIONS.into_iter()
                    .map(|(_, _, caption)| caption)
                    .chain([SAVE, ("立即上传", "Upload now"), ("未加密", "Unencrypted")])
                    .flat_map(|(zh, en)| [zh, en]),
            ),
        ]
    }

    fn save_webdav_form(
        &mut self,
        approval: Option<(&str, u64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let state = &owner.read(cx).webdav;
        if state.busy() || !self.webdav.dirty(&state.config, cx) {
            return;
        }
        let mut config = match self.webdav.config(&state.config, self.language, cx) {
            Ok(config) => config,
            Err(error) => {
                self.webdav.validation_error = Some(error);
                cx.notify();
                return;
            }
        };
        self.webdav.validation_error = None;
        if let Some((url, revision)) = approval {
            if state.revision != revision || config.connection.url != url {
                return;
            }
            config.connection.confirmed_http_url = Some(url.to_owned());
        } else if config.connection.confirmed_http_url.is_none()
            && is_lan_http_url(&config.connection.url)
        {
            self.confirm_lan_http(config.connection.url, state.revision, window, cx);
            return;
        }
        owner.update(cx, |owner, cx| owner.configure_webdav(config, cx));
    }

    fn confirm_lan_http(
        &self,
        url: String,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = cx.weak_entity();
        let language = self.language;
        let url = SharedString::from(url);
        // Only show the authority. Paths may contain private identifiers.
        let server = url[7..].split('/').next().unwrap_or_default();
        let message = tr(
            language,
            "HTTP 无法验证服务器身份。局域网内的其他人可能窃取登录凭据或篡改传输。同步内容仍会加密。仅在可信网络使用。此授权仅对当前地址有效，包括自动上传。",
            "HTTP cannot verify the server. Others on the LAN could steal login credentials or tamper with traffic. Sync content stays encrypted. Use only on a trusted network. This approval applies to this URL, including automatic uploads.",
        );
        let description = SharedString::from(format!("http://{server}\n{message}"));
        // Kit buttons don't take mouse focus. Restore to Save rather than
        // autoscrolling back to an offscreen input when this dialog closes.
        window.focus(&self.webdav.save_focus, cx);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let settings = settings.clone();
            let url = url.clone();
            dialog
                .confirm()
                .title(tr(language, "允许局域网 HTTP？", "Allow HTTP on this LAN?"))
                .description(description.clone())
                .cancel_text(tr(language, "取消", "Cancel"))
                .ok_text(tr(
                    language,
                    "我了解风险，保存并允许",
                    "Accept risk and save",
                ))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ = settings.update(cx, |view, cx| {
                        view.save_webdav_form(Some((&url, revision)), window, cx);
                    });
                    true
                })
        });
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

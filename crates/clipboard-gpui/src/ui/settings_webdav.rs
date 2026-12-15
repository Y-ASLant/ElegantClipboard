mod actions;
mod connection;

use super::settings_common::{form_control, owner_state};
use super::settings_fields::{
    PROXY_URL_EXAMPLE, SettingLabel, multi_toggle, segment_field, settings_field, settings_form,
};
use super::settings_kit::{settings_grid, stat_tile, tiles_item};
use super::*;
use chrono::{DateTime, Local};
use clipboard_core::webdav::SyncSelection;
use clipboard_platform::{
    http_proxy::ProxyMode,
    webdav::{
        WebDavAction, WebDavConfig, WebDavConnection, is_lan_http_url, validate_passphrase,
        validate_server_url,
    },
};
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::{
    input::NumberInput,
    setting::{SettingField, SettingItem},
};
use std::borrow::Cow;

#[derive(Clone, Copy)]
enum Field {
    Url,
    RemoteDir,
    Username,
    Password,
    Passphrase,
    ProxyUrl,
    ImageLimit,
    FileLimit,
    Interval,
}

impl Field {
    const ALL: [Self; 9] = [
        Self::Url,
        Self::RemoteDir,
        Self::Username,
        Self::Password,
        Self::Passphrase,
        Self::ProxyUrl,
        Self::ImageLimit,
        Self::FileLimit,
        Self::Interval,
    ];

    fn masked(self) -> bool {
        matches!(self, Self::Password | Self::Passphrase | Self::ProxyUrl)
    }

    fn label(self) -> SettingLabel {
        match self {
            Self::Url => ("服务器 URL", "Server URL"),
            Self::RemoteDir => ("远程目录", "Remote directory"),
            Self::Username => ("用户名", "Username"),
            Self::Password => ("登录密码", "Login password"),
            Self::Passphrase => ("端到端加密口令", "End-to-end encryption passphrase"),
            Self::ProxyUrl => ("代理 URL", "Proxy URL"),
            Self::ImageLimit => ("图片大小上限 (KiB)", "Image size limit (KiB)"),
            Self::FileLimit => ("文件大小上限 (KiB)", "File size limit (KiB)"),
            Self::Interval => ("上传间隔（秒）", "Upload interval (seconds)"),
        }
    }

    fn placeholder(self, language: LanguagePreference) -> &'static str {
        match self {
            Self::Url => "https://example.com/dav/",
            Self::RemoteDir => "/backups/clipboard",
            Self::Username => "alex@example.com",
            Self::Password => tr(language, "密码或应用专用密码", "Password or app password"),
            Self::Passphrase => tr(language, "启用同步时必填", "Required for sync"),
            Self::ProxyUrl => PROXY_URL_EXAMPLE,
            Self::ImageLimit | Self::FileLimit | Self::Interval => "",
        }
    }

    fn number(self, config: &WebDavConfig) -> Option<u64> {
        match self {
            Self::ImageLimit => Some(config.selection.max_image_kib),
            Self::FileLimit => Some(config.selection.max_file_kib),
            Self::Interval => Some(config.interval_secs),
            Self::Url
            | Self::RemoteDir
            | Self::Username
            | Self::Password
            | Self::Passphrase
            | Self::ProxyUrl => None,
        }
    }

    fn text(self, config: &WebDavConfig) -> Cow<'_, str> {
        Cow::Borrowed(match self {
            Self::Url => &config.connection.url,
            Self::RemoteDir => &config.connection.remote_dir,
            Self::Username => &config.connection.username,
            Self::Password => &config.connection.password,
            Self::Passphrase => &config.encryption_passphrase,
            Self::ProxyUrl => &config.connection.proxy_url,
            Self::ImageLimit => return Cow::Owned(config.selection.max_image_kib.to_string()),
            Self::FileLimit => return Cow::Owned(config.selection.max_file_kib.to_string()),
            Self::Interval => return Cow::Owned(config.interval_secs.to_string()),
        })
    }
}

type SelectionChoice = (SettingLabel, bool, fn(&mut SyncSelection, bool));

#[derive(PartialEq, Eq)]
struct WebDavOptions {
    enabled: bool,
    auto_sync: bool,
    selection: SyncSelection,
    proxy: ProxyMode,
}

impl From<&WebDavConfig> for WebDavOptions {
    fn from(config: &WebDavConfig) -> Self {
        Self {
            enabled: config.enabled,
            auto_sync: config.auto_sync,
            selection: config.selection.clone(),
            proxy: config.connection.proxy,
        }
    }
}

pub(super) struct WebDavForm {
    options: WebDavOptions,
    save_focus: FocusHandle,
    inputs: [Entity<InputState>; Field::ALL.len()],
    pub(super) revision: u64,
    validation_error: Option<&'static str>,
    _input_changes: [Subscription; Field::ALL.len()],
}

impl WebDavForm {
    pub(super) fn new(
        config: &WebDavConfig,
        revision: u64,
        language: LanguagePreference,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> Self {
        let inputs = Field::ALL.map(|field| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(field.masked())
                    .placeholder(field.placeholder(language))
                    .default_value(field.text(config).into_owned())
            })
        });
        let input_changes = std::array::from_fn(|i| {
            cx.subscribe_in(&inputs[i], window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.webdav.validation_error = None;
                    cx.notify();
                }
            })
        });
        Self {
            options: WebDavOptions::from(config),
            save_focus: cx.focus_handle(),
            inputs,
            revision,
            validation_error: None,
            _input_changes: input_changes,
        }
    }

    pub(super) fn sync_language(
        &self,
        language: LanguagePreference,
        window: &mut Window,
        cx: &mut App,
    ) {
        for field in [Field::Password, Field::Passphrase] {
            self.input(field).update(cx, |input, cx| {
                input.set_placeholder(field.placeholder(language), window, cx);
            });
        }
    }

    pub(super) fn sync_saved(
        &mut self,
        config: &WebDavConfig,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) {
        self.revision = revision;
        self.options = WebDavOptions::from(config);
        self.validation_error = None;
        for field in Field::ALL {
            let value = field.text(config);
            if self.value(field, cx) != value {
                self.input(field).update(cx, |input, cx| {
                    input.set_value(value.into_owned(), window, cx)
                });
            }
        }
    }

    fn input(&self, field: Field) -> &Entity<InputState> {
        &self.inputs[field as usize]
    }

    fn value<'a>(&'a self, field: Field, cx: &'a App) -> Cow<'a, str> {
        // Dirty checks run on every render. Borrow contiguous input instead of copying credentials.
        self.input(field).read(cx).text().slice(..).into()
    }

    fn dirty(&self, config: &WebDavConfig, cx: &App) -> bool {
        self.options != WebDavOptions::from(config)
            || (config.connection.confirmed_http_url.is_none()
                && is_lan_http_url(&config.connection.url))
            || Field::ALL.into_iter().any(|field| {
                let value = self.value(field, cx);
                if let Some(saved) = field.number(config) {
                    value.trim().parse::<u64>() != Ok(saved)
                } else {
                    let text = if matches!(field, Field::Password | Field::Passphrase) {
                        value.as_ref()
                    } else {
                        value.trim()
                    };
                    text != field.text(config)
                }
            })
    }

    fn config(
        &self,
        saved: &WebDavConfig,
        language: LanguagePreference,
        cx: &App,
    ) -> Result<WebDavConfig, &'static str> {
        let limit = |field| {
            self.value(field, cx).trim().parse::<u64>().map_err(|_| {
                tr(
                    language,
                    "大小上限须为非负整数，0 表示不限。",
                    "Size limits must be whole numbers, with 0 for no limit.",
                )
            })
        };
        let interval_secs = self
            .value(Field::Interval, cx)
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|secs| (30..=86_400).contains(secs))
            .ok_or_else(|| {
                tr(
                    language,
                    "上传间隔须为 30 到 86400 秒。",
                    "Enter an upload interval from 30 to 86400 seconds.",
                )
            })?;
        let url = self.value(Field::Url, cx);
        let proxy_url = self.value(Field::ProxyUrl, cx);
        let password = self.value(Field::Password, cx);
        let passphrase = self.value(Field::Passphrase, cx);
        let selection = &self.options.selection;
        let lan_http = is_lan_http_url(&url);
        if self.options.enabled || !url.trim().is_empty() {
            if !lan_http && validate_server_url(&url).is_err() {
                return Err(tr(
                    language,
                    "请使用 HTTPS。HTTP 仅限本机或局域网地址。网址不能包含凭据、查询参数或片段。",
                    "Use HTTPS. HTTP is limited to local or LAN addresses. Omit credentials, queries and fragments.",
                ));
            }
            if !lan_http && self.options.proxy == ProxyMode::Custom && proxy_url.trim().is_empty() {
                return Err(tr(
                    language,
                    "请选择其他代理模式或填写代理 URL。",
                    "Enter a proxy URL or choose another proxy mode.",
                ));
            }
        }
        if (self.options.enabled || !passphrase.is_empty())
            && validate_passphrase(&passphrase, &password).is_err()
        {
            return Err(tr(
                language,
                "加密口令去掉首尾空白后至少 12 个字符，不能与登录密码相同。停用同步时可留空。",
                "Use at least 12 characters excluding outer whitespace, different from your login password. Leave blank only if sync is off.",
            ));
        }
        if self.options.enabled
            && !(selection.text || selection.images || selection.files || selection.settings)
        {
            return Err(tr(
                language,
                "请至少选择一种要同步的内容。",
                "Select at least one type of content to sync.",
            ));
        }
        Ok(WebDavConfig {
            enabled: self.options.enabled,
            auto_sync: self.options.auto_sync,
            interval_secs,
            encryption_passphrase: passphrase.into_owned(),
            legacy_warning: saved.legacy_warning,
            connection: WebDavConnection {
                url: url.trim().to_owned(),
                confirmed_http_url: saved
                    .connection
                    .confirmed_http_url
                    .as_ref()
                    .filter(|approved| lan_http && approved.as_str() == url.trim())
                    .cloned(),
                username: self.value(Field::Username, cx).trim().to_owned(),
                password: password.into_owned(),
                remote_dir: self.value(Field::RemoteDir, cx).trim().to_owned(),
                proxy: if lan_http {
                    ProxyMode::None
                } else {
                    self.options.proxy
                },
                proxy_url: proxy_url.trim().to_owned(),
            },
            selection: SyncSelection {
                max_image_kib: limit(Field::ImageLimit)?,
                max_file_kib: limit(Field::FileLimit)?,
                ..selection.clone()
            },
        })
    }
}

impl SettingsWindowView {
    /// Sync state at a glance: enabled, last successful sync, automatic uploads.
    pub(super) fn settings_webdav_status_items(&self, cx: &mut Context<Self>) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let state = &owner.webdav;
        let language = self.language;
        let enabled = state.config.enabled;
        let auto_sync = enabled && state.config.auto_sync;
        let busy = state.busy();
        let last_sync = state.last_sync.as_deref().map_or_else(
            || tr(language, "从未", "Never").to_owned(),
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
        vec![tiles_item(
            &["同步状态", "Sync status", "WebDAV", "上次同步", "Last sync"],
            move |_, _, cx| {
                settings_grid(3)
                    .child(stat_tile(
                        tr(language, "同步", "Sync"),
                        if enabled {
                            tr(language, "已启用", "Enabled")
                        } else {
                            tr(language, "已停用", "Disabled")
                        },
                        busy.then(|| SharedString::from(tr(language, "正在同步…", "Working…"))),
                        cx,
                    ))
                    .child(stat_tile(
                        tr(language, "上次成功同步", "Last successful sync"),
                        last_sync.clone(),
                        None,
                        cx,
                    ))
                    .child(stat_tile(
                        tr(language, "定时自动上传", "Automatic uploads"),
                        if auto_sync {
                            tr(language, "开启", "On")
                        } else {
                            tr(language, "关闭", "Off")
                        },
                        None,
                        cx,
                    ))
            },
        )]
    }

    pub(super) fn settings_webdav_selection_items(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let saving = owner.webdav.saving;
        let options = &self.webdav.options;
        let language = self.language;
        let label = move |zh, en| tr(language, zh, en);
        let choices: [SelectionChoice; 4] = [
            (
                ("文本", "Text"),
                options.selection.text,
                |selection, value| selection.text = value,
            ),
            (
                ("图片", "Images"),
                options.selection.images,
                |selection, value| selection.images = value,
            ),
            (
                ("文件", "Files"),
                options.selection.files,
                |selection, value| selection.files = value,
            ),
            (
                ("可移植设置", "Portable settings"),
                options.selection.settings,
                |selection, value| selection.settings = value,
            ),
        ];
        let icons = [
            KitIcon::FileText,
            KitIcon::Image,
            KitIcon::Files,
            KitIcon::Settings,
        ];
        let update = Self::change_webdav_draft(cx, move |form, (i, value): (usize, bool)| {
            choices[i].2(&mut form.options.selection, value);
        });
        let description = (
            "连接凭据和本机设置不会同步。",
            "Connection credentials and device-specific settings aren't synced.",
        );
        vec![
            SettingItem::render(move |options, _, _| {
                let update = update.clone();
                multi_toggle(
                    "settings-webdav-selection",
                    std::array::from_fn::<_, 4, _>(|i| {
                        let ((zh, en), checked, _) = choices[i];
                        (
                            icons[i],
                            label(zh, en),
                            checked,
                            saving || options.is_disabled(),
                        )
                    }),
                    options.size(),
                    move |i, value, cx| update((i, value), cx),
                )
            })
            .keywords(
                choices
                    .into_iter()
                    .map(|(title, ..)| title)
                    .chain([description])
                    .flat_map(|(zh, en)| [zh, en]),
            ),
        ]
    }

    /// Size limits and the upload schedule.
    pub(super) fn settings_webdav_limits_items(&self, cx: &mut Context<Self>) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let saving = owner.webdav.saving;
        let auto_sync = self.webdav.options.auto_sync;
        let language = self.language;
        let label = move |zh, en| tr(language, zh, en);
        let size_fields = [Field::ImageLimit, Field::FileLimit];
        let limits = size_fields.map(|field| (field.label(), self.webdav.input(field).clone()));
        let no_limit = ("0 表示不限大小。", "0 means no size limit.");
        let interval = self.webdav.input(Field::Interval).clone();
        let interval_label = Field::Interval.label();
        let interval = self
            .setting(
                interval_label,
                SettingField::render(move |options, window, cx| {
                    let interval =
                        settings_common::draft_state(&interval, options.is_disabled(), window, cx);
                    form_control(NumberInput::new(&interval), options.size())
                        .stepper(false)
                        .placeholder("30–86400")
                        .accessibility_label(label(interval_label.0, interval_label.1))
                        .disabled(options.is_disabled())
                        .w_40()
                        .max_w_full()
                }),
            )
            .disabled(saving);
        vec![
            SettingItem::render(move |options, window, cx| {
                settings_form(options).children(limits.iter().map(|&((zh, en), ref input)| {
                    let input =
                        settings_common::draft_state(input, options.is_disabled(), window, cx);
                    let title = label(zh, en);
                    settings_field().label(title).child(
                        form_control(NumberInput::new(&input), options.size())
                            .stepper(false)
                            .placeholder(label("0 不限", "0 = unlimited"))
                            .accessibility_label(title)
                            .disabled(options.is_disabled())
                            .w_full(),
                    )
                }))
            })
            .keywords(
                size_fields
                    .map(Field::label)
                    .into_iter()
                    .chain([no_limit])
                    .flat_map(|(zh, en)| [zh, en]),
            )
            .disabled(saving),
            self.setting(
                ("定时自动上传", "Automatic uploads"),
                SettingField::switch(
                    move |_| auto_sync,
                    Self::change_webdav_draft(cx, |form, value| form.options.auto_sync = value),
                ),
            )
            .disabled(saving),
            interval,
        ]
    }

    fn change_webdav_draft<T: 'static>(
        cx: &Context<Self>,
        set: impl Fn(&mut WebDavForm, T) + Clone + 'static,
    ) -> impl Fn(T, &mut App) + Clone + 'static {
        let settings = cx.weak_entity();
        move |value, cx| {
            let _ = settings.update(cx, |view, cx| {
                if owner_state(&view.owner, cx).is_some_and(|owner| !owner.webdav.saving) {
                    set(&mut view.webdav, value);
                    view.webdav.validation_error = None;
                    cx.notify();
                }
            });
        }
    }
}

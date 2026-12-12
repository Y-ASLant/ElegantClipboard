mod actions;

use super::settings_common::owner_state;
use super::settings_fields::{
    PROXY_URL_EXAMPLE, SettingLabel, multi_toggle, segment_field, settings_field, settings_form,
};
use super::settings_kit::{settings_grid, stat_tile, tiles_item};
use super::*;
use chrono::{DateTime, Local};
use clipboard_core::webdav::SyncSelection;
use clipboard_platform::{
    http_proxy::ProxyMode,
    webdav::{WebDavAction, WebDavConfig, WebDavConnection},
};
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::{
    input::{InputContentType, NumberInput},
    setting::{SettingField, SettingItem},
};
use std::borrow::Cow;

#[derive(Clone, Copy)]
enum Field {
    Url,
    RemoteDir,
    Username,
    Password,
    ProxyUrl,
    ImageLimit,
    FileLimit,
    Interval,
}

impl Field {
    const ALL: [Self; 8] = [
        Self::Url,
        Self::RemoteDir,
        Self::Username,
        Self::Password,
        Self::ProxyUrl,
        Self::ImageLimit,
        Self::FileLimit,
        Self::Interval,
    ];

    fn label(self) -> SettingLabel {
        match self {
            Self::Url => ("服务器 URL", "Server URL"),
            Self::RemoteDir => ("远程目录", "Remote directory"),
            Self::Username => ("用户名", "Username"),
            Self::Password => ("密码", "Password"),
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
            Self::ProxyUrl => PROXY_URL_EXAMPLE,
            Self::ImageLimit | Self::FileLimit | Self::Interval => "",
        }
    }

    fn number(self, config: &WebDavConfig) -> Option<u64> {
        match self {
            Self::ImageLimit => Some(config.selection.max_image_kib),
            Self::FileLimit => Some(config.selection.max_file_kib),
            Self::Interval => Some(config.interval_secs),
            Self::Url | Self::RemoteDir | Self::Username | Self::Password | Self::ProxyUrl => None,
        }
    }

    fn text(self, config: &WebDavConfig) -> Cow<'_, str> {
        Cow::Borrowed(match self {
            Self::Url => &config.connection.url,
            Self::RemoteDir => &config.connection.remote_dir,
            Self::Username => &config.connection.username,
            Self::Password => &config.connection.password,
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
    accept_invalid_certs: bool,
}

impl From<&WebDavConfig> for WebDavOptions {
    fn from(config: &WebDavConfig) -> Self {
        Self {
            enabled: config.enabled,
            auto_sync: config.auto_sync,
            selection: config.selection.clone(),
            proxy: config.connection.proxy,
            accept_invalid_certs: config.connection.accept_invalid_certs,
        }
    }
}

pub(super) struct WebDavForm {
    options: WebDavOptions,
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
                    .masked(matches!(field, Field::Password))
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
        self.input(Field::Password).update(cx, |input, cx| {
            input.set_placeholder(Field::Password.placeholder(language), window, cx);
        });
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
            || Field::ALL.into_iter().any(|field| {
                let value = self.value(field, cx);
                if let Some(saved) = field.number(config) {
                    value.trim().parse::<u64>() != Ok(saved)
                } else {
                    let text = if matches!(field, Field::Password) {
                        value.as_ref()
                    } else {
                        value.trim()
                    };
                    text != field.text(config)
                }
            })
    }

    fn config(&self, language: LanguagePreference, cx: &App) -> Result<WebDavConfig, &'static str> {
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
        let selection = &self.options.selection;
        if self.options.enabled {
            if url.trim().is_empty() {
                return Err(tr(
                    language,
                    "启用 WebDAV 同步前，请填写服务器 URL。",
                    "Enter a server URL before enabling WebDAV sync.",
                ));
            }
            if self.options.proxy == ProxyMode::Custom && proxy_url.trim().is_empty() {
                return Err(tr(
                    language,
                    "请选择其他代理模式或填写代理 URL。",
                    "Enter a proxy URL or choose another proxy mode.",
                ));
            }
            if !(selection.text || selection.images || selection.files || selection.settings) {
                return Err(tr(
                    language,
                    "请至少选择一种要同步的内容。",
                    "Select at least one type of content to sync.",
                ));
            }
        }
        Ok(WebDavConfig {
            enabled: self.options.enabled,
            auto_sync: self.options.auto_sync,
            interval_secs,
            connection: WebDavConnection {
                url: url.trim().to_owned(),
                username: self.value(Field::Username, cx).trim().to_owned(),
                password: self.value(Field::Password, cx).into_owned(),
                remote_dir: self.value(Field::RemoteDir, cx).trim().to_owned(),
                proxy: self.options.proxy,
                proxy_url: proxy_url.trim().to_owned(),
                accept_invalid_certs: self.options.accept_invalid_certs,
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
    pub(super) fn settings_webdav_connection_items(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let saving = owner.webdav.saving;
        let language = self.language;
        let label = move |zh, en| tr(language, zh, en);
        let form = &self.webdav;
        let connection = [
            Field::Url,
            Field::RemoteDir,
            Field::Username,
            Field::Password,
        ];
        let fields = connection.map(|field| (field, form.input(field).clone()));
        let enabled = form.options.enabled;
        let mut items = vec![
            self.setting(
                ("启用 WebDAV 同步", "Enable WebDAV sync"),
                SettingField::switch(
                    move |_| enabled,
                    Self::change_webdav_draft(cx, |form, value| form.options.enabled = value),
                ),
            )
            .disabled(saving),
            SettingItem::render(move |options, _, _| {
                settings_form(options).children(fields.iter().map(|&(field, ref input)| {
                    let (zh, en) = field.label();
                    let title = label(zh, en);
                    settings_field().label(title).child(
                        Input::new(input)
                            .with_size(options.size())
                            .aria_label(title)
                            .disabled(options.is_disabled())
                            .when(matches!(field, Field::Password), |input| {
                                input.content_type(InputContentType::Password)
                            }),
                    )
                }))
            })
            .keywords(
                connection
                    .map(Field::label)
                    .into_iter()
                    .flat_map(|(zh, en)| [zh, en]),
            )
            .disabled(saving),
            self.setting(
                ("代理模式", "Proxy mode"),
                segment_field(
                    [
                        (ProxyMode::System, label("系统代理", "System proxy"), false),
                        (ProxyMode::None, label("不使用代理", "No proxy"), false),
                        (
                            ProxyMode::Custom,
                            label("自定义代理", "Custom proxy"),
                            false,
                        ),
                    ],
                    form.options.proxy,
                    Self::change_webdav_draft(cx, |form, value| form.options.proxy = value),
                ),
            )
            .layout(Axis::Vertical)
            .disabled(saving),
        ];
        if form.options.proxy == ProxyMode::Custom {
            let input = form.input(Field::ProxyUrl).clone();
            let (zh, en) = Field::ProxyUrl.label();
            items.push(
                self.setting(
                    (zh, en),
                    SettingField::render(move |options, _, _| {
                        Input::new(&input)
                            .with_size(options.size())
                            .aria_label(label(zh, en))
                            .disabled(options.is_disabled())
                            .w_full()
                    }),
                )
                .layout(Axis::Vertical)
                .disabled(saving),
            );
        }
        let accept_invalid_certs = form.options.accept_invalid_certs;
        let certificate_title = ("允许无效的 TLS 证书", "Allow invalid TLS certificates");
        items.push(
            self.setting(
                certificate_title,
                SettingField::switch(
                    move |_| accept_invalid_certs,
                    Self::change_webdav_draft(cx, |form, value| {
                        form.options.accept_invalid_certs = value;
                    }),
                ),
            )
            .disabled(saving),
        );
        if accept_invalid_certs {
            let warning = label(
                "跳过证书验证会让凭据和剪贴板数据面临拦截风险。仅在信任的服务器和网络上使用。",
                "Skipping certificate verification can expose credentials and clipboard data. Use only with a trusted server and network.",
            );
            items.push(
                SettingItem::render(move |_, _, _| {
                    Alert::warning("webdav-tls-warning", warning)
                        .small()
                        .whitespace_normal()
                })
                .keywords([certificate_title.0, certificate_title.1]),
            );
        }
        items
    }

    /// Sync state at a glance: enabled, last successful sync, automatic uploads.
    pub(super) fn settings_webdav_status_items(&self, cx: &mut Context<Self>) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let state = &owner.webdav;
        let language = self.language;
        let enabled = state.config.enabled;
        let auto_sync = state.config.auto_sync;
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
                SettingField::render(move |options, _, _| {
                    NumberInput::new(&interval)
                        .with_size(options.size())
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
            SettingItem::render(move |options, _, _| {
                settings_form(options).children(limits.iter().map(|&((zh, en), ref input)| {
                    let title = label(zh, en);
                    settings_field().label(title).child(
                        NumberInput::new(input)
                            .with_size(options.size())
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

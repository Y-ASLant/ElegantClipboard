mod actions;

use super::settings_common::owner_state;
use super::settings_fields::{SettingLabel, radio_field};
use super::settings_kit::{checkbox_tile, settings_grid, stat_tile, tiles_item};
use super::*;
use chrono::{DateTime, Local};
use clipboard_core::webdav::SyncSelection;
use clipboard_platform::{
    http_proxy::ProxyMode,
    webdav::{WebDavAction, WebDavConfig, WebDavConnection},
};
use gpui_kit::component::{
    input::{InputContentType, NumberInput},
    setting::{SettingField, SettingItem},
};
use std::borrow::Cow;

#[derive(Clone, Copy)]
enum Field {
    Password,
    ImageLimit,
    FileLimit,
    Interval,
}

impl Field {
    const ALL: [Self; 4] = [
        Self::Password,
        Self::ImageLimit,
        Self::FileLimit,
        Self::Interval,
    ];

    fn label(self) -> SettingLabel {
        match self {
            Self::Password => ("密码", "Password"),
            Self::ImageLimit => ("图片大小上限 (KiB)", "Image size limit (KiB)"),
            Self::FileLimit => ("文件大小上限 (KiB)", "File size limit (KiB)"),
            Self::Interval => ("上传间隔（秒）", "Upload interval (seconds)"),
        }
    }

    fn number(self, config: &WebDavConfig) -> Option<u64> {
        match self {
            Self::ImageLimit => Some(config.selection.max_image_kib),
            Self::FileLimit => Some(config.selection.max_file_kib),
            Self::Interval => Some(config.interval_secs),
            Self::Password => None,
        }
    }

    fn text(self, config: &WebDavConfig) -> Cow<'_, str> {
        self.number(config).map_or_else(
            || Cow::Borrowed(config.connection.password.as_str()),
            |value| Cow::Owned(value.to_string()),
        )
    }
}

type SelectionChoice = (SettingLabel, bool, fn(&mut SyncSelection, bool));
type DraftSetter = Rc<dyn Fn(bool, &mut App)>;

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
    url: SharedString,
    username: SharedString,
    remote_dir: SharedString,
    proxy_url: SharedString,
    inputs: [Entity<InputState>; Field::ALL.len()],
    pub(super) revision: u64,
    validation_error: Option<&'static str>,
    _input_changes: [Subscription; Field::ALL.len()],
}

impl WebDavForm {
    pub(super) fn new(
        config: &WebDavConfig,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> Self {
        let inputs = Field::ALL.map(|field| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(matches!(field, Field::Password))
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
            url: config.connection.url.as_str().into(),
            username: config.connection.username.as_str().into(),
            remote_dir: config.connection.remote_dir.as_str().into(),
            proxy_url: config.connection.proxy_url.as_str().into(),
            inputs,
            revision,
            validation_error: None,
            _input_changes: input_changes,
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
        self.url = config.connection.url.as_str().into();
        self.username = config.connection.username.as_str().into();
        self.remote_dir = config.connection.remote_dir.as_str().into();
        self.proxy_url = config.connection.proxy_url.as_str().into();
        self.validation_error = None;
        for (field, input) in Field::ALL.into_iter().zip(&self.inputs) {
            let value = field.text(config);
            if &*input.read(cx).value() != value.as_ref() {
                input.update(cx, |input, cx| {
                    input.set_value(value.into_owned(), window, cx)
                });
            }
        }
    }

    fn input(&self, field: Field) -> &Entity<InputState> {
        &self.inputs[field as usize]
    }

    fn value(&self, field: Field, cx: &App) -> SharedString {
        self.input(field).read(cx).value()
    }

    fn dirty(&self, config: &WebDavConfig, cx: &App) -> bool {
        self.options != WebDavOptions::from(config)
            || self.url.trim() != config.connection.url
            || self.username.trim() != config.connection.username
            || self.remote_dir.trim() != config.connection.remote_dir
            || self.proxy_url.trim() != config.connection.proxy_url
            || Field::ALL.into_iter().any(|field| {
                let value = self.value(field, cx);
                if let Some(saved) = field.number(config) {
                    value.trim().parse::<u64>() != Ok(saved)
                } else {
                    *value != config.connection.password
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
        let selection = &self.options.selection;
        if self.options.enabled {
            if self.url.trim().is_empty() {
                return Err(tr(
                    language,
                    "启用 WebDAV 同步前，请填写服务器 URL。",
                    "Enter a server URL before enabling WebDAV sync.",
                ));
            }
            if self.options.proxy == ProxyMode::Custom && self.proxy_url.trim().is_empty() {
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
                url: self.url.trim().to_owned(),
                username: self.username.trim().to_owned(),
                password: self.value(Field::Password, cx).to_string(),
                remote_dir: self.remote_dir.trim().to_owned(),
                proxy: self.options.proxy,
                proxy_url: self.proxy_url.trim().to_owned(),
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
        let label = |zh, en| tr(language, zh, en);
        let form = &self.webdav;
        let text = |title, value: &SharedString, get: fn(&mut WebDavForm) -> &mut SharedString| {
            let current = value.clone();
            self.setting(
                title,
                SettingField::input(
                    move |_| current.clone(),
                    Self::change_webdav_draft(cx, move |form, value| *get(form) = value),
                ),
            )
            .disabled(saving)
        };
        let password = form.input(Field::Password).clone();
        let (zh, en) = Field::Password.label();
        let password_label = label(zh, en);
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
            text(("服务器 URL", "Server URL"), &form.url, |form| {
                &mut form.url
            }),
            text(
                ("远程目录", "Remote directory"),
                &form.remote_dir,
                |form| &mut form.remote_dir,
            ),
            text(("用户名", "Username"), &form.username, |form| {
                &mut form.username
            }),
            self.setting(
                (zh, en),
                SettingField::render(move |options, _, _| {
                    Input::new(&password)
                        .with_size(options.size())
                        .aria_label(password_label)
                        .content_type(InputContentType::Password)
                        .disabled(options.is_disabled())
                        .w_full()
                        .when(options.layout() == Axis::Horizontal, |input| input.w_64())
                }),
            )
            .disabled(saving),
            self.setting(
                ("代理模式", "Proxy mode"),
                radio_field(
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
            items.push(text(("代理 URL", "Proxy URL"), &form.proxy_url, |form| {
                &mut form.proxy_url
            }));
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
                            .format("%Y-%m-%d %H:%M")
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

    /// Synced content types as checkbox tiles.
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
        let setters: Vec<DraftSetter> = choices
            .iter()
            .map(|&(_, _, set)| {
                Rc::new(Self::change_webdav_draft(cx, move |form, value| {
                    set(&mut form.options.selection, value);
                })) as DraftSetter
            })
            .collect();
        vec![tiles_item(
            &[
                "同步内容",
                "Sync content",
                "WebDAV",
                "文本",
                "Text",
                "图片",
                "Images",
                "文件",
                "Files",
            ],
            move |options, _, cx| {
                settings_grid(2).children(choices.iter().zip(setters.iter()).enumerate().map(
                    |(index, (&((zh, en), current, _), apply))| {
                        let apply = apply.clone();
                        checkbox_tile(
                            SharedString::from(format!("settings-webdav-selection-{index}")),
                            label(zh, en),
                            (index == 3).then(|| {
                                SharedString::from(label(
                                    "连接凭据和本机设置不会同步。",
                                    "Connection credentials and device-specific settings aren't synced.",
                                ))
                            }),
                            current,
                            saving || options.is_disabled(),
                            options.size(),
                            move |checked, _, cx| apply(*checked, cx),
                            cx,
                        )
                    },
                ))
            },
        )]
    }

    /// Size limits and the upload schedule.
    pub(super) fn settings_webdav_limits_items(&self, cx: &mut Context<Self>) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let saving = owner.webdav.saving;
        let auto_sync = self.webdav.options.auto_sync;
        let label = |zh, en| tr(self.language, zh, en);
        let number = |field: Field| {
            let (zh, en) = field.label();
            let title = label(zh, en);
            let input = self.webdav.input(field).clone();
            self.setting(
                (zh, en),
                SettingField::render(move |options, _, _| {
                    NumberInput::new(&input)
                        .with_size(options.size())
                        .stepper(false)
                        .accessibility_label(title)
                        .disabled(options.is_disabled())
                        .w_full()
                        .when(options.layout() == Axis::Horizontal, |input| input.w_64())
                }),
            )
            .disabled(saving)
        };
        let no_limit = label("0 表示不限大小。", "0 means no size limit.");
        vec![
            number(Field::ImageLimit).description(no_limit),
            number(Field::FileLimit).description(no_limit),
            self.setting(
                ("定时自动上传", "Automatic uploads"),
                SettingField::switch(
                    move |_| auto_sync,
                    Self::change_webdav_draft(cx, |form, value| form.options.auto_sync = value),
                ),
            )
            .disabled(saving),
            number(Field::Interval).description(label(
                "30–86400 秒；仅在启用同步时上传。",
                "30–86400 seconds; uploads only while sync is enabled.",
            )),
        ]
    }

    fn change_webdav_draft<T: 'static>(
        cx: &Context<Self>,
        set: impl Fn(&mut WebDavForm, T) + 'static,
    ) -> impl Fn(T, &mut App) + 'static {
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

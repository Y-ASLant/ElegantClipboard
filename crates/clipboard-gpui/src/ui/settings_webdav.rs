mod actions;

use super::settings_common::{
    settings_column_field, settings_columns, settings_description, settings_field, settings_inline,
    settings_number_field, settings_stack, settings_toggle,
};
use super::*;
use clipboard_core::webdav::SyncSelection;
use clipboard_platform::{
    http_proxy::ProxyMode,
    webdav::{WebDavAction, WebDavConfig, WebDavConnection},
};
use gpui_kit::component::{
    checkbox::Checkbox,
    input::{InputContentType, NumberInput},
    switch::Switch,
};
use std::borrow::Cow;

#[derive(Clone, Copy)]
enum Field {
    Url,
    Username,
    Password,
    RemoteDir,
    ProxyUrl,
    ImageLimit,
    FileLimit,
    Interval,
}

impl Field {
    const ALL: [Self; 8] = [
        Self::Url,
        Self::Username,
        Self::Password,
        Self::RemoteDir,
        Self::ProxyUrl,
        Self::ImageLimit,
        Self::FileLimit,
        Self::Interval,
    ];

    fn label(self, language: LanguagePreference) -> &'static str {
        match self {
            Self::Url => tr(language, "服务器 URL", "Server URL"),
            Self::Username => tr(language, "用户名", "Username"),
            Self::Password => tr(language, "密码", "Password"),
            Self::RemoteDir => tr(language, "远程目录", "Remote directory"),
            Self::ProxyUrl => tr(language, "代理 URL", "Proxy URL"),
            Self::ImageLimit => tr(language, "图片大小上限 (KiB)", "Image size limit (KiB)"),
            Self::FileLimit => tr(language, "文件大小上限 (KiB)", "File size limit (KiB)"),
            Self::Interval => tr(language, "上传间隔（秒）", "Upload interval (seconds)"),
        }
    }

    fn number(self, config: &WebDavConfig) -> Option<u64> {
        match self {
            Self::ImageLimit => Some(config.selection.max_image_kib),
            Self::FileLimit => Some(config.selection.max_file_kib),
            Self::Interval => Some(config.interval_secs),
            _ => None,
        }
    }

    fn text(self, config: &WebDavConfig) -> Cow<'_, str> {
        match self {
            Self::Url => (&*config.connection.url).into(),
            Self::Username => (&*config.connection.username).into(),
            Self::Password => (&*config.connection.password).into(),
            Self::RemoteDir => (&*config.connection.remote_dir).into(),
            Self::ProxyUrl => (&*config.connection.proxy_url).into(),
            _ => self.number(config).unwrap().to_string().into(),
        }
    }
}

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
            || Field::ALL.into_iter().any(|field| {
                let value = self.value(field, cx);
                if let Some(saved) = field.number(config) {
                    value.trim().parse::<u64>() != Ok(saved)
                } else {
                    let value = if matches!(field, Field::Password) {
                        &*value
                    } else {
                        value.trim()
                    };
                    value != field.text(config).as_ref()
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
                password: self.value(Field::Password, cx).to_string(),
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
    pub(super) fn settings_webdav_connection(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = settings_common::owner_state(&self.owner, cx) else {
            return div().into_any_element();
        };
        let disabled = state.webdav.saving;
        let language = self.language;
        let label = |zh, en| tr(language, zh, en);
        let form = &self.webdav;
        let text = |field: Field| {
            let label = field.label(language);
            settings_column_field(label).child(
                Input::new(form.input(field))
                    .large()
                    .w_full()
                    .aria_label(label)
                    .disabled(disabled)
                    .when(matches!(field, Field::Password), |input| {
                        input.content_type(InputContentType::Password)
                    }),
            )
        };
        let modes = [ProxyMode::System, ProxyMode::None, ProxyMode::Custom];
        let selected = modes
            .iter()
            .position(|&mode| mode == form.options.proxy)
            .unwrap();
        settings_stack()
            .child(
                settings_toggle(cx, Switch::new("webdav-enabled"))
                    .label(label("启用 WebDAV 同步", "Enable WebDAV sync"))
                    .checked(form.options.enabled)
                    .disabled(disabled)
                    .on_change(cx.listener(|view, checked, _, cx| {
                        view.webdav.options.enabled = *checked;
                        view.webdav.validation_error = None;
                        cx.notify();
                    })),
            )
            .child(
                settings_columns()
                    .children([Field::Url, Field::RemoteDir, Field::Username, Field::Password].map(text)),
            )
            .child(
                settings_field(label("代理模式", "Proxy mode")).child(
                    TabBar::new("webdav-proxy-mode")
                        .w_full()
                        .min_w_0()
                        .large()
                        .h(px(visual::CONTROL_HEIGHT_LARGE))
                        .segmented()
                        .last_empty_space(div().w_0())
                        .selected_index(selected)
                        .on_click(cx.listener(move |view, index: &usize, _, cx| {
                            view.webdav.options.proxy = modes[*index];
                            view.webdav.validation_error = None;
                            cx.notify();
                        }))
                        .children(
                            [
                                label("系统代理", "System proxy"),
                                label("不使用代理", "No proxy"),
                                label("自定义代理", "Custom proxy"),
                            ]
                            .map(|label| {
                                Tab::new()
                                    .label(label)
                                    .text_size(px(visual::TEXT_BODY))
                                    .aria_label(label)
                                    .disabled(disabled)
                                    .flex_1()
                            }),
                        ),
                ),
            )
            .when(form.options.proxy == ProxyMode::Custom, |body| {
                body.child(text(Field::ProxyUrl))
            })
            .child(self.webdav_checkbox(
                "webdav-invalid-certs",
                label("允许无效的 TLS 证书", "Allow invalid TLS certificates"),
                form.options.accept_invalid_certs,
                disabled,
                |options, checked| options.accept_invalid_certs = checked,
                cx,
            ))
            .when(form.options.accept_invalid_certs, |body| {
                body.child(
                    Alert::warning(
                        "webdav-tls-warning",
                        label(
                            "跳过证书验证会让凭据和剪贴板数据面临拦截风险。仅在信任的服务器和网络上使用。",
                            "Skipping certificate verification can expose credentials and clipboard data. Use only with a trusted server and network.",
                        ),
                    )
                    .small()
                    .whitespace_normal(),
                )
            })
            .into_any_element()
    }

    pub(super) fn settings_webdav_selection(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = settings_common::owner_state(&self.owner, cx) else {
            return div().into_any_element();
        };
        let disabled = state.webdav.saving;
        let language = self.language;
        let label = |zh, en| tr(language, zh, en);
        let options = &self.webdav.options;
        let number = |field: Field| {
            let label = field.label(language);
            settings_column_field(label).child(settings_number_field(
                NumberInput::new(self.webdav.input(field))
                    .stepper(false)
                    .accessibility_label(label),
                disabled,
            ))
        };
        settings_stack()
            .child(
                settings_inline()
                    .child(self.webdav_checkbox(
                        "webdav-text",
                        label("文本", "Text"),
                        options.selection.text,
                        disabled,
                        |opts, value| opts.selection.text = value,
                        cx,
                    ))
                    .child(self.webdav_checkbox(
                        "webdav-images",
                        label("图片", "Images"),
                        options.selection.images,
                        disabled,
                        |opts, value| opts.selection.images = value,
                        cx,
                    ))
                    .child(self.webdav_checkbox(
                        "webdav-files",
                        label("文件", "Files"),
                        options.selection.files,
                        disabled,
                        |opts, value| opts.selection.files = value,
                        cx,
                    ))
                    .child(self.webdav_checkbox(
                        "webdav-settings",
                        label("可移植设置", "Portable settings"),
                        options.selection.settings,
                        disabled,
                        |opts, value| opts.selection.settings = value,
                        cx,
                    )),
            )
            .child(settings_columns().children([Field::ImageLimit, Field::FileLimit].map(number)))
            .child(settings_description(
                label(
                    "0 表示不限大小。连接凭据和本机设置不会同步。",
                    "0 means no size limit. Connection credentials and device-specific settings aren't synced.",
                ),
                cx,
            ))
            .child(
                settings_toggle(cx, Switch::new("webdav-auto-upload"))
                    .label(label("定时自动上传", "Automatic uploads"))
                    .checked(options.auto_sync)
                    .disabled(disabled)
                    .on_change(cx.listener(|view, checked, _, cx| {
                        view.webdav.options.auto_sync = *checked;
                        view.webdav.validation_error = None;
                        cx.notify();
                    })),
            )
            .child(number(Field::Interval))
            .child(settings_description(
                label(
                    "30–86400 秒；仅在启用同步时上传。",
                    "30–86400 seconds; uploads only while sync is enabled.",
                ),
                cx,
            ))
            .into_any_element()
    }

    fn webdav_checkbox(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        disabled: bool,
        set: fn(&mut WebDavOptions, bool),
        cx: &Context<Self>,
    ) -> Checkbox {
        settings_toggle(cx, Checkbox::new(id))
            .label(label)
            .checked(checked)
            .disabled(disabled)
            .on_change(cx.listener(move |view, checked, _, cx| {
                set(&mut view.webdav.options, *checked);
                view.webdav.validation_error = None;
                cx.notify();
            }))
    }
}

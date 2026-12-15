use super::super::settings_fields::label_with_tooltip;
use super::*;
use gpui_kit::component::{input::InputContentType, tooltip::Tooltip};

impl Field {
    fn connection_hint(self, language: LanguagePreference) -> Option<&'static str> {
        match self {
            Self::Url => Some(tr(
                language,
                "默认使用有效证书的 HTTPS。局域网 HTTP（如 http://192.168.1.10/dav/）须在保存时确认风险。请勿在地址中包含凭据、查询参数或片段。",
                "Use HTTPS with a trusted certificate. LAN HTTP (e.g. http://192.168.1.10/dav/) requires confirmation when saving. Omit credentials, queries and fragments.",
            )),
            Self::Passphrase => Some(tr(
                language,
                "所有设备使用同一口令。去掉首尾空白后至少 12 个字符，不能与登录密码相同。口令遗失后无法恢复已加密的数据，只能在新的空目录重新同步。",
                "Use the same passphrase on every device. It must differ from your login password and contain at least 12 characters excluding outer spaces. If you lose it, encrypted data cannot be recovered. Start over in a new, empty remote directory.",
            )),
            _ => None,
        }
    }
}

impl SettingsWindowView {
    pub(in crate::ui) fn settings_webdav_connection_items(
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
            Field::Passphrase,
        ];
        let fields = connection.map(|field| (field, form.input(field).clone()));
        let enabled = form.options.enabled;
        let lan_http = is_lan_http_url(&form.value(Field::Url, cx));
        let mut items = Vec::new();
        if owner.webdav.config.legacy_warning {
            let warning = label(
                "旧版同步可能已上传明文凭据。请更换 WebDAV 密码、翻译密钥和代理密码。旧数据不会自动删除；请在下方清理后，手动清空服务器版本历史和回收站。",
                "Older versions may have uploaded unencrypted credentials. Rotate your WebDAV password, translation keys and proxy credentials. Old data is not deleted automatically. After cleanup below, clear server version history and trash manually.",
            );
            items.push(
                SettingItem::render(move |_, _, _| {
                    Alert::warning("webdav-legacy-warning", warning)
                        .small()
                        .whitespace_normal()
                })
                .keywords([
                    "旧版",
                    "Legacy",
                    "密码",
                    "Password",
                    "凭据",
                    "Credentials",
                ]),
            );
        }
        items.extend([
            self.setting(
                ("启用 WebDAV 同步", "Enable WebDAV sync"),
                SettingField::switch(
                    move |_| enabled,
                    Self::change_webdav_draft(cx, |form, value| form.options.enabled = value),
                ),
            )
            .disabled(saving),
            SettingItem::render(move |options, window, cx| {
                settings_form(options).children(fields.iter().map(|&(field, ref input)| {
                    let input =
                        settings_common::draft_state(input, options.is_disabled(), window, cx);
                    let (zh, en) = field.label();
                    let title = label(zh, en);
                    let row = match field.connection_hint(language) {
                        Some(hint) => settings_field().label_fn(move |_, cx| {
                            label_with_tooltip(title, cx, move |window, cx| {
                                Tooltip::new(hint)
                                    .max_w(rems(24.))
                                    .whitespace_normal()
                                    .build(window, cx)
                            })
                            .aria_description(hint)
                        }),
                        None => settings_field().label(title),
                    };
                    row.child(
                        form_control(Input::new(&input), options.size())
                            .aria_label(title)
                            .disabled(options.is_disabled())
                            .when(field.masked(), |input| {
                                input.content_type(InputContentType::Password)
                            }),
                    )
                }))
            })
            .keywords(
                connection
                    .map(Field::label)
                    .into_iter()
                    .flat_map(|(zh, en)| [zh, en])
                    .chain([
                        "TLS",
                        "HTTPS",
                        "HTTP",
                        "局域网",
                        "LAN",
                        "证书",
                        "Certificate",
                    ]),
            )
            .disabled(saving),
        ]);
        if lan_http {
            let warning = label(
                "局域网 HTTP 不加密连接，登录凭据可能泄露。仅直连，不使用应用代理。建议改用 HTTPS。",
                "LAN HTTP can expose login credentials. Connections are direct, without an app proxy. Use HTTPS when possible.",
            );
            items.push(
                SettingItem::render(move |_, _, _| {
                    Alert::warning("webdav-http-warning", warning)
                        .small()
                        .whitespace_normal()
                })
                .keywords([
                    "HTTP",
                    "局域网",
                    "LAN",
                    "代理模式",
                    "Proxy mode",
                    "服务器 URL",
                    "Server URL",
                ]),
            );
            return items;
        }
        items.push(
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
        );
        if form.options.proxy == ProxyMode::Custom {
            let input = form.input(Field::ProxyUrl).clone();
            let (zh, en) = Field::ProxyUrl.label();
            items.push(
                self.setting(
                    (zh, en),
                    SettingField::render(move |options, window, cx| {
                        let input =
                            settings_common::draft_state(&input, options.is_disabled(), window, cx);
                        form_control(Input::new(&input), options.size())
                            .aria_label(label(zh, en))
                            .content_type(InputContentType::Password)
                            .disabled(options.is_disabled())
                            .w_full()
                    }),
                )
                .layout(Axis::Vertical)
                .disabled(saving),
            );
        }
        items
    }
}

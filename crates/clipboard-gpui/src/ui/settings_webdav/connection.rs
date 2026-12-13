use super::super::settings_common::settings_description;
use super::*;
use gpui_kit::component::input::InputContentType;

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
            SettingItem::render(move |options, _, cx| {
                let inputs = settings_form(options).children(fields.iter().map(|&(field, ref input)| {
                    let (zh, en) = field.label();
                    let title = label(zh, en);
                    settings_field().label(title).child(
                        form_control(Input::new(input), options.size())
                            .aria_label(title)
                            .disabled(options.is_disabled())
                            .when(field.masked(), |input| {
                                input.content_type(InputContentType::Password)
                            }),
                    )
                }));
                v_flex().w_full().min_w_0().gap_2().child(inputs).child(
                    settings_description(
                        label(
                            "仅支持证书有效的 HTTPS。所有设备需使用同一加密口令（至少 12 个字符，不能与登录密码相同）。口令遗失后数据无法恢复，只能在新的空目录开始同步。",
                            "HTTPS with a trusted certificate is required. Use the same passphrase on every device: at least 12 characters, different from your login password. If lost, encrypted data cannot be recovered. Start over in a new, empty remote directory.",
                        ),
                        cx,
                    ),
                )
            })
            .keywords(
                connection
                    .map(Field::label)
                    .into_iter()
                    .flat_map(|(zh, en)| [zh, en])
                    .chain(["TLS", "证书", "Certificate"]),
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
        ]);
        if form.options.proxy == ProxyMode::Custom {
            let input = form.input(Field::ProxyUrl).clone();
            let (zh, en) = Field::ProxyUrl.label();
            items.push(
                self.setting(
                    (zh, en),
                    SettingField::render(move |options, _, _| {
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

use super::super::settings_common::{owner_state, settings_description};
use super::super::settings_fields::{
    labeled_radios, paired_columns, settings_actions, settings_field, settings_form,
};
use super::super::settings_kit::{checkbox_tile, switch_tile, tiles_item};
use super::super::translation_events::{TranslationUi, translation_error};
use super::super::*;
use super::{Field, TranslationForm, proxy_label};
use clipboard_platform::translation::{TranslationProvider, selection_supported};
use clipboard_platform::{TranslationSource, http_proxy::ProxyMode};
use gpui_kit::component::{
    input::InputContentType,
    select::Select,
    setting::{SettingField, SettingItem},
};

impl SettingsWindowView {
    /// Enable and history switches as tiles.
    pub(in crate::ui) fn settings_translation_toggle_items(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let form = &self.translation;
        let saving = owner.translation.saving;
        let language = self.language;
        let enabled = form.enabled;
        let record = form.record_translation;
        let set_enabled = Self::change_translation_draft(cx, |form, value| form.enabled = value);
        let set_record =
            Self::change_translation_draft(cx, |form, value| form.record_translation = value);
        vec![tiles_item(
            &[
                "翻译开关",
                "Translation switches",
                "启用翻译",
                "Enable translation",
                "将复制的译文保存到历史记录",
                "Save copied translations to history",
            ],
            move |options, _, cx| {
                let set_enabled = set_enabled.clone();
                let set_record = set_record.clone();
                paired_columns([
                    switch_tile(
                        "settings-translation-enabled",
                        tr(language, "启用翻译", "Enable translation"),
                        None,
                        enabled,
                        saving || options.is_disabled(),
                        options.size(),
                        move |checked, _, cx| set_enabled(*checked, cx),
                        cx,
                    ),
                    checkbox_tile(
                        "settings-translation-record",
                        tr(
                            language,
                            "将复制的译文保存到历史记录",
                            "Save copied translations to history",
                        ),
                        None,
                        record,
                        saving || options.is_disabled(),
                        options.size(),
                        move |checked, _, cx| set_record(*checked, cx),
                        cx,
                    ),
                ])
            },
        )]
    }

    pub(in crate::ui) fn settings_translation_service_items(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let form = &self.translation;
        let saving = owner.translation.saving;
        let language = self.language;
        let provider_select = form.provider_select.clone();
        let provider_label_text = tr(language, "翻译服务", "Translation provider");
        let proxy = form.proxy;
        let set_proxy = Self::change_translation_draft(cx, |form, value| form.proxy = value);
        let mut items = vec![
            SettingItem::render(move |options, _, _| {
                settings_form(options)
                    .child(
                        settings_field().label(provider_label_text).child(
                            Select::new(&provider_select)
                                .with_size(options.size())
                                .w_72()
                                .max_w_full()
                                .disabled(options.is_disabled())
                                .accessibility_label(provider_label_text)
                                .search_placeholder(tr(language, "搜索服务", "Search providers")),
                        ),
                    )
                    .child(
                        settings_field()
                            .label(tr(language, "代理模式", "Proxy mode"))
                            .child(
                                labeled_radios(
                                    "settings-translation-proxy",
                                    [ProxyMode::System, ProxyMode::None, ProxyMode::Custom]
                                        .map(|mode| (mode, proxy_label(mode, language))),
                                    proxy,
                                    options.size(),
                                    set_proxy.clone(),
                                )
                                .disabled(options.is_disabled()),
                            ),
                    )
            })
            .keywords(["翻译服务", "Translation provider", "代理模式", "Proxy mode"])
            .disabled(saving),
        ];
        let provider_fields: &[Field] = match form.provider {
            TranslationProvider::Microsoft | TranslationProvider::GoogleFree => &[],
            TranslationProvider::GoogleApi => &[Field::GoogleApiKey],
            TranslationProvider::Baidu => &[Field::BaiduAppId, Field::BaiduSecretKey],
            TranslationProvider::DeepLx => &[Field::DeepLxEndpoint],
            TranslationProvider::OpenAi => &[
                Field::OpenAiEndpoint,
                Field::OpenAiModel,
                Field::OpenAiApiKey,
            ],
        };
        // Provider changes can reuse a row index. Retain the input per credential
        // so a field can never inherit another credential's setter or text.
        items.extend(
            provider_fields
                .iter()
                .map(|&field| self.translation_text_item(field, saving)),
        );
        if form.proxy == ProxyMode::Custom {
            items.push(self.translation_text_item(Field::ProxyUrl, saving));
        }
        self.append_language_items(&mut items, saving, cx);
        items
    }

    fn append_language_items(
        &self,
        items: &mut Vec<SettingItem>,
        saving: bool,
        cx: &Context<Self>,
    ) {
        let form = &self.translation;
        let language = self.language;
        let automatic = form.automatic;
        items.push(
            self.setting(
                ("自动选择翻译语言", "Choose languages automatically"),
                SettingField::switch(
                    move |_| automatic,
                    Self::change_translation_draft(cx, |form, value| form.automatic = value),
                ),
            )
            .description(tr(
                language,
                "中文译成英语，其他语言译成中文。",
                "Chinese is translated into English; other languages are translated into Chinese.",
            ))
            .disabled(saving),
        );
        if !automatic {
            let fields = [
                (("源语言", "Source language"), form.source_select.clone()),
                (("目标语言", "Target language"), form.target_select.clone()),
            ];
            items.push(
                SettingItem::render(move |options, _, _| {
                    settings_form(options).children(fields.iter().map(|&((zh, en), ref select)| {
                        let label = tr(language, zh, en);
                        settings_field().label(label).child(
                            Select::new(select)
                                .with_size(options.size())
                                .w_72()
                                .max_w_full()
                                .disabled(options.is_disabled())
                                .accessibility_label(label)
                                .search_placeholder(tr(language, "搜索语言", "Search languages")),
                        )
                    }))
                })
                .keywords(["源语言", "Source language", "目标语言", "Target language"])
                .disabled(saving),
            );
        }
    }

    /// Selection-translation shortcut row.
    pub(in crate::ui) fn settings_translation_shortcut_items(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        vec![self.translation_shortcut_item(owner.translation.saving, cx)]
    }

    /// Save and test actions with their status.
    pub(in crate::ui) fn settings_translation_action_items(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        vec![self.translation_action_item(&owner.translation, cx)]
    }

    fn translation_text_item(&self, field: Field, saving: bool) -> SettingItem {
        let (zh, en) = field.label();
        let label = tr(self.language, zh, en);
        let input = self.translation.input(field).clone();
        self.setting(
            (zh, en),
            SettingField::render(move |options, _, _| {
                Input::new(&input)
                    .with_size(options.size())
                    .aria_label(label)
                    .disabled(options.is_disabled())
                    .w_full()
                    .when(options.layout() == Axis::Horizontal, |input| input.w_64())
                    .when(field.masked(), |input| {
                        input.content_type(InputContentType::Password)
                    })
            }),
        )
        .disabled(saving)
    }

    fn translation_shortcut_item(&self, saving: bool, cx: &Context<Self>) -> SettingItem {
        let language = self.language;
        let label = |zh, en| tr(language, zh, en);
        let title = ("划词翻译快捷键", "Translate selection shortcut");
        if !selection_supported() {
            return self
                .setting(
                    title,
                    SettingField::render(move |_, _, _| {
                        Alert::warning(
                            "translation-selection-unavailable",
                            tr(
                                language,
                                "当前桌面会话不支持划词翻译（Wayland 下不可用）；仍可翻译历史记录文本。",
                                "Translation of text selected in other apps is unavailable in this desktop session (including Wayland). You can still translate history text.",
                            ),
                        )
                        .small()
                        .whitespace_normal()
                    }),
                )
                .layout(Axis::Vertical);
        }
        let editing = self.shortcut_editing == Some(ShortcutTarget::Translation);
        let listening = self.translation_shortcut_listening();
        let shortcut_error = if editing {
            self.shortcut_capture_error.clone()
        } else {
            None
        };
        let shortcut = self.translation.selection_shortcut.clone();
        let record_label = if listening {
            label("取消录制", "Cancel recording")
        } else {
            label("录制快捷键", "Record shortcut")
        };
        let clear_label = label("清除", "Clear");
        let unset = label("未设置", "Not set");
        let panel = self.shortcut_listen_renderer("translation-shortcut-recorder", language, cx);
        let settings = cx.weak_entity();
        self.setting(
            title,
            SettingField::render(move |options, _, cx| {
                let record = settings.clone();
                let clear = settings.clone();
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(shortcut_binding_display(&shortcut, unset))
                            .child(
                                ButtonGroup::new("translation-shortcut-actions")
                                    .small()
                                    .disabled(options.is_disabled())
                                    .child(
                                        Button::new("translation-shortcut-record")
                                            .outline()
                                            .label(record_label)
                                            .on_click(move |_, window, cx| {
                                                let _ = record.update(cx, |view, cx| {
                                                    if view.translation_shortcut_listening() {
                                                        view.cancel_shortcut_edit(cx);
                                                    } else {
                                                        view.shortcut_editing =
                                                            Some(ShortcutTarget::Translation);
                                                        view.start_shortcut_recording(window, cx);
                                                    }
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("translation-shortcut-clear")
                                            .ghost()
                                            .label(clear_label)
                                            .disabled(shortcut.trim().is_empty())
                                            .on_click(move |_, _, cx| {
                                                let _ = clear.update(cx, |view, cx| {
                                                    view.translation.selection_shortcut.clear();
                                                    if view.shortcut_editing
                                                        == Some(ShortcutTarget::Translation)
                                                    {
                                                        view.cancel_shortcut_edit(cx);
                                                    }
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                            ),
                    )
                    .when(listening, |body| body.child(panel(cx)))
                    .when_some(shortcut_error.clone(), |body, error| {
                        body.child(Alert::error("translation-shortcut-error", error).small().whitespace_normal())
                    })
            }),
        )
        .layout(Axis::Vertical)
        .disabled(saving)
        .description(if cfg!(target_os = "linux") {
            label(
                "清除后关闭快捷键。仅在启用翻译并保存后生效；使用快捷键后，先预览划词文本，再确认翻译。",
                "Clear the shortcut to turn it off. It works after you save with translation enabled. After using it, review the selected text before confirming translation.",
            )
        } else {
            label(
                "清除后关闭快捷键。仅在启用翻译并保存后生效。",
                "Clear it to turn the shortcut off. It works only after you save with translation enabled.",
            )
        })
    }

    fn translation_action_item(&self, state: &TranslationUi, cx: &Context<Self>) -> SettingItem {
        let label = |zh, en| tr(self.language, zh, en);
        let busy = state.busy();
        let dirty = self.translation.dirty(&state.config, cx);
        let listening = self.translation_shortcut_listening();
        let save_error = state.settings_error.clone();
        let test_error = state.test_error.filter(|_| !dirty).map(|error| {
            format!(
                "{}: {}",
                label("翻译测试失败", "Translation test failed"),
                translation_error(self.language, error),
            )
        });
        let status = if state.saving {
            Some(label("正在保存翻译设置…", "Saving translation settings…"))
        } else if busy {
            Some(label("正在翻译…", "Translating…"))
        } else if dirty {
            Some(label(
                "请先保存更改，再测试翻译。",
                "Save changes before testing translation.",
            ))
        } else {
            None
        };
        let description = label(
            "仅发送您主动提交的文本。测试会发送“Hello”。",
            "Only text you explicitly submit is sent. A test sends “Hello”.",
        );
        let save_label = label("保存翻译设置", "Save translation settings");
        let test_label = label("测试翻译", "Test translation");
        let settings = cx.weak_entity();
        SettingItem::render(move |options, _, cx| {
            let save = settings.clone();
            let test = settings.clone();
            v_flex()
                .w_full()
                .gap_2()
                .child(settings_description(description, cx))
                .when_some(status, |body, status| {
                    body.child(settings_description(status, cx))
                })
                .when_some(save_error.clone(), |body, error| {
                    body.child(
                        Alert::error("translation-save-error", error)
                            .small()
                            .whitespace_normal(),
                    )
                })
                .when_some(test_error.clone(), |body, error| {
                    body.child(
                        Alert::error("translation-test-error", error)
                            .small()
                            .whitespace_normal(),
                    )
                })
                .child(
                    settings_actions()
                        .child(
                            Button::new("translation-test")
                                .outline()
                                .with_size(options.size())
                                .label(test_label)
                                .disabled(busy || dirty || listening)
                                .on_click(move |_, _, cx| {
                                    let _ =
                                        test.update(cx, |view, cx| view.test_translation_form(cx));
                                }),
                        )
                        .child(
                            Button::new("translation-save")
                                .primary()
                                .with_size(options.size())
                                .label(save_label)
                                .disabled(busy || !dirty || listening)
                                .on_click(move |_, _, cx| {
                                    let _ =
                                        save.update(cx, |view, cx| view.save_translation_form(cx));
                                }),
                        ),
                )
        })
        .keywords([
            "保存翻译设置",
            "Save translation settings",
            "测试翻译",
            "Test translation",
        ])
    }

    fn change_translation_draft<T: 'static>(
        cx: &Context<Self>,
        set: impl Fn(&mut TranslationForm, T) + Clone + 'static,
    ) -> impl Fn(T, &mut App) + Clone + 'static {
        let settings = cx.weak_entity();
        move |value, cx| {
            let _ = settings.update(cx, |view, cx| {
                if owner_state(&view.owner, cx).is_some_and(|owner| !owner.translation.saving) {
                    set(&mut view.translation, value);
                    cx.notify();
                }
            });
        }
    }

    fn translation_shortcut_listening(&self) -> bool {
        self.shortcut_recording && self.shortcut_editing == Some(ShortcutTarget::Translation)
    }

    fn save_translation_form(&self, cx: &mut Context<Self>) {
        if self.translation_shortcut_listening() {
            return;
        }
        let _ = self.owner.update(cx, |owner, cx| {
            if !owner.translation.busy() && self.translation.dirty(&owner.translation.config, cx) {
                owner.configure_translation(self.translation.config(cx), cx);
            }
        });
    }

    fn test_translation_form(&self, cx: &mut Context<Self>) {
        if self.translation_shortcut_listening() {
            return;
        }
        let _ = self.owner.update(cx, |owner, cx| {
            if !owner.translation.busy() && !self.translation.dirty(&owner.translation.config, cx) {
                owner.start_translation(TranslationSource::Test, cx);
            }
        });
    }
}

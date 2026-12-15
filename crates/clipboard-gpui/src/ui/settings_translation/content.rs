use super::super::settings_common::{form_control, owner_state};
use super::super::settings_fields::{
    add_setting_keywords, responsive_row, segments, settings_field, settings_form,
    settings_primary_button,
};
use super::super::translation_events::{TranslationUi, translation_error};
use super::super::*;
use super::{Field, TranslationForm, proxy_label};
use clipboard_platform::translation::{TranslationProvider, selection_supported};
use clipboard_platform::{TranslationSource, http_proxy::ProxyMode};
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::{
    input::InputContentType,
    select::Select,
    setting::{SettingField, SettingItem},
};

fn translation_row() -> Div {
    h_flex()
        .min_w_0()
        .gap(px(visual::SPACE_2))
        .text_sm()
        .whitespace_nowrap()
}

impl SettingsWindowView {
    pub(in crate::ui) fn settings_translation_toggle_items(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let form = &self.translation;
        let saving = owner.translation.saving;
        let enabled = form.enabled;
        let record = form.record_translation;
        vec![
            self.setting(
                ("启用翻译", "Enable translation"),
                SettingField::switch(
                    move |_| enabled,
                    Self::change_translation_draft(cx, |form, value| form.enabled = value),
                ),
            )
            .disabled(saving),
            self.setting(
                (
                    "将复制的译文保存到历史记录",
                    "Save copied translations to history",
                ),
                SettingField::switch(
                    move |_| record,
                    Self::change_translation_draft(cx, |form, value| {
                        form.record_translation = value
                    }),
                ),
            )
            .disabled(saving),
        ]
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
            SettingItem::render(move |options, _, cx| {
                settings_form(options)
                    .child(
                        settings_field().label(provider_label_text).child(
                            form_control(Select::new(&provider_select), options.size())
                                .w_full()
                                .min_w_0()
                                .disabled(options.is_disabled())
                                .accessibility_label(provider_label_text)
                                .empty(move |_, _| {
                                    list_surface::search_empty(tr(
                                        language,
                                        "没有匹配的服务",
                                        "No matching providers",
                                    ))
                                })
                                .search_placeholder(tr(language, "搜索服务", "Search providers")),
                        ),
                    )
                    .child(
                        settings_field()
                            .label(tr(language, "代理模式", "Proxy mode"))
                            .child(segments(
                                "settings-translation-proxy",
                                [ProxyMode::System, ProxyMode::None, ProxyMode::Custom]
                                    .map(|mode| (mode, proxy_label(mode, language))),
                                proxy,
                                options.is_disabled(),
                                cx,
                                set_proxy.clone(),
                            )),
                    )
            })
            .keywords([
                "翻译服务",
                "Translation provider",
                "代理模式",
                "Proxy mode",
                "OpenAI Chat Completions",
                "OpenAI Responses",
                "Anthropic Messages",
                "Claude",
                "Gemini generateContent",
            ])
            .disabled(saving),
        ];
        let provider_fields: &[Field] = match form.provider {
            TranslationProvider::Microsoft | TranslationProvider::GoogleFree => &[],
            TranslationProvider::GoogleApi => &[Field::GoogleApiKey],
            TranslationProvider::Baidu => &[Field::BaiduAppId, Field::BaiduSecretKey],
            TranslationProvider::DeepLx => &[Field::DeepLxEndpoint],
            TranslationProvider::Llm(protocol) => &Field::llm(protocol),
        };
        // Provider changes can reuse a row index. Retain the input per credential
        // so a field can never inherit another credential's setter or text.
        items.extend(provider_fields.iter().map(|&field| match field {
            Field::Model(protocol) => self.translation_model_item(protocol, saving, cx),
            _ => self.translation_text_item(field, saving),
        }));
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
        let automatic_language = self.setting(
            ("自动选择翻译语言", "Choose languages automatically"),
            SettingField::switch(
                move |_| automatic,
                Self::change_translation_draft(cx, |form, value| form.automatic = value),
            ),
        );
        items.push(add_setting_keywords(
            automatic_language.disabled(saving),
            &[
                "中文译成英语，其他语言译成中文。",
                "Chinese is translated into English; other languages are translated into Chinese.",
            ],
        ));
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
                            form_control(Select::new(select), options.size())
                                .w_full()
                                .min_w_0()
                                .disabled(options.is_disabled())
                                .accessibility_label(label)
                                .empty(move |_, _| {
                                    list_surface::search_empty(tr(
                                        language,
                                        "没有匹配的语言",
                                        "No matching languages",
                                    ))
                                })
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
        vec![self.translation_action_item(&owner.translation, owner.global_shortcuts.pending, cx)]
    }

    fn translation_text_item(&self, field: Field, saving: bool) -> SettingItem {
        let (zh, en) = field.label();
        let label = tr(self.language, zh, en);
        let input = self.translation.input(field).clone();
        self.setting(
            (zh, en),
            SettingField::render(move |options, window, cx| {
                let input = settings_common::draft_state(&input, options.is_disabled(), window, cx);
                form_control(Input::new(&input), options.size())
                    .aria_label(label)
                    .disabled(options.is_disabled())
                    .map(|input| field.size_control(input, options.layout()))
                    .when(
                        matches!(field, Field::Endpoint(_) | Field::DeepLxEndpoint),
                        |input| input.content_type(InputContentType::Url),
                    )
                    .when(field.masked(), |input| {
                        input.content_type(InputContentType::Password)
                    })
                    .when(field.is_api_key(), |input| input.mask_toggle())
            }),
        )
        .disabled(saving)
    }

    fn translation_shortcut_item(&self, saving: bool, cx: &Context<Self>) -> SettingItem {
        let language = self.language;
        let label = move |zh, en| tr(language, zh, en);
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
                                "当前桌面会话无法读取选区，仍可翻译历史记录文本。",
                                "This desktop session cannot read selections. You can still translate history text.",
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
            owner_state(&self.owner, cx).and_then(|owner| owner.translation.shortcut_error.clone())
        };
        let wayland = crate::capabilities::wayland_session();
        let shortcut = SharedString::from(self.translation.selection_shortcut.as_str());
        let full_title = label(title.0, title.1);
        let short_title = label("快捷键", "Shortcut");
        let record_label = if listening {
            label("取消录制", "Cancel recording")
        } else {
            label("录制快捷键", "Record shortcut")
        };
        let clear_label = label("清除", "Clear");
        let unset = label("未设置", "Not set");
        let panel = self.shortcut_listen_renderer("translation-shortcut-recorder", language, cx);
        let settings = cx.weak_entity();
        SettingItem::render(move |options, window, cx| {
            let record = settings.clone();
            let clear = settings.clone();
            let empty = shortcut.trim().is_empty();
            let rem = window.rem_size();
            // Reserve space for the current Kbd before expanding the title and buttons.
            let binding_width = if empty {
                visual::toolbar_text_width(unset.into(), rem * 0.875, window, cx)
            } else {
                visual::toolbar_text_width(shortcut.clone(), rem * 0.75, window, cx) + rem * 0.5
            };
            let full_width = binding_width
                + px(2. * visual::SPACE_2)
                + rem
                    * match language {
                        LanguagePreference::Chinese => 16.,
                        LanguagePreference::English => 26.,
                    };
            let (row, compact) = responsive_row(
                "translation-shortcut-row",
                translation_row(),
                full_width,
                window,
                cx,
            );
            let action = |id: &'static str, caption: &'static str, icon: Icon| {
                form_control(Button::new(id), options.size())
                    .accessibility_label(caption)
                    .when(compact, |button| {
                        button
                            .w(px(visual::CONTROL_HEIGHT))
                            .icon(icon)
                            .tooltip(caption)
                    })
                    .when(!compact, |button| button.label(caption))
            };
            let record_icon = if listening {
                KitIcon::X
            } else {
                KitIcon::Keyboard
            };
            let buttons = ButtonGroup::new("translation-shortcut-actions")
                .ml_auto()
                .flex_none()
                .outline()
                .disabled(options.is_disabled())
                .child(
                    action(
                        "translation-shortcut-record",
                        record_label,
                        Icon::new(record_icon),
                    )
                    .on_click(move |_, window, cx| {
                        let _ = record.update(cx, |view, cx| {
                            if view.translation_shortcut_listening() {
                                view.cancel_shortcut_edit(cx);
                            } else {
                                view.shortcut_editing = Some(ShortcutTarget::Translation);
                                view.start_shortcut_recording(window, cx);
                            }
                        });
                    }),
                )
                .child(
                    action(
                        "translation-shortcut-clear",
                        clear_label,
                        Icon::new(IconName::Delete),
                    )
                    .disabled(empty)
                    .on_click(move |_, _, cx| {
                        let _ = clear.update(cx, |view, cx| {
                            view.translation.selection_shortcut.clear();
                            if view.shortcut_editing == Some(ShortcutTarget::Translation) {
                                view.cancel_shortcut_edit(cx);
                            }
                            cx.notify();
                        });
                    }),
                );
            v_flex()
                .w_full()
                .gap(px(visual::SPACE_2))
                .child(
                    row.child(if compact { short_title } else { full_title })
                        .child(shortcut_binding_display(&shortcut, unset))
                        .child(buttons),
                )
                .when(listening, |body| body.child(panel(cx)))
                .when(wayland, |body| {
                    body.child(div().whitespace_normal().text_color(cx.theme().muted_foreground).child(label(
                        "Wayland 需要桌面授权和主选区支持。以系统分配的快捷键为准，确认原文后才会发送。",
                        "Wayland requires desktop permission and primary selection support. Use the shortcut assigned by your desktop and confirm the text before sending.",
                    )))
                })
                .when_some(shortcut_error.clone(), |body, error| {
                    body.child(
                        Alert::error("translation-shortcut-error", error)
                            .small()
                            .whitespace_normal(),
                    )
                })
        })
        .keywords([title.0, title.1])
        .disabled(saving)
    }

    fn translation_action_item(
        &self,
        state: &TranslationUi,
        shortcuts_pending: bool,
        cx: &Context<Self>,
    ) -> SettingItem {
        let language = self.language;
        let label = |zh, en| tr(language, zh, en);
        let busy = state.busy();
        let dirty = self.translation.dirty(&state.config, cx);
        let can_save = dirty || state.shortcut_error.is_some();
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
            Some(label("保存中…", "Saving…"))
        } else if busy {
            Some(label("翻译中…", "Translating…"))
        } else if dirty {
            Some(label("未保存", "Unsaved"))
        } else {
            None
        };
        let test_hint = label(
            "向翻译服务发送“Hello”",
            "Send “Hello” to the translation provider",
        );
        let save_label = label("保存翻译设置", "Save translation settings");
        let short_save = label("保存", "Save");
        let test_label = label("测试翻译", "Test translation");
        let settings = cx.weak_entity();
        SettingItem::render(move |options, window, cx| {
            let save = settings.clone();
            let test = settings.clone();
            let full_width = window.rem_size()
                * match language {
                    LanguagePreference::Chinese => 18.,
                    LanguagePreference::English => 28.,
                };
            let (row, compact) = responsive_row(
                "translation-action-row",
                translation_row(),
                full_width,
                window,
                cx,
            );
            v_flex()
                .w_full()
                .gap(px(visual::SPACE_2))
                .child(
                    row.child(
                        form_control(Button::new("translation-test").outline(), options.size())
                            .label(test_label)
                            .tooltip(test_hint)
                            .disabled(busy || dirty || listening)
                            .on_click(move |_, _, cx| {
                                let _ = test.update(cx, |view, cx| view.test_translation_form(cx));
                            }),
                    )
                    .when_some(status, |row, status| {
                        row.child(div().text_color(cx.theme().muted_foreground).child(status))
                    })
                    .child(
                        form_control(
                            settings_primary_button(
                                "translation-save",
                                busy || shortcuts_pending || !can_save || listening,
                                cx,
                            ),
                            options.size(),
                        )
                        .ml_auto()
                        .accessibility_label(save_label)
                        .label(if compact { short_save } else { save_label })
                        .when(compact, |button| button.tooltip(save_label))
                        .on_click(move |_, _, cx| {
                            let _ = save.update(cx, |view, cx| view.save_translation_form(cx));
                        }),
                    ),
                )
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
            if !owner.translation.busy()
                && (self.translation.dirty(&owner.translation.config, cx)
                    || owner.translation.shortcut_error.is_some())
            {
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

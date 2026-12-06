use super::super::settings_common::{
    owner_state, settings_column_field, settings_columns, settings_description, settings_field,
    settings_inline, settings_shortcut_row, settings_stack, settings_toggle,
};
use super::super::*;
use super::{Field, TranslationForm};
use clipboard_platform::translation::{TranslationProvider, selection_supported};
use clipboard_platform::{TranslationSource, http_proxy::ProxyMode};
use gpui_kit::component::input::InputContentType;
use gpui_kit::component::switch::Switch;

impl SettingsWindowView {
    pub(in crate::ui) fn settings_translation_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return div().into_any_element();
        };
        let state = &owner.translation;
        let language = self.language;
        let label = |zh, en| tr(language, zh, en);
        let form = &self.translation;
        let busy = state.busy();
        let saving = state.saving;
        let dirty = form.dirty(&state.config, cx);
        let available = selection_supported();
        let save_error = state.settings_error.clone();
        let test_error = state.test_error.filter(|_| !dirty).map(|error| {
            format!(
                "{}: {}",
                label("翻译测试失败", "Translation test failed"),
                super::super::translation_events::translation_error(language, error),
            )
        });
        let status = if saving {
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
        let provider_fields: &[Field] = match form.provider.value(cx) {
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
        let text = |field: Field| {
            let label = field.label(language);
            settings_column_field(label).child(
                Input::new(form.input(field))
                    .large()
                    .w_full()
                    .aria_label(label)
                    .disabled(saving)
                    .when(field.masked(), |input| {
                        input.content_type(InputContentType::Password)
                    }),
            )
        };
        let provider = label("翻译服务", "Translation provider");
        let proxy = label("代理模式", "Proxy mode");
        let source = label("源语言", "Source language");
        let target = label("目标语言", "Target language");
        let listening =
            self.shortcut_recording && self.shortcut_editing == Some(ShortcutTarget::Translation);
        let shortcut_error = (self.shortcut_editing == Some(ShortcutTarget::Translation))
            .then(|| self.shortcut_capture_error.clone())
            .flatten();
        let shortcut = form.selection_shortcut.clone();
        settings_stack()
            .child(
                settings_inline().justify_between().child(self.translation_toggle(
                    "translation-enabled",
                    label("启用翻译", "Enable translation"),
                    form.enabled,
                    saving,
                    |form, checked| form.enabled = checked,
                    cx,
                )).child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap(px(visual::SPACE_2))
                        .child(
                            Button::new("translation-save")
                                .primary()
                                .label(label("保存翻译设置", "Save translation settings"))
                                .disabled(busy || !dirty || listening)
                                .on_click(cx.listener(|view, _, _, cx| view.save_translation_form(cx))),
                        )
                        .child(
                            Button::new("translation-test")
                                .outline()
                                .label(label("测试翻译", "Test translation"))
                                .disabled(busy || dirty || listening)
                                .on_click(cx.listener(|view, _, _, cx| view.test_translation_form(cx))),
                        ),
                ),
            )
            .child(settings_description(
                label(
                    "仅发送您主动提交的文本。测试会发送“Hello”。",
                    "Only text you explicitly submit is sent. A test sends “Hello”.",
                ),
                cx,
            ))
            .child(
                settings_columns()
                    .child(settings_column_field(provider).child(form.provider.control(provider, saving)))
                    .child(settings_column_field(proxy).child(form.proxy.control(proxy, saving))),
            )
            .when(!provider_fields.is_empty(), |body| {
                body.child(settings_columns().children(provider_fields.iter().copied().map(text)))
            })
            .when(form.proxy.value(cx) == ProxyMode::Custom, |body| {
                body.child(text(Field::ProxyUrl))
            })
            .child(settings_inline().child(self.translation_toggle(
                "translation-automatic",
                label("自动选择翻译语言", "Choose languages automatically"),
                form.automatic,
                saving,
                |form, checked| form.automatic = checked,
                cx,
            )).child(self.translation_toggle(
                "translation-record",
                label("将复制的译文保存到历史记录", "Save copied translations to history"),
                form.record_translation,
                saving,
                |form, checked| form.record_translation = checked,
                cx,
            )))
            .when(form.automatic, |body| {
                body.child(settings_description(
                    label(
                        "中文译成英语，其他语言译成中文。",
                        "Chinese is translated into English; other languages are translated into Chinese.",
                    ),
                    cx,
                ))
            })
            .when(!form.automatic, |body| {
                body.child(
                    settings_columns()
                        .child(settings_column_field(source).child(form.source.control(source, saving)))
                        .child(settings_column_field(target).child(form.target.control(target, saving))),
                )
            })
            .when(available, |body| {
                body.child(settings_field(label("划词翻译快捷键", "Translate selection shortcut")).child(
                    settings_shortcut_row()
                        .child(shortcut_binding_display(&shortcut, label("未设置", "Not set")))
                        .child(
                            Button::new("translation-shortcut-record")
                                .outline()
                                .small()
                                .label(if listening {
                                    label("取消录制", "Cancel recording")
                                } else {
                                    label("录制快捷键", "Record shortcut")
                                })
                                .disabled(saving)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.shortcut_editing == Some(ShortcutTarget::Translation)
                                        && this.shortcut_recording
                                    {
                                        this.shortcut_editing = None;
                                        this.shortcut_recording = false;
                                        this.shortcut_capture_error = None;
                                        cx.notify();
                                    } else {
                                        this.shortcut_editing = Some(ShortcutTarget::Translation);
                                        this.start_shortcut_recording(window, cx);
                                    }
                                })),
                        )
                        .child(
                            Button::new("translation-shortcut-clear")
                                .ghost()
                                .small()
                                .label(label("清除", "Clear"))
                                .disabled(saving || shortcut.trim().is_empty())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.translation.selection_shortcut.clear();
                                    if this.shortcut_editing == Some(ShortcutTarget::Translation) {
                                        this.shortcut_editing = None;
                                        this.shortcut_recording = false;
                                        this.shortcut_capture_error = None;
                                    }
                                    cx.notify();
                                })),
                        ),
                ))
                .when(listening, |body| {
                    body.child(self.shortcut_listen_panel(
                        "translation-shortcut-recorder",
                        language,
                        cx,
                    ))
                })
                .when_some(shortcut_error, |body, error| {
                    body.child(Alert::error("translation-shortcut-error", error).small().whitespace_normal())
                })
                .child(settings_description(
                    label(
                        "清除后关闭快捷键。仅在启用翻译并保存后生效。",
                        "Clear it to turn the shortcut off. It works only after you save with translation enabled.",
                    ),
                    cx,
                ))
                .when(cfg!(target_os = "linux"), |body| {
                    body.child(settings_description(
                        label(
                            "划词后先预览文本，再确认翻译。",
                            "After using the shortcut, review the selected text before confirming translation.",
                        ),
                        cx,
                    ))
                })
            })
            .when(!available, |body| {
                body.child(settings_description(
                    label(
                        "当前桌面会话不支持划词翻译（Wayland 下不可用）；仍可翻译历史记录文本。",
                        "Translation of text selected in other apps is unavailable in this desktop session (including Wayland). You can still translate history text.",
                    ),
                    cx,
                ))
            })
            .when_some(status, |body, status| body.child(settings_description(status, cx)))
            .when_some(save_error, |body, error| {
                body.child(Alert::error("translation-save-error", error).small().whitespace_normal())
            })
            .when_some(test_error, |body, error| {
                body.child(Alert::error("translation-test-error", error).small().whitespace_normal())
            })
            .into_any_element()
    }

    fn translation_toggle(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        disabled: bool,
        set: fn(&mut TranslationForm, bool),
        cx: &Context<Self>,
    ) -> Switch {
        settings_toggle(cx, Switch::new(id))
            .label(label)
            .checked(checked)
            .disabled(disabled)
            .on_change(cx.listener(move |view, checked, _, cx| {
                set(&mut view.translation, *checked);
                cx.notify();
            }))
    }

    fn save_translation_form(&self, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |owner, cx| {
            if !owner.translation.busy() && self.translation.dirty(&owner.translation.config, cx) {
                owner.configure_translation(self.translation.config(cx), cx);
            }
        });
    }

    fn test_translation_form(&self, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |owner, cx| {
            if !owner.translation.busy() && !self.translation.dirty(&owner.translation.config, cx) {
                owner.start_translation(TranslationSource::Test, cx);
            }
        });
    }
}

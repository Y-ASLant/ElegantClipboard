use super::settings_common::{
    owner_state, settings_column_field, settings_columns, settings_description, settings_field,
    settings_inline, settings_stack, settings_toggle,
};
use super::*;
use clipboard_platform::translation::{
    TranslationConfig, TranslationLanguage, TranslationProvider, selection_supported,
};
use clipboard_platform::{TranslationSource, http_proxy::ProxyMode};
use gpui_kit::component::{
    IndexPath,
    input::InputContentType,
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectEvent, SelectState},
    switch::Switch,
};

#[derive(Clone, Copy)]
enum Field {
    DeepLxEndpoint,
    GoogleApiKey,
    BaiduAppId,
    BaiduSecretKey,
    OpenAiEndpoint,
    OpenAiApiKey,
    OpenAiModel,
    ProxyUrl,
    SelectionShortcut,
}

impl Field {
    const ALL: [Self; 9] = [
        Self::DeepLxEndpoint,
        Self::GoogleApiKey,
        Self::BaiduAppId,
        Self::BaiduSecretKey,
        Self::OpenAiEndpoint,
        Self::OpenAiApiKey,
        Self::OpenAiModel,
        Self::ProxyUrl,
        Self::SelectionShortcut,
    ];

    fn saved(self, config: &TranslationConfig) -> &str {
        match self {
            Self::DeepLxEndpoint => &config.deeplx_endpoint,
            Self::GoogleApiKey => &config.google_api_key,
            Self::BaiduAppId => &config.baidu_app_id,
            Self::BaiduSecretKey => &config.baidu_secret_key,
            Self::OpenAiEndpoint => &config.openai_endpoint,
            Self::OpenAiApiKey => &config.openai_api_key,
            Self::OpenAiModel => &config.openai_model,
            Self::ProxyUrl => &config.proxy_url,
            Self::SelectionShortcut => &config.selection_shortcut,
        }
    }

    fn label(self, language: LanguagePreference) -> &'static str {
        let (zh, en) = match self {
            Self::DeepLxEndpoint => ("DeepLX 接口地址", "DeepLX endpoint"),
            Self::GoogleApiKey => ("Google API 密钥", "Google API key"),
            Self::BaiduAppId => ("百度应用 ID", "Baidu App ID"),
            Self::BaiduSecretKey => ("百度密钥", "Baidu secret key"),
            Self::OpenAiEndpoint => ("OpenAI 接口地址", "OpenAI endpoint"),
            Self::OpenAiApiKey => ("OpenAI API 密钥", "OpenAI API key"),
            Self::OpenAiModel => ("OpenAI 模型", "OpenAI model"),
            Self::ProxyUrl => ("代理 URL", "Proxy URL"),
            Self::SelectionShortcut => ("划词翻译快捷键", "Translate selection shortcut"),
        };
        tr(language, zh, en)
    }

    fn masked(self) -> bool {
        matches!(
            self,
            Self::GoogleApiKey
                | Self::BaiduAppId
                | Self::BaiduSecretKey
                | Self::OpenAiApiKey
                | Self::ProxyUrl
        )
    }
}

#[derive(Clone)]
struct Choice {
    index: usize,
    title: SharedString,
}

impl SearchableListItem for Choice {
    type Value = usize;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.index
    }
}

struct Picker<T: 'static> {
    choices: &'static [T],
    label: fn(T, LanguagePreference) -> &'static str,
    select: Entity<SelectState<SearchableVec<Choice>>>,
    _subscription: Subscription,
}

impl<T: Copy + Eq + 'static> Picker<T> {
    fn new(
        choices: &'static [T],
        value: T,
        label: fn(T, LanguagePreference) -> &'static str,
        language: LanguagePreference,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> Self {
        let selected = choices.iter().position(|&choice| choice == value).unwrap();
        let select = cx.new(|cx| {
            SelectState::new(
                Self::items(choices, label, language),
                Some(IndexPath::new(selected)),
                window,
                cx,
            )
        });
        let subscription = cx.subscribe_in(
            &select,
            window,
            |_, _, _: &SelectEvent<SearchableVec<Choice>>, _, cx| cx.notify(),
        );
        Self {
            choices,
            label,
            select,
            _subscription: subscription,
        }
    }

    fn items(
        choices: &[T],
        label: fn(T, LanguagePreference) -> &'static str,
        language: LanguagePreference,
    ) -> SearchableVec<Choice> {
        SearchableVec::new(
            choices
                .iter()
                .enumerate()
                .map(|(index, &value)| Choice {
                    index,
                    title: label(value, language).into(),
                })
                .collect::<Vec<_>>(),
        )
    }

    fn value(&self, cx: &App) -> T {
        self.choices[*self.select.read(cx).selected_value().unwrap()]
    }

    fn set(&self, value: T, window: &mut Window, cx: &mut App) {
        let selected = self
            .choices
            .iter()
            .position(|&choice| choice == value)
            .unwrap();
        self.select.update(cx, |select, cx| {
            if select.selected_value() != Some(&selected) {
                select.set_selected_value(&selected, window, cx);
            }
        });
    }

    fn sync_language(&self, language: LanguagePreference, window: &mut Window, cx: &mut App) {
        self.select.update(cx, |select, cx| {
            let selected = *select.selected_value().unwrap();
            select.set_items(Self::items(self.choices, self.label, language), window, cx);
            select.set_selected_value(&selected, window, cx);
        });
    }

    fn control(&self, label: &'static str, disabled: bool) -> Select<SearchableVec<Choice>> {
        Select::new(&self.select)
            .w_full()
            .h(px(visual::CONTROL_HEIGHT_LARGE))
            .disabled(disabled)
            .accessibility_label(label)
    }
}

fn provider_label(provider: TranslationProvider, language: LanguagePreference) -> &'static str {
    match provider {
        TranslationProvider::Microsoft => tr(language, "微软翻译", "Microsoft Translator"),
        TranslationProvider::GoogleFree => {
            tr(language, "谷歌翻译（免费）", "Google Translate (free)")
        }
        TranslationProvider::GoogleApi => tr(language, "谷歌翻译（API）", "Google Translate (API)"),
        TranslationProvider::Baidu => tr(language, "百度翻译", "Baidu Translate"),
        TranslationProvider::DeepLx => "DeepLX",
        TranslationProvider::OpenAi => tr(language, "OpenAI 兼容", "OpenAI-compatible"),
    }
}

fn proxy_label(proxy: ProxyMode, language: LanguagePreference) -> &'static str {
    match proxy {
        ProxyMode::System => tr(language, "系统代理", "System proxy"),
        ProxyMode::None => tr(language, "不使用代理", "No proxy"),
        ProxyMode::Custom => tr(language, "自定义代理", "Custom proxy"),
    }
}

fn language_label(value: TranslationLanguage, language: LanguagePreference) -> &'static str {
    use TranslationLanguage::*;
    let (zh, en) = match value {
        Auto => ("自动检测", "Detect automatically"),
        Chinese => ("中文", "Chinese"),
        English => ("英语", "English"),
        Japanese => ("日语", "Japanese"),
        Korean => ("韩语", "Korean"),
        Thai => ("泰语", "Thai"),
        French => ("法语", "French"),
        German => ("德语", "German"),
        Russian => ("俄语", "Russian"),
        Vietnamese => ("越南语", "Vietnamese"),
        Spanish => ("西班牙语", "Spanish"),
        Portuguese => ("葡萄牙语", "Portuguese"),
        Arabic => ("阿拉伯语", "Arabic"),
        Italian => ("意大利语", "Italian"),
    };
    tr(language, zh, en)
}

const SOURCES: [TranslationLanguage; TranslationLanguage::TARGETS.len() + 1] = {
    let mut choices = [TranslationLanguage::Auto; TranslationLanguage::TARGETS.len() + 1];
    let mut index = 0;
    while index < TranslationLanguage::TARGETS.len() {
        choices[index + 1] = TranslationLanguage::TARGETS[index];
        index += 1;
    }
    choices
};

pub(super) struct TranslationForm {
    pub(super) revision: u64,
    enabled: bool,
    automatic: bool,
    record_translation: bool,
    provider: Picker<TranslationProvider>,
    source: Picker<TranslationLanguage>,
    target: Picker<TranslationLanguage>,
    proxy: Picker<ProxyMode>,
    inputs: [Entity<InputState>; Field::ALL.len()],
    _input_changes: [Subscription; Field::ALL.len()],
}

impl TranslationForm {
    pub(super) fn new(
        config: &TranslationConfig,
        revision: u64,
        language: LanguagePreference,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> Self {
        let inputs = Field::ALL.map(|field| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(field.masked())
                    .default_value(field.saved(config).to_owned())
            })
        });
        let input_changes = std::array::from_fn(|i| {
            cx.subscribe_in(&inputs[i], window, |_, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        });
        Self {
            revision,
            enabled: config.enabled,
            automatic: config.automatic,
            record_translation: config.record_translation,
            provider: Picker::new(
                &TranslationProvider::ALL,
                config.provider,
                provider_label,
                language,
                window,
                cx,
            ),
            source: Picker::new(
                &SOURCES,
                config.source_language,
                language_label,
                language,
                window,
                cx,
            ),
            target: Picker::new(
                &TranslationLanguage::TARGETS,
                config.target_language,
                language_label,
                language,
                window,
                cx,
            ),
            proxy: Picker::new(
                &[ProxyMode::System, ProxyMode::None, ProxyMode::Custom],
                config.proxy,
                proxy_label,
                language,
                window,
                cx,
            ),
            inputs,
            _input_changes: input_changes,
        }
    }

    pub(super) fn sync_saved(
        &mut self,
        config: &TranslationConfig,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) {
        self.revision = revision;
        self.enabled = config.enabled;
        self.automatic = config.automatic;
        self.record_translation = config.record_translation;
        self.provider.set(config.provider, window, cx);
        self.source.set(config.source_language, window, cx);
        self.target.set(config.target_language, window, cx);
        self.proxy.set(config.proxy, window, cx);
        for field in Field::ALL {
            let value = field.saved(config);
            let input = self.input(field);
            if &*input.read(cx).value() != value {
                input.update(cx, |input, cx| {
                    input.set_value(value.to_owned(), window, cx)
                });
            }
        }
    }

    pub(super) fn sync_language(
        &self,
        language: LanguagePreference,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.provider.sync_language(language, window, cx);
        self.source.sync_language(language, window, cx);
        self.target.sync_language(language, window, cx);
        self.proxy.sync_language(language, window, cx);
    }

    fn input(&self, field: Field) -> &Entity<InputState> {
        &self.inputs[field as usize]
    }

    fn value(&self, field: Field, cx: &App) -> SharedString {
        self.input(field).read(cx).value()
    }

    fn dirty(&self, config: &TranslationConfig, cx: &App) -> bool {
        self.enabled != config.enabled
            || self.record_translation != config.record_translation
            || self.automatic != config.automatic
            || self.provider.value(cx) != config.provider
            || self.source.value(cx) != config.source_language
            || self.target.value(cx) != config.target_language
            || self.proxy.value(cx) != config.proxy
            || Field::ALL
                .into_iter()
                .any(|field| self.value(field, cx).trim() != field.saved(config).trim())
    }

    fn config(&self, cx: &App) -> TranslationConfig {
        let text = |field| self.value(field, cx).trim().to_owned();
        TranslationConfig {
            enabled: self.enabled,
            record_translation: self.record_translation,
            provider: self.provider.value(cx),
            automatic: self.automatic,
            source_language: self.source.value(cx),
            target_language: self.target.value(cx),
            deeplx_endpoint: text(Field::DeepLxEndpoint),
            google_api_key: text(Field::GoogleApiKey),
            baidu_app_id: text(Field::BaiduAppId),
            baidu_secret_key: text(Field::BaiduSecretKey),
            openai_endpoint: text(Field::OpenAiEndpoint),
            openai_api_key: text(Field::OpenAiApiKey),
            openai_model: text(Field::OpenAiModel),
            proxy: self.proxy.value(cx),
            proxy_url: text(Field::ProxyUrl),
            selection_shortcut: text(Field::SelectionShortcut),
        }
    }
}

impl SettingsWindowView {
    pub(super) fn settings_translation_content(&self, cx: &mut Context<Self>) -> AnyElement {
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
                super::translation_events::translation_error(language, error),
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
        let shortcut_example = if cfg!(target_os = "macos") {
            "Cmd+Shift+T"
        } else {
            "Ctrl+Alt+T"
        };
        settings_stack()
            .child(
                Alert::warning(
                    "translation-privacy",
                    label(
                        "只有您主动提交翻译的文本才会发送给所选服务。测试会发送示例文本“Hello”。",
                        "Only text you explicitly submit for translation is sent to the selected provider. A test sends the sample text “Hello”.",
                    ),
                )
                .small()
                .whitespace_normal(),
            )
            .child(self.translation_toggle(
                "translation-enabled",
                label("启用翻译", "Enable translation"),
                form.enabled,
                saving,
                |form, checked| form.enabled = checked,
                cx,
            ))
            .child(settings_field(provider).child(form.provider.control(provider, saving)))
            .when(!provider_fields.is_empty(), |body| {
                body.child(settings_columns().children(provider_fields.iter().copied().map(text)))
            })
            .child(settings_field(proxy).child(form.proxy.control(proxy, saving)))
            .when(form.proxy.value(cx) == ProxyMode::Custom, |body| {
                body.child(text(Field::ProxyUrl))
            })
            .child(self.translation_toggle(
                "translation-automatic",
                label("自动选择翻译语言", "Choose languages automatically"),
                form.automatic,
                saving,
                |form, checked| form.automatic = checked,
                cx,
            ))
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
            .child(self.translation_toggle(
                "translation-record",
                label("将复制的译文保存到历史记录", "Save copied translations to history"),
                form.record_translation,
                saving,
                |form, checked| form.record_translation = checked,
                cx,
            ))
            .when(available, |body| {
                let hint = label(
                    "留空则关闭快捷键。仅在启用翻译时生效。",
                    "Leave blank to turn off the shortcut. It only works when translation is enabled.",
                );
                let example = label("例如", "Example:");
                body.child(text(Field::SelectionShortcut))
                    .child(settings_description(format!("{example} {shortcut_example} · {hint}"), cx))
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
            .child(
                settings_inline()
                    .child(
                        Button::new("translation-save")
                            .primary()
                            .label(label("保存翻译设置", "Save translation settings"))
                            .disabled(busy || !dirty)
                            .on_click(cx.listener(|view, _, _, cx| view.save_translation_form(cx))),
                    )
                    .child(
                        Button::new("translation-test")
                            .outline()
                            .label(label("测试翻译", "Test translation"))
                            .disabled(busy || dirty)
                            .on_click(cx.listener(|view, _, _, cx| view.test_translation_form(cx))),
                    ),
            )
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

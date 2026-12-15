use super::list_surface::{ChoiceList, choice_index};
use super::settings_common::owner_state;
use super::settings_fields::{PROXY_URL_EXAMPLE, SettingLabel};
use super::*;
use clipboard_platform::http_proxy::ProxyMode;
use clipboard_platform::translation::{
    LlmConfig, LlmProtocol, TranslationConfig, TranslationLanguage, TranslationProvider,
};
use gpui_kit::component::searchable_list::SearchableListItem;
use gpui_kit::component::select::{SelectEvent, SelectState};

mod content;
mod models;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Field {
    DeepLxEndpoint,
    GoogleApiKey,
    BaiduAppId,
    BaiduSecretKey,
    Endpoint(LlmProtocol),
    ApiKey(LlmProtocol),
    Model(LlmProtocol),
    ProxyUrl,
}

impl Field {
    fn llm(protocol: LlmProtocol) -> [Self; 3] {
        [
            Self::Endpoint(protocol),
            Self::ApiKey(protocol),
            Self::Model(protocol),
        ]
    }

    fn all() -> impl Iterator<Item = Self> {
        let common = [
            Self::DeepLxEndpoint,
            Self::GoogleApiKey,
            Self::BaiduAppId,
            Self::BaiduSecretKey,
            Self::ProxyUrl,
        ];
        let models = TranslationProvider::ALL
            .into_iter()
            .filter_map(|provider| match provider {
                TranslationProvider::Llm(protocol) => Some(Self::llm(protocol)),
                _ => None,
            });
        common.into_iter().chain(models.flatten())
    }

    fn saved(self, config: &TranslationConfig) -> &str {
        match self {
            Self::DeepLxEndpoint => &config.deeplx_endpoint,
            Self::GoogleApiKey => &config.google_api_key,
            Self::BaiduAppId => &config.baidu_app_id,
            Self::BaiduSecretKey => &config.baidu_secret_key,
            Self::Endpoint(protocol) => &config.llm(protocol).endpoint,
            Self::ApiKey(protocol) => &config.llm(protocol).api_key,
            Self::Model(protocol) => &config.llm(protocol).model,
            Self::ProxyUrl => &config.proxy_url,
        }
    }

    fn label(self) -> SettingLabel {
        match self {
            Self::DeepLxEndpoint => ("DeepLX 接口地址", "DeepLX endpoint"),
            Self::GoogleApiKey => ("Google API 密钥", "Google API key"),
            Self::BaiduAppId => ("百度应用 ID", "Baidu App ID"),
            Self::BaiduSecretKey => ("百度密钥", "Baidu secret key"),
            Self::Endpoint(_) => ("接口地址", "API endpoint"),
            Self::ApiKey(_) => ("API 密钥", "API key"),
            Self::Model(_) => ("模型", "Model"),
            Self::ProxyUrl => ("代理 URL", "Proxy URL"),
        }
    }

    fn placeholder(self) -> &'static str {
        match self {
            Self::DeepLxEndpoint => "http://localhost:1188/translate",
            Self::GoogleApiKey => "AIza…",
            Self::BaiduAppId => "20240101…",
            Self::BaiduSecretKey => "Secret Key",
            Self::Endpoint(protocol) => protocol.default_endpoint(),
            Self::ApiKey(LlmProtocol::Anthropic) => "sk-ant-…",
            Self::ApiKey(LlmProtocol::Gemini) => "AIza…",
            Self::ApiKey(_) => "sk-…",
            Self::Model(protocol) => protocol.default_model(),
            Self::ProxyUrl => PROXY_URL_EXAMPLE,
        }
    }

    fn size_control<T: Styled>(self, control: T, layout: Axis) -> T {
        match (layout, self) {
            (Axis::Horizontal, Self::Endpoint(_) | Self::ApiKey(_) | Self::Model(_)) => {
                control.w_96().max_w_full()
            }
            (Axis::Horizontal, _) => control.w_64(),
            (Axis::Vertical, _) => control.w_full(),
        }
    }

    fn is_api_key(self) -> bool {
        matches!(
            self,
            Self::GoogleApiKey | Self::BaiduSecretKey | Self::ApiKey(_)
        )
    }

    fn masked(self) -> bool {
        self.is_api_key() || matches!(self, Self::BaiduAppId | Self::ProxyUrl)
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
        TranslationProvider::Llm(protocol) => match protocol {
            LlmProtocol::ChatCompletions => "OpenAI Chat Completions",
            LlmProtocol::Responses => "OpenAI Responses",
            LlmProtocol::Anthropic => "Anthropic Messages",
            LlmProtocol::Gemini => "Gemini generateContent",
        },
    }
}

fn proxy_label(proxy: ProxyMode, language: LanguagePreference) -> &'static str {
    match proxy {
        ProxyMode::System => tr(language, "系统代理", "System proxy"),
        ProxyMode::None => tr(language, "不使用代理", "No proxy"),
        ProxyMode::Custom => tr(language, "自定义代理", "Custom proxy"),
    }
}

pub(super) fn language_label(
    value: TranslationLanguage,
    language: LanguagePreference,
) -> &'static str {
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

/// 下拉条目：值是稳定键（服务英文名、语言代码），标题跟随界面语言。
#[derive(Clone)]
pub(super) struct ChoiceItem {
    value: SharedString,
    label: SharedString,
}

impl SearchableListItem for ChoiceItem {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }
}

pub(super) type ChoiceSelect = SelectState<ChoiceList<ChoiceItem>>;

pub(super) fn provider_key(provider: TranslationProvider) -> &'static str {
    provider_label(provider, LanguagePreference::English)
}

pub(super) fn provider_items(language: LanguagePreference) -> Vec<ChoiceItem> {
    TranslationProvider::ALL
        .into_iter()
        .map(|provider| ChoiceItem {
            value: provider_key(provider).into(),
            label: provider_label(provider, language).into(),
        })
        .collect()
}

pub(super) fn language_items(
    choices: &'static [TranslationLanguage],
    language: LanguagePreference,
) -> Vec<ChoiceItem> {
    choices
        .iter()
        .map(|&choice| ChoiceItem {
            value: choice.code().into(),
            label: language_label(choice, language).into(),
        })
        .collect()
}

pub(super) struct TranslationForm {
    pub(super) revision: u64,
    enabled: bool,
    automatic: bool,
    record_translation: bool,
    provider: TranslationProvider,
    source: TranslationLanguage,
    target: TranslationLanguage,
    proxy: ProxyMode,
    pub(super) selection_shortcut: String,
    pub(super) provider_select: Entity<ChoiceSelect>,
    pub(super) source_select: Entity<ChoiceSelect>,
    pub(super) target_select: Entity<ChoiceSelect>,
    inputs: HashMap<Field, (Entity<InputState>, Subscription)>,
    catalog: Option<models::Catalog>,
    _select_changes: [Subscription; 3],
}

impl TranslationForm {
    pub(super) fn new(
        config: &TranslationConfig,
        revision: u64,
        language: LanguagePreference,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> Self {
        let inputs = Field::all()
            .map(|field| {
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .masked(field.masked())
                        .placeholder(field.placeholder())
                        .default_value(field.saved(config).to_owned())
                });
                let change = cx.subscribe_in(&input, window, |_, _, event, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                });
                (field, (input, change))
            })
            .collect();
        let provider_select = Self::bind_select(
            provider_items(language),
            provider_key(config.provider),
            window,
            cx,
        );
        let source_select = Self::bind_select(
            language_items(&SOURCES, language),
            config.source_language.code(),
            window,
            cx,
        );
        let target_select = Self::bind_select(
            language_items(&TranslationLanguage::TARGETS, language),
            config.target_language.code(),
            window,
            cx,
        );
        let select_changes = [
            Self::subscribe_select(&provider_select, window, cx, |form, value| {
                if let Some(provider) = TranslationProvider::ALL
                    .into_iter()
                    .find(|&provider| provider_key(provider) == value.as_ref())
                {
                    form.provider = provider;
                }
            }),
            Self::subscribe_select(&source_select, window, cx, |form, value| {
                if let Some(&choice) = SOURCES
                    .iter()
                    .find(|choice| choice.code() == value.as_ref())
                {
                    form.source = choice;
                }
            }),
            Self::subscribe_select(&target_select, window, cx, |form, value| {
                if let Some(&choice) = TranslationLanguage::TARGETS
                    .iter()
                    .find(|choice| choice.code() == value.as_ref())
                {
                    form.target = choice;
                }
            }),
        ];
        Self {
            revision,
            enabled: config.enabled,
            automatic: config.automatic,
            record_translation: config.record_translation,
            provider: config.provider,
            source: config.source_language,
            target: config.target_language,
            proxy: config.proxy,
            selection_shortcut: config.selection_shortcut.clone(),
            provider_select,
            source_select,
            target_select,
            inputs,
            catalog: None,
            _select_changes: select_changes,
        }
    }

    fn bind_select(
        items: Vec<ChoiceItem>,
        selected: &str,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> Entity<ChoiceSelect> {
        let index = items
            .iter()
            .position(|item| item.value.as_str() == selected)
            .unwrap_or(0);
        cx.new(|cx| {
            SelectState::new(
                ChoiceList::new(items),
                Some(choice_index(index)),
                window,
                cx,
            )
            .searchable(true)
        })
    }

    fn subscribe_select(
        select: &Entity<ChoiceSelect>,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
        apply: fn(&mut TranslationForm, &SharedString),
    ) -> Subscription {
        cx.subscribe_in(
            select,
            window,
            move |this, _, event: &SelectEvent<ChoiceList<ChoiceItem>>, window, cx| {
                let SelectEvent::Confirm(value) = event;
                let Some(value) = value else {
                    return;
                };
                if owner_state(&this.owner, cx).is_some_and(|owner| owner.translation.saving) {
                    return;
                }
                let provider = this.translation.provider;
                apply(&mut this.translation, value);
                if provider != this.translation.provider {
                    this.translation.hide_api_keys(window, cx);
                }
                cx.notify();
            },
        )
    }

    // Provider drafts outlive their controls. Never reopen a previously revealed key.
    fn hide_api_keys(&self, window: &mut Window, cx: &mut App) {
        for (&field, (input, _)) in &self.inputs {
            if field.is_api_key() && !input.read(cx).presentation().is_masked() {
                input.update(cx, |input, cx| input.set_masked(true, window, cx));
            }
        }
    }

    /// 草稿或语言变化后把三个选择器对齐到草稿值；`rebuild` 时重建条目以跟随语言。
    pub(super) fn sync_selects(
        &mut self,
        language: LanguagePreference,
        rebuild: bool,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) {
        let provider = provider_key(self.provider);
        let source = self.source.code();
        let target = self.target.code();
        if rebuild {
            self.provider_select.update(cx, |select, cx| {
                select.set_items(ChoiceList::new(provider_items(language)), window, cx);
            });
            self.source_select.update(cx, |select, cx| {
                select.set_items(
                    ChoiceList::new(language_items(&SOURCES, language)),
                    window,
                    cx,
                );
            });
            self.target_select.update(cx, |select, cx| {
                select.set_items(
                    ChoiceList::new(language_items(&TranslationLanguage::TARGETS, language)),
                    window,
                    cx,
                );
            });
        }
        for (select, value) in [
            (&self.provider_select, provider),
            (&self.source_select, source),
            (&self.target_select, target),
        ] {
            select.update(cx, |select, cx| {
                let value: SharedString = value.into();
                if select.selected_value() != Some(&value) {
                    select.set_selected_value(&value, window, cx);
                }
            });
        }
    }

    pub(super) fn sync_saved(
        &mut self,
        config: &TranslationConfig,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) {
        self.hide_api_keys(window, cx);
        self.revision = revision;
        self.enabled = config.enabled;
        self.automatic = config.automatic;
        self.record_translation = config.record_translation;
        self.provider = config.provider;
        self.source = config.source_language;
        self.target = config.target_language;
        self.proxy = config.proxy;
        self.selection_shortcut
            .clone_from(&config.selection_shortcut);
        self.sync_selects(LanguagePreference::Chinese, false, window, cx);
        for (&field, (input, _)) in &self.inputs {
            let value = field.saved(config);
            if &*input.read(cx).value() != value {
                input.update(cx, |input, cx| {
                    input.set_value(value.to_owned(), window, cx)
                });
            }
        }
    }

    fn input(&self, field: Field) -> &Entity<InputState> {
        &self.inputs[&field].0
    }

    fn dirty(&self, config: &TranslationConfig, cx: &App) -> bool {
        self.enabled != config.enabled
            || self.record_translation != config.record_translation
            || self.automatic != config.automatic
            || self.provider != config.provider
            || self.source != config.source_language
            || self.target != config.target_language
            || self.proxy != config.proxy
            || self.selection_shortcut.trim() != config.selection_shortcut.trim()
            || self.inputs.iter().any(|(&field, (input, _))| {
                input.read(cx).value().trim() != field.saved(config).trim()
            })
    }

    fn config(&self, cx: &App) -> TranslationConfig {
        let text = |field| self.input(field).read(cx).value().trim().to_owned();
        let llm = |protocol| LlmConfig {
            endpoint: text(Field::Endpoint(protocol)),
            api_key: text(Field::ApiKey(protocol)),
            model: text(Field::Model(protocol)),
        };
        TranslationConfig {
            enabled: self.enabled,
            record_translation: self.record_translation,
            provider: self.provider,
            automatic: self.automatic,
            source_language: self.source,
            target_language: self.target,
            deeplx_endpoint: text(Field::DeepLxEndpoint),
            google_api_key: text(Field::GoogleApiKey),
            baidu_app_id: text(Field::BaiduAppId),
            baidu_secret_key: text(Field::BaiduSecretKey),
            openai: llm(LlmProtocol::ChatCompletions),
            openai_responses: llm(LlmProtocol::Responses),
            anthropic: llm(LlmProtocol::Anthropic),
            gemini: llm(LlmProtocol::Gemini),
            proxy: self.proxy,
            proxy_url: text(Field::ProxyUrl),
            selection_shortcut: self.selection_shortcut.trim().to_owned(),
        }
    }
}

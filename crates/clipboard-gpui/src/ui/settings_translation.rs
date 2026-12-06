use super::*;
use clipboard_platform::http_proxy::ProxyMode;
use clipboard_platform::translation::{
    TranslationConfig, TranslationLanguage, TranslationProvider,
};
use gpui_kit::component::{
    IndexPath,
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectEvent, SelectState},
};
mod content;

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
}

impl Field {
    const ALL: [Self; 8] = [
        Self::DeepLxEndpoint,
        Self::GoogleApiKey,
        Self::BaiduAppId,
        Self::BaiduSecretKey,
        Self::OpenAiEndpoint,
        Self::OpenAiApiKey,
        Self::OpenAiModel,
        Self::ProxyUrl,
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
    pub(super) selection_shortcut: String,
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
            selection_shortcut: config.selection_shortcut.clone(),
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
        self.selection_shortcut
            .clone_from(&config.selection_shortcut);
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
            || self.selection_shortcut.trim() != config.selection_shortcut.trim()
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
            selection_shortcut: self.selection_shortcut.trim().to_owned(),
        }
    }
}

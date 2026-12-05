use anyhow::Result;
use clipboard_core::database::SettingsRepository;

use super::{
    TranslatedText, TranslationError, TranslationLanguage, TranslationProvider,
    automatic_languages, providers,
};
use crate::http_proxy::ProxyMode;

#[derive(Clone, PartialEq, Eq)]
pub struct TranslationConfig {
    pub enabled: bool,
    pub record_translation: bool,
    pub provider: TranslationProvider,
    pub automatic: bool,
    pub source_language: TranslationLanguage,
    pub target_language: TranslationLanguage,
    pub deeplx_endpoint: String,
    pub google_api_key: String,
    pub baidu_app_id: String,
    pub baidu_secret_key: String,
    pub openai_endpoint: String,
    pub openai_api_key: String,
    pub openai_model: String,
    pub proxy: ProxyMode,
    pub proxy_url: String,
    pub selection_shortcut: String,
}

impl Default for TranslationConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            record_translation: false,
            provider: TranslationProvider::Microsoft,
            automatic: true,
            source_language: TranslationLanguage::Auto,
            target_language: TranslationLanguage::Chinese,
            deeplx_endpoint: String::new(),
            google_api_key: String::new(),
            baidu_app_id: String::new(),
            baidu_secret_key: String::new(),
            openai_endpoint: String::new(),
            openai_api_key: String::new(),
            openai_model: String::new(),
            proxy: ProxyMode::System,
            proxy_url: String::new(),
            selection_shortcut: String::new(),
        }
    }
}

fn bool_key(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

impl TranslationConfig {
    pub(crate) fn load(repo: &SettingsRepository) -> Result<Self> {
        let get = |key| repo.get(key).map(Option::unwrap_or_default);
        let get_bool = |key| get(key).map(|value| value == "true");
        let enabled = get_bool("plugin_translate_enabled")? && get_bool("translate_enabled")?;
        let provider_key = get("translate_provider")?;
        let provider = TranslationProvider::ALL
            .into_iter()
            .find(|provider| provider.key() == provider_key)
            .unwrap_or(TranslationProvider::Microsoft);
        let source_language = TranslationLanguage::from_code(&get("translate_source_language")?);
        let target_language = TranslationLanguage::from_code(&get("translate_target_language")?)
            .filter(|lang| *lang != TranslationLanguage::Auto);
        let automatic = get("translate_language_mode")? != "manual"
            || source_language.is_none()
            || target_language.is_none();
        let proxy = ProxyMode::from_key(&get("translate_proxy_mode")?);
        let selection_shortcut = if get_bool("translate_selection_enabled")? {
            get("translate_selection_shortcut")?
        } else {
            String::new()
        };
        Ok(Self {
            enabled,
            record_translation: get_bool("translate_record_translation")?,
            provider,
            automatic,
            source_language: source_language.unwrap_or(TranslationLanguage::Auto),
            target_language: target_language.unwrap_or(TranslationLanguage::Chinese),
            deeplx_endpoint: get("translate_deeplx_endpoint")?,
            google_api_key: get("translate_google_api_key")?,
            baidu_app_id: get("translate_baidu_app_id")?,
            baidu_secret_key: get("translate_baidu_secret_key")?,
            openai_endpoint: get("translate_openai_endpoint")?,
            openai_api_key: get("translate_openai_api_key")?,
            openai_model: get("translate_openai_model")?,
            proxy,
            proxy_url: get("translate_proxy_url")?,
            selection_shortcut,
        })
    }

    pub(crate) fn save(&self, repo: &SettingsRepository) -> Result<()> {
        if self.enabled {
            self.manual_languages()?;
            providers::validate(self)?;
        }
        let language_mode = if self.automatic { "auto" } else { "manual" };
        let selection_shortcut = self.selection_shortcut.trim();
        repo.set_batch(&[
            ("plugin_translate_enabled", bool_key(self.enabled)),
            ("translate_enabled", bool_key(self.enabled)),
            (
                "translate_record_translation",
                bool_key(self.record_translation),
            ),
            ("translate_provider", self.provider.key()),
            ("translate_language_mode", language_mode),
            ("translate_source_language", self.source_language.code()),
            ("translate_target_language", self.target_language.code()),
            ("translate_deeplx_endpoint", self.deeplx_endpoint.trim()),
            ("translate_google_api_key", self.google_api_key.trim()),
            ("translate_baidu_app_id", self.baidu_app_id.trim()),
            ("translate_baidu_secret_key", self.baidu_secret_key.trim()),
            ("translate_openai_endpoint", self.openai_endpoint.trim()),
            ("translate_openai_api_key", self.openai_api_key.trim()),
            ("translate_openai_model", self.openai_model.trim()),
            ("translate_proxy_mode", self.proxy.key()),
            ("translate_proxy_url", self.proxy_url.trim()),
            (
                "translate_selection_enabled",
                bool_key(!selection_shortcut.is_empty()),
            ),
            ("translate_selection_shortcut", selection_shortcut),
        ])?;
        Ok(())
    }

    pub(crate) fn translate(&self, text: &str) -> Result<TranslatedText, TranslationError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(TranslationError::NoText);
        }
        let (from, to) = self
            .manual_languages()?
            .unwrap_or_else(|| automatic_languages(text));
        let text = providers::translate(self, text, from, to)?;
        Ok(TranslatedText { text, from, to })
    }

    fn manual_languages(
        &self,
    ) -> Result<Option<(TranslationLanguage, TranslationLanguage)>, TranslationError> {
        if self.automatic {
            return Ok(None);
        }
        if self.target_language == TranslationLanguage::Auto
            || self.target_language == self.source_language
        {
            return Err(TranslationError::InvalidLanguages);
        }
        Ok(Some((self.source_language, self.target_language)))
    }
}

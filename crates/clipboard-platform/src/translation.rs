use std::fmt;

mod config;
mod providers;
mod selection;

pub use config::{LlmConfig, TranslationConfig};
pub(crate) use selection::read_selection;
pub use selection::selection_supported;

pub const MAX_TRANSLATION_BYTES: usize = 32 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslationProvider {
    Microsoft,
    GoogleFree,
    GoogleApi,
    Baidu,
    DeepLx,
    Llm(LlmProtocol),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LlmProtocol {
    ChatCompletions,
    Responses,
    Anthropic,
    Gemini,
}

impl TranslationProvider {
    pub const ALL: [Self; 9] = [
        Self::Microsoft,
        Self::GoogleFree,
        Self::GoogleApi,
        Self::Baidu,
        Self::DeepLx,
        Self::Llm(LlmProtocol::ChatCompletions),
        Self::Llm(LlmProtocol::Responses),
        Self::Llm(LlmProtocol::Anthropic),
        Self::Llm(LlmProtocol::Gemini),
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Microsoft => "microsoft",
            Self::GoogleFree => "google_free",
            Self::GoogleApi => "google_api",
            Self::Baidu => "baidu",
            Self::DeepLx => "deeplx",
            Self::Llm(LlmProtocol::ChatCompletions) => "openai",
            Self::Llm(LlmProtocol::Responses) => "openai_responses",
            Self::Llm(LlmProtocol::Anthropic) => "anthropic",
            Self::Llm(LlmProtocol::Gemini) => "gemini",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslationLanguage {
    Auto,
    Chinese,
    English,
    Japanese,
    Korean,
    Thai,
    French,
    German,
    Russian,
    Vietnamese,
    Spanish,
    Portuguese,
    Arabic,
    Italian,
}

impl TranslationLanguage {
    pub const TARGETS: [Self; 13] = [
        Self::Chinese,
        Self::English,
        Self::Japanese,
        Self::Korean,
        Self::Thai,
        Self::French,
        Self::German,
        Self::Russian,
        Self::Vietnamese,
        Self::Spanish,
        Self::Portuguese,
        Self::Arabic,
        Self::Italian,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Chinese => "zh",
            Self::English => "en",
            Self::Japanese => "ja",
            Self::Korean => "ko",
            Self::Thai => "th",
            Self::French => "fr",
            Self::German => "de",
            Self::Russian => "ru",
            Self::Vietnamese => "vi",
            Self::Spanish => "es",
            Self::Portuguese => "pt",
            Self::Arabic => "ar",
            Self::Italian => "it",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        if code == Self::Auto.code() {
            Some(Self::Auto)
        } else {
            Self::TARGETS.into_iter().find(|lang| lang.code() == code)
        }
    }
}

pub struct TranslatedText {
    pub text: String,
    pub from: TranslationLanguage,
    pub to: TranslationLanguage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslationError {
    Disabled,
    Busy,
    NoText,
    SelectionUnavailable,
    SelectionChanged,
    TooLong { limit: usize, bytes: bool },
    MissingCredentials,
    MissingEndpoint,
    InvalidEndpoint,
    InvalidModel,
    InvalidProxy,
    InvalidLanguages,
    Network,
    TimedOut,
    HttpStatus(u16),
    Rejected,
    InvalidResponse,
    HistoryUnavailable,
}

impl fmt::Display for TranslationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::Disabled => "Translation is disabled",
            Self::Busy => "A translation is already in progress",
            Self::NoText => "There is no text to translate",
            Self::SelectionUnavailable => "Selected text is unavailable",
            Self::SelectionChanged => "The selected text changed",
            Self::TooLong { limit, bytes } => {
                let unit = if *bytes { "bytes" } else { "characters" };
                return write!(f, "Text exceeds the translation limit of {limit} {unit}");
            }
            Self::MissingCredentials => "Enter valid credentials for the translation provider",
            Self::MissingEndpoint => "Enter a translation endpoint",
            Self::InvalidEndpoint => {
                "Use a valid HTTP(S) translation endpoint without URL credentials or a fragment"
            }
            Self::InvalidModel => "Check the Gemini model ID and the model in the endpoint",
            Self::InvalidProxy => "Check the translation proxy settings",
            Self::InvalidLanguages => "Choose a target language different from the source language",
            Self::Network => "Could not reach the translation provider",
            Self::TimedOut => "The translation request timed out",
            Self::HttpStatus(status) => {
                return write!(f, "The translation provider returned HTTP {status}");
            }
            Self::Rejected => "The translation provider rejected the request",
            Self::InvalidResponse => "The translation provider returned an invalid response",
            Self::HistoryUnavailable => "The history text is unavailable",
        };
        f.write_str(message)
    }
}

impl std::error::Error for TranslationError {}

fn automatic_languages(text: &str) -> (TranslationLanguage, TranslationLanguage) {
    use TranslationLanguage::{Auto, Chinese, English};

    let mut han = 0;
    let mut letters = 0;
    for ch in text.chars().take(200) {
        let code = ch as u32;
        // A passage containing kana is not treated as Chinese even if it is mostly kanji.
        if matches!(code, 0x3041..=0x309f | 0x30a1..=0x30ff | 0x31f0..=0x31ff | 0xff66..=0xff9f) {
            return (Auto, Chinese);
        }
        if matches!(code, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x2fa1f | 0x30000..=0x323af)
        {
            han += 1;
            letters += 1;
        } else if ch.is_alphabetic() {
            letters += 1;
        }
    }
    if han * 10 > letters * 3 {
        (Chinese, English)
    } else {
        (Auto, Chinese)
    }
}

#[cfg(test)]
mod tests;

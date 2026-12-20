//! Google and Microsoft web translation adapters.

use serde::Deserialize;
use serde_json::Value;
use ureq::http;
use url::{Url, form_urlencoded};

use super::{MAX_RESPONSE_BYTES, Request, Result, agent, json_request, receive, request};
use crate::{
    http_proxy::ProxyMode,
    translation::{TranslationError, TranslationLanguage, TranslationProvider},
};

const GOOGLE_TRANSLATE_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/t";
const MICROSOFT_TRANSLATE_ENDPOINT: &str = "https://edge.microsoft.com/translate/translatetext";

#[derive(Deserialize)]
struct MicrosoftResponseItem {
    translations: Vec<MicrosoftTranslation>,
}

#[derive(Deserialize)]
struct MicrosoftTranslation {
    text: String,
}

pub(super) fn endpoint(provider: TranslationProvider) -> Result<Url> {
    let raw = match provider {
        TranslationProvider::Google => GOOGLE_TRANSLATE_ENDPOINT,
        TranslationProvider::Microsoft => MICROSOFT_TRANSLATE_ENDPOINT,
        TranslationProvider::Llm(_) => return Err(TranslationError::InvalidEndpoint),
    };
    Url::parse(raw).map_err(|_| TranslationError::InvalidEndpoint)
}

pub(super) fn translate(
    provider: TranslationProvider,
    text: &str,
    to: TranslationLanguage,
    proxy_mode: ProxyMode,
    proxy_url: &str,
) -> Result<String> {
    let endpoint = endpoint(provider)?;
    let request = build_request(provider, &endpoint, text, to)?;
    let client = agent(proxy_mode, proxy_url, &endpoint)?;
    let bytes = receive(&client, request, MAX_RESPONSE_BYTES)?;
    match provider {
        TranslationProvider::Google => parse_google(&bytes),
        TranslationProvider::Microsoft => parse_microsoft(&bytes),
        TranslationProvider::Llm(_) => Err(TranslationError::InvalidResponse),
    }
}

fn build_request(
    provider: TranslationProvider,
    endpoint: &Url,
    text: &str,
    to: TranslationLanguage,
) -> Result<Request> {
    let mut endpoint = endpoint.clone();
    match provider {
        TranslationProvider::Google => {
            endpoint
                .query_pairs_mut()
                .append_pair("client", "gtx")
                .append_pair("dt", "t")
                .append_pair("sl", "auto")
                .append_pair("tl", google_language(to));
            let mut form = form_urlencoded::Serializer::new(String::new());
            form.append_pair("q", text);
            request(http::Method::POST, &endpoint)
                .header(
                    http::header::CONTENT_TYPE,
                    "application/x-www-form-urlencoded;charset=UTF-8",
                )
                .body(form.finish().into_bytes())
                .map_err(|_| TranslationError::InvalidEndpoint)
        }
        TranslationProvider::Microsoft => {
            endpoint
                .query_pairs_mut()
                .append_pair("to", microsoft_language(to))
                .append_pair("isEnterpriseClient", "false");
            json_request(request(http::Method::POST, &endpoint), [text])
        }
        TranslationProvider::Llm(_) => Err(TranslationError::InvalidEndpoint),
    }
}

fn google_language(language: TranslationLanguage) -> &'static str {
    if language == TranslationLanguage::Chinese {
        "zh-CN"
    } else {
        language.code()
    }
}

fn microsoft_language(language: TranslationLanguage) -> &'static str {
    if language == TranslationLanguage::Chinese {
        "zh-Hans"
    } else {
        language.code()
    }
}

fn translated_text(text: Option<&str>) -> Result<String> {
    let text = text
        .filter(|text| !text.trim().is_empty())
        .ok_or(TranslationError::InvalidResponse)?;
    Ok(text.trim().to_owned())
}

fn parse_google(bytes: &[u8]) -> Result<String> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| TranslationError::InvalidResponse)?;
    let text = value
        .as_array()
        .and_then(|items| items.first())
        .and_then(|item| {
            item.as_str()
                .or_else(|| item.get(0).and_then(Value::as_str))
        });
    translated_text(text)
}

fn parse_microsoft(bytes: &[u8]) -> Result<String> {
    let items: Vec<MicrosoftResponseItem> =
        serde_json::from_slice(bytes).map_err(|_| TranslationError::InvalidResponse)?;
    translated_text(
        items
            .first()
            .and_then(|item| item.translations.first())
            .map(|translation| translation.text.as_str()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_parser_accepts_flat_response() {
        assert_eq!(
            parse_google(r#"["Bonjour","fr"]"#.as_bytes()),
            Ok("Bonjour".into())
        );
    }

    #[test]
    fn google_parser_accepts_nested_response() {
        assert_eq!(
            parse_google(r#"[["你好","en"]]"#.as_bytes()),
            Ok("你好".into())
        );
    }

    #[test]
    fn microsoft_parser_reads_translation_text() {
        assert_eq!(
            parse_microsoft(r#"[{"translations":[{"text":"你好","to":"zh-Hans"}]}]"#.as_bytes(),),
            Ok("你好".into())
        );
    }

    #[test]
    fn google_parser_rejects_empty_translation() {
        assert_eq!(
            parse_google(r#"[["","en"]]"#.as_bytes()),
            Err(TranslationError::InvalidResponse)
        );
    }

    #[test]
    fn microsoft_parser_rejects_missing_translation() {
        assert_eq!(
            parse_microsoft(r#"[]"#.as_bytes()),
            Err(TranslationError::InvalidResponse)
        );
    }
}

use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use ureq::{Agent, http};
use url::Url;

use super::{
    MAX_TRANSLATION_BYTES, TranslationConfig, TranslationError, TranslationLanguage,
    TranslationProvider,
};
use crate::http_proxy::{self, ProxyMode};

mod free;
mod llm;
mod models;

enum LlmRoute<'a> {
    Translate(&'a str),
    Models,
}

const MAX_RESPONSE_BYTES: u64 = 256 * 1024;
const CLIENT_USER_AGENT: &str = concat!("ElegantClipboard/", env!("CARGO_PKG_VERSION"));

// Keep the request target, credentials, source text, and server data out of surfaced errors.
type Result<T, E = TranslationError> = std::result::Result<T, E>;
type Request = http::Request<Vec<u8>>;

pub(super) fn validate(config: &TranslationConfig) -> Result<()> {
    let endpoint = endpoint(config)?;
    proxy(config.proxy, &config.proxy_url, &endpoint)?;
    Ok(())
}

pub(super) fn translate(
    config: &TranslationConfig,
    text: &str,
    from: TranslationLanguage,
    to: TranslationLanguage,
) -> Result<String> {
    check_size(text)?;
    match config.provider {
        TranslationProvider::Google | TranslationProvider::Microsoft => {
            free::translate(config.provider, text, to, config.proxy, &config.proxy_url)
        }
        TranslationProvider::Llm(protocol) => {
            let endpoint = endpoint(config)?;
            let translation_agent = agent(config.proxy, &config.proxy_url, &endpoint)?;
            let request = protocol.request(config.llm(protocol), &endpoint, text, from, to)?;
            let data = receive(&translation_agent, request, MAX_RESPONSE_BYTES)?;
            parse_translation(config.provider, &data)
        }
    }
}

fn check_size(text: &str) -> Result<()> {
    if text.len() > MAX_TRANSLATION_BYTES {
        return Err(TranslationError::TooLong {
            limit: MAX_TRANSLATION_BYTES,
            bytes: true,
        });
    }
    Ok(())
}

fn endpoint(config: &TranslationConfig) -> Result<Url> {
    match config.provider {
        TranslationProvider::Google | TranslationProvider::Microsoft => {
            free::endpoint(config.provider)
        }
        TranslationProvider::Llm(protocol) => {
            let llm = config.llm(protocol);
            protocol.url_for(&llm.endpoint, &llm.api_key, LlmRoute::Translate(&llm.model))
        }
    }
}

fn custom_endpoint(raw: &str) -> Result<Url> {
    if raw.is_empty() {
        return Err(TranslationError::MissingEndpoint);
    }
    let authority = raw
        .split_once("://")
        .and_then(|(_, tail)| tail.split(['/', '?', '#']).next())
        .unwrap_or_default();
    let endpoint = Url::parse(raw).map_err(|_| TranslationError::InvalidEndpoint)?;
    if !matches!(endpoint.scheme(), "http" | "https")
        || authority.is_empty()
        || authority.contains('@')
        || raw.contains('\\')
        || raw.chars().any(char::is_control)
        || endpoint.host().is_none()
        || endpoint.fragment().is_some()
    {
        return Err(TranslationError::InvalidEndpoint);
    }
    Ok(endpoint)
}

fn proxy(mode: ProxyMode, address: &str, endpoint: &Url) -> Result<Option<ureq::Proxy>> {
    http_proxy::configure(mode, address, endpoint).map_err(|_| TranslationError::InvalidProxy)
}

fn agent(mode: ProxyMode, address: &str, endpoint: &Url) -> Result<Agent> {
    Ok(Agent::config_builder()
        .proxy(proxy(mode, address, endpoint)?)
        .user_agent(CLIENT_USER_AGENT)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_resolve(Some(Duration::from_secs(15)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .new_agent())
}

fn request(method: http::Method, endpoint: &Url) -> http::request::Builder {
    http::Request::builder()
        .method(method)
        .uri(endpoint.as_str())
}

fn json_request(builder: http::request::Builder, data: impl Serialize) -> Result<Request> {
    let data = serde_json::to_vec(&data).map_err(|_| TranslationError::Rejected)?;
    builder
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(data)
        .map_err(|_| TranslationError::InvalidEndpoint)
}

fn bearer(key: &str) -> Result<http::HeaderValue> {
    sensitive_header(&format!("Bearer {key}"))
}

fn sensitive_header(raw: &str) -> Result<http::HeaderValue> {
    let mut value =
        http::HeaderValue::from_str(raw).map_err(|_| TranslationError::MissingCredentials)?;
    value.set_sensitive(true);
    Ok(value)
}

fn receive(agent: &Agent, request: Request, limit: u64) -> Result<Vec<u8>> {
    fn request_error(error: ureq::Error) -> TranslationError {
        match error {
            ureq::Error::Timeout(_) => TranslationError::TimedOut,
            ureq::Error::BodyExceedsLimit(_) => TranslationError::InvalidResponse,
            _ => TranslationError::Network,
        }
    }
    let mut response = agent.run(request).map_err(request_error)?;
    if !response.status().is_success() {
        return Err(TranslationError::HttpStatus(response.status().as_u16()));
    }
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(request_error)
}

fn chinese_code(lang: TranslationLanguage, chinese: &'static str) -> &'static str {
    if lang == TranslationLanguage::Chinese {
        chinese
    } else {
        lang.code()
    }
}

fn parse_translation(provider: TranslationProvider, bytes: &[u8]) -> Result<String> {
    let TranslationProvider::Llm(protocol) = provider else {
        return Err(TranslationError::InvalidResponse);
    };
    let mut value: Value =
        serde_json::from_slice(bytes).map_err(|_| TranslationError::InvalidResponse)?;
    if value.get("error").is_some_and(|error| !error.is_null()) {
        return Err(TranslationError::Rejected);
    }
    let text = protocol.translation(&mut value)?;
    if text.trim().is_empty() {
        return Err(TranslationError::InvalidResponse);
    }
    Ok(text)
}

fn take_text(value: &mut Value, pointer: &str) -> Result<String> {
    match value.pointer_mut(pointer).map(Value::take) {
        Some(Value::String(text)) => Ok(text),
        _ => Err(TranslationError::InvalidResponse),
    }
}

#[cfg(test)]
mod tests;

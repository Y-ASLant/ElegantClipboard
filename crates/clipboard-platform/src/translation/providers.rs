use std::time::Duration;

use md5::{Digest, Md5};
use serde::Serialize;
use serde_json::Value;
use ureq::{Agent, http};
use url::{Url, form_urlencoded};

use super::{
    MAX_TRANSLATION_BYTES, TranslationConfig, TranslationError, TranslationLanguage,
    TranslationProvider,
};
use crate::http_proxy;

const EDGE_AUTH: &str = "https://edge.microsoft.com/translate/auth";
const EDGE_TRANSLATE: &str = "https://api-edge.cognitive.microsofttranslator.com/translate";
const EDGE_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0";
const GOOGLE_FREE: &str = "https://translate.googleapis.com/translate_a/single";
const GOOGLE_API: &str = "https://translation.googleapis.com/language/translate/v2";
const BAIDU: &str = "https://fanyi-api.baidu.com/api/trans/vip/translate";
const OPENAI_DEFAULT: &str = "https://api.openai.com/v1";
const GOOGLE_FREE_BYTES: usize = 2_000;
const BAIDU_BYTES: usize = 6_000;
const GOOGLE_API_CHARACTERS: usize = 5_000;
const MAX_RESPONSE_BYTES: u64 = 256 * 1024;
const MAX_TOKEN_BYTES: u64 = 8 * 1024;

// Keep the request target, credentials, source text, and server data out of surfaced errors.
type Result<T, E = TranslationError> = std::result::Result<T, E>;
type Request = http::Request<Vec<u8>>;

pub(super) fn validate(config: &TranslationConfig) -> Result<()> {
    let endpoint = endpoint(config)?;
    proxy(config, &endpoint)?;
    Ok(())
}

pub(super) fn translate(
    config: &TranslationConfig,
    text: &str,
    from: TranslationLanguage,
    to: TranslationLanguage,
) -> Result<String> {
    use TranslationProvider::{Baidu, DeepLx, GoogleApi, GoogleFree, Microsoft, OpenAi};

    check_size(config.provider, text)?;
    let endpoint = endpoint(config)?;
    let translation_agent = agent(config, &endpoint)?;
    let request = match config.provider {
        Microsoft => {
            let auth = Url::parse(EDGE_AUTH).expect("static Edge auth URL");
            let request = request(http::Method::GET, &auth)
                .header(http::header::USER_AGENT, EDGE_USER_AGENT)
                .body(Vec::new())
                .map_err(|_| TranslationError::InvalidEndpoint)?;
            let raw = receive(&agent(config, &auth)?, request, MAX_TOKEN_BYTES)?;
            let token = std::str::from_utf8(&raw)
                .map_err(|_| TranslationError::InvalidResponse)?
                .trim();
            if token.len() < 20 || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
                return Err(TranslationError::InvalidResponse);
            }
            microsoft_request(endpoint, text, from, to, token)?
        }
        GoogleFree => google_free_request(endpoint, text, from, to)?,
        GoogleApi => google_api_request(endpoint, text, from, to, config.google_api_key.trim())?,
        Baidu => {
            let salt = chrono::Utc::now().timestamp_millis().to_string();
            baidu_request(
                endpoint,
                text,
                from,
                to,
                config.baidu_app_id.trim(),
                config.baidu_secret_key.trim(),
                &salt,
            )?
        }
        DeepLx => deeplx_request(endpoint, text, from, to)?,
        OpenAi => openai_request(
            endpoint,
            text,
            from,
            to,
            config.openai_api_key.trim(),
            config.openai_model.trim(),
        )?,
    };
    let data = receive(&translation_agent, request, MAX_RESPONSE_BYTES)?;
    parse_translation(config.provider, &data)
}

fn check_size(provider: TranslationProvider, text: &str) -> Result<()> {
    let byte_limit = match provider {
        // Worst-case percent encoding is 3x, leaving room for the rest of the URL on GET.
        TranslationProvider::GoogleFree => GOOGLE_FREE_BYTES,
        TranslationProvider::Baidu => BAIDU_BYTES,
        _ => MAX_TRANSLATION_BYTES,
    };
    if text.len() > byte_limit {
        return Err(TranslationError::TooLong {
            limit: byte_limit,
            bytes: true,
        });
    }
    if provider == TranslationProvider::GoogleApi
        && text.len() > GOOGLE_API_CHARACTERS
        && text.chars().take(GOOGLE_API_CHARACTERS + 1).count() > GOOGLE_API_CHARACTERS
    {
        return Err(TranslationError::TooLong {
            limit: GOOGLE_API_CHARACTERS,
            bytes: false,
        });
    }
    Ok(())
}

fn endpoint(config: &TranslationConfig) -> Result<Url> {
    use TranslationProvider::{Baidu, DeepLx, GoogleApi, GoogleFree, Microsoft, OpenAi};

    let fixed = match config.provider {
        Microsoft => EDGE_TRANSLATE,
        GoogleFree => GOOGLE_FREE,
        GoogleApi => {
            require(config.google_api_key.trim())?;
            GOOGLE_API
        }
        Baidu => {
            require(config.baidu_app_id.trim())?;
            require(config.baidu_secret_key.trim())?;
            BAIDU
        }
        DeepLx => return custom_endpoint(config.deeplx_endpoint.trim()),
        OpenAi => {
            let key = config.openai_api_key.trim();
            require(key)?;
            if !key.bytes().all(|byte| byte.is_ascii_graphic()) {
                return Err(TranslationError::MissingCredentials);
            }
            let raw = config.openai_endpoint.trim();
            let mut endpoint = custom_endpoint(if raw.is_empty() { OPENAI_DEFAULT } else { raw })?;
            let path = endpoint.path().trim_end_matches('/');
            if !path.ends_with("/chat/completions") {
                let path = format!("{path}/chat/completions");
                endpoint.set_path(&path);
            } else if path.len() != endpoint.path().len() {
                let path = path.to_owned();
                endpoint.set_path(&path);
            }
            return Ok(endpoint);
        }
    };
    Ok(Url::parse(fixed).expect("static translation endpoint"))
}

fn require(value: &str) -> Result<()> {
    if value.is_empty() {
        return Err(TranslationError::MissingCredentials);
    }
    Ok(())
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

fn proxy(config: &TranslationConfig, endpoint: &Url) -> Result<Option<ureq::Proxy>> {
    http_proxy::configure(config.proxy, config.proxy_url.trim(), endpoint)
        .map_err(|_| TranslationError::InvalidProxy)
}

fn agent(config: &TranslationConfig, endpoint: &Url) -> Result<Agent> {
    Ok(Agent::config_builder()
        .proxy(proxy(config, endpoint)?)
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
    let mut value = http::HeaderValue::from_str(&format!("Bearer {key}"))
        .map_err(|_| TranslationError::MissingCredentials)?;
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

fn microsoft_request(
    mut endpoint: Url,
    text: &str,
    from: TranslationLanguage,
    to: TranslationLanguage,
    token: &str,
) -> Result<Request> {
    #[derive(Serialize)]
    struct Text<'a> {
        #[serde(rename = "Text")]
        text: &'a str,
    }
    endpoint
        .query_pairs_mut()
        .append_pair("api-version", "3.0")
        .append_pair("to", chinese_code(to, "zh-Hans"));
    if from != TranslationLanguage::Auto {
        endpoint
            .query_pairs_mut()
            .append_pair("from", chinese_code(from, "zh-Hans"));
    }
    json_request(
        request(http::Method::POST, &endpoint)
            .header(http::header::AUTHORIZATION, bearer(token)?)
            .header(http::header::USER_AGENT, EDGE_USER_AGENT),
        [Text { text }],
    )
}

fn google_free_request(
    mut endpoint: Url,
    text: &str,
    from: TranslationLanguage,
    to: TranslationLanguage,
) -> Result<Request> {
    endpoint.query_pairs_mut().extend_pairs([
        ("client", "gtx"),
        ("sl", chinese_code(from, "zh-CN")),
        ("tl", chinese_code(to, "zh-CN")),
        ("dt", "t"),
        ("q", text),
    ]);
    request(http::Method::GET, &endpoint)
        .body(Vec::new())
        .map_err(|_| TranslationError::InvalidEndpoint)
}

fn google_api_request(
    mut endpoint: Url,
    text: &str,
    from: TranslationLanguage,
    to: TranslationLanguage,
    api_key: &str,
) -> Result<Request> {
    #[derive(Serialize)]
    struct Body<'a> {
        q: &'a str,
        target: &'static str,
        format: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        source: Option<&'static str>,
    }
    endpoint.query_pairs_mut().append_pair("key", api_key);
    json_request(
        request(http::Method::POST, &endpoint),
        Body {
            q: text,
            target: chinese_code(to, "zh-CN"),
            format: "text",
            source: (from != TranslationLanguage::Auto).then(|| chinese_code(from, "zh-CN")),
        },
    )
}

fn baidu_code(lang: TranslationLanguage) -> &'static str {
    use TranslationLanguage::*;
    match lang {
        Japanese => "jp",
        Korean => "kor",
        French => "fra",
        Vietnamese => "vie",
        Spanish => "spa",
        Arabic => "ara",
        _ => lang.code(),
    }
}

fn baidu_request(
    endpoint: Url,
    text: &str,
    from: TranslationLanguage,
    to: TranslationLanguage,
    app_id: &str,
    secret_key: &str,
    salt: &str,
) -> Result<Request> {
    let mut digest = Md5::new();
    for part in [app_id, text, salt, secret_key] {
        digest.update(part.as_bytes());
    }
    let digest = digest.finalize();
    let mut signature = String::with_capacity(digest.len() * 2);
    for byte in digest {
        signature.push(b"0123456789abcdef"[(byte >> 4) as usize] as char);
        signature.push(b"0123456789abcdef"[(byte & 0xf) as usize] as char);
    }
    let body = form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("q", text),
            ("from", baidu_code(from)),
            ("to", baidu_code(to)),
            ("appid", app_id),
            ("salt", salt),
            ("sign", signature.as_str()),
        ])
        .finish()
        .into_bytes();
    request(http::Method::POST, &endpoint)
        .header(
            http::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(body)
        .map_err(|_| TranslationError::InvalidEndpoint)
}

fn deeplx_code(lang: TranslationLanguage) -> &'static str {
    use TranslationLanguage::*;
    match lang {
        Auto => "",
        Chinese => "ZH",
        English => "EN",
        Japanese => "JA",
        Korean => "KO",
        Thai => "TH",
        French => "FR",
        German => "DE",
        Russian => "RU",
        Vietnamese => "VI",
        Spanish => "ES",
        Portuguese => "PT",
        Arabic => "AR",
        Italian => "IT",
    }
}

fn deeplx_request(
    endpoint: Url,
    text: &str,
    from: TranslationLanguage,
    to: TranslationLanguage,
) -> Result<Request> {
    #[derive(Serialize)]
    struct Body<'a> {
        text: &'a str,
        source_lang: &'static str,
        target_lang: &'static str,
    }
    json_request(
        request(http::Method::POST, &endpoint),
        Body {
            text,
            source_lang: deeplx_code(from),
            target_lang: deeplx_code(to),
        },
    )
}

fn openai_request(
    endpoint: Url,
    text: &str,
    from: TranslationLanguage,
    to: TranslationLanguage,
    api_key: &str,
    model: &str,
) -> Result<Request> {
    #[derive(Serialize)]
    struct Message<'a> {
        role: &'static str,
        content: &'a str,
    }
    #[derive(Serialize)]
    struct Body<'a> {
        model: &'a str,
        messages: [Message<'a>; 2],
    }
    let source = if from == TranslationLanguage::Auto {
        "the detected language"
    } else {
        chinese_code(from, "Simplified Chinese")
    };
    let target = chinese_code(to, "Simplified Chinese");
    let prompt = format!(
        "Translate the user text from {source} to {target}. Return only the translation, without explanations."
    );
    json_request(
        request(http::Method::POST, &endpoint)
            .header(http::header::AUTHORIZATION, bearer(api_key)?),
        Body {
            model: if model.is_empty() {
                "gpt-4o-mini"
            } else {
                model
            },
            messages: [
                Message {
                    role: "system",
                    content: &prompt,
                },
                Message {
                    role: "user",
                    content: text,
                },
            ],
        },
    )
}

fn parse_translation(provider: TranslationProvider, bytes: &[u8]) -> Result<String> {
    use TranslationProvider::{Baidu, DeepLx, GoogleApi, GoogleFree, Microsoft, OpenAi};
    let mut value: Value =
        serde_json::from_slice(bytes).map_err(|_| TranslationError::InvalidResponse)?;
    if value.get("error").is_some_and(|error| !error.is_null()) {
        return Err(TranslationError::Rejected);
    }
    let text = match provider {
        Microsoft => take_text(&mut value, "/0/translations/0/text")?,
        GoogleApi => take_text(&mut value, "/data/translations/0/translatedText")?,
        GoogleFree => {
            let segments = value
                .get(0)
                .and_then(Value::as_array)
                .ok_or(TranslationError::InvalidResponse)?;
            let mut text = String::new();
            for segment in segments {
                match segment.get(0) {
                    Some(Value::String(part)) => text.push_str(part),
                    // The API may append a segment with a null translation for metadata.
                    Some(Value::Null) => (),
                    _ => return Err(TranslationError::InvalidResponse),
                }
            }
            text
        }
        Baidu => {
            if value.get("error_code").is_some() {
                return Err(TranslationError::Rejected);
            }
            let results = value
                .get("trans_result")
                .and_then(Value::as_array)
                .ok_or(TranslationError::InvalidResponse)?;
            let mut text = String::new();
            for (index, line) in results.iter().enumerate() {
                if index != 0 {
                    text.push('\n');
                }
                text.push_str(
                    line.get("dst")
                        .and_then(Value::as_str)
                        .ok_or(TranslationError::InvalidResponse)?,
                );
            }
            text
        }
        DeepLx => {
            if let Some(code) = value.get("code") {
                let code = code.as_u64().ok_or(TranslationError::InvalidResponse)?;
                if !(200..300).contains(&code) {
                    return Err(TranslationError::Rejected);
                }
            }
            match take_text(&mut value, "/data") {
                Ok(data) if !data.trim().is_empty() => data,
                _ => take_text(&mut value, "/alternatives/0")?,
            }
        }
        OpenAi => {
            let mut text = take_text(&mut value, "/choices/0/message/content")?;
            text.truncate(text.trim_end().len());
            let leading = text.len() - text.trim_start().len();
            text.drain(..leading);
            text
        }
    };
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

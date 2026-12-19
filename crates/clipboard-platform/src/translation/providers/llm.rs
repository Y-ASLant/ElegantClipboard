use super::{
    LlmRoute, Request, Result, TranslationError, TranslationLanguage, Url, Value, bearer,
    chinese_code, http, json_request, request, sensitive_header, take_text,
};
use crate::translation::{LlmConfig, LlmProtocol};
use serde::Serialize;

impl LlmProtocol {
    pub fn default_endpoint(self) -> &'static str {
        match self {
            Self::ChatCompletions => "https://api.deepseek.com/v1",
            Self::Responses => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::ChatCompletions => "gpt-4o-mini",
            Self::Responses => "gpt-5.4-mini",
            Self::Anthropic => "claude-haiku-4-5",
            Self::Gemini => "gemini-3.1-flash-lite",
        }
    }

    pub(super) fn url_for(self, endpoint: &str, key: &str, route: LlmRoute<'_>) -> Result<Url> {
        let key = key.trim();
        if key.is_empty() || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(TranslationError::MissingCredentials);
        }
        let endpoint = endpoint.trim();
        let mut url = super::custom_endpoint(if endpoint.is_empty() {
            self.default_endpoint()
        } else {
            endpoint
        })?;
        let path = url.path().trim_end_matches('/');
        let suffix = match self {
            Self::ChatCompletions => "/chat/completions",
            Self::Responses => "/responses",
            Self::Anthropic => "/messages",
            Self::Gemini => ":generateContent",
        };
        let (base, fixed_model) = if self == Self::Gemini {
            if let Some(full) = path.strip_suffix(suffix) {
                let (base, id) = full
                    .rsplit_once("/models/")
                    .ok_or(TranslationError::InvalidEndpoint)?;
                validate_model_id(id)?;
                (base, Some(id))
            } else {
                (path.strip_suffix("/models").unwrap_or(path), None)
            }
        } else {
            (path.strip_suffix(suffix).unwrap_or(path), None)
        };
        let base = if path.is_empty() && self != Self::ChatCompletions {
            "/v1"
        } else {
            base
        };
        let path = match route {
            LlmRoute::Models => format!("{base}/models"),
            LlmRoute::Translate(raw) if self == Self::Gemini => {
                let raw = raw.trim();
                let id = if raw.is_empty() {
                    fixed_model.unwrap_or_else(|| self.default_model())
                } else {
                    let id = raw.strip_prefix("models/").unwrap_or(raw);
                    validate_model_id(id)?;
                    if fixed_model.is_some_and(|fixed| fixed != id) {
                        return Err(TranslationError::InvalidModel);
                    }
                    id
                };
                format!("{base}/models/{id}{suffix}")
            }
            LlmRoute::Translate(_) => format!("{base}{suffix}"),
        };
        url.set_path(&path);
        Ok(url)
    }

    pub(super) fn authenticated(
        self,
        method: http::Method,
        endpoint: &Url,
        api_key: &str,
    ) -> Result<http::request::Builder> {
        let key = api_key.trim();
        let builder = request(method, endpoint);
        Ok(match self {
            Self::ChatCompletions | Self::Responses => {
                builder.header(http::header::AUTHORIZATION, bearer(key)?)
            }
            Self::Anthropic => builder
                .header("x-api-key", sensitive_header(key)?)
                .header("anthropic-version", "2023-06-01"),
            Self::Gemini => builder.header("x-goog-api-key", sensitive_header(key)?),
        })
    }

    pub(super) fn request(
        self,
        config: &LlmConfig,
        endpoint: &Url,
        text: &str,
        from: TranslationLanguage,
        to: TranslationLanguage,
    ) -> Result<Request> {
        let source = if from == TranslationLanguage::Auto {
            "the detected language"
        } else {
            chinese_code(from, "Simplified Chinese")
        };
        let target = chinese_code(to, "Simplified Chinese");
        let prompt = format!(
            "Translate the user text from {source} to {target}. Return only the translation, without explanations."
        );
        let model = config.model.trim();
        let model = if model.is_empty() {
            self.default_model()
        } else {
            model
        };
        let post = self.authenticated(http::Method::POST, endpoint, &config.api_key)?;
        match self {
            Self::ChatCompletions => {
                #[derive(Serialize)]
                struct Chat<'a> {
                    model: &'a str,
                    messages: [Message<'a>; 2],
                }
                json_request(
                    post,
                    Chat {
                        model,
                        messages: [
                            Message {
                                role: "system",
                                content: &prompt,
                            },
                            Message::user(text),
                        ],
                    },
                )
            }
            Self::Responses => {
                #[derive(Serialize)]
                struct Responses<'a> {
                    model: &'a str,
                    instructions: &'a str,
                    input: &'a str,
                    store: bool,
                }
                json_request(
                    post,
                    Responses {
                        model,
                        instructions: &prompt,
                        input: text,
                        store: false,
                    },
                )
            }
            Self::Anthropic => {
                #[derive(Serialize)]
                struct Messages<'a> {
                    model: &'a str,
                    system: &'a str,
                    messages: [Message<'a>; 1],
                    max_tokens: u32,
                }
                json_request(
                    post,
                    Messages {
                        model,
                        system: &prompt,
                        messages: [Message::user(text)],
                        max_tokens: 8192,
                    },
                )
            }
            Self::Gemini => {
                #[derive(Serialize)]
                struct Part<'a> {
                    text: &'a str,
                }
                #[derive(Serialize)]
                struct Content<'a> {
                    parts: [Part<'a>; 1],
                }
                #[derive(Serialize)]
                #[serde(rename_all = "camelCase")]
                struct GenerateContent<'a> {
                    system_instruction: Content<'a>,
                    contents: [Content<'a>; 1],
                }
                json_request(
                    post,
                    GenerateContent {
                        system_instruction: Content {
                            parts: [Part { text: &prompt }],
                        },
                        contents: [Content {
                            parts: [Part { text }],
                        }],
                    },
                )
            }
        }
    }

    pub(super) fn translation(self, value: &mut Value) -> Result<String> {
        let mut text = String::new();
        match self {
            Self::ChatCompletions => {
                check_stop(value, "/choices/0/finish_reason", &["stop"])?;
                text = take_text(value, "/choices/0/message/content")?;
            }
            Self::Responses => {
                check_stop(value, "/status", &["completed"])?;
                for item in blocks(value, "/output")? {
                    match item["type"].as_str() {
                        Some("reasoning") => continue,
                        Some("message") => check_stop(item, "/status", &["completed"])?,
                        _ => return Err(TranslationError::InvalidResponse),
                    }
                    for part in blocks(item, "/content")? {
                        match part["type"].as_str() {
                            Some("output_text") => append_text(&mut text, part)?,
                            Some("refusal") => return Err(TranslationError::Rejected),
                            _ => return Err(TranslationError::InvalidResponse),
                        }
                    }
                }
            }
            Self::Anthropic => {
                check_stop(value, "/stop_reason", &["end_turn", "stop_sequence"])?;
                for part in blocks(value, "/content")? {
                    match part["type"].as_str() {
                        Some("text") => append_text(&mut text, part)?,
                        Some("thinking" | "redacted_thinking") => continue,
                        _ => return Err(TranslationError::InvalidResponse),
                    }
                }
            }
            Self::Gemini => {
                if value.pointer("/promptFeedback/blockReason").is_some() {
                    return Err(TranslationError::Rejected);
                }
                check_stop(value, "/candidates/0/finishReason", &["STOP"])?;
                for part in blocks(value, "/candidates/0/content/parts")? {
                    if part["thought"] != true {
                        append_text(&mut text, part)?;
                    }
                }
            }
        }
        text.truncate(text.trim_end().len());
        let leading = text.len() - text.trim_start().len();
        text.drain(..leading);
        Ok(text)
    }
}

// Gemini puts the model in the URL. Gateways may use provider/model names.
fn validate_model_id(model: &str) -> Result<()> {
    for segment in model.split('/') {
        if matches!(segment, "" | "." | "..")
            || !segment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err(TranslationError::InvalidModel);
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct Message<'a> {
    role: &'static str,
    content: &'a str,
}

impl<'a> Message<'a> {
    fn user(content: &'a str) -> Self {
        Self {
            role: "user",
            content,
        }
    }
}

// Compatible gateways may omit stop metadata. Never accept explicitly partial output.
fn check_stop(value: &Value, path: &str, complete: &[&str]) -> Result<()> {
    if let Some(reason) = value.pointer(path)
        && !reason.as_str().is_some_and(|s| complete.contains(&s))
    {
        return Err(TranslationError::Rejected);
    }
    Ok(())
}

fn blocks<'a>(value: &'a mut Value, path: &str) -> Result<&'a mut Vec<Value>> {
    value
        .pointer_mut(path)
        .and_then(Value::as_array_mut)
        .ok_or(TranslationError::InvalidResponse)
}

fn append_text(text: &mut String, part: &mut Value) -> Result<()> {
    let content = take_text(part, "/text")?;
    if text.is_empty() {
        *text = content;
    } else {
        text.push_str(&content);
    }
    Ok(())
}

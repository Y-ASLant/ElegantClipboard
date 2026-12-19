use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread::{self, JoinHandle},
    time::Instant,
};

use crate::http_proxy::ProxyMode;
use serde_json::json;

use crate::translation::{LlmConfig, LlmProtocol};
use LlmProtocol::{Anthropic, ChatCompletions, Gemini, Responses};
use TranslationLanguage::{English, Japanese};
use TranslationProvider::Llm;

#[test]
fn oversized_inputs_fail_before_contacting_a_provider() {
    let config = TranslationConfig {
        provider: Llm(ChatCompletions),
        ..TranslationConfig::default()
    };
    let input = "x".repeat(MAX_TRANSLATION_BYTES + 1);
    assert_eq!(
        config.translate(&input).err(),
        Some(TranslationError::TooLong {
            limit: MAX_TRANSLATION_BYTES,
            bytes: true,
        })
    );
}

mod catalog;

type CapturedRequest = (String, Vec<u8>);

fn serve_once(
    status: &'static str,
    headers: &'static str,
    response: Vec<u8>,
) -> (String, JoinHandle<CapturedRequest>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let worker = thread::spawn(move || respond(&listener, status, headers, &response));
    (address, worker)
}

fn respond(
    listener: &TcpListener,
    status: &str,
    headers: &str,
    response: &[u8],
) -> CapturedRequest {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("loopback accept: {error}"),
        }
    };
    // Windows can inherit the listener's nonblocking mode on accept.
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(&mut stream);
    let mut head = String::new();
    let mut line = String::new();
    let mut len = 0;
    loop {
        assert_ne!(
            reader.read_line(&mut line).unwrap(),
            0,
            "incomplete request"
        );
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            len = value.trim().parse().unwrap();
        }
        head.push_str(&line);
        line.clear();
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body).unwrap();
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n", response.len()).unwrap();
    // For oversized responses the client is allowed to close early.
    let _ = stream.write_all(response);
    (head, body)
}

#[test]
fn openai_accepts_base_and_full_chat_endpoints() {
    for suffix in [
        "/api/v1/",
        "/api/v1/chat/completions",
        "/api/v1/chat/completions/",
    ] {
        let (address, worker) = serve_once(
            "200 OK",
            "",
            br#"{"choices":[{"message":{"content":" hello\n"}}]}"#.to_vec(),
        );
        let config = TranslationConfig {
            provider: Llm(ChatCompletions),
            proxy: ProxyMode::None,
            openai: LlmConfig {
                endpoint: format!("{address}{suffix}?version=1"),
                api_key: " key-for-fixture ".into(),
                model: " compatible-test-model ".into(),
            },
            automatic: false,
            source_language: Japanese,
            target_language: English,
            ..TranslationConfig::default()
        };
        let result = config.translate("かな").unwrap();
        let (head, body) = worker.join().unwrap();
        assert_eq!(
            head.lines().next(),
            Some("POST /api/v1/chat/completions?version=1 HTTP/1.1")
        );
        assert!(
            head.lines()
                .any(|line| line.eq_ignore_ascii_case("Authorization: Bearer key-for-fixture"))
        );
        assert!(head.lines().any(|line| {
            line.eq_ignore_ascii_case(concat!(
                "User-Agent: ElegantClipboard/",
                env!("CARGO_PKG_VERSION")
            ))
        }));
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["model"], "compatible-test-model");
        assert!(
            body["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("from ja to en")
        );
        assert_eq!(
            body["messages"][1],
            json!({"role": "user", "content": "かな"})
        );
        assert_eq!(
            (result.text.as_str(), result.from, result.to),
            ("hello", Japanese, English)
        );
    }
}

#[test]
fn responses_uses_stateless_input_and_reads_all_message_text_after_reasoning() {
    let response = json!({"status":"completed","output":[
        {"type":"reasoning","summary":[]},
        {"type":"message","content":[{"type":"output_text","text":" 第一行\n"}]},
        {"type":"message","content":[{"type":"output_text","text":"第二行 "}]}
    ]});
    for suffix in ["/gateway/v1/", "/gateway/v1/responses/"] {
        let (address, worker) = serve_once("200 OK", "", serde_json::to_vec(&response).unwrap());
        let config = TranslationConfig {
            provider: Llm(Responses),
            proxy: ProxyMode::None,
            openai_responses: LlmConfig {
                endpoint: format!("{address}{suffix}?version=2"),
                api_key: "responses-key".into(),
                model: "custom-model".into(),
            },
            ..TranslationConfig::default()
        };
        let result = config.translate("First\nSecond").unwrap();
        let (head, body) = worker.join().unwrap();
        assert_eq!(result.text, "第一行\n第二行");
        assert!(head.starts_with("POST /gateway/v1/responses?version=2 HTTP/1.1\r\n"));
        assert!(
            head.lines()
                .any(|s| s.eq_ignore_ascii_case("Authorization: Bearer responses-key"))
        );
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["store"], false);
        assert_eq!(body["model"], "custom-model");
        assert_eq!(body["input"], "First\nSecond");
        assert!(
            body["instructions"]
                .as_str()
                .unwrap()
                .contains("Simplified Chinese")
        );
    }
}

#[test]
fn anthropic_separates_system_from_source_and_excludes_thinking() {
    let response = br#"{"stop_reason":"end_turn","content":[
        {"type":"thinking","thinking":"private"},
        {"type":"text","text":"Good "},{"type":"text","text":"morning"}
    ]}"#;
    for suffix in ["/v1", "/v1/messages/"] {
        let (address, worker) = serve_once("200 OK", "", response.to_vec());
        let config = TranslationConfig {
            provider: Llm(Anthropic),
            proxy: ProxyMode::None,
            anthropic: LlmConfig {
                endpoint: format!("{address}{suffix}"),
                api_key: "claude-key".into(),
                model: "claude-custom".into(),
            },
            ..TranslationConfig::default()
        };
        let result = config.translate("早安").unwrap();
        let (head, body) = worker.join().unwrap();
        assert_eq!(result.text, "Good morning");
        assert!(head.starts_with("POST /v1/messages HTTP/1.1\r\n"));
        assert!(
            head.lines()
                .any(|s| s.eq_ignore_ascii_case("x-api-key: claude-key"))
        );
        assert!(
            head.lines()
                .any(|s| s.eq_ignore_ascii_case("anthropic-version: 2023-06-01"))
        );
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["model"], "claude-custom");
        assert!(body["max_tokens"].as_u64().unwrap() > 0);
        assert!(
            body["system"]
                .as_str()
                .unwrap()
                .contains("from Simplified Chinese to en")
        );
        assert_eq!(body["messages"], json!([{"role":"user","content":"早安"}]));
    }
}

#[test]
fn gemini_routes_model_in_path_and_uses_only_visible_parts_of_first_candidate() {
    let response = br#"{"candidates":[
        {"finishReason":"STOP","content":{"parts":[
            {"thought":true,"text":"private"},{"text":"Good "},{"text":"morning"}
        ]}},
        {"content":{"parts":[{"text":"alternate"}]}}
    ]}"#;
    for (suffix, model, expected) in [
        ("/v1beta/", "gemini-test", "gemini-test"),
        ("/v1beta/models", "models/gemini-test", "gemini-test"),
        (
            "/v1beta/models/gemini-test:generateContent",
            "",
            "gemini-test",
        ),
        ("/v1beta", "vendor/model-v4.1", "vendor/model-v4.1"),
    ] {
        let (address, worker) = serve_once("200 OK", "", response.to_vec());
        let config = TranslationConfig {
            provider: Llm(Gemini),
            proxy: ProxyMode::None,
            gemini: LlmConfig {
                endpoint: format!("{address}{suffix}?version=1"),
                api_key: "gemini-key".into(),
                model: model.into(),
            },
            ..TranslationConfig::default()
        };
        let result = config.translate("早安").unwrap();
        let (head, body) = worker.join().unwrap();
        assert_eq!(result.text, "Good morning");
        assert!(head.starts_with(&format!(
            "POST /v1beta/models/{expected}:generateContent?version=1 HTTP/1.1\r\n"
        )));
        assert!(
            head.lines()
                .any(|s| s.eq_ignore_ascii_case("x-goog-api-key: gemini-key"))
        );
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert!(
            body["systemInstruction"]["parts"][0]["text"]
                .as_str()
                .unwrap()
                .contains("to en")
        );
        assert_eq!(body["contents"][0]["parts"][0]["text"], "早安");
    }
}

#[test]
fn llm_refusals_truncation_and_missing_parts_never_publish_partial_translations() {
    for (protocol, response) in [
        (
            ChatCompletions,
            r#"{"choices":[{"finish_reason":"length","message":{"content":"partial"}}]}"#,
        ),
        (
            Responses,
            r#"{"status":"incomplete","output":[{"type":"message","content":[{"type":"output_text","text":"partial"}]}]}"#,
        ),
        (
            Responses,
            r#"{"output":[{"type":"message","content":[{"type":"refusal","refusal":"private"}]}]}"#,
        ),
        (
            Anthropic,
            r#"{"stop_reason":"max_tokens","content":[{"type":"text","text":"partial"}]}"#,
        ),
        (
            Gemini,
            r#"{"candidates":[{"finishReason":"SAFETY","content":{"parts":[{"text":"partial"}]}}]}"#,
        ),
    ] {
        assert_eq!(
            parse_translation(Llm(protocol), response.as_bytes()),
            Err(TranslationError::Rejected)
        );
    }
    for (protocol, response) in [
        (
            Anthropic,
            r#"{"content":[{"type":"text","text":"partial"},{"type":"text"}]}"#,
        ),
        (
            Gemini,
            r#"{"candidates":[{"content":{"parts":[{"thought":true,"text":"private"}]}}]}"#,
        ),
    ] {
        assert_eq!(
            parse_translation(Llm(protocol), response.as_bytes()),
            Err(TranslationError::InvalidResponse)
        );
    }
}

#[test]
fn network_errors_never_echo_credentials_text_or_error_body() {
    for (status, headers, response, expected) in [
        (
            "307 Temporary Redirect",
            "Location: /redirect?key=private-url\r\n",
            br#"{"error":"private-body"}"#.to_vec(),
            TranslationError::HttpStatus(307),
        ),
        (
            "200 OK",
            "",
            br#"{"error":"private-body"}"#.to_vec(),
            TranslationError::Rejected,
        ),
    ] {
        let (address, worker) = serve_once(status, headers, response);
        let config = TranslationConfig {
            provider: Llm(ChatCompletions),
            proxy: ProxyMode::None,
            openai: LlmConfig {
                endpoint: format!("{address}/v1?key=private-url"),
                api_key: "private-key".into(),
                ..LlmConfig::default()
            },
            ..TranslationConfig::default()
        };
        let error = config.translate("private-source").err().unwrap();
        worker.join().unwrap();
        assert_eq!(error, expected);
        assert!(!format!("{error} {error:?}").contains("private-"));
    }
}

#[test]
fn oversized_success_responses_are_rejected() {
    let response = serde_json::to_vec(&json!({
        "choices": [{"message": {"content": "x".repeat(MAX_RESPONSE_BYTES as usize)}}]
    }))
    .unwrap();
    let (address, worker) = serve_once("200 OK", "", response);
    let config = TranslationConfig {
        provider: Llm(ChatCompletions),
        proxy: ProxyMode::None,
        openai: LlmConfig {
            endpoint: address,
            api_key: "fixture-key".into(),
            model: "fixture-model".into(),
        },
        ..TranslationConfig::default()
    };
    let error = config.translate("hello").err();
    worker.join().unwrap();
    assert_eq!(error, Some(TranslationError::InvalidResponse));
}

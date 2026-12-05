use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread::{self, JoinHandle},
    time::Instant,
};

use crate::http_proxy::ProxyMode;
use serde_json::json;

use TranslationLanguage::{Auto, Chinese, English, Japanese, Korean};
use TranslationProvider::{Baidu, DeepLx, GoogleApi, GoogleFree, Microsoft, OpenAi};

#[test]
fn fixed_requests_encode_text_credentials_and_provider_language_codes() {
    let text = "汉字 & a+b?";
    let request = microsoft_request(
        Url::parse(EDGE_TRANSLATE).unwrap(),
        text,
        Auto,
        Chinese,
        "fixture-token",
    )
    .unwrap();
    assert_eq!(request.method(), http::Method::POST);
    assert_eq!(request.uri().query(), Some("api-version=3.0&to=zh-Hans"));
    assert_eq!(
        request.headers()[http::header::AUTHORIZATION],
        "Bearer fixture-token"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(request.body()).unwrap(),
        json!([{ "Text": text }])
    );

    let request =
        google_free_request(Url::parse(GOOGLE_FREE).unwrap(), text, Chinese, Japanese).unwrap();
    assert_eq!(request.method(), http::Method::GET);
    assert_eq!(
        request.uri().query(),
        Some("client=gtx&sl=zh-CN&tl=ja&dt=t&q=%E6%B1%89%E5%AD%97+%26+a%2Bb%3F")
    );

    let request =
        google_api_request(Url::parse(GOOGLE_API).unwrap(), text, Auto, Chinese, "k+&?").unwrap();
    assert_eq!(request.method(), http::Method::POST);
    assert_eq!(request.uri().query(), Some("key=k%2B%26%3F"));
    assert_eq!(
        serde_json::from_slice::<Value>(request.body()).unwrap(),
        json!({"q": text, "target": "zh-CN", "format": "text"})
    );

    // Public example from Baidu's API documentation, with non-ISO language codes
    // to check conversion. The language pair is not part of the digest.
    let request = baidu_request(
        Url::parse(BAIDU).unwrap(),
        "apple",
        Japanese,
        Korean,
        "2015063000000001",
        "12345678",
        "1435660288",
    )
    .unwrap();
    assert_eq!(
        request.headers()[http::header::CONTENT_TYPE],
        "application/x-www-form-urlencoded",
    );
    assert_eq!(
        request.body().as_slice(),
        b"q=apple&from=jp&to=kor&appid=2015063000000001&salt=1435660288&sign=f89f9594663708c1605f3d736d01d2d4",
    );
}

#[test]
fn fixed_provider_results_reassemble_segments_without_silent_partial_success() {
    assert_eq!(
        parse_translation(
            Microsoft,
            br#"[{"translations":[{"text":"first","to":"en"}]}]"#
        )
        .unwrap(),
        "first"
    );
    assert_eq!(
        parse_translation(
            GoogleFree,
            br#"[[["Hello. ","original"],["Goodbye.","original"],[null,null]],null,"ja"]"#
        )
        .unwrap(),
        "Hello. Goodbye."
    );
    assert_eq!(
        parse_translation(
            GoogleApi,
            br#"{"data":{"translations":[{"translatedText":"a & b"}]}}"#
        )
        .unwrap(),
        "a & b"
    );
    assert_eq!(
        parse_translation(
            Baidu,
            br#"{"trans_result":[{"dst":"line one"},{"dst":"line two"}]}"#
        )
        .unwrap(),
        "line one\nline two"
    );
    assert_eq!(
        parse_translation(Baidu, br#"{"error_code":"54001","error_msg":"private"}"#),
        Err(TranslationError::Rejected)
    );
    assert_eq!(
        parse_translation(Baidu, br#"{"trans_result":[{"dst":"line one"},{}]}"#),
        Err(TranslationError::InvalidResponse)
    );
    assert_eq!(
        parse_translation(GoogleFree, br#"[[["line one"],{}]]"#),
        Err(TranslationError::InvalidResponse)
    );
}

#[test]
fn oversized_inputs_fail_before_contacting_a_provider() {
    for (provider, input, expected) in [
        (
            GoogleFree,
            "中".repeat(667),
            TranslationError::TooLong {
                limit: 2_000,
                bytes: true,
            },
        ),
        (
            Baidu,
            "中".repeat(2_001),
            TranslationError::TooLong {
                limit: 6_000,
                bytes: true,
            },
        ),
        (
            GoogleApi,
            "🗣".repeat(5_001),
            TranslationError::TooLong {
                limit: 5_000,
                bytes: false,
            },
        ),
        (
            OpenAi,
            "x".repeat(MAX_TRANSLATION_BYTES + 1),
            TranslationError::TooLong {
                limit: MAX_TRANSLATION_BYTES,
                bytes: true,
            },
        ),
    ] {
        let config = TranslationConfig {
            provider,
            ..TranslationConfig::default()
        };
        assert_eq!(config.translate(&input).err(), Some(expected));
    }
}

type CapturedRequest = (String, Vec<u8>);

fn serve_once(
    status: &'static str,
    headers: &'static str,
    response: Vec<u8>,
) -> (String, JoinHandle<CapturedRequest>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let worker = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("loopback accept: {error}"),
            }
        };
        drop(listener);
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
        let _ = stream.write_all(&response);
        (head, body)
    });
    (address, worker)
}

#[test]
fn deeplx_posts_json_to_the_exact_endpoint() {
    let (address, worker) = serve_once(
        "200 OK",
        "",
        br#"{"code":200,"data":"","alternatives":["hello"]}"#.to_vec(),
    );
    let config = TranslationConfig {
        provider: DeepLx,
        proxy: ProxyMode::None,
        deeplx_endpoint: format!(" {address}/token/translate?version=1 "),
        ..TranslationConfig::default()
    };
    let result = config.translate(" 你好 \n").unwrap();
    let (head, body) = worker.join().unwrap();
    assert_eq!(
        head.lines().next(),
        Some("POST /token/translate?version=1 HTTP/1.1")
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"text": "你好", "source_lang": "ZH", "target_lang": "EN"})
    );
    assert_eq!(
        (result.text.as_str(), result.from, result.to),
        ("hello", Chinese, English)
    );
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
            provider: OpenAi,
            proxy: ProxyMode::None,
            openai_endpoint: format!("{address}{suffix}?version=1"),
            openai_api_key: " key-for-fixture ".into(),
            openai_model: " compatible-test-model ".into(),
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
            provider: OpenAi,
            proxy: ProxyMode::None,
            openai_endpoint: format!("{address}/v1?key=private-url"),
            openai_api_key: "private-key".into(),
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
        "data": "x".repeat(MAX_RESPONSE_BYTES as usize)
    }))
    .unwrap();
    let (address, worker) = serve_once("200 OK", "", response);
    let config = TranslationConfig {
        provider: DeepLx,
        proxy: ProxyMode::None,
        deeplx_endpoint: format!("{address}/translate"),
        ..TranslationConfig::default()
    };
    let error = config.translate("hello").err();
    worker.join().unwrap();
    assert_eq!(error, Some(TranslationError::InvalidResponse));
}

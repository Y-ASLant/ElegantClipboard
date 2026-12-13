use super::*;

#[test]
fn model_list_uses_provider_auth_and_replaces_full_operation_path() {
    for (protocol, path, auth) in [
        (
            ChatCompletions,
            "/chat/completions",
            "Authorization: Bearer api-fixture",
        ),
        (
            Responses,
            "/responses/",
            "Authorization: Bearer api-fixture",
        ),
        (Anthropic, "/messages", "x-api-key: api-fixture"),
        (
            Gemini,
            "/models/vendor/flash:generateContent",
            "x-goog-api-key: api-fixture",
        ),
    ] {
        let (address, server) = serve_once(
            "200 OK",
            "",
            br#"{"data":[{"id":"vendor/flash"},{"id":""},{"id":"vendor/flash"},{"id":"chat"}]}"#
                .to_vec(),
        );
        let ids = protocol
            .list_models(
                &format!("{address}/proxy/v1{path}?tenant=a"),
                " api-fixture ",
                ProxyMode::None,
                "",
            )
            .unwrap();
        let (head, body) = server.join().unwrap();
        assert_eq!(ids, ["chat", "vendor/flash"]);
        assert!(head.starts_with("GET /proxy/v1/models?tenant=a HTTP/1.1\r\n"));
        assert!(head.lines().any(|h| h.eq_ignore_ascii_case(auth)));
        if protocol == Anthropic {
            assert!(
                head.lines()
                    .any(|h| h.eq_ignore_ascii_case("anthropic-version: 2023-06-01"))
            );
        }
        assert!(body.is_empty());
    }
}

#[test]
fn gemini_unversioned_host_uses_stable_api_for_discovery_and_translation() {
    let (address, server) = serve_once(
        "200 OK",
        "",
        br#"{"models":[
        {"name":"models/embed","supportedGenerationMethods":["embedContent"]},
        {"name":"models/vendor/flash","supportedGenerationMethods":["generateContent"]}
    ]}"#
        .to_vec(),
    );
    let ids = Gemini
        .list_models(&address, "key", ProxyMode::None, "")
        .unwrap();
    assert_eq!(ids, ["vendor/flash"]);
    assert!(
        server
            .join()
            .unwrap()
            .0
            .starts_with("GET /v1/models HTTP/1.1\r\n")
    );

    let (address, server) = serve_once(
        "200 OK",
        "",
        br#"{"candidates":[{"content":{"parts":[{"text":"ok"}]}}]}"#.to_vec(),
    );
    let config = TranslationConfig {
        provider: Llm(Gemini),
        proxy: ProxyMode::None,
        gemini: LlmConfig {
            endpoint: address,
            model: ids.into_iter().next().unwrap(),
            api_key: "key".into(),
        },
        ..TranslationConfig::default()
    };
    assert_eq!(config.translate("Hello").unwrap().text, "ok");
    assert!(
        server
            .join()
            .unwrap()
            .0
            .starts_with("POST /v1/models/vendor/flash:generateContent HTTP/1.1\r\n")
    );
}

#[test]
fn pagination_follows_opaque_cursors_on_the_same_endpoint_and_rejects_cycles() {
    for (protocol, base, cursor, first, second) in [
        (
            Anthropic,
            "/v1",
            "after_id=a%2Fb",
            r#"{"data":[{"id":"one"}],"has_more":true,"last_id":"a/b"}"#,
            r#"{"data":[{"id":"two"}],"has_more":false}"#,
        ),
        (
            Gemini,
            "/v1beta",
            "pageToken=a%2Bb",
            r#"{"models":[{"name":"models/one"}],"nextPageToken":"a+b"}"#,
            r#"{"models":[{"name":"models/two"}]}"#,
        ),
    ] {
        for repeated in [false, true] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            let endpoint = format!("http://{}{base}?tenant=1", listener.local_addr().unwrap());
            let server = thread::spawn(move || {
                respond(&listener, "200 OK", "", first.as_bytes());
                respond(
                    &listener,
                    "200 OK",
                    "",
                    if repeated { first } else { second }.as_bytes(),
                )
            });
            let ids = protocol.list_models(&endpoint, "key", ProxyMode::None, "");
            let (head, _) = server.join().unwrap();
            assert!(head.starts_with(&format!("GET {base}/models?tenant=1&{cursor} HTTP/1.1\r\n")));
            if repeated {
                assert_eq!(ids, Err(TranslationError::InvalidResponse));
            } else {
                assert_eq!(ids.unwrap(), ["one", "two"]);
            }
        }
    }
}

#[test]
fn rejected_catalog_never_redirects_or_discloses_credentials() {
    let (address, server) = serve_once(
        "307 Temporary Redirect",
        "Location: /other\r\n",
        b"private-body".to_vec(),
    );
    let result = Responses.list_models(
        &format!("{address}/v1?key=private-url"),
        "private-key",
        ProxyMode::None,
        "",
    );
    server.join().unwrap();
    assert_eq!(result, Err(TranslationError::HttpStatus(307)));
    assert_eq!(
        Gemini.list_models("", "   ", ProxyMode::None, ""),
        Err(TranslationError::MissingCredentials)
    );
}

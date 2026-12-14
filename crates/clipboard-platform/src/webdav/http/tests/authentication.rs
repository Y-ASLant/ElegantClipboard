use std::collections::HashMap;

use sha2::{Digest, Sha256};

use super::*;

const HEAD: &str = "HEAD /dav/base%20path/a%23b HTTP/1.1";
const BASIC: &str = "WWW-Authenticate: Basic realm=\"dav\"\r\n";

fn challenge(nonce: &str, stale: bool) -> String {
    format!(
        "WWW-Authenticate: Digest realm=\"my, dav\", nonce=\"{nonce}\", opaque=\"CaseSensitive\", \
         algorithm=SHA-256, qop=\"auth,auth-int\", stale={stale}\r\n"
    )
}

fn fields(header: Option<&str>) -> HashMap<&str, String> {
    let challenges = http_auth::parse_challenges(header.unwrap()).unwrap();
    assert_eq!(challenges.len(), 1);
    let challenge = &challenges[0];
    assert_eq!(challenge.scheme, "Digest");
    challenge
        .params
        .iter()
        .map(|(k, v)| (*k, v.to_unescaped()))
        .collect()
}

// Recompute the server's expected response using the actual request line and client nonce.
fn verify_sha256(request: &str, header: Option<&str>, nonce: &str, count: u32) {
    let params = fields(header);
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap();
    let uri = parts.next().unwrap();
    assert_eq!(params["username"], "user");
    assert_eq!(params["uri"], uri);
    assert_eq!(params["realm"], "my, dav");
    assert_eq!(params["opaque"], "CaseSensitive");
    assert_eq!(params["nonce"], nonce);
    assert_eq!(params["nc"], format!("{count:08x}"));
    assert_eq!(params["algorithm"], "SHA-256");
    assert_eq!(params["qop"], "auth");
    let hash = |s: &str| hex::encode(Sha256::digest(s));
    let a1 = hash("user:my, dav:pass");
    let a2 = hash(&format!("{method}:{uri}"));
    let cnonce = &params["cnonce"];
    let expected = hash(&format!("{a1}:{nonce}:{count:08x}:{cnonce}:auth:{a2}"));
    assert_eq!(params["response"], expected);
}

#[test]
fn prefers_digest_and_replays_the_stream_after_a_stale_nonce() {
    const PROBE: &str = "PROPFIND /dav/base%20path/ HTTP/1.1";
    const PUT: &str = "PUT /dav/base%20path/a%23b HTTP/1.1";
    let (mut connection, worker) = serve(vec![
        Exchange {
            headers: format!("{BASIC}{}", challenge("Old", false)),
            ..exchange(PROBE, "401 Unauthorized")
        },
        Exchange {
            body: COLLECTION,
            check_auth: |r, h| verify_sha256(r, h, "Old", 1),
            ..exchange(PROBE, "207 Multi-Status")
        },
        Exchange {
            headers: challenge("New", true),
            check_auth: |r, h| verify_sha256(r, h, "Old", 2),
            ..exchange(PUT, "401 Unauthorized")
        },
        Exchange {
            check_auth: |r, h| verify_sha256(r, h, "New", 1),
            ..exchange(PUT, "201 Created")
        },
        Exchange {
            check_auth: |r, h| verify_sha256(r, h, "New", 2),
            ..exchange(HEAD, "200 OK")
        },
    ]);
    connection.remote_dir.clear();
    let client = client(&connection);
    client.test().unwrap();
    let data = vec![42; 1024 * 1024];
    client
        .upload(
            &["a#b"],
            "application/octet-stream",
            data.len() as u64,
            Cursor::new(data),
        )
        .unwrap();
    assert!(client.exists(&["a#b"]).unwrap());
    worker.join().unwrap();
}

#[test]
fn md5_auth_int_signs_the_conditional_put_body() {
    const PUT: &str = "PUT /dav/base%20path/vault HTTP/1.1";
    const MARKER: &[u8] = b"encrypted marker";
    let (mut connection, worker) = serve(vec![
        Exchange {
            headers: "WWW-Authenticate: Digest realm=\"dav\", nonce=\"N\", qop=\"auth-int\"\r\n"
                .into(),
            create_body: Some(MARKER),
            ..exchange(PUT, "401 Unauthorized")
        },
        Exchange {
            create_body: Some(MARKER),
            check_auth: |_, header| {
                let params = fields(header);
                assert_eq!(params["qop"], "auth-int");
                let hash = |s: &[u8]| hex::encode(md5::Md5::digest(s));
                let a1 = hash(b"user:dav:pass");
                let a2 = hash(format!("PUT:/dav/base%20path/vault:{}", hash(MARKER)).as_bytes());
                let cnonce = &params["cnonce"];
                let expected = hash(format!("{a1}:N:00000001:{cnonce}:auth-int:{a2}").as_bytes());
                assert_eq!(params["response"], expected);
            },
            ..exchange(PUT, "412 Precondition Failed")
        },
    ]);
    connection.remote_dir.clear();
    assert!(!client(&connection).create(&["vault"], MARKER).unwrap());
    worker.join().unwrap();
}

#[test]
fn basic_is_sent_only_after_a_challenge_and_reused_for_download() {
    let basic = |_: &str, header: Option<&str>| assert_eq!(header, Some("Basic dXNlcjpwYXNz"));
    let (mut connection, worker) = serve(vec![
        Exchange {
            headers: BASIC.into(),
            ..exchange(HEAD, "401 Unauthorized")
        },
        Exchange {
            check_auth: basic,
            ..exchange(HEAD, "200 OK")
        },
        Exchange {
            check_auth: basic,
            body: "data",
            ..exchange("GET /dav/base%20path/a%23b HTTP/1.1", "200 OK")
        },
    ]);
    connection.remote_dir.clear();
    let client = client(&connection);
    assert!(client.exists(&["a#b"]).unwrap());
    let mut body = client.download(&["a#b"]).unwrap().unwrap();
    assert_eq!(body.read_to_string().unwrap(), "data");
    worker.join().unwrap();
}

#[test]
fn same_origin_redirect_signs_the_new_path_and_unmodified_query() {
    const GET: &str = "GET /dav/base%20path/marker HTTP/1.1";
    let (mut connection, worker) = serve(vec![
        Exchange {
            headers: challenge("Origin", false),
            ..exchange(GET, "401 Unauthorized")
        },
        Exchange {
            headers: "Location: ../download?sig=A%2Fb+C%3D&part=2&part=1\r\n".into(),
            check_auth: |r, h| verify_sha256(r, h, "Origin", 1),
            ..exchange(GET, "302 Found")
        },
        Exchange {
            body: "marker bytes",
            check_auth: |r, h| verify_sha256(r, h, "Origin", 2),
            ..exchange(
                "GET /dav/download?sig=A%2Fb+C%3D&part=2&part=1 HTTP/1.1",
                "200 OK",
            )
        },
    ]);
    connection.remote_dir.clear();
    let mut body = client(&connection).download(&["marker"]).unwrap().unwrap();
    assert_eq!(body.read_to_string().unwrap(), "marker bytes");
    worker.join().unwrap();
}

#[test]
fn legacy_digest_without_qop_signs_the_encoded_uri() {
    let (mut connection, worker) = serve(vec![
        Exchange {
            headers:
                "WWW-Authenticate: Basic realm=\"dav\", Digest realm=\"dav\", nonce=\"abc\"\r\n"
                    .into(),
            ..exchange(HEAD, "401 Unauthorized")
        },
        Exchange {
            check_auth: |_, header| {
                let params = fields(header);
                assert!(!params.contains_key("qop"));
                let hash = |s: &str| hex::encode(md5::Md5::digest(s));
                let a1 = hash("user:dav:pass");
                let a2 = hash("HEAD:/dav/base%20path/a%23b");
                assert_eq!(params["response"], hash(&format!("{a1}:abc:{a2}")));
            },
            ..exchange(HEAD, "200 OK")
        },
    ]);
    connection.remote_dir.clear();
    assert!(client(&connection).exists(&["a#b"]).unwrap());
    worker.join().unwrap();
}

#[test]
fn unusable_challenge_does_not_expose_server_data_or_credentials() {
    let (mut connection, worker) = serve(vec![Exchange {
        headers:
            "WWW-Authenticate: Digest realm=\"private\", algorithm=unknown, nonce=\"sensitive\"\r\n"
                .into(),
        ..exchange(HEAD, "401 Unauthorized")
    }]);
    connection.remote_dir.clear();
    connection.password = "secret-login".into();
    let error = client(&connection).exists(&["a#b"]).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("HTTP 401"));
    for value in ["private", "sensitive", "secret-login"] {
        assert!(!message.contains(value));
    }
    worker.join().unwrap();
}

#[test]
fn digest_rejection_never_downgrades_or_loops_on_stale_challenges() {
    for (rejection, stale) in [
        (BASIC.to_owned(), false),
        (challenge("Rejected", false), false),
        (challenge("Expired", true), true),
    ] {
        let mut script = vec![
            Exchange {
                headers: challenge("First", false),
                ..exchange(HEAD, "401 Unauthorized")
            },
            Exchange {
                headers: rejection,
                check_auth: |r, h| verify_sha256(r, h, "First", 1),
                ..exchange(HEAD, "401 Unauthorized")
            },
        ];
        if stale {
            script.push(Exchange {
                headers: challenge("YetAnother", true),
                check_auth: |r, h| verify_sha256(r, h, "Expired", 1),
                ..exchange(HEAD, "401 Unauthorized")
            });
        }
        let (mut connection, worker) = serve(script);
        connection.remote_dir.clear();
        let error = client(&connection).exists(&["a#b"]).unwrap_err();
        assert!(error.to_string().contains("HTTP 401"));
        worker.join().unwrap();
    }
}

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

use super::*;
use crate::http_proxy::ProxyMode;

mod authentication;
mod redirects;

const COLLECTION: &str = r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
const FILE: &str = r#"<multistatus xmlns="DAV:"><response><href>/dav/base%20path/clipboard_sync.zip</href><propstat><prop><resourcetype/><getetag>"v1"</getetag></prop><status>HTTP/1.1 200 OK</status></propstat></response></multistatus>"#;

struct Exchange<'a> {
    request: &'a str,
    tunnel: Option<&'a str>,
    response: &'a str,
    headers: String,
    body: &'a str,
    create_body: Option<&'a [u8]>,
    if_match: bool,
    check_auth: fn(&str, Option<&str>),
}

fn exchange<'a>(request: &'a str, response: &'a str) -> Exchange<'a> {
    Exchange {
        request,
        tunnel: None,
        response,
        headers: String::new(),
        body: "",
        create_body: None,
        if_match: request.starts_with("DELETE "),
        check_auth: |_, header| assert!(header.is_none()),
    }
}

fn accept(listener: &TcpListener) -> TcpStream {
    let deadline = Instant::now() + Duration::from_secs(3);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("Did not receive connection: {error}"),
        }
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    stream
}

fn client(connection: &WebDavConnection) -> DavClient<'_> {
    fixture::trust_server(connection, || DavClient::new(connection)).unwrap()
}

fn serve(script: Vec<Exchange<'static>>) -> (WebDavConnection, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let connection = WebDavConnection {
        url: format!(
            "https://{}/dav/base%20path/",
            listener.local_addr().unwrap()
        ),
        remote_dir: "/My clips/日本%/".into(),
        username: "user".into(),
        password: "pass".into(),
        proxy: ProxyMode::None,
        proxy_url: String::new(),
    };
    let worker = thread::spawn(move || {
        for expected in script {
            let mut socket = accept(&listener);
            if let Some(target) = expected.tunnel {
                redirects::accept_connect(&mut socket, target);
            }
            let mut reader = BufReader::new(fixture::tls_stream(socket).unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim_end(), expected.request);
            let mut headers = String::new();
            let mut authorization = None;
            loop {
                line.clear();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("authorization")
                {
                    assert!(authorization.replace(value.trim().to_owned()).is_none());
                }
                headers.push_str(&line.to_ascii_lowercase());
            }
            (expected.check_auth)(expected.request, authorization.as_deref());
            if headers.contains("expect: 100-continue\r\n") {
                reader
                    .get_mut()
                    .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")
                    .unwrap();
            }
            if expected.request.starts_with("PROPFIND ") {
                assert!(headers.contains("depth: 0\r\n"));
            }
            if expected.if_match {
                assert!(headers.contains("if-match: \"v1\"\r\n"));
            }
            let length: u64 = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .map(|value| value.parse().unwrap())
                .unwrap_or(0);
            if let Some(data) = expected.create_body {
                assert!(headers.contains("if-none-match: *\r\n"));
                assert_eq!(length, data.len() as u64);
                let mut body = vec![0; data.len()];
                reader.read_exact(&mut body).unwrap();
                assert_eq!(body, data);
            } else if expected.request.starts_with("PUT ") {
                assert!(headers.contains("content-type: application/octet-stream\r\n"));
                assert!(!headers.contains("if-none-match:"));
                assert_eq!(length, 1048576);
                assert!(!headers.contains("transfer-encoding:"));
                let mut buffer = [0; 8192];
                for _ in 0..length / buffer.len() as u64 {
                    reader.read_exact(&mut buffer).unwrap();
                    assert!(buffer.iter().all(|&byte| byte == 42));
                }
            } else {
                let mut body = Vec::new();
                (&mut reader).take(length).read_to_end(&mut body).unwrap();
                if expected.request.starts_with("PROPFIND ") {
                    let xml =
                        roxmltree::Document::parse(std::str::from_utf8(&body).unwrap()).unwrap();
                    for tag in ["resourcetype", "getetag"] {
                        assert!(xml.descendants().any(|n| n.has_tag_name(("DAV:", tag))));
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 {}\r\nConnection: close\r\nContent-Length: {}\r\n{}\r\n{}",
                expected.response,
                expected.body.len(),
                expected.headers,
                expected.body
            );
            reader.into_inner().write_all(response.as_bytes()).unwrap();
        }
    });
    (connection, worker)
}

#[test]
fn checks_base_and_creates_encoded_collections() {
    let (connection, worker) = serve(vec![
        Exchange {
            body: COLLECTION,
            ..exchange("PROPFIND /dav/base%20path/ HTTP/1.1", "207 Multi-Status")
        },
        exchange(
            "MKCOL /dav/base%20path/My%20clips/ HTTP/1.1",
            "405 Method Not Allowed",
        ),
        Exchange {
            body: COLLECTION,
            ..exchange(
                "PROPFIND /dav/base%20path/My%20clips/ HTTP/1.1",
                "207 Multi-Status",
            )
        },
        exchange(
            "MKCOL /dav/base%20path/My%20clips/%E6%97%A5%E6%9C%AC%25/ HTTP/1.1",
            "201 Created",
        ),
        exchange(
            "MKCOL /dav/base%20path/My%20clips/%E6%97%A5%E6%9C%AC%25/media/ HTTP/1.1",
            "201 Created",
        ),
    ]);
    let client = client(&connection);
    client.test().unwrap();
    client.ensure_collections(&["media"]).unwrap();
    worker.join().unwrap();
}

#[test]
fn checks_file_status_and_streams_payloads() {
    let (mut connection, worker) = serve(vec![
        exchange("HEAD /dav/base%20path/a%23b.zip HTTP/1.1", "404 Not Found"),
        exchange("GET /dav/base%20path/a%23b.zip HTTP/1.1", "404 Not Found"),
        exchange(
            "GET /dav/base%20path/a%23b.zip HTTP/1.1",
            "401 Unauthorized",
        ),
        exchange(
            "HEAD /dav/base%20path/a%23b.zip HTTP/1.1",
            "503 Service Unavailable",
        ),
        exchange("PUT /dav/base%20path/a%23b.zip HTTP/1.1", "201 Created"),
        exchange("HEAD /dav/base%20path/a%23b.zip HTTP/1.1", "200 OK"),
        Exchange {
            body: "data",
            ..exchange("GET /dav/base%20path/a%23b.zip HTTP/1.1", "200 OK")
        },
    ]);
    connection.remote_dir.clear();
    let client = client(&connection);
    let path = &["a#b.zip"];
    assert!(!client.exists(path).unwrap());
    assert!(client.download(path).unwrap().is_none());
    assert!(
        client
            .download(path)
            .err()
            .unwrap()
            .to_string()
            .contains("HTTP 401")
    );
    assert!(
        client
            .exists(path)
            .unwrap_err()
            .to_string()
            .contains("HTTP 503")
    );
    client
        .upload(
            path,
            "application/octet-stream",
            1024 * 1024,
            Cursor::new(vec![42; 1024 * 1024]),
        )
        .unwrap();
    assert!(client.exists(path).unwrap());
    assert_eq!(
        client
            .download(path)
            .unwrap()
            .unwrap()
            .read_to_string()
            .unwrap(),
        "data"
    );
    worker.join().unwrap();
}

#[test]
fn rejects_insecure_or_credential_bearing_urls_before_connecting() {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let address = target.local_addr().unwrap();
    for url in [
        format!("http://{address}/"),
        format!("https://user:private@{address}/"),
        format!("https://@{address}/"),
        format!("https://{address}/?token=private"),
        format!("https://{address}/#private"),
        format!("https://{address}\\@private/"),
        format!("https:///{address}/"),
        format!("https:{address}/https://private"),
    ] {
        assert!(validate_server_url(&url).is_err());
        let connection = WebDavConnection {
            url,
            password: "private".into(),
            proxy: ProxyMode::None,
            ..WebDavConnection::default()
        };
        let error = DavClient::new(&connection).err().unwrap();
        assert!(!format!("{error:#}").contains("private"));
    }
    assert!(matches!(target.accept(), Err(e) if e.kind() == io::ErrorKind::WouldBlock));
}

#[test]
fn rejects_untrusted_issuer_and_trusted_certificate_for_wrong_host() {
    for wrong_host in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let connection = WebDavConnection {
            url: format!("https://{}/private-path", listener.local_addr().unwrap()),
            password: "private-password".into(),
            proxy: ProxyMode::None,
            ..WebDavConnection::default()
        };
        let worker = thread::spawn(move || {
            let socket = accept(&listener);
            let mut stream = if wrong_host {
                fixture::wrong_name_stream(socket)
            } else {
                fixture::tls_stream(socket).unwrap()
            };
            assert!(stream.read(&mut [0]).is_err());
            assert!(stream.conn.is_handshaking());
        });
        let client = if wrong_host {
            client(&connection)
        } else {
            DavClient::new(&connection).unwrap()
        };
        let error = client.test().unwrap_err();
        assert!(!format!("{error:#}").contains("private"));
        worker.join().unwrap();
    }
}

#[test]
fn marker_creation_is_conditional_and_only_conflicts_return_false() {
    let put = |response| Exchange {
        create_body: Some(b"encrypted marker"),
        ..exchange("PUT /dav/base%20path/vault HTTP/1.1", response)
    };
    let (mut connection, worker) = serve(vec![
        put("201 Created"),
        put("412 Precondition Failed"),
        put("403 Forbidden"),
    ]);
    connection.remote_dir.clear();
    let client = client(&connection);
    let create = || client.create(&["vault"], b"encrypted marker");
    assert!(create().unwrap());
    assert!(!create().unwrap());
    assert!(create().is_err());
    worker.join().unwrap();
}

#[test]
fn deletes_only_the_validated_legacy_file_and_rejects_replacement_races() {
    const PROBE: &str = "PROPFIND /dav/base%20path/clipboard_sync.zip HTTP/1.1";
    const DELETE: &str = "DELETE /dav/base%20path/clipboard_sync.zip HTTP/1.1";
    let probe = |body| Exchange {
        body,
        ..exchange(PROBE, "207 Multi-Status")
    };
    let (mut connection, worker) = serve(vec![
        probe(COLLECTION),
        exchange(PROBE, "404 Not Found"),
        probe(FILE),
        exchange(DELETE, "412 Precondition Failed"),
        probe(FILE),
        exchange(DELETE, "404 Not Found"),
        probe(FILE),
        exchange(DELETE, "204 No Content"),
    ]);
    connection.remote_dir.clear();
    let client = client(&connection);
    for path in [
        &[][..],
        &[LEGACY_MEDIA],
        &[LEGACY_MEDIA, "other.png"],
        &[LEGACY_MEDIA, "../zip"],
        &["vault"],
    ] {
        assert!(client.legacy_file(path).is_err());
    }
    let remove = || match client.legacy_file(&[LEGACY_ARCHIVE])? {
        Some(file) => file.delete(),
        None => Ok(false),
    };
    assert!(remove().is_err());
    assert!(!remove().unwrap());
    assert!(remove().is_err());
    assert!(!remove().unwrap());
    assert!(remove().unwrap());
    worker.join().unwrap();
}

#[test]
fn cleanup_stops_if_a_manifest_changes_before_the_read() {
    let (mut connection, worker) = serve(vec![
        Exchange {
            body: FILE,
            ..exchange(
                "PROPFIND /dav/base%20path/clipboard_sync.zip HTTP/1.1",
                "207 Multi-Status",
            )
        },
        Exchange {
            if_match: true,
            ..exchange(
                "GET /dav/base%20path/clipboard_sync.zip HTTP/1.1",
                "412 Precondition Failed",
            )
        },
    ]);
    connection.remote_dir.clear();
    let error = crate::webdav::legacy::clean(
        &client(&connection),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap_err();
    assert!(error.to_string().contains("HTTP 412"));
    worker.join().unwrap();
}

#[test]
fn invalid_legacy_index_never_echoes_plaintext_values() {
    let (mut connection, worker) = serve(vec![Exchange {
        body: r#"["private-path-containing-a-token"]"#,
        ..exchange("GET /dav/base%20path/media_map.json HTTP/1.1", "200 OK")
    }]);
    connection.remote_dir.clear();
    let error = crate::webdav::legacy::read_index(&client(&connection)).unwrap_err();
    assert!(!format!("{error:#}").contains("private-path-containing-a-token"));
    worker.join().unwrap();
}

#[test]
fn ambiguous_resources_and_non_strong_etags_never_authorize_deletion() {
    let url = Url::parse("https://dav.invalid/dav/base%20path/clipboard_sync.zip").unwrap();
    for xml in [
        FILE.replace("\"v1\"", "W/\"v1\""),
        FILE.replace("\"v1\"", "*"),
        FILE.replace("\"v1\"", "\"a\", \"b\""),
        FILE.replace("<getetag>\"v1\"</getetag>", ""),
        FILE.replace("<resourcetype/>", ""),
        FILE.replace("<resourcetype/>", "<resourcetype><other/></resourcetype>"),
        FILE.replace("200 OK", "404 Not Found"),
        FILE.replace("<href>/", "<href>https://other.invalid/"),
        FILE.replace("</multistatus>", "<response/></multistatus>"),
    ] {
        assert!(!matches!(
            properties::parse(&xml, &url),
            Ok(Resource::File(Some(_)))
        ));
    }
}

#[test]
fn rejects_redirect_without_using_target_or_exposing_its_credentials() {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let location = format!(
        "Location: http://user:secret@{}/target\r\n",
        target.local_addr().unwrap()
    );
    let (mut connection, worker) = serve(vec![Exchange {
        headers: location,
        ..exchange("HEAD /dav/base%20path/media HTTP/1.1", "302 Found")
    }]);
    connection.remote_dir.clear();
    let client = client(&connection);
    let error = client.exists(&["media"]).unwrap_err().to_string();
    assert!(error.contains("HTTP 302"));
    assert!(!error.contains("secret"));
    assert!(matches!(target.accept(), Err(e) if e.kind() == io::ErrorKind::WouldBlock));
    worker.join().unwrap();
}

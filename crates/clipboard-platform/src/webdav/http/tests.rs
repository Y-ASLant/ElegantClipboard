use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

use super::*;

const COLLECTION: &str = r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;

struct Exchange<'a> {
    request: &'a str,
    response: &'a str,
    headers: String,
    body: &'a str,
}

fn exchange<'a>(request: &'a str, response: &'a str) -> Exchange<'a> {
    Exchange {
        request,
        response,
        headers: String::new(),
        body: "",
    }
}

fn serve(script: Vec<Exchange<'static>>) -> (WebDavConnection, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let connection = WebDavConnection {
        url: format!("http://{}/dav/base%20path/", listener.local_addr().unwrap()),
        remote_dir: "/My clips/日本%/".into(),
        username: "user".into(),
        password: "pass".into(),
        proxy: ProxyMode::None,
        proxy_url: String::new(),
        accept_invalid_certs: false,
    };
    let worker = thread::spawn(move || {
        for expected in script {
            let deadline = Instant::now() + Duration::from_secs(3);
            let stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("Did not receive request {}: {error}", expected.request),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim_end(), expected.request);
            let mut headers = String::new();
            loop {
                line.clear();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                headers.push_str(&line.to_ascii_lowercase());
            }
            assert!(headers.contains("authorization: basic dxnlcjpwyxnz\r\n"));
            if expected.request.starts_with("PROPFIND ") {
                assert!(headers.contains("depth: 0\r\n"));
            }
            if expected.request.starts_with("PUT ") {
                assert!(headers.contains("content-type: application/octet-stream\r\n"));
                assert!(headers.contains("content-length: 1048576\r\n"));
                assert!(!headers.contains("transfer-encoding:"));
            }
            let length: u64 = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .map(|value| value.parse().unwrap())
                .unwrap_or(0);
            if expected.request.starts_with("PUT ") {
                let mut buffer = [0; 8192];
                for _ in 0..length / buffer.len() as u64 {
                    reader.read_exact(&mut buffer).unwrap();
                    assert!(buffer.iter().all(|&byte| byte == 42));
                }
            } else {
                let mut body = Vec::new();
                (&mut reader).take(length).read_to_end(&mut body).unwrap();
                if expected.request.starts_with("PROPFIND ") {
                    assert_eq!(body, RESOURCE_TYPE);
                }
            }
            let mut stream = reader.into_inner();
            write!(
                stream,
                "HTTP/1.1 {}\r\nConnection: close\r\nContent-Length: {}\r\n{}\r\n{}",
                expected.response,
                expected.body.len(),
                expected.headers,
                expected.body
            )
            .unwrap();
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
    let client = DavClient::new(&connection).unwrap();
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
    let client = DavClient::new(&connection).unwrap();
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
            io::repeat(42),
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
    let client = DavClient::new(&connection).unwrap();
    let error = client.exists(&["media"]).unwrap_err().to_string();
    assert!(error.contains("HTTP 302"));
    assert!(!error.contains("secret"));
    assert!(matches!(target.accept(), Err(e) if e.kind() == io::ErrorKind::WouldBlock));
    worker.join().unwrap();
}

#[cfg(windows)]
#[test]
fn windows_system_proxy_routes_by_scheme_and_bypasses_local_servers() {
    let proxy = "http=plain.proxy.test:8080;https=secure.proxy.test:8443";
    let exclusions = "<local>;127.*;*.internal.test";
    let http = Url::parse("http://dav.example.test/").unwrap();
    let https = Url::parse("https://dav.example.test/").unwrap();
    assert_eq!(
        windows_proxy(&http, proxy, exclusions).unwrap().host(),
        "plain.proxy.test"
    );
    assert_eq!(
        windows_proxy(&https, proxy, exclusions).unwrap().host(),
        "secure.proxy.test"
    );
    assert!(windows_proxy(&http, "https=secure.proxy.test:8443", exclusions).is_none());
    for url in [
        "http://localhost/",
        "http://127.0.0.1:8800/",
        "https://dav.internal.test/",
    ] {
        assert!(windows_proxy(&Url::parse(url).unwrap(), proxy, exclusions).is_none());
    }
}

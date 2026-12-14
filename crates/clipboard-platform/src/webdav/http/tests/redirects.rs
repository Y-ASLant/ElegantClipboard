use super::*;
use ureq::{
    config::Config,
    unversioned::{
        resolver::{ResolvedSocketAddrs, Resolver},
        transport::NextTimeout,
    },
};

const GET: &str = "GET /dav/base%20path/clipboard-v2.vault HTTP/1.1";
const PATH: &[&str] = &["clipboard-v2.vault"];
const BASIC: &str = "WWW-Authenticate: Basic realm=\"dav\"\r\n";

fn moved(request: &'static str, status: &'static str, location: &str) -> Exchange<'static> {
    Exchange {
        headers: format!("Location: {location}\r\n"),
        ..exchange(request, status)
    }
}

#[test]
fn five_relative_hops_work_but_a_sixth_is_not_requested() {
    let mut script = vec![
        moved(GET, "301 Moved Permanently", "/dl/first"),
        moved("GET /dl/first HTTP/1.1", "302 Found", "second"),
        moved("GET /dl/second HTTP/1.1", "303 See Other", "?part=3"),
        moved(
            "GET /dl/second?part=3 HTTP/1.1",
            "307 Temporary Redirect",
            "../last",
        ),
        moved("GET /last HTTP/1.1", "308 Permanent Redirect", "/target"),
        Exchange {
            body: "signed data",
            ..exchange("GET /target HTTP/1.1", "200 OK")
        },
    ];
    script.extend((0..6).map(|_| moved(GET, "302 Found", "clipboard-v2.vault")));
    let (mut connection, worker) = serve(script);
    connection.remote_dir.clear();
    let client = client(&connection);
    let mut body = client.download(PATH).unwrap().unwrap();
    assert_eq!(body.read_to_string().unwrap(), "signed data");
    let error = client.download(PATH).unwrap_err();
    assert!(error.to_string().contains("exceeded 5 redirects"));
    worker.join().unwrap();
}

#[test]
fn missing_download_target_is_not_a_missing_vault() {
    let (mut connection, worker) = serve(vec![
        moved(GET, "302 Found", "/expired?sig=private"),
        exchange("GET /expired?sig=private HTTP/1.1", "404 Not Found"),
        exchange(GET, "404 Not Found"),
    ]);
    connection.remote_dir.clear();
    let client = client(&connection);
    let error = client.download(PATH).unwrap_err();
    assert!(error.to_string().contains("HTTP 404"));
    assert!(!format!("{error:#}").contains("private"));
    assert!(client.download(PATH).unwrap().is_none());
    worker.join().unwrap();
}

#[test]
fn rejects_unsafe_or_ambiguous_locations_without_disclosing_them() {
    let cases = [
        "",
        "Location: /private\r\nLocation: /second\r\n",
        "Location: http://127.0.0.1/private\r\n",
        "Location: https://user:private@cdn.example.test/file\r\n",
        "Location: //@cdn.example.test/private\r\n",
        "Location: https:///private\r\n",
        "Location: /private#secret\r\n",
        "Location: https://cdn.example.test\\private\r\n",
        "Location: https://[invalid/private\r\n",
    ];
    let (mut connection, worker) = serve(
        cases
            .iter()
            .map(|headers| Exchange {
                headers: headers.to_string(),
                ..exchange(GET, "302 Found")
            })
            .collect(),
    );
    connection.remote_dir.clear();
    let client = client(&connection);
    for _ in cases {
        let error = client.download(PATH).unwrap_err();
        assert!(error.to_string().contains("302"), "{error:#}");
        assert!(!format!("{error:#}").contains("private"));
    }
    worker.join().unwrap();
}

#[test]
fn port_changes_and_non_public_addresses_are_blocked_before_connecting() {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let port = target.local_addr().unwrap().port();
    let hosts = [
        "127.0.0.1",
        "[::ffff:127.0.0.1]",
        "[::1]",
        "10.0.0.1",
        "169.254.169.254",
        "198.18.0.2",
        "198.19.0.3",
        "[fc00::1]",
        "[fe80::1]",
    ];
    let (mut connection, worker) = serve(
        hosts
            .iter()
            .map(|host| {
                moved(
                    GET,
                    "302 Found",
                    &format!("https://{host}:{port}/?sig=private"),
                )
            })
            .collect(),
    );
    connection.remote_dir.clear();
    let client = client(&connection);
    for _ in hosts {
        let error = client.download(PATH).unwrap_err();
        assert!(error.to_string().contains("non-public"), "{error:#}");
        assert!(!format!("{error:#}").contains("private"));
    }
    worker.join().unwrap();
    assert!(matches!(target.accept(), Err(e) if e.kind() == io::ErrorKind::WouldBlock));
}

// The loopback fixture terminates every CONNECT itself; it never dials any destination.
pub(super) fn accept_connect(socket: &mut TcpStream, target: &str) {
    let mut reader = BufReader::new(&mut *socket);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line, format!("CONNECT {target} HTTP/1.1\r\n"));
    loop {
        line.clear();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        assert!(!line.to_ascii_lowercase().starts_with("authorization:"));
    }
    socket
        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
        .unwrap();
}

#[derive(Debug)]
struct CdnDns {
    answers: &'static [[u8; 4]],
    probe: Option<[u8; 4]>,
}

impl Resolver for CdnDns {
    fn resolve(
        &self,
        uri: &http::Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        if uri.host() == Some("127.0.0.1") {
            return DefaultResolver::default().resolve(uri, config, timeout);
        }
        let mut addrs = self.empty();
        if uri.host() == Some("webdav-fake-ip.invalid") {
            addrs.push((self.probe.ok_or(ureq::Error::HostNotFound)?, 443).into());
        } else {
            assert!(config.proxy().is_some());
            for &ip in self.answers {
                addrs.push((ip, uri.port_u16().unwrap()).into());
            }
        }
        Ok(addrs)
    }
}

fn use_local_proxy(connection: &mut WebDavConnection) {
    let proxy_port = Url::parse(&connection.url).unwrap().port().unwrap();
    connection.proxy = ProxyMode::Custom;
    connection.proxy_url = format!("http://127.0.0.1:{proxy_port}");
    connection.url = "https://127.0.0.1/dav/base%20path/".into();
    connection.remote_dir.clear();
}

#[test]
fn signed_cdn_read_pins_public_ip_without_forwarding_auth() {
    check_signed_download(
        CdnDns {
            answers: &[[93, 184, 216, 34]],
            probe: None,
        },
        "93.184.216.34:30443",
    );
}

#[test]
fn local_fake_ip_proxy_receives_cdn_hostname_without_dav_auth() {
    check_signed_download(
        CdnDns {
            answers: &[[198, 18, 0, 17]],
            probe: Some([198, 18, 0, 18]),
        },
        "cdn.example.test:30443",
    );
}

fn check_signed_download(dns: CdnDns, target: &'static str) {
    const ORIGIN: Option<&str> = Some("127.0.0.1:443");
    const SIGNED: &str = "https://cdn.example.test:30443/dl?sig=A%2Fb+C%3D&part=1";
    const DOWNLOAD: &str = "GET /dl?sig=A%2Fb+C%3D&part=1 HTTP/1.1";
    let authenticated = |_: &str, h: Option<&str>| assert_eq!(h, Some("Basic dXNlcjpwYXNz"));
    let (mut connection, worker) = serve(vec![
        // A foreign challenge before DAV auth must not solicit the DAV password.
        Exchange {
            tunnel: ORIGIN,
            ..moved(GET, "302 Found", SIGNED)
        },
        Exchange {
            tunnel: Some(target),
            headers: BASIC.into(),
            ..exchange(DOWNLOAD, "401 Unauthorized")
        },
        Exchange {
            tunnel: ORIGIN,
            headers: BASIC.into(),
            ..exchange(GET, "401 Unauthorized")
        },
        Exchange {
            tunnel: ORIGIN,
            check_auth: authenticated,
            ..moved(GET, "302 Found", SIGNED)
        },
        // Relative hops at the CDN remain anonymous even with a cached DAV login.
        Exchange {
            tunnel: Some(target),
            ..moved(DOWNLOAD, "307 Temporary Redirect", "payload?sig=B%2B1")
        },
        Exchange {
            tunnel: Some(target),
            body: "vault marker",
            ..exchange("GET /payload?sig=B%2B1 HTTP/1.1", "200 OK")
        },
        Exchange {
            tunnel: ORIGIN,
            check_auth: authenticated,
            ..exchange("HEAD /dav/base%20path/media HTTP/1.1", "200 OK")
        },
    ]);
    use_local_proxy(&mut connection);
    let client = client(&connection);
    client
        .download_agent
        .set(redirect::agent(client.agent.config(), dns))
        .unwrap();
    let error = client.download(PATH).unwrap_err();
    assert!(error.to_string().contains("HTTP 401"));
    assert!(!format!("{error:#}").contains("sig="));
    let mut body = client.download(PATH).unwrap().unwrap();
    assert_eq!(body.read_to_string().unwrap(), "vault marker");
    assert!(client.exists(&["media"]).unwrap());
    worker.join().unwrap();
}

#[test]
fn fake_ip_requires_distinct_synthetic_dns_and_a_non_local_domain() {
    const MAPPED: [u8; 4] = [198, 18, 0, 17];
    const PROBE: Option<[u8; 4]> = Some([198, 18, 0, 18]);
    let dns = |answers, probe| CdnDns { answers, probe };
    let cases = [
        ("cdn.example.test", dns(&[MAPPED], None)),
        ("cdn.example.test", dns(&[MAPPED], Some(MAPPED))),
        ("cdn.example.test", dns(&[MAPPED, [10, 0, 0, 1]], PROBE)),
        ("cdn.example.test", dns(&[[192, 168, 1, 1]], PROBE)),
        ("198.18.0.17", dns(&[MAPPED], PROBE)),
        ("router.local", dns(&[MAPPED], PROBE)),
        ("localhost", dns(&[MAPPED], PROBE)),
    ];
    for (host, resolver) in cases {
        let (mut connection, worker) = serve(vec![Exchange {
            tunnel: Some("127.0.0.1:443"),
            ..moved(GET, "302 Found", &format!("https://{host}:30443/secret"))
        }]);
        use_local_proxy(&mut connection);
        let client = client(&connection);
        client
            .download_agent
            .set(redirect::agent(client.agent.config(), resolver))
            .unwrap();
        let error = client.download(PATH).unwrap_err();
        assert!(error.to_string().contains("non-public"), "{error:#}");
        assert!(!format!("{error:#}").contains("secret"));
        worker.join().unwrap();
    }
}

#[test]
fn writes_and_conditional_cleanup_never_follow_even_same_origin_redirects() {
    const PROBE: &str = "PROPFIND /dav/base%20path/clipboard_sync.zip HTTP/1.1";
    let (mut connection, worker) = serve(vec![
        Exchange {
            create_body: Some(b"marker"),
            ..moved(
                "PUT /dav/base%20path/vault HTTP/1.1",
                "307 Temporary Redirect",
                "/other",
            )
        },
        Exchange {
            body: FILE,
            ..exchange(PROBE, "207 Multi-Status")
        },
        Exchange {
            if_match: true,
            ..moved(
                "GET /dav/base%20path/clipboard_sync.zip HTTP/1.1",
                "302 Found",
                "/other",
            )
        },
        moved(
            "DELETE /dav/base%20path/clipboard_sync.zip HTTP/1.1",
            "308 Permanent Redirect",
            "/other",
        ),
    ]);
    connection.remote_dir.clear();
    let client = client(&connection);
    assert!(
        client
            .create(&["vault"], b"marker")
            .unwrap_err()
            .to_string()
            .contains("HTTP 307")
    );
    let file = client.legacy_file(&[LEGACY_ARCHIVE]).unwrap().unwrap();
    assert!(
        file.download()
            .unwrap_err()
            .to_string()
            .contains("HTTP 302")
    );
    assert!(file.delete().unwrap_err().to_string().contains("HTTP 308"));
    worker.join().unwrap();
}

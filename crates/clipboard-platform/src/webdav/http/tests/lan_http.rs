use super::*;

fn approved(url: &str) -> WebDavConnection {
    WebDavConnection {
        url: url.into(),
        confirmed_http_url: Some(url.into()),
        ..WebDavConnection::default()
    }
}

#[test]
fn http_requires_confirmation_for_the_exact_local_url() {
    for url in [
        "http://127.0.0.1:8080/dav/",
        "http://localhost/",
        "http://[::1]/",
        "http://192.168.1.5/dav/",
        "http://10.1.2.3:9000/",
        "http://172.16.0.1/",
        "http://172.31.255.254/",
        "http://[fd12:3456::1]/",
        "http://[fc00::1]/",
        "http://nas/",
        "http://nas.local/",
        "http://files.lan/",
        "http://files.home.arpa/",
    ] {
        let mut connection = approved(url);
        assert!(is_lan_http_url(url));
        assert!(DavClient::new(&connection).is_ok(), "{url}");
        connection.confirmed_http_url = None;
        assert!(DavClient::new(&connection).is_err());
        assert!(validate_server_url(url).is_err());
    }
    let mut connection = approved("http://192.168.2.1:8888/dav");
    for other in [
        "http://192.168.2.1:8889/dav",
        "http://192.168.2.2:8888/dav",
        "http://192.168.2.1:8888/other",
    ] {
        connection.url = other.to_owned();
        assert!(DavClient::new(&connection).is_err());
    }
}

#[test]
fn approval_never_permits_public_or_ambiguous_http_urls() {
    for url in [
        "http://webdav.123pan.cn/webdav/",
        "http://localhost.example.org/",
        "http://nas.local.evil.com/",
        "http://8.8.8.8/",
        "http://172.15.255.255/",
        "http://172.32.0.1/",
        "http://192.169.0.1/",
        "http://0.0.0.0/",
        "http://198.18.0.11/",
        "http://169.254.169.254/",
        "http://[::]/",
        "http://[2606:4700:4700::1111]/",
        "http://[::ffff:8.8.8.8]/",
        "http://127.1/",
        "http://0x7f000001/",
        "http://user:private@127.0.0.1/",
        "http://@localhost/",
        "http://localhost/?private",
        "http://localhost/#private",
        "http://localhost:0/",
        "http://localhost\\@private/",
        "http:///localhost/",
        "ftp://192.168.1.2/",
    ] {
        assert!(!is_lan_http_url(url), "{url}");
        let error = DavClient::new(&approved(url)).err().unwrap();
        assert!(!format!("{error:#}").contains("private"));
    }
}

#[test]
fn confirmed_http_connects_directly_and_refuses_redirects() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    other.set_nonblocking(true).unwrap();
    let mut connection = approved(&format!("http://{}/dav/", server.local_addr().unwrap()));
    connection.remote_dir.clear();
    connection.proxy = ProxyMode::Custom;
    connection.proxy_url = format!("http://{}", other.local_addr().unwrap());
    let location = format!("https://{}/private", other.local_addr().unwrap());
    let worker = thread::spawn(move || {
        for expected in [
            Exchange {
                body: COLLECTION,
                ..exchange("PROPFIND /dav/ HTTP/1.1", "207 Multi-Status")
            },
            Exchange {
                create_body: Some(b"marker"),
                ..exchange("PUT /dav/marker HTTP/1.1", "201 Created")
            },
            Exchange {
                body: "marker",
                ..exchange("GET /dav/marker HTTP/1.1", "200 OK")
            },
            Exchange {
                headers: format!("Location: {location}\r\n"),
                ..exchange("GET /dav/redirect HTTP/1.1", "302 Found")
            },
        ] {
            respond(accept(&server), expected);
        }
    });
    let client = DavClient::new(&connection).unwrap();
    client.test().unwrap();
    assert!(client.create(&["marker"], b"marker").unwrap());
    assert_eq!(
        client
            .download(&["marker"])
            .unwrap()
            .unwrap()
            .read_to_string()
            .unwrap(),
        "marker"
    );
    let error = client.download(&["redirect"]).unwrap_err();
    assert!(error.to_string().contains("HTTP 302"));
    assert!(matches!(other.accept(), Err(error) if error.kind() == io::ErrorKind::WouldBlock));
    worker.join().unwrap();
}

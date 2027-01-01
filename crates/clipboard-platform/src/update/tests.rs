use super::*;
use ed25519_dalek::{Signer, SigningKey};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread,
    time::Instant,
};
use update_manifest::{Asset, asset_names};

fn signed(version: &str) -> (Vec<u8>, Vec<u8>, String) {
    let key = SigningKey::from_bytes(&[71; 32]);
    let changelog = format!(
        "# History\r\n## 9.0.0 · Stable\r\nfuture\r\n## {version} · 2027-01-02\r\nnew\r\n## 2.0.0\r\nolder\r\n## 1.9.0-beta.7\r\nbeta"
    );
    let assets = asset_names(version)
        .into_iter()
        .enumerate()
        .map(|(index, name)| Asset {
            name,
            size: 100 + index as u64,
            sha256: hex::encode([index as u8 + 1; 32]),
        })
        .collect();
    let json = serde_json::to_vec(&Manifest::new(version, changelog, assets).unwrap()).unwrap();
    let signature = key.sign(&json).to_bytes().to_vec();
    (json, signature, hex::encode(key.verifying_key().as_bytes()))
}

// Exercise the actual HTTP reader and fail on unexpected requests, including
// attempts to fall back to an unsigned API or to follow an untrusted feed link.
fn serve(
    current: &str,
    key: &str,
    responses: Vec<(&'static str, u16, Vec<u8>)>,
) -> Result<UpdateStatus> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let root = format!("http://{}/releases", listener.local_addr()?);
    listener.set_nonblocking(true)?;
    let feed_root = root.clone();
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        for (path, status, body) in responses {
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("expected {path}: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut lines = BufReader::new(&stream).lines();
            let request = lines.next().unwrap().unwrap();
            assert_eq!(request, format!("GET /releases{path} HTTP/1.1"));
            for line in lines {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                assert!(!line.to_ascii_lowercase().starts_with("authorization:"));
            }
            let body = if path == ".atom" {
                String::from_utf8(body)
                    .unwrap()
                    .replace("$repo", &feed_root)
                    .into_bytes()
            } else {
                body
            };
            write!(
                stream,
                "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        }
    });
    let agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(3)))
        .build()
        .into();
    let result = check(&agent, &root, current, key);
    server.join().unwrap();
    result
}

const JSON: &str = "/latest/download/latest.json";
const SIGNATURE: &str = "/latest/download/latest.json.sig";

#[test]
fn only_a_newer_signed_stable_version_is_installable_and_history_stays_ordered() -> Result<()> {
    let (raw, sig, key) = signed("2.0.2");
    let check = |current| {
        serve(
            current,
            &key,
            vec![(JSON, 200, raw.clone()), (SIGNATURE, 200, sig.clone())],
        )
    };
    let status = check("2.0.1")?;
    let info = status.available.unwrap();
    assert_eq!(info.version, "2.0.2");
    assert_eq!(info.download_size, 100);
    assert_eq!(info.sha256, [1; 32]);
    assert_eq!(
        setup_url(&info.version),
        "https://github.com/Y-ASLant/ElegantClipboard/releases/download/v2.0.2/ElegantClipboard-v2.0.2-windows-x64-setup.exe"
    );
    let versions: Vec<_> = status.history.iter().map(|n| n.version.as_str()).collect();
    assert_eq!(&versions[..3], &["2.0.2", "2.0.1", "2.0.0"]);
    assert_eq!(status.history[0].date, "2027-01-02");
    assert_eq!(status.history[0].body, "new");
    assert_eq!(versions.iter().filter(|&&v| v == "2.0.0").count(), 1);
    assert!(!versions.iter().any(|v| v.contains('-')));
    assert!(check("2.0.2")?.available.is_none());
    assert!(check("2.0.10")?.available.is_none());
    Ok(())
}

#[test]
fn missing_or_invalid_signature_never_enables_an_unsigned_update() {
    let (raw, mut sig, key) = signed("2.0.2");
    let check = |replies| serve("2.0.1", &key, replies);
    assert!(check(vec![(JSON, 404, vec![])]).is_err());
    assert!(check(vec![(JSON, 200, raw.clone()), (SIGNATURE, 404, vec![])]).is_err());
    let mut changed = raw.clone();
    changed.push(b' ');
    assert!(check(vec![(JSON, 200, changed), (SIGNATURE, 200, sig.clone())]).is_err());
    sig[0] ^= 1;
    assert!(check(vec![(JSON, 200, raw), (SIGNATURE, 200, sig)]).is_err());
    let (raw, sig, _) = signed("2.0.3-beta.1");
    assert!(check(vec![(JSON, 200, raw), (SIGNATURE, 200, sig)]).is_err());
}

#[test]
fn beta_checks_only_accept_the_latest_official_prerelease_tag() -> Result<()> {
    let feed = br#"<feed xmlns="http://www.w3.org/2005/Atom">
        <entry><link rel="alternate" href="$repo/tag/v3.0.0"/></entry>
        <entry><link rel="alternate" href="https://example.org/releases/tag/v9.0.0-beta.1"/></entry>
        <entry><link rel="alternate" href="$repo/tag/v2.1.0-beta.9"/></entry>
        <entry><link rel="alternate" href="$repo/tag/v2.1.0-beta.10"/></entry>
        </feed>"#;
    let check = |version| {
        let (raw, sig, public) = signed(version);
        serve(
            "2.1.0-beta.9",
            &public,
            vec![
                (".atom", 200, feed.to_vec()),
                ("/download/v2.1.0-beta.10/latest.json", 200, raw),
                ("/download/v2.1.0-beta.10/latest.json.sig", 200, sig),
            ],
        )
    };
    let status = check("2.1.0-beta.10")?;
    assert_eq!(status.available.unwrap().version, "2.1.0-beta.10");
    assert!(
        status
            .history
            .iter()
            .all(|entry| entry.version.contains("-beta."))
    );
    assert_eq!(status.history[1].version, "2.1.0-beta.9");
    assert!(check("2.1.0-beta.11").is_err());
    assert!(check("2.1.0").is_err());
    Ok(())
}

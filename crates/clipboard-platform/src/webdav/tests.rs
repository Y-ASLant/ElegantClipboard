use super::*;
use super::{crypto::Vault, http::fixture};
use crate::http_proxy::ProxyMode;
use anyhow::Context;
use clipboard_core::{
    database::{Database, SettingsRepository},
    webdav::{MAX_SYNC_ARCHIVE_BYTES, MediaEntry, SyncSelection},
};
use std::{
    collections::HashMap,
    fs,
    io::{self, BufRead, BufReader, Cursor, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{Arc, Mutex, atomic::Ordering},
    thread::{self, JoinHandle},
    time::Duration,
};

const ZIP: &str = "/elegant-clipboard/clipboard_sync.zip";
const INDEX: &str = "/elegant-clipboard/media_map.json";
const SNAPSHOT: &str = "/elegant-clipboard/clipboard-v2.enc";
const MARKER: &str = "/elegant-clipboard/clipboard-v2.vault";
const FILE: &[u8] = br#"<d:multistatus xmlns:d="DAV:"><d:response><d:propstat><d:prop><d:resourcetype/><d:getetag>"v1"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
const COLLECTION: &[u8] = br#"<d:multistatus xmlns:d="DAV:"><d:response><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;

#[derive(Default)]
struct Files {
    objects: HashMap<String, Vec<u8>>,
    dirs: std::collections::HashSet<String>,
    redirect_reads: bool,
}

struct Server {
    files: Arc<Mutex<Files>>,
    done: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    config: WebDavConfig,
}

impl Server {
    fn new(selection: SyncSelection) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let config = WebDavConfig {
            connection: WebDavConnection {
                url: format!("https://{}/", listener.local_addr()?),
                proxy: ProxyMode::None,
                ..WebDavConnection::default()
            },
            selection,
            enabled: true,
            encryption_passphrase: "test vault not a login".into(),
            ..WebDavConfig::default()
        };
        let files = Arc::new(Mutex::new(Files::default()));
        let done = Arc::new(AtomicBool::new(false));
        let server_files = files.clone();
        let stop = done.clone();
        let worker = thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => serve(stream, &server_files).unwrap(),
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2))
                    }
                    Err(error) => panic!("WebDAV fixture accept: {error}"),
                }
            }
        });
        Ok(Self {
            files,
            config,
            done,
            thread: Some(worker),
        })
    }

    fn run(&self, job: WebDavJob, dir: &Path) -> Result<WebDavTransfer> {
        fixture::trust_server(&self.config.connection, || {
            job.run(&self.config, dir, &self.done)
        })
    }

    fn upload(&self, dir: &Path) -> Result<usize> {
        let job = WebDavJob::Upload {
            device: "fixture-device".into(),
        };
        match self.run(job, dir)? {
            WebDavTransfer::Uploaded(items) => Ok(items),
            _ => unreachable!(),
        }
    }

    fn download(&self, dir: &Path, history: &History) -> Result<SyncImportReport> {
        let transfer = self.run(WebDavJob::Download(tempfile::tempdir_in(dir)?), dir)?;
        match transfer.finish(history, dir, &self.done)? {
            WebDavReport::Downloaded {
                report: Some(report),
            } => Ok(report),
            _ => anyhow::bail!("Expected synchronized records"),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(worker) = self.thread.take() {
            worker.join().unwrap();
        }
    }
}

fn serve(stream: TcpStream, files: &Mutex<Files>) -> Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut reader = BufReader::new(fixture::tls_stream(stream)?);
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut parts = request.split_whitespace();
    let method = parts.next().context("HTTP method missing")?;
    let path = parts.next().context("HTTP path missing")?;
    let mut len = 0;
    let mut create_only = false;
    let mut match_version = false;
    loop {
        let mut header = String::new();
        ensure!(
            reader.read_line(&mut header)? != 0,
            "Truncated HTTP headers"
        );
        if header == "\r\n" {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "content-length" => len = value.trim().parse()?,
                "if-none-match" => create_only = value.trim() == "*",
                "if-match" => match_version = value.trim() == "\"v1\"",
                _ => {}
            }
        }
    }
    let mut data = vec![0; len];
    reader.read_exact(&mut data)?;
    let mut files = files.lock().unwrap();
    if files.redirect_reads && method == "GET" && files.objects.contains_key(path) {
        write!(
            reader.into_inner(),
            "HTTP/1.1 302 Found\r\nLocation: {path}?sig=A%2Fb+C\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )?;
        return Ok(());
    }
    let path = path.strip_suffix("?sig=A%2Fb+C").unwrap_or(path);
    let mut reply = &[][..];
    let status = match method {
        "MKCOL" if files.dirs.insert(path.into()) => "201 Created",
        "MKCOL" => "405 Method Not Allowed",
        "PROPFIND" if path == "/" || files.dirs.contains(path) => {
            reply = COLLECTION;
            "207 Multi-Status"
        }
        "PROPFIND" if files.objects.contains_key(path) => {
            reply = FILE;
            "207 Multi-Status"
        }
        "DELETE" if !match_version => "412 Precondition Failed",
        "DELETE" if files.objects.remove(path).is_some() => "204 No Content",
        "PUT" if create_only && files.objects.contains_key(path) => "412 Precondition Failed",
        "GET" if files.objects.contains_key(path) => {
            reply = &files.objects[path];
            "200 OK"
        }
        "HEAD" if files.objects.contains_key(path) => "200 OK",
        "PUT" => {
            files.objects.insert(path.into(), data);
            "201 Created"
        }
        _ => "404 Not Found",
    };
    let mut stream = reader.into_inner();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reply.len()
    )?;
    stream.write_all(reply)?;
    Ok(())
}

#[test]
fn redirected_marker_can_be_verified_reopened_and_used_to_download() -> Result<()> {
    let source = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let history = History::open(source.path().join("clipboard.db"))?;
    let imported = History::open(target.path().join("clipboard.db"))?;
    let server = Server::new(SyncSelection::default())?;
    server.files.lock().unwrap().redirect_reads = true;
    history.capture("before redirect")?;
    assert_eq!(server.upload(source.path())?, 1);
    let marker = server.files.lock().unwrap().objects[MARKER].clone();
    history.capture("after redirect")?;
    assert_eq!(server.upload(source.path())?, 2);
    assert_eq!(server.files.lock().unwrap().objects[MARKER], marker);
    assert_eq!(server.download(target.path(), &imported)?.items, 2);
    assert_eq!(imported.list("after redirect", 10, false)?.len(), 1);
    Ok(())
}

#[test]
fn empty_groups_alone_round_trip_without_replacing_local_groups() -> Result<()> {
    let source = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let history = History::open(source.path().join("clipboard.db"))?;
    let imported = History::open(target.path().join("clipboard.db"))?;
    for name in ["Later", "Work", "待办"] {
        history.create_group(name)?;
    }
    let work = imported.create_group("Work")?;
    let local = imported.capture("keep this record")?.unwrap();
    imported.move_to_group(local, None, Some(work.id))?;

    let server = Server::new(SyncSelection::default())?;
    assert_eq!(server.upload(source.path())?, 0);
    let report = server.download(target.path(), &imported)?;
    assert_eq!((report.items, report.empty_groups_added), (0, 2));
    assert_eq!(
        server
            .download(target.path(), &imported)?
            .empty_groups_added,
        0
    );
    let groups = imported.groups()?;
    assert_eq!(groups[0].id, work.id);
    assert_eq!(
        groups
            .iter()
            .map(|g| (g.name.as_str(), g.item_count))
            .collect::<Vec<_>>(),
        [("Work", 1), ("Later", 0), ("待办", 0)]
    );
    Ok(())
}

#[test]
fn webdav_round_trip_merges_text_and_verified_media_with_limits() -> Result<()> {
    let source = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let db = Database::new(source.path().join("clipboard.db"))?;
    let history = History::new(&db);
    let imported = History::open(target.path().join("clipboard.db"))?;
    let settings = SettingsRepository::new(&db);
    settings.set("webdav_password", "must-not-leave-device")?;
    settings.set("translate_openai_api_key", "private-key-not-for-sync")?;
    settings.set("gpui_theme_mode", "dark")?;
    history.capture("remote searchable content")?;
    imported.capture("local untouched content")?;
    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(2, 3).write_to(&mut png, image::ImageFormat::Png)?;
    history.capture_image(png.get_ref(), 2, 3, &source.path().join("images"))?;
    let exact = source.path().join("资料.txt");
    let too_big = source.path().join("oversize.txt");
    fs::write(&exact, [42; 1024])?;
    fs::write(&too_big, [43; 1025])?;
    for path in [exact, too_big] {
        history.capture_files(
            &[path.to_str().unwrap().into()],
            &source.path().join("images"),
        )?;
    }
    let server = Server::new(SyncSelection {
        max_file_kib: 1,
        settings: true,
        ..SyncSelection::default()
    })?;
    assert_eq!(server.upload(source.path())?, 3);
    {
        let files = server.files.lock().unwrap();
        assert!(!files.objects.contains_key(ZIP) && !files.objects.contains_key(INDEX));
        let vault = Vault::unlock(&server.config.encryption_passphrase, &files.objects[MARKER])?;
        let mut bytes = Vec::new();
        vault.open(
            remote::SNAPSHOT,
            &files.objects[SNAPSHOT][..],
            MAX_SYNC_ARCHIVE_BYTES,
            &mut bytes,
            &server.done,
        )?;
        let archive = SyncArchive::read(Cursor::new(bytes))?;
        assert_eq!(archive.settings.len(), 1);
        assert_eq!(archive.settings["gpui_theme_mode"], "dark");
        let mut assets = 0;
        for (path, data) in &files.objects {
            if let Some(name) = path.strip_prefix("/elegant-clipboard/media-v2/") {
                assets += 1;
                assert!(media::valid_hash(name));
                assert!(!archive.media_map.iter().any(|entry| entry.hash == name));
                assert!(!data.starts_with(b"\x89PNG") && !data.starts_with(&[42; 32]));
            }
            for plain in [
                "remote searchable content",
                "资料.txt",
                "private-key-not-for-sync",
                "must-not-leave-device",
                &server.config.encryption_passphrase,
            ] {
                assert!(
                    !data
                        .windows(plain.len())
                        .any(|chunk| chunk == plain.as_bytes())
                );
            }
        }
        assert_eq!(assets, 2);
        assert!(
            archive
                .media_map
                .iter()
                .all(|entry| !Path::new(&entry.local_path).is_absolute())
        );
    }
    assert_eq!(server.download(target.path(), &imported)?.items, 3);
    assert_eq!(server.download(target.path(), &imported)?.items, 0);
    let records = imported.list("", 20, false)?;
    assert_eq!(records.len(), 4);
    let file = records
        .iter()
        .find(|item| item.content_type == "files")
        .unwrap();
    let paths = History::file_paths_for_copy(file)?;
    let path = PathBuf::from(&paths[0]);
    assert_eq!(path.file_name().unwrap(), "资料.txt");
    assert!(path.starts_with(target.path().join(media::FILES_DIRECTORY)));
    assert_eq!(fs::read(path)?, [42; 1024]);
    let image = records
        .iter()
        .find_map(|item| item.image_path.as_deref())
        .unwrap();
    assert_eq!(fs::read(image)?, *png.get_ref());
    assert_eq!(imported.list("searchable", 20, false)?.len(), 1);
    assert_eq!(imported.list("untouched", 20, false)?.len(), 1);
    Ok(())
}

#[test]
fn unreadable_legacy_index_never_triggers_partial_cleanup_or_plaintext_overwrite() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let history = History::open(dir.path().join("clipboard.db"))?;
    let path = dir.path().join("doc.txt");
    fs::write(&path, b"sync me")?;
    history.capture_files(&[path.to_str().unwrap().into()], &dir.path().join("images"))?;
    let server = Server::new(SyncSelection::default())?;
    {
        let mut files = server.files.lock().unwrap();
        files.objects.insert(INDEX.into(), b"bad index".to_vec());
        files
            .objects
            .insert(ZIP.into(), b"previous archive".to_vec());
    }
    assert_eq!(server.upload(dir.path())?, 1);
    assert!(server.run(WebDavJob::CleanLegacy, dir.path()).is_err());
    let mut files = server.files.lock().unwrap();
    assert_eq!(files.objects[INDEX], b"bad index");
    assert_eq!(files.objects[ZIP], b"previous archive");
    files.objects.remove(ZIP);
    drop(files);
    assert!(server.run(WebDavJob::CleanLegacy, dir.path()).is_err());
    assert_eq!(server.files.lock().unwrap().objects[INDEX], b"bad index");
    Ok(())
}

#[test]
fn webdav_hash_mismatch_does_not_install_files_or_import_history() -> Result<()> {
    let source = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let history = History::open(source.path().join("clipboard.db"))?;
    let imported = History::open(target.path().join("clipboard.db"))?;
    let file = source.path().join("test.txt");
    fs::write(&file, b"before")?;
    history.capture_files(
        &[file.to_str().unwrap().into()],
        &source.path().join("images"),
    )?;
    let server = Server::new(SyncSelection::default())?;
    assert_eq!(server.upload(source.path())?, 1);
    {
        let mut files = server.files.lock().unwrap();
        let (_, data) = files
            .objects
            .iter_mut()
            .find(|(path, _)| path.contains("/media-v2/"))
            .unwrap();
        *data.last_mut().unwrap() ^= 1;
    }
    assert!(server.download(target.path(), &imported).is_err());
    assert_eq!(imported.count("", false)?, 0);
    assert!(!target.path().join(media::FILES_DIRECTORY).exists());
    Ok(())
}

#[test]
fn webdav_download_resolves_legacy_files_missing_from_the_embedded_index() -> Result<()> {
    let source = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let history = History::open(source.path().join("clipboard.db"))?;
    let imported = History::open(target.path().join("clipboard.db"))?;
    let mut paths = Vec::new();
    for name in ["embedded.txt", "external.txt"] {
        let path = source.path().join(name);
        fs::write(&path, name)?;
        paths.push(path.to_str().unwrap().to_owned());
    }
    history.capture_files(&paths, &source.path().join("images"))?;
    let mut server = Server::new(SyncSelection {
        settings: true,
        ..Default::default()
    })?;
    let mut archive = SyncArchive::snapshot(
        &source.path().join("clipboard.db"),
        &server.config.selection,
    )?;
    archive
        .settings
        .insert("gpui_theme_mode".into(), "dark".into());
    {
        let mut files = server.files.lock().unwrap();
        for path in paths {
            let bytes = fs::read(&path)?;
            let entry = MediaEntry {
                file_name: Path::new(&path)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                hash: blake3::hash(&bytes).to_hex().to_string(),
                ext: "txt".into(),
                size: bytes.len() as u64,
                media_type: "file".into(),
                local_path: path,
                device_id: "older-device".into(),
            };
            files.objects.insert(
                format!("/elegant-clipboard/media/{}", media::remote_name(&entry)),
                bytes,
            );
            archive.media_map.push(entry);
        }
        files
            .objects
            .insert(INDEX.into(), serde_json::to_vec(&archive.media_map)?);
        archive.media_map.pop();
        let mut zip = Cursor::new(Vec::new());
        archive.write(&mut zip)?;
        files.objects.insert(ZIP.into(), zip.into_inner());
        files.objects.insert(
            "/elegant-clipboard/media/personal.txt".into(),
            b"unrelated".to_vec(),
        );
    }
    assert!(matches!(
        server.run(
            WebDavJob::Download(tempfile::tempdir_in(target.path())?),
            target.path()
        )?,
        WebDavTransfer::Downloaded(None)
    ));
    server.config.enabled = false;
    server.config.encryption_passphrase.clear();
    // Keep the legacy hash check as well as AEAD verification of new media.
    let legacy_file = format!(
        "/elegant-clipboard/media/{}.txt",
        blake3::hash(b"external.txt").to_hex()
    );
    let original = server
        .files
        .lock()
        .unwrap()
        .objects
        .insert(legacy_file.clone(), b"modified.txt".to_vec())
        .unwrap();
    let import = || {
        server.run(
            WebDavJob::ImportLegacy(tempfile::tempdir_in(target.path())?),
            target.path(),
        )
    };
    assert!(import().is_err());
    assert_eq!(imported.count("", false)?, 0);
    assert!(!target.path().join(media::FILES_DIRECTORY).exists());
    server
        .files
        .lock()
        .unwrap()
        .objects
        .insert(legacy_file, original);
    let imported_data = import()?;
    let report = imported_data.finish(&imported, target.path(), &server.done)?;
    assert!(matches!(
        report,
        WebDavReport::Downloaded {
            report: Some(SyncImportReport {
                items: 1,
                settings_changed: false,
                ..
            })
        }
    ));
    let item = &imported.list("", 10, false)?[0];
    let local = History::file_paths_for_copy(item)?;
    let bytes = local
        .iter()
        .map(fs::read_to_string)
        .collect::<io::Result<Vec<_>>>()?;
    assert_eq!(bytes, ["embedded.txt", "external.txt"]);
    assert!(matches!(
        server.run(WebDavJob::CleanLegacy, target.path())?,
        WebDavTransfer::LegacyCleaned(4)
    ));
    let files = server.files.lock().unwrap();
    assert_eq!(files.objects.len(), 1);
    assert_eq!(
        files.objects["/elegant-clipboard/media/personal.txt"],
        b"unrelated"
    );
    Ok(())
}

#[test]
fn wrong_passphrase_or_missing_marker_cannot_replace_a_snapshot() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let history = History::open(dir.path().join("clipboard.db"))?;
    history.capture("existing history")?;
    let mut server = Server::new(SyncSelection::default())?;
    server.upload(dir.path())?;
    let snapshot = server.files.lock().unwrap().objects[SNAPSHOT].clone();
    history.capture("later record")?;
    server.config.encryption_passphrase = "unrelated other vault".into();
    assert!(server.upload(dir.path()).is_err());
    assert!(server.download(dir.path(), &history).is_err());
    assert_eq!(server.files.lock().unwrap().objects[SNAPSHOT], snapshot);
    server.files.lock().unwrap().objects.remove(MARKER);
    assert!(server.upload(dir.path()).is_err());
    let files = server.files.lock().unwrap();
    assert_eq!(files.objects[SNAPSHOT], snapshot);
    assert!(!files.objects.contains_key(MARKER));
    Ok(())
}

#[test]
fn tampered_snapshot_does_not_fall_back_to_a_legacy_archive() -> Result<()> {
    let source = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let db = source.path().join("clipboard.db");
    History::open(db.clone())?.capture("confidential")?;
    let imported = History::open(target.path().join("clipboard.db"))?;
    let server = Server::new(SyncSelection::default())?;
    server.upload(source.path())?;
    let mut old = Cursor::new(Vec::new());
    SyncArchive::snapshot(&db, &server.config.selection)?.write(&mut old)?;
    {
        let mut files = server.files.lock().unwrap();
        files.objects.insert(ZIP.into(), old.into_inner());
        *files.objects.get_mut(SNAPSHOT).unwrap().last_mut().unwrap() ^= 1;
    }
    assert!(server.download(target.path(), &imported).is_err());
    assert_eq!(imported.count("", false)?, 0);
    Ok(())
}

#[test]
fn encryption_requires_a_separate_passphrase_before_creating_remote_data() -> Result<()> {
    let dir = tempfile::tempdir()?;
    History::open(dir.path().join("clipboard.db"))?.capture("protected entry")?;
    let mut server = Server::new(SyncSelection::default())?;
    server.config.connection.password = "shared webdav login".into();
    for passphrase in [
        "",
        "   short       ",
        "shared webdav login",
        " shared webdav login ",
    ] {
        server.config.encryption_passphrase = passphrase.into();
        assert!(server.upload(dir.path()).is_err());
    }
    assert!(server.files.lock().unwrap().objects.is_empty());
    Ok(())
}

#[test]
fn legacy_cleanup_never_touches_encrypted_data_or_unknown_paths() -> Result<()> {
    let source = tempfile::tempdir()?;
    let history = History::open(source.path().join("clipboard.db"))?;
    history.capture("encrypted record")?;
    let server = Server::new(SyncSelection::default())?;
    server.upload(source.path())?;
    let mut files = server.files.lock().unwrap();
    let encrypted = files.objects.clone();
    files.objects.insert(
        INDEX.into(),
        br#"[{"hash":"../clipboard-v2","ext":"enc","media_type":"file","local_path":"/unsafe"}]"#
            .to_vec(),
    );
    drop(files);
    assert!(server.run(WebDavJob::CleanLegacy, source.path()).is_err());
    server
        .files
        .lock()
        .unwrap()
        .objects
        .insert(INDEX.into(), b"[]".to_vec());
    assert!(matches!(
        server.run(WebDavJob::CleanLegacy, source.path())?,
        WebDavTransfer::LegacyCleaned(1)
    ));
    assert_eq!(server.files.lock().unwrap().objects, encrypted);
    Ok(())
}

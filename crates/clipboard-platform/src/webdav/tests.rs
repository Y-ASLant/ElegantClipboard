use super::*;
use crate::http_proxy::ProxyMode;
use clipboard_core::{
    database::{Database, SettingsRepository},
    webdav::SyncSelection,
};
use std::{
    collections::HashMap,
    fs,
    io::{self, BufRead, BufReader, Cursor, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{Arc, Mutex, atomic::Ordering},
    thread::{self, JoinHandle},
    time::Duration,
};

const ZIP: &str = "/elegant-clipboard/clipboard_sync.zip";
const INDEX: &str = "/elegant-clipboard/media_map.json";
const COLLECTION: &[u8] = br#"<d:multistatus xmlns:d="DAV:"><d:response><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;

#[derive(Default)]
struct Files {
    objects: HashMap<String, Vec<u8>>,
    dirs: std::collections::HashSet<String>,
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
                url: format!("http://{}/", listener.local_addr()?),
                proxy: ProxyMode::None,
                ..WebDavConnection::default()
            },
            selection,
            enabled: true,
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

    fn upload(&self, dir: &Path) -> Result<usize> {
        let job = WebDavJob::Upload {
            device: "fixture-device".into(),
        };
        match job.run(&self.config, dir, &self.done)? {
            WebDavTransfer::Uploaded(items) => Ok(items),
            _ => unreachable!(),
        }
    }

    fn download(&self, dir: &Path, history: &History) -> Result<SyncImportReport> {
        let transfer =
            WebDavJob::Download(tempfile::tempdir_in(dir)?).run(&self.config, dir, &self.done)?;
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
    let mut reader = BufReader::new(stream);
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut parts = request.split_whitespace();
    let method = parts.next().context("HTTP method missing")?;
    let path = parts.next().context("HTTP path missing")?;
    let mut len = 0;
    loop {
        let mut header = String::new();
        ensure!(
            reader.read_line(&mut header)? != 0,
            "Truncated HTTP headers"
        );
        if header == "\r\n" {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            len = value.trim().parse()?;
        }
    }
    let mut data = vec![0; len];
    reader.read_exact(&mut data)?;
    let mut files = files.lock().unwrap();
    let mut reply = &[][..];
    let status = match method {
        "MKCOL" if files.dirs.insert(path.into()) => "201 Created",
        "MKCOL" => "405 Method Not Allowed",
        "PROPFIND" if path == "/" || files.dirs.contains(path) => {
            reply = COLLECTION;
            "207 Multi-Status"
        }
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
fn webdav_round_trip_merges_text_and_verified_media_with_limits() -> Result<()> {
    let source = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let db = Database::new(source.path().join("clipboard.db"))?;
    let history = History::new(&db);
    let imported = History::open(target.path().join("clipboard.db"))?;
    SettingsRepository::new(&db).set("webdav_password", "must-not-leave-device")?;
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
        ..SyncSelection::default()
    })?;
    assert_eq!(server.upload(source.path())?, 3);
    {
        let files = server.files.lock().unwrap();
        let archive = SyncArchive::read(Cursor::new(&files.objects[ZIP]))?;
        assert!(!archive.settings.contains_key("webdav_password"));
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
fn webdav_unreadable_index_leaves_the_previous_snapshot_untouched() -> Result<()> {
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
    assert!(server.upload(dir.path()).is_err());
    let files = server.files.lock().unwrap();
    assert_eq!(files.objects[INDEX], b"bad index");
    assert_eq!(files.objects[ZIP], b"previous archive");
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
            .find(|(path, _)| path.contains("/media/"))
            .unwrap();
        data.copy_from_slice(b"forged");
    }
    assert!(
        server
            .download(target.path(), &imported)
            .unwrap_err()
            .to_string()
            .contains("校验和")
    );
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
    let server = Server::new(SyncSelection::default())?;
    assert_eq!(server.upload(source.path())?, 1);
    {
        let mut files = server.files.lock().unwrap();
        let mut archive = SyncArchive::read(Cursor::new(&files.objects[ZIP]))?;
        archive
            .media_map
            .retain(|entry| entry.file_name == "embedded.txt");
        let mut zip = Cursor::new(Vec::new());
        archive.write(&mut zip)?;
        files.objects.insert(ZIP.into(), zip.into_inner());
    }
    assert_eq!(server.download(target.path(), &imported)?.items, 1);
    let item = &imported.list("", 10, false)?[0];
    let local = History::file_paths_for_copy(item)?;
    let bytes = local
        .iter()
        .map(fs::read_to_string)
        .collect::<io::Result<Vec<_>>>()?;
    assert_eq!(bytes, ["embedded.txt", "external.txt"]);
    Ok(())
}

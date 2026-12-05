use super::{ARCHIVE_NAME, check_active, http::DavClient, media::*, prepare_items, read_index};
use anyhow::{Context, Result, ensure};
use clipboard_core::{
    History,
    database::{ClipboardItem, ContentType},
    webdav::{MAX_SYNC_ARCHIVE_BYTES, MediaEntry, SyncArchive, SyncSelection},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::{self, Seek},
    path::{Component, Path, PathBuf},
    sync::atomic::AtomicBool,
};

struct Source {
    path: PathBuf,
    entry: MediaEntry,
}

struct ExportMedia<'a> {
    root: &'a Path,
    selection: &'a SyncSelection,
    device: &'a str,
    stop: &'a AtomicBool,
    sources: Vec<Source>,
    cache: HashMap<MediaKind, HashMap<String, Option<usize>>>,
    assets: BTreeMap<(MediaKind, String), usize>,
}

impl ExportMedia<'_> {
    fn find(&mut self, kind: MediaKind, raw: &str) -> Option<usize> {
        let cache = self.cache.entry(kind).or_default();
        if let Some(source) = cache.get(raw) {
            return *source;
        }
        let source = read_source(self.root, kind, raw, self.selection, self.device, self.stop).map(
            |source| {
                let index = self.sources.len();
                self.sources.push(source);
                index
            },
        );
        cache.insert(raw.to_owned(), source);
        source
    }

    fn include(&mut self, kind: MediaKind, index: usize) -> String {
        let reference = self.sources[index].entry.local_path.clone();
        self.assets
            .entry((kind, reference.clone()))
            .or_insert(index);
        reference
    }

    fn prepare(&mut self, item: &mut ClipboardItem) -> Result<bool> {
        let kind = item.kind();
        if kind == Some(ContentType::Files) {
            let Ok(paths) = History::file_paths_for_copy(item) else {
                return Ok(false);
            };
            let Some(sources) = paths
                .iter()
                .map(|p| self.find(MediaKind::File, p))
                .collect::<Option<Vec<_>>>()
            else {
                return Ok(false);
            };
            let paths: Vec<_> = sources
                .into_iter()
                .map(|source| self.include(MediaKind::File, source))
                .collect();
            item.file_paths = Some(serde_json::to_string(&paths)?);
        } else {
            item.file_paths = None;
        }
        if kind == Some(ContentType::Image) {
            let Some(source) = item
                .image_path
                .as_deref()
                .and_then(|path| self.find(MediaKind::Image, path))
            else {
                return Ok(false);
            };
            item.image_path = Some(self.include(MediaKind::Image, source));
        } else {
            item.image_path = None;
        }
        item.file_payload = None;
        item.source_app_icon = item.source_app_icon.take().and_then(|path| {
            (self.selection.images || self.selection.files)
                .then(|| self.find(MediaKind::Icon, &path))
                .flatten()
                .map(|source| self.include(MediaKind::Icon, source))
        });
        Ok(true)
    }
}

fn read_source(
    root: &Path,
    kind: MediaKind,
    raw: &str,
    selection: &SyncSelection,
    device: &str,
    stop: &AtomicBool,
) -> Option<Source> {
    let original = Path::new(raw);
    let path = if original.is_absolute() {
        original.to_path_buf()
    } else if kind != MediaKind::File
        && original
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        if original.starts_with(kind.directory()) {
            root.join(original)
        } else {
            root.join(kind.directory()).join(original)
        }
    } else {
        return None;
    };
    let limit = kind.limit(selection);
    let metadata = fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > limit {
        return None;
    }
    let (hash, size) = copy_checked(File::open(&path).ok()?, io::sink(), limit, stop).ok()??;
    let hash = hash.to_hex().to_string();
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| valid_extension(ext))
        .unwrap_or_default()
        .to_owned();
    let mut entry = MediaEntry {
        hash,
        ext,
        media_type: kind.wire().into(),
        local_path: String::new(),
        device_id: device.into(),
        file_name: String::new(),
        size,
    };
    if kind == MediaKind::File {
        entry.file_name = path.file_name().and_then(|name| name.to_str())?.to_owned();
    }
    // Send a stable reference, not the account name or directory layout on this machine.
    entry.local_path = destination(Path::new(""), kind, &entry)?
        .into_os_string()
        .into_string()
        .ok()?;
    #[cfg(windows)]
    {
        entry.local_path = entry.local_path.replace('\\', "/");
    }
    Some(Source { path, entry })
}

pub(super) fn run(
    client: &DavClient,
    mut archive: SyncArchive,
    root: &Path,
    selection: &SyncSelection,
    device: &str,
    stop: &AtomicBool,
) -> Result<usize> {
    let mut media = ExportMedia {
        root,
        selection,
        device,
        stop,
        sources: Vec::new(),
        cache: HashMap::new(),
        assets: BTreeMap::new(),
    };
    prepare_items(&mut archive, stop, |item| media.prepare(item))?;
    ensure!(
        !archive.items.is_empty() || !archive.settings.is_empty(),
        "没有符合条件的记录或设置可上传"
    );
    archive.media_map = media
        .assets
        .values()
        .map(|&index| media.sources[index].entry.clone())
        .collect();
    let mut zip = tempfile::tempfile()?;
    archive.write(&mut zip)?;
    let len = zip.stream_position()?;
    ensure!(
        len <= MAX_SYNC_ARCHIVE_BYTES,
        "WebDAV 同步压缩包超过 64 MiB"
    );
    zip.rewind()?;
    check_active(stop)?;
    if media.assets.is_empty() {
        client.ensure_collections(&[])?;
    } else {
        client.ensure_collections(&["media"])?;
        let mut uploaded = HashSet::new();
        for ((kind, _), index) in media.assets {
            let source = &media.sources[index];
            let name = remote_name(&source.entry);
            if uploaded.insert(name.clone()) {
                put_media(client, source, &name, kind.limit(selection), stop)?;
            }
        }
        // An unreadable index is not an empty index. Keep other clients' references and
        // publish media before the ZIP so readers never depend on an in-flight upload.
        let mut index = read_index(client)?;
        let references: HashSet<_> = index.iter().map(reference_key).collect();
        let added: Vec<_> = archive
            .media_map
            .into_iter()
            .filter(|entry| !references.contains(&reference_key(entry)))
            .collect();
        if !added.is_empty() {
            index.extend(added);
            super::put_index(client, &index, stop)?;
        }
    }
    check_active(stop)?;
    client.upload(&[ARCHIVE_NAME], "application/zip", len, zip)?;
    Ok(archive.items.len())
}

fn reference_key(entry: &MediaEntry) -> (&str, &str, &str, &str, &str) {
    (
        &entry.device_id,
        &entry.media_type,
        &entry.local_path,
        &entry.hash,
        &entry.ext,
    )
}

fn put_media(
    client: &DavClient,
    source: &Source,
    name: &str,
    limit: u64,
    stop: &AtomicBool,
) -> Result<()> {
    check_active(stop)?;
    let path = &["media", name];
    if client.exists(path)? {
        return Ok(());
    }
    let mut snapshot = tempfile::tempfile()?;
    let (hash, size) = copy_checked(File::open(&source.path)?, &mut snapshot, limit, stop)
        .context("准备上传媒体失败")?
        .context("文件在同步过程中超出大小限制，请重试")?;
    ensure!(
        matches_entry(hash, size, &source.entry),
        "文件在同步过程中已更改，请重试"
    );
    snapshot.rewind()?;
    check_active(stop)?;
    client.upload(path, "application/octet-stream", size, snapshot)
}

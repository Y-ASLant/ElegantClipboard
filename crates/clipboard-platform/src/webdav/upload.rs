use super::{WebDavConfig, check_active, http::DavClient, media::*, prepare_items, remote};
use anyhow::{Result, ensure};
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
    config: &WebDavConfig,
    device: &str,
    stop: &AtomicBool,
) -> Result<usize> {
    let mut media = ExportMedia {
        root,
        selection: &config.selection,
        device,
        stop,
        sources: Vec::new(),
        cache: HashMap::new(),
        assets: BTreeMap::new(),
    };
    prepare_items(&mut archive, stop, |item| media.prepare(item))?;
    ensure!(
        !archive.items.is_empty()
            || !archive.empty_groups.is_empty()
            || !archive.settings.is_empty(),
        "没有符合条件的记录、分组或设置可上传"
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
    let vault = remote::open_or_create(client, &config.encryption_passphrase, stop)?;
    if !media.assets.is_empty() {
        client.ensure_collections(&[remote::MEDIA])?;
        let mut uploaded = HashSet::new();
        for index in media.assets.into_values() {
            check_active(stop)?;
            let source = &media.sources[index];
            let name = remote::media_name(&vault, &source.entry);
            if !uploaded.insert(name.clone()) {
                continue;
            }
            let path = &[remote::MEDIA, &name];
            if !client.exists(path)? {
                remote::upload(
                    client,
                    &vault,
                    path,
                    File::open(&source.path)?,
                    source.entry.size,
                    Some(&source.entry.hash),
                    stop,
                )?;
            }
        }
    }
    // The complete media map is inside the authenticated snapshot. Publish it last.
    remote::upload(client, &vault, &[remote::SNAPSHOT], zip, len, None, stop)?;
    Ok(archive.items.len())
}

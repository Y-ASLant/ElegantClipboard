use super::{ARCHIVE_NAME, check_active, http::DavClient, media::*, prepare_items, read_index};
use anyhow::{Context, Result, ensure};
use clipboard_core::{
    History,
    database::{ClipboardItem, ContentType},
    webdav::{MAX_SYNC_ARCHIVE_BYTES, MediaEntry, SyncArchive, SyncImportReport, SyncSelection},
};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use tempfile::{NamedTempFile, TempDir};

pub(crate) struct Download {
    archive: SyncArchive,
    files: HashMap<PathBuf, PendingFile>,
    _stage: TempDir,
}

struct PendingFile {
    source: NamedTempFile,
    hash: blake3::Hash,
    size: u64,
}

impl Download {
    pub fn commit(
        self,
        root: &Path,
        history: &History,
        stop: &AtomicBool,
    ) -> Result<SyncImportReport> {
        let mut installed = Vec::new();
        let result = (|| {
            for (destination, file) in self.files {
                check_active(stop)?;
                if check_destination(root, &destination)? {
                    let existing =
                        copy_checked(File::open(&destination)?, io::sink(), file.size, stop)?;
                    ensure!(
                        existing == Some((file.hash, file.size)),
                        "WebDAV 下载位置已有不同内容的文件：{}",
                        destination.display()
                    );
                    continue;
                }
                fs::create_dir_all(destination.parent().context("WebDAV 下载路径缺少父目录")?)?;
                file.source
                    .persist_noclobber(&destination)
                    .context("无法保存 WebDAV 媒体")?;
                installed.push(destination);
            }
            check_active(stop)?;
            history.merge_webdav(self.archive)
        })();
        if result.is_err() {
            for path in installed {
                let _ = fs::remove_file(path);
            }
        }
        result
    }
}

#[derive(Clone)]
struct ReadyMedia {
    path: PathBuf,
    size: u64,
    dimensions: Option<(i64, i64)>,
}

struct ImportMedia<'a> {
    client: &'a DavClient,
    root: &'a Path,
    stage: &'a Path,
    selection: &'a SyncSelection,
    stop: &'a AtomicBool,
    index: HashMap<(&'a str, &'a str), &'a MediaEntry>,
    remote_index: Option<HashMap<String, HashMap<String, MediaEntry>>>,
    cache: HashMap<MediaKind, HashMap<String, Option<ReadyMedia>>>,
    files: HashMap<PathBuf, PendingFile>,
}

impl ImportMedia<'_> {
    fn get(&mut self, kind: MediaKind, reference: &str) -> Result<Option<ReadyMedia>> {
        if let Some(ready) = self
            .cache
            .get(&kind)
            .and_then(|values| values.get(reference))
        {
            return Ok(ready.clone());
        }
        let limit = kind.limit(self.selection);
        let remote;
        let entry = if let Some(&entry) = self.index.get(&(kind.wire(), reference)) {
            Some(entry)
        } else {
            // Legacy servers may keep some references only in the separate index.
            remote = self.remote_entry(kind, reference)?;
            remote.as_ref()
        };
        let ready = match entry {
            Some(entry) if entry.size <= limit => self.fetch(kind, entry, limit)?,
            _ => None,
        };
        self.cache
            .entry(kind)
            .or_default()
            .insert(reference.to_owned(), ready.clone());
        Ok(ready)
    }

    fn remote_entry(&mut self, kind: MediaKind, reference: &str) -> Result<Option<MediaEntry>> {
        if self.remote_index.is_none() {
            let mut index = HashMap::<String, HashMap<String, MediaEntry>>::new();
            for entry in read_index(self.client)? {
                index
                    .entry(entry.media_type.clone())
                    .or_default()
                    .entry(entry.local_path.clone())
                    .or_insert(entry);
            }
            self.remote_index = Some(index);
        }
        Ok(self
            .remote_index
            .as_ref()
            .and_then(|index| index.get(kind.wire()))
            .and_then(|values| values.get(reference))
            .cloned())
    }

    fn fetch(
        &mut self,
        kind: MediaKind,
        entry: &MediaEntry,
        limit: u64,
    ) -> Result<Option<ReadyMedia>> {
        let Some(path) = destination(self.root, kind, entry) else {
            return Ok(None);
        };
        let (file, size) = if let Some(existing) = self.files.get(&path) {
            if existing.size > limit {
                return Ok(None);
            }
            ensure!(
                matches_entry(existing.hash, existing.size, entry),
                "WebDAV 媒体大小或校验和不匹配"
            );
            (existing.source.reopen()?, existing.size)
        } else if check_destination(self.root, &path)? {
            let mut file = File::open(&path)?;
            let Some((hash, size)) = copy_checked(&mut file, io::sink(), limit, self.stop)? else {
                return Ok(None);
            };
            ensure!(
                matches_entry(hash, size, entry),
                "WebDAV 下载位置已有不同内容的文件：{}",
                path.display()
            );
            file.rewind()?;
            (file, size)
        } else {
            check_active(self.stop)?;
            let name = remote_name(entry);
            let Some(body) = self.client.download(&["media", &name])? else {
                // v1.2.10 can publish the ZIP before background media has arrived.
                return Ok(None);
            };
            let mut source = NamedTempFile::new_in(self.stage)?;
            let Some((hash, size)) =
                copy_checked(body.into_reader(), &mut source, limit, self.stop)?
            else {
                return Ok(None);
            };
            ensure!(
                matches_entry(hash, size, entry),
                "WebDAV 媒体大小或校验和不匹配"
            );
            let file = source.reopen()?;
            self.files
                .insert(path.clone(), PendingFile { source, hash, size });
            (file, size)
        };
        let dimensions = match kind {
            MediaKind::Image | MediaKind::Icon => Some(validate_image(file)?),
            MediaKind::File => None,
        };
        Ok(Some(ReadyMedia {
            path,
            size,
            dimensions,
        }))
    }

    fn prepare(&mut self, item: &mut ClipboardItem) -> Result<bool> {
        let kind = item.kind();
        // Never resolve or paste arbitrary paths/payloads from another machine.
        item.file_payload = None;
        if kind == Some(ContentType::Files) {
            let Ok(paths) = History::file_paths_for_copy(item) else {
                return Ok(false);
            };
            let mut local = Vec::with_capacity(paths.len());
            for reference in paths {
                let Some(file) = self.get(MediaKind::File, &reference)? else {
                    return Ok(false);
                };
                local.push(file.path);
            }
            let paths = serde_json::to_string(&local)?;
            item.byte_size = paths.len() as i64;
            item.file_paths = Some(paths);
        } else {
            item.file_paths = None;
        }
        if kind == Some(ContentType::Image) {
            let Some(reference) = &item.image_path else {
                return Ok(false);
            };
            let Some(media) = self.get(MediaKind::Image, reference)? else {
                return Ok(false);
            };
            if let Some((width, height)) = media.dimensions {
                item.image_width = Some(width);
                item.image_height = Some(height);
            }
            item.byte_size = i64::try_from(media.size)?;
            item.image_path = Some(
                media
                    .path
                    .to_str()
                    .context("本地图片路径无法编码为 UTF-8")?
                    .to_owned(),
            );
        } else {
            item.image_path = None;
        }
        item.source_app_icon = match item.source_app_icon.take() {
            Some(reference) if self.selection.images || self.selection.files => self
                .get(MediaKind::Icon, &reference)?
                .and_then(|media| media.path.into_os_string().into_string().ok()),
            _ => None,
        };
        Ok(true)
    }
}

pub(super) fn run(
    client: &DavClient,
    root: &Path,
    selection: &SyncSelection,
    stage: TempDir,
    stop: &AtomicBool,
) -> Result<Option<Download>> {
    check_active(stop)?;
    let Some(body) = client.download(&[ARCHIVE_NAME])? else {
        return Ok(None);
    };
    let mut zip = tempfile::tempfile_in(stage.path())?;
    let size = io::copy(
        &mut body.into_reader().take(MAX_SYNC_ARCHIVE_BYTES + 1),
        &mut zip,
    )?;
    ensure!(
        size <= MAX_SYNC_ARCHIVE_BYTES,
        "WebDAV 同步压缩包超过 64 MiB"
    );
    zip.rewind()?;
    let mut archive = SyncArchive::read(zip)?;
    archive.apply_selection(selection);
    let embedded = std::mem::take(&mut archive.media_map);
    let mut index = HashMap::new();
    for entry in &embedded {
        index
            .entry((entry.media_type.as_str(), entry.local_path.as_str()))
            .or_insert(entry);
    }
    let mut media = ImportMedia {
        client,
        root,
        stage: stage.path(),
        selection,
        stop,
        index,
        remote_index: None,
        cache: HashMap::new(),
        files: HashMap::new(),
    };
    prepare_items(&mut archive, stop, |item| media.prepare(item))?;
    // A partially available legacy file set cannot create orphan downloads locally.
    let mut referenced = std::collections::HashSet::new();
    for item in &archive.items {
        referenced.extend(
            item.image_path
                .iter()
                .chain(&item.source_app_icon)
                .map(PathBuf::from),
        );
        if item.kind() == Some(ContentType::Files) {
            referenced.extend(
                History::file_paths_for_copy(item)?
                    .into_iter()
                    .map(PathBuf::from),
            );
        }
    }
    media.files.retain(|path, _| referenced.contains(path));
    Ok(Some(Download {
        archive,
        files: media.files,
        _stage: stage,
    }))
}

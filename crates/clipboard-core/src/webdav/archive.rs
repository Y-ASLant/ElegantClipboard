use super::{MAX_SYNC_ARCHIVE_BYTES, SyncArchive};
use crate::{
    backup_common::check_central_directory_names, database::ClipboardItem, preferences::WEBDAV_KEYS,
};
use anyhow::{Context, Result, ensure};
use serde::{
    Serialize,
    de::DeserializeOwned,
    ser::{SerializeMap, SerializeStruct},
};
use std::{
    collections::{BTreeMap, HashSet},
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, result::ZipError, write::SimpleFileOptions};

const MAX_ENTRIES: usize = 16;
const ITEMS: (&str, u64) = ("items.json", 256 * 1024 * 1024);
const MEDIA: (&str, u64) = ("media_map.json", 32 * 1024 * 1024);
const GROUPS: (&str, u64) = ("item_groups.json", 4 * 1024 * 1024);
const EMPTY_GROUPS: (&str, u64) = ("empty_groups.json", 4 * 1024 * 1024);
const SETTINGS: (&str, u64) = ("settings.json", 1024 * 1024);

impl SyncArchive {
    pub fn read(mut reader: impl Read + Seek) -> Result<Self> {
        ensure!(
            reader.seek(SeekFrom::End(0))? <= MAX_SYNC_ARCHIVE_BYTES,
            "WebDAV 同步归档超过允许大小"
        );
        let (start, len) = {
            let zip = ZipArchive::new(&mut reader).context("无法读取 WebDAV 同步归档")?;
            (zip.central_directory_start(), zip.len())
        };
        check_central_directory_names(&mut reader, start, len, MAX_ENTRIES)?;
        let mut zip = ZipArchive::new(reader)?;
        let mut archive = Self {
            items: read_entry(&mut zip, ITEMS)?,
            media_map: read_entry(&mut zip, MEDIA)?,
            settings: read_entry(&mut zip, SETTINGS)?,
            item_groups: read_entry(&mut zip, GROUPS)?,
            empty_groups: read_entry(&mut zip, EMPTY_GROUPS)?,
        };
        let mut ids = HashSet::with_capacity(archive.items.len());
        for item in &mut archive.items {
            ensure!(ids.insert(item.id), "WebDAV 同步归档包含重复记录 ID");
            item.group_id = None;
        }
        archive.item_groups.retain(|id, _| ids.contains(id));
        archive
            .settings
            .retain(|key, _| WEBDAV_KEYS.contains(&key.as_str()));
        Ok(archive)
    }

    pub fn write(&self, mut writer: impl Write + Seek) -> Result<()> {
        let start = writer.stream_position()?;
        let mut zip = ZipWriter::new(BoundedWriter {
            inner: writer,
            pos: start,
            limit: MAX_SYNC_ARCHIVE_BYTES,
        });
        if !self.items.is_empty() {
            write_entry(&mut zip, ITEMS, &WireItems(&self.items))?;
            if !self.item_groups.is_empty() {
                write_entry(&mut zip, GROUPS, &WireGroups(self))?;
            }
        }
        if !self.empty_groups.is_empty() {
            write_entry(&mut zip, EMPTY_GROUPS, &self.empty_groups)?;
        }
        if !self.media_map.is_empty() {
            write_entry(&mut zip, MEDIA, &self.media_map)?;
        }
        if WEBDAV_KEYS
            .iter()
            .any(|key| self.settings.contains_key(*key))
        {
            write_entry(&mut zip, SETTINGS, &WireSettings(&self.settings))?;
        }
        zip.finish()?.flush()?;
        Ok(())
    }
}

fn read_entry<T: DeserializeOwned + Default>(
    zip: &mut ZipArchive<impl Read + Seek>,
    (name, limit): (&str, u64),
) -> Result<T> {
    let entry = match zip.by_name(name) {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => return Ok(T::default()),
        Err(error) => {
            return Err(error).with_context(|| format!("无法打开 WebDAV 归档条目：{name}"));
        }
    };
    let size = entry.size();
    ensure!(
        entry.is_file() && size <= limit,
        "WebDAV 归档条目无效或超过允许大小：{name}"
    );
    let mut reader = BufReader::new(entry.take(limit + 1));
    let value = serde_json::from_reader(&mut reader)
        .with_context(|| format!("无法读取 WebDAV 归档条目：{name}"))?;
    ensure!(
        limit + 1 - reader.get_ref().limit() == size,
        "WebDAV 归档条目大小不符：{name}"
    );
    Ok(value)
}

fn write_entry(
    zip: &mut ZipWriter<impl Write + Seek>,
    (name, limit): (&str, u64),
    value: &impl Serialize,
) -> Result<()> {
    zip.start_file(
        name,
        SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
    )?;
    let mut writer = BoundedWriter {
        inner: BufWriter::new(zip),
        pos: 0,
        limit,
    };
    serde_json::to_writer(&mut writer, value)
        .with_context(|| format!("无法生成 WebDAV 归档条目：{name}"))?;
    writer
        .inner
        .into_inner()
        .map_err(|error| error.into_error())?;
    Ok(())
}

struct BoundedWriter<W> {
    inner: W,
    pos: u64,
    limit: u64,
}

impl<W: Write> Write for BoundedWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() as u64 > self.limit.saturating_sub(self.pos) {
            return Err(io::Error::other("WebDAV 同步归档超过允许大小"));
        }
        let wrote = self.inner.write(data)?;
        self.pos += wrote as u64;
        Ok(wrote)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl<W: Seek> Seek for BoundedWriter<W> {
    fn seek(&mut self, seek: SeekFrom) -> io::Result<u64> {
        self.pos = self.inner.seek(seek)?;
        Ok(self.pos)
    }

    fn stream_position(&mut self) -> io::Result<u64> {
        Ok(self.pos)
    }
}

struct WireSettings<'a>(&'a BTreeMap<String, String>);

impl Serialize for WireSettings<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        for key in WEBDAV_KEYS {
            if let Some(value) = self.0.get(*key) {
                map.serialize_entry(key, value)?;
            }
        }
        map.end()
    }
}

struct WireGroups<'a>(&'a SyncArchive);

impl Serialize for WireGroups<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        for item in &self.0.items {
            if let Some(name) = self.0.item_groups.get(&item.id) {
                map.serialize_entry(&item.id, name)?;
            }
        }
        map.end()
    }
}

struct WireItems<'a>(&'a [ClipboardItem]);

impl Serialize for WireItems<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(WireItem))
    }
}

struct WireItem<'a>(&'a ClipboardItem);

impl Serialize for WireItem<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Leave the legacy field present but null. Numeric group IDs have no
        // cross-device meaning and would violate the legacy foreign key.
        let item = self.0;
        let mut row = serializer.serialize_struct("ClipboardItem", 29)?;
        row.serialize_field("id", &item.id)?;
        row.serialize_field("content_type", &item.content_type)?;
        row.serialize_field("text_content", &item.text_content)?;
        row.serialize_field("html_content", &item.html_content)?;
        row.serialize_field("rtf_content", &item.rtf_content)?;
        row.serialize_field("image_path", &item.image_path)?;
        row.serialize_field("file_paths", &item.file_paths)?;
        row.serialize_field("file_payload", &item.file_payload)?;
        row.serialize_field("content_hash", &item.content_hash)?;
        row.serialize_field("semantic_hash", &item.semantic_hash)?;
        row.serialize_field("preview", &item.preview)?;
        row.serialize_field("byte_size", &item.byte_size)?;
        row.serialize_field("image_width", &item.image_width)?;
        row.serialize_field("image_height", &item.image_height)?;
        row.serialize_field("is_pinned", &item.is_pinned)?;
        row.serialize_field("is_favorite_pinned", &item.is_favorite_pinned)?;
        row.serialize_field("is_favorite", &item.is_favorite)?;
        row.serialize_field("favorite_order", &item.favorite_order)?;
        row.serialize_field("sort_order", &item.sort_order)?;
        row.serialize_field("created_at", &item.created_at)?;
        row.serialize_field("updated_at", &item.updated_at)?;
        row.serialize_field("access_count", &item.access_count)?;
        row.serialize_field("last_accessed_at", &item.last_accessed_at)?;
        row.serialize_field("char_count", &item.char_count)?;
        row.serialize_field("source_app_name", &item.source_app_name)?;
        row.serialize_field("source_app_icon", &item.source_app_icon)?;
        row.serialize_field("note", &item.note)?;
        row.serialize_field("group_id", &None::<i64>)?;
        row.serialize_field("formats", &item.formats)?;
        row.end()
    }
}

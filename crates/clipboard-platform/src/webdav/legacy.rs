//! Only explicitly confirmed operations may read or delete the old plaintext format.
use super::{LEGACY_ARCHIVE, LEGACY_INDEX, LEGACY_MEDIA, check_active, http::DavClient, media::*};
use anyhow::{Context, Result, ensure};
use clipboard_core::webdav::{MAX_SYNC_ARCHIVE_BYTES, MediaEntry, SyncArchive};
use std::{
    collections::BTreeSet,
    io::{self, Read, Seek},
    sync::atomic::AtomicBool,
};

pub(super) fn read_archive(client: &DavClient) -> Result<Option<SyncArchive>> {
    let Some(body) = client.download(&[LEGACY_ARCHIVE])? else {
        return Ok(None);
    };
    let mut zip = tempfile::tempfile()?;
    let size = io::copy(
        &mut body.into_reader().take(MAX_SYNC_ARCHIVE_BYTES + 1),
        &mut zip,
    )?;
    ensure!(
        size <= MAX_SYNC_ARCHIVE_BYTES,
        "旧版 WebDAV 同步包超过 64 MiB"
    );
    zip.rewind()?;
    let mut archive = SyncArchive::read(zip).context("旧版同步包无效，请在服务器上手动检查")?;
    // Even allowlisted preferences in a legacy archive are unauthenticated.
    archive.settings.clear();
    Ok(Some(archive))
}

pub(super) fn read_index(client: &DavClient) -> Result<Option<Vec<MediaEntry>>> {
    let Some(body) = client.download(&[LEGACY_INDEX])? else {
        return Ok(None);
    };
    let mut data = Vec::new();
    body.into_reader()
        .take(MAX_SYNC_ARCHIVE_BYTES + 1)
        .read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= MAX_SYNC_ARCHIVE_BYTES,
        "旧版 WebDAV 媒体索引超过 64 MiB"
    );
    serde_json::from_slice(&data)
        .map(Some)
        .context("旧版 WebDAV 媒体索引无效，请在服务器上手动检查")
}

pub(super) fn clean(client: &DavClient, stop: &AtomicBool) -> Result<usize> {
    check_active(stop)?;
    let archive = read_archive(client)?;
    let index = read_index(client)?;
    // Validate every reference before the first DELETE. Never enumerate or
    // recursively remove the user's WebDAV directory, even if the index lies.
    let mut names = BTreeSet::new();
    for entry in archive
        .iter()
        .flat_map(|archive| &archive.media_map)
        .chain(index.iter().flatten())
    {
        ensure!(
            valid_hash(&entry.hash) && valid_extension(&entry.ext),
            "旧版 WebDAV 媒体引用无效，未执行清理"
        );
        names.insert(remote_name(entry));
    }
    let mut removed = 0;
    for name in names {
        check_active(stop)?;
        removed += usize::from(client.delete_file(&[LEGACY_MEDIA, &name])?);
    }
    // Keep both manifests available for retry until all referenced files are gone.
    if index.is_some() {
        check_active(stop)?;
        removed += usize::from(client.delete_file(&[LEGACY_INDEX])?);
    }
    if archive.is_some() {
        check_active(stop)?;
        removed += usize::from(client.delete_file(&[LEGACY_ARCHIVE])?);
    }
    Ok(removed)
}

//! Only explicitly confirmed operations may read or delete the old plaintext format.
use super::{LEGACY_ARCHIVE, LEGACY_INDEX, LEGACY_MEDIA, check_active, http::DavClient, media::*};
use anyhow::{Result, anyhow, ensure};
use clipboard_core::webdav::{MAX_SYNC_ARCHIVE_BYTES, MediaEntry, SyncArchive};
use std::{
    collections::BTreeSet,
    io::{self, Read, Seek},
    sync::atomic::AtomicBool,
};

pub(super) fn read_archive(client: &DavClient) -> Result<Option<SyncArchive>> {
    client
        .download(&[LEGACY_ARCHIVE])?
        .map(parse_archive)
        .transpose()
}

fn parse_archive(body: ureq::Body) -> Result<SyncArchive> {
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
    // JSON errors can include plaintext credentials or clipboard contents.
    let mut archive =
        SyncArchive::read(zip).map_err(|_| anyhow!("旧版同步包无效，请在服务器上手动检查"))?;
    // Even allowlisted preferences in a legacy archive are unauthenticated.
    archive.settings.clear();
    Ok(archive)
}

pub(super) fn read_index(client: &DavClient) -> Result<Option<Vec<MediaEntry>>> {
    client
        .download(&[LEGACY_INDEX])?
        .map(parse_index)
        .transpose()
}

fn parse_index(body: ureq::Body) -> Result<Vec<MediaEntry>> {
    let mut data = Vec::new();
    body.into_reader()
        .take(MAX_SYNC_ARCHIVE_BYTES + 1)
        .read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= MAX_SYNC_ARCHIVE_BYTES,
        "旧版 WebDAV 媒体索引超过 64 MiB"
    );
    serde_json::from_slice(&data)
        .map_err(|_| anyhow!("旧版 WebDAV 媒体索引无效，请在服务器上手动检查"))
}

fn collect_names(names: &mut BTreeSet<String>, entries: Vec<MediaEntry>) -> Result<()> {
    for entry in entries {
        ensure!(
            valid_hash(&entry.hash) && valid_extension(&entry.ext),
            "旧版 WebDAV 媒体引用无效，未执行清理"
        );
        names.insert(remote_name(&entry));
    }
    Ok(())
}

pub(super) fn clean(client: &DavClient, stop: &AtomicBool) -> Result<usize> {
    check_active(stop)?;
    // Validate every reference before the first DELETE. Never enumerate or
    // recursively remove the user's WebDAV directory, even if the index lies.
    let mut names = BTreeSet::new();
    let archive = client.legacy_file(&[LEGACY_ARCHIVE])?;
    if let Some(file) = &archive {
        collect_names(&mut names, parse_archive(file.download()?)?.media_map)?;
    }
    check_active(stop)?;
    let index = client.legacy_file(&[LEGACY_INDEX])?;
    if let Some(file) = &index {
        collect_names(&mut names, parse_index(file.download()?)?)?;
    }
    let mut removed = 0;
    for name in names {
        check_active(stop)?;
        if let Some(file) = client.legacy_file(&[LEGACY_MEDIA, &name])? {
            removed += usize::from(file.delete()?);
        }
    }
    // Keep both manifests available for retry until all referenced files are gone.
    for file in [index, archive].into_iter().flatten() {
        check_active(stop)?;
        removed += usize::from(file.delete()?);
    }
    Ok(removed)
}

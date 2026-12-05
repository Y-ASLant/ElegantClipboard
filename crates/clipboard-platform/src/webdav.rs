//! WebDAV transport for the legacy-compatible clipboard synchronization format.
mod download;
mod http;
mod media;
mod settings;
mod upload;

pub(crate) use settings::{DEVICE_KEY, LAST_SYNC_KEY};
pub use settings::{ProxyMode, WebDavConfig, WebDavConnection};

use anyhow::{Context, Result, ensure};
use clipboard_core::{
    History,
    database::ClipboardItem,
    webdav::{MediaEntry, SyncArchive, SyncImportReport},
};
use http::DavClient;
use media::check_active;
use std::{io::Read, path::Path, sync::atomic::AtomicBool};
use tempfile::TempDir;

const ARCHIVE_NAME: &str = "clipboard_sync.zip";
const MEDIA_MAP_NAME: &str = "media_map.json";
const MAX_INDEX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebDavAction {
    Test,
    Upload,
    Download,
}

#[derive(Debug)]
pub enum WebDavReport {
    Connected,
    Uploaded { items: usize },
    Downloaded { report: Option<SyncImportReport> },
}

pub(crate) enum WebDavJob {
    Test,
    Upload { device: String },
    Download(TempDir),
}

pub(crate) enum WebDavTransfer {
    Connected,
    Uploaded(usize),
    Downloaded(Option<download::Download>),
}

impl WebDavJob {
    pub(crate) fn run(
        self,
        config: &WebDavConfig,
        data_dir: &Path,
        stop: &AtomicBool,
    ) -> Result<WebDavTransfer> {
        check_active(stop)?;
        let client = DavClient::new(&config.connection)?;
        match self {
            Self::Test => {
                client.test()?;
                Ok(WebDavTransfer::Connected)
            }
            Self::Upload { device } => {
                let archive =
                    SyncArchive::snapshot(&data_dir.join("clipboard.db"), &config.selection)?;
                upload::run(&client, archive, data_dir, &config.selection, &device, stop)
                    .map(WebDavTransfer::Uploaded)
            }
            Self::Download(stage) => {
                download::run(&client, data_dir, &config.selection, stage, stop)
                    .map(WebDavTransfer::Downloaded)
            }
        }
    }
}

impl WebDavTransfer {
    pub(crate) fn finish(
        self,
        history: &History,
        data_dir: &Path,
        stop: &AtomicBool,
    ) -> Result<WebDavReport> {
        Ok(match self {
            Self::Connected => WebDavReport::Connected,
            Self::Uploaded(items) => WebDavReport::Uploaded { items },
            Self::Downloaded(download) => WebDavReport::Downloaded {
                report: download
                    .map(|download| download.commit(data_dir, history, stop))
                    .transpose()?,
            },
        })
    }
}

fn prepare_items(
    archive: &mut SyncArchive,
    stop: &AtomicBool,
    mut prepare: impl FnMut(&mut ClipboardItem) -> Result<bool>,
) -> Result<()> {
    let mut result = Ok(());
    archive.items.retain_mut(|item| {
        if result.is_err() {
            return true;
        }
        match check_active(stop).and_then(|()| prepare(item)) {
            Ok(true) => true,
            Ok(false) => {
                archive.item_groups.remove(&item.id);
                false
            }
            Err(error) => {
                result = Err(error);
                true
            }
        }
    });
    result
}

fn read_index(client: &DavClient) -> Result<Vec<MediaEntry>> {
    let Some(body) = client.download(&[MEDIA_MAP_NAME])? else {
        return Ok(Vec::new());
    };
    let mut data = Vec::new();
    body.into_reader()
        .take(MAX_INDEX_BYTES + 1)
        .read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= MAX_INDEX_BYTES,
        "WebDAV 媒体索引超过 64 MiB"
    );
    serde_json::from_slice(&data).context("WebDAV 媒体索引无效")
}

fn put_index(client: &DavClient, items: &[MediaEntry], stop: &AtomicBool) -> Result<()> {
    let data = serde_json::to_vec(items)?;
    let len = data.len() as u64;
    ensure!(len <= MAX_INDEX_BYTES, "WebDAV 媒体索引超过 64 MiB");
    check_active(stop)?;
    client.upload(&[MEDIA_MAP_NAME], "application/json", len, data.as_slice())
}

#[cfg(test)]
mod tests;

//! Encrypted WebDAV synchronization. Legacy data is never used as an automatic fallback.
mod crypto;
mod download;
mod http;
mod legacy;
mod media;
mod remote;
mod settings;
mod upload;

pub use http::{is_lan_http_url, validate_server_url};
pub(crate) use settings::{DEVICE_KEY, LAST_SYNC_KEY};
pub use settings::{WebDavConfig, WebDavConnection};

use anyhow::{Result, ensure};
use clipboard_core::{
    History,
    database::ClipboardItem,
    webdav::{SyncArchive, SyncImportReport},
};
use http::DavClient;
use media::check_active;
use std::{path::Path, sync::atomic::AtomicBool};
use tempfile::TempDir;

const LEGACY_ARCHIVE: &str = "clipboard_sync.zip";
const LEGACY_INDEX: &str = "media_map.json";
const LEGACY_MEDIA: &str = "media";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebDavAction {
    Test,
    Upload,
    Download,
    ImportLegacy,
    CleanLegacy,
}

impl WebDavAction {
    /// Only encrypted transfers require sync to be enabled and update its timestamp.
    pub fn is_sync(self) -> bool {
        matches!(self, Self::Upload | Self::Download)
    }
}

#[derive(Debug)]
pub enum WebDavReport {
    Connected,
    Uploaded { items: usize },
    Downloaded { report: Option<SyncImportReport> },
    LegacyCleaned { removed: usize },
}

pub(crate) enum WebDavJob {
    Test,
    Upload { device: String },
    Download(TempDir),
    ImportLegacy(TempDir),
    CleanLegacy,
}

pub(crate) enum WebDavTransfer {
    Connected,
    Uploaded(usize),
    Downloaded(Option<download::Download>),
    LegacyCleaned(usize),
}

/// The server receives the WebDAV login password, so it cannot protect the vault.
pub fn validate_passphrase(passphrase: &str, password: &str) -> Result<()> {
    ensure!(
        passphrase.trim().chars().count() >= 12,
        "同步加密口令至少需要 12 个字符"
    );
    ensure!(
        passphrase.trim() != password.trim(),
        "同步加密口令不能与 WebDAV 登录密码相同"
    );
    Ok(())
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
        let selection = &config.selection;
        let passphrase = &config.encryption_passphrase;
        if matches!(self, Self::Upload { .. } | Self::Download(_)) {
            ensure!(config.enabled, "WebDAV 同步未开启");
            validate_passphrase(passphrase, &config.connection.password)?;
        }
        match self {
            Self::Test => {
                client.test()?;
                Ok(WebDavTransfer::Connected)
            }
            Self::Upload { device } => {
                let archive = SyncArchive::snapshot(&data_dir.join("clipboard.db"), selection)?;
                upload::run(&client, archive, data_dir, config, &device, stop)
                    .map(WebDavTransfer::Uploaded)
            }
            Self::Download(stage) => {
                let Some(vault) = remote::unlock(&client, passphrase)? else {
                    return Ok(WebDavTransfer::Downloaded(None));
                };
                download::run(&client, Some(&vault), data_dir, selection, stage, stop)
                    .map(WebDavTransfer::Downloaded)
            }
            Self::ImportLegacy(stage) => {
                download::run(&client, None, data_dir, selection, stage, stop)
                    .map(WebDavTransfer::Downloaded)
            }
            Self::CleanLegacy => legacy::clean(&client, stop).map(WebDavTransfer::LegacyCleaned),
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
            Self::LegacyCleaned(removed) => WebDavReport::LegacyCleaned { removed },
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

#[cfg(test)]
mod tests;

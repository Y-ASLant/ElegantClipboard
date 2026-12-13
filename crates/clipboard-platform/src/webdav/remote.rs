use super::{check_active, crypto::Vault, http::DavClient, media::remote_name};
use anyhow::{Context, Result, ensure};
use clipboard_core::webdav::MediaEntry;
use std::io::{self, Read, Seek, Write};
use std::sync::atomic::AtomicBool;

// Never put encrypted objects in paths that a 1.x client could replace with plaintext.
pub(super) const MARKER: &str = "clipboard-v2.vault";
pub(super) const SNAPSHOT: &str = "clipboard-v2.enc";
pub(super) const MEDIA: &str = "media-v2";

fn marker(client: &DavClient) -> Result<Option<Vec<u8>>> {
    let Some(body) = client.download(&[MARKER])? else {
        ensure!(
            !client.exists(&[SNAPSHOT])?,
            "远端同步库缺少加密标记，已停止同步以保护已有数据"
        );
        return Ok(None);
    };
    let mut bytes = Vec::new();
    body.into_reader().take(1025).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 1024, "远端同步库加密标记无效");
    Ok(Some(bytes))
}

pub(super) fn unlock(client: &DavClient, passphrase: &str) -> Result<Option<Vault>> {
    marker(client)?
        .map(|bytes| Vault::unlock(passphrase, &bytes))
        .transpose()
}

pub(super) fn open_or_create(
    client: &DavClient,
    passphrase: &str,
    stop: &AtomicBool,
) -> Result<Vault> {
    if let Some(vault) = unlock(client, passphrase)? {
        return Ok(vault);
    }
    let (vault, bytes) = Vault::create(passphrase)?;
    check_active(stop)?;
    client.ensure_collections(&[])?;
    if !client.create(&[MARKER], &bytes)? {
        // Another client initialized this directory first. Never overwrite its marker.
        return unlock(client, passphrase)?.context("无法读取新建的远端同步库");
    }
    ensure!(
        marker(client)?.as_ref() == Some(&bytes),
        "无法确认远端同步库的加密标记"
    );
    Ok(vault)
}

pub(super) fn media_name(vault: &Vault, entry: &MediaEntry) -> String {
    vault.object_name(&remote_name(entry))
}

/// Stage only ciphertext for the PUT. Recheck the bytes read from a media source
/// against the earlier snapshot before making them visible to another device.
pub(super) fn upload(
    client: &DavClient,
    vault: &Vault,
    path: &[&str],
    source: impl Read,
    size: u64,
    media_hash: Option<&str>,
    stop: &AtomicBool,
) -> Result<()> {
    check_active(stop)?;
    let mut encrypted = tempfile::tempfile()?;
    let purpose = path.join("/");
    let len = if let Some(hash) = media_hash {
        let mut checked = Hashing::new(source);
        let len = vault.seal(&purpose, &mut checked, size, &mut encrypted, stop)?;
        ensure!(
            checked.digest().to_hex().as_str() == hash,
            "文件在同步期间已更改，请重试"
        );
        len
    } else {
        vault.seal(&purpose, source, size, &mut encrypted, stop)?
    };
    encrypted.rewind()?;
    check_active(stop)?;
    client.upload(path, "application/octet-stream", len, encrypted)
}

pub(super) struct Hashing<T> {
    inner: T,
    hash: blake3::Hasher,
}

impl<T> Hashing<T> {
    pub(super) fn new(inner: T) -> Self {
        Self {
            inner,
            hash: blake3::Hasher::new(),
        }
    }

    pub(super) fn digest(&self) -> blake3::Hash {
        self.hash.finalize()
    }
}

impl<R: Read> Read for Hashing<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buf)?;
        self.hash.update(&buf[..count]);
        Ok(count)
    }
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let count = self.inner.write(buf)?;
        self.hash.update(&buf[..count]);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

//! Immutable, content-addressed images embedded in TODO Markdown.
use crate::{History, MAX_IMAGE_BYTES};
use anyhow::{Result, bail, ensure};
use std::{
    fs::{self, File, Metadata},
    io::{ErrorKind, Read, Write},
    path::{Component, Path},
};

mod references;
pub(crate) use references::referenced_keys;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as storage;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as storage;

pub const DIRECTORY: &str = "todo-assets";
pub const URI_PREFIX: &str = "todo-asset:";
const PENDING: &str = ".pending-";

pub(crate) fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Only canonical image destinations resolve. Paths, filenames, fragments and
/// query strings are never interpreted as part of an object identifier.
pub fn image_key(uri: &str) -> Option<&str> {
    uri.strip_prefix(URI_PREFIX).filter(|key| valid_key(key))
}

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions, not just symbolic links.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

fn check_file(meta: &Metadata) -> Result<()> {
    ensure!(meta.is_file() && !is_link(meta), "待办附件不是普通文件");
    ensure!(meta.len() <= MAX_IMAGE_BYTES as u64, "图片超过 50 MiB");
    Ok(())
}

/// Open the validated object directly when reading its contents.
pub(crate) fn open_asset(data_dir: &Path, key: &str) -> Result<File> {
    ensure!(valid_key(key), "待办附件标识无效");
    storage::open_asset(data_dir, key)
}

/// Hash exactly the bounded bytes written. A source file may grow after opening.
fn copy_hashed(mut source: impl Read, mut output: impl Write) -> Result<blake3::Hash> {
    let mut hasher = blake3::Hasher::new();
    let mut buffer = [0; 32 * 1024];
    let mut length = 0u64;
    loop {
        let count = match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        length += count as u64;
        ensure!(length <= MAX_IMAGE_BYTES as u64, "图片超过 50 MiB");
        let block = &buffer[..count];
        output.write_all(block)?;
        hasher.update(block);
    }
    Ok(hasher.finalize())
}

pub(crate) fn copy_verified(input: impl Read, output: impl Write, key: &str) -> Result<()> {
    ensure!(
        copy_hashed(input, output)?.to_hex().as_str() == key,
        "待办附件校验失败：{key}"
    );
    Ok(())
}

pub fn store_bytes(data_dir: &Path, bytes: &[u8]) -> Result<String> {
    ensure!(bytes.len() <= MAX_IMAGE_BYTES, "图片超过 50 MiB");
    storage::store(data_dir, bytes)
}

/// Open once without following links; validate and store these same bytes after image admission.
pub fn read_image_file(source: &Path) -> Result<Vec<u8>> {
    if source.components().any(|c| c == Component::ParentDir) {
        bail!("待办附件路径包含上级目录");
    }
    read_bounded(storage::open_source(source)?)
}

pub fn read_stored_image(data_dir: &Path, key: &str) -> Result<Vec<u8>> {
    let bytes = read_bounded(open_asset(data_dir, key)?)?;
    ensure!(
        blake3::hash(&bytes).to_hex().as_str() == key,
        "待办图片校验失败"
    );
    Ok(bytes)
}

fn read_bounded(file: File) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_IMAGE_BYTES, "图片超过 50 MiB");
    Ok(bytes)
}

impl History {
    /// Run under the exclusive profile lock, before any editor or import starts.
    /// Drafts intentionally pin objects for the rest of the current process.
    pub fn sweep_todo_assets_on_startup(&self, data_dir: &Path) -> Result<()> {
        let root = data_dir.join(DIRECTORY);
        if fs::symlink_metadata(&root).is_err_and(|e| e.kind() == ErrorKind::NotFound) {
            return Ok(());
        }
        // Gather the complete set before unlinking even one object.
        let keep = referenced_keys(&self.db.read_connection().lock())?;
        storage::sweep(data_dir, |name| {
            let pending = name.strip_prefix(PENDING).is_some_and(|suffix| {
                suffix.len() == 24 && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
            });
            pending || (valid_key(name) && !keep.contains(name))
        })
    }
}

#[cfg(test)]
mod tests;

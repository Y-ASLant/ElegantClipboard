use anyhow::{Context, Result, ensure};
use clipboard_core::{
    MAX_IMAGE_PIXELS,
    webdav::{MediaEntry, SyncSelection, limit_bytes},
};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) const FILES_DIRECTORY: &str = "webdav-files";
const MAX_ICON_BYTES: u64 = 2 * 1024 * 1024;
const MAX_NAME_BYTES: usize = 180;

#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) enum MediaKind {
    Image,
    File,
    Icon,
}

impl MediaKind {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::File => "file",
            Self::Icon => "icon",
        }
    }

    pub fn directory(self) -> &'static str {
        match self {
            Self::Image => "images",
            Self::File => FILES_DIRECTORY,
            Self::Icon => "icons",
        }
    }

    pub fn limit(self, selection: &SyncSelection) -> u64 {
        match self {
            Self::Image => limit_bytes(selection.max_image_kib),
            Self::File => limit_bytes(selection.max_file_kib),
            Self::Icon => MAX_ICON_BYTES,
        }
    }
}

pub(super) fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(super) fn valid_extension(ext: &str) -> bool {
    ext.len() <= 16
        && ext
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

pub(super) fn remote_name(entry: &MediaEntry) -> String {
    // Empty `ext` in v1.2.10 still produced a trailing dot on the server.
    format!("{}.{}", entry.hash, entry.ext)
}

pub(super) fn portable_name(name: &str) -> bool {
    if name.is_empty()
        || name.len() > MAX_NAME_BYTES
        || name.ends_with([' ', '.'])
        || name
            .chars()
            .any(|ch| ch.is_control() || "<>:\"/\\|?*".contains(ch))
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

pub(super) fn destination(root: &Path, kind: MediaKind, entry: &MediaEntry) -> Option<PathBuf> {
    if entry.media_type != kind.wire() || !valid_hash(&entry.hash) || !valid_extension(&entry.ext) {
        return None;
    }
    let dir = root.join(kind.directory());
    if kind == MediaKind::File {
        let name = if entry.file_name.is_empty() {
            entry.local_path.rsplit(['/', '\\']).next()?
        } else {
            &entry.file_name
        };
        return portable_name(name).then(|| dir.join(&entry.hash).join(name));
    }
    let extension = entry.ext.as_str();
    let extension = if extension.is_empty() {
        "png"
    } else {
        extension
    };
    Some(dir.join(format!("{}.{extension}", entry.hash)))
}

pub(super) fn check_active(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Acquire), "WebDAV 同步已取消");
    Ok(())
}

/// Hash the exact bytes written, never following a server-provided local path.
pub(super) fn copy_checked(
    mut src: impl Read,
    mut dest: impl Write,
    limit: u64,
    stop: &AtomicBool,
) -> Result<Option<(blake3::Hash, u64)>> {
    let mut hash = blake3::Hasher::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        check_active(stop)?;
        let n = match src.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        if n == 0 {
            return Ok(Some((hash.finalize(), hash.count())));
        }
        if n as u64 > limit.saturating_sub(hash.count()) {
            return Ok(None);
        }
        hash.update(&buffer[..n]);
        dest.write_all(&buffer[..n])?;
    }
}

pub(super) fn matches_entry(hash: blake3::Hash, size: u64, entry: &MediaEntry) -> bool {
    hash.to_hex().as_str() == entry.hash && (entry.size == 0 || entry.size == size)
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}

/// Deny linked children of the app's media root before reading or publishing.
pub(super) fn check_destination(root: &Path, path: &Path) -> Result<bool> {
    let relative = path.strip_prefix(root)?;
    let mut parent = root.to_path_buf();
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        parent.push(part);
        let metadata = match fs::symlink_metadata(&parent) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        ensure!(
            !is_link(&metadata)
                && if parts.peek().is_some() {
                    metadata.is_dir()
                } else {
                    metadata.is_file()
                },
            "WebDAV 媒体目录包含链接或非普通文件"
        );
    }
    Ok(true)
}

pub(super) fn validate_image(file: File) -> Result<(i64, i64)> {
    let reader = image::ImageReader::new(io::BufReader::new(file)).with_guessed_format()?;
    let (width, height) = reader.into_dimensions().context("WebDAV 图片格式无效")?;
    ensure!(
        width > 0 && height > 0 && u64::from(width) * u64::from(height) <= MAX_IMAGE_PIXELS,
        "WebDAV 图片尺寸超出限制"
    );
    Ok((i64::from(width), i64::from(height)))
}

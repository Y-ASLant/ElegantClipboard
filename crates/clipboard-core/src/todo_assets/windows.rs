//! Pin directories without FILE_SHARE_DELETE while using path-based Win32 APIs.
//! FILE_FLAG_OPEN_REPARSE_POINT opens a junction/symlink itself, not its target.
use super::{DIRECTORY, PENDING, check_file, copy_hashed, copy_verified, is_link};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read},
    os::windows::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf, Prefix},
};

const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;

fn pin(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(3) // FILE_SHARE_READ | FILE_SHARE_WRITE
        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    ensure!(meta.is_dir() && !is_link(&meta), "附件目录不是普通目录");
    Ok(file)
}

struct Directory {
    path: PathBuf,
    _profile: File,
    _directory: File,
}

impl Directory {
    fn open(data_dir: &Path, create: bool) -> Result<Self> {
        let data_dir = if data_dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            data_dir
        };
        let profile = pin(data_dir)?;
        let path = data_dir.join(DIRECTORY);
        if create {
            match fs::create_dir(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        let directory = pin(&path)?;
        Ok(Self {
            path,
            _profile: profile,
            _directory: directory,
        })
    }
}

fn open_regular(path: &Path) -> Result<File> {
    check_file(&fs::symlink_metadata(path)?)?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(path)?;
    check_file(&file.metadata()?)?;
    Ok(file)
}

pub(super) fn open_source(source: &Path) -> Result<File> {
    // Do not interpret device namespaces or alternate data streams as file drops.
    for part in source.components() {
        match part {
            Component::Prefix(prefix) => ensure!(
                matches!(
                    prefix.kind(),
                    Prefix::Disk(_)
                        | Prefix::UNC(..)
                        | Prefix::VerbatimDisk(_)
                        | Prefix::VerbatimUNC(..)
                ),
                "待办附件路径不是普通文件路径"
            ),
            Component::Normal(name) => ensure!(
                !name.as_encoded_bytes().contains(&b':'),
                "待办附件路径包含备用数据流"
            ),
            _ => {}
        }
    }
    let ancestors: Vec<_> = source
        .ancestors()
        .skip(1)
        .take_while(|p| !p.as_os_str().is_empty())
        .collect();
    let _pins = ancestors
        .into_iter()
        .rev()
        .map(pin)
        .collect::<Result<Vec<_>>>()?;
    open_regular(source)
}

pub(super) fn open_asset(data_dir: &Path, key: &str) -> Result<File> {
    let dir = Directory::open(data_dir, false)?;
    open_regular(&dir.path.join(key))
}

pub(super) fn store(data_dir: &Path, source: impl Read) -> Result<String> {
    let dir = Directory::open(data_dir, true)?;
    let mut pending = tempfile::Builder::new()
        .prefix(PENDING)
        .rand_bytes(24)
        .tempfile_in(&dir.path)?;
    let key = copy_hashed(source, &mut pending)?.to_hex().to_string();
    pending.as_file().sync_all()?;
    let path = dir.path.join(&key);
    match pending.persist_noclobber(&path) {
        Ok(_) => {}
        Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
            copy_verified(open_regular(&path)?, io::sink(), &key)?;
        }
        Err(e) => return Err(e.error).context("无法保存待办附件"),
    }
    Ok(key)
}

pub(super) fn sweep(data_dir: &Path, discard: impl Fn(&str) -> bool) -> Result<()> {
    let dir = Directory::open(data_dir, false)?;
    for entry in fs::read_dir(&dir.path)? {
        let entry = entry?;
        if entry.file_name().to_str().is_some_and(&discard) {
            let meta = fs::symlink_metadata(entry.path())?;
            if meta.is_file() && !is_link(&meta) {
                fs::remove_file(entry.path())?;
            }
        }
    }
    Ok(())
}

//! All managed entry operations are relative to a pinned directory descriptor.
//! A swapped directory symlink must not redirect a reader, publisher, or sweep.
use super::{DIRECTORY, PENDING, check_file, copy_hashed, copy_verified};
use anyhow::{Context, Result, ensure};
use rustix::{
    fs::{self, AtFlags, Dir, FileType, Mode, OFlags},
    io::Errno,
};
use std::{
    fs::File,
    io::{self, Read},
    path::{Component, Path},
    sync::atomic::{AtomicU64, Ordering},
};

fn dir_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

fn directory(data_dir: &Path, create: bool) -> Result<File> {
    let data_dir = if data_dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        data_dir
    };
    let profile = fs::open(data_dir, dir_flags(), Mode::empty())?;
    if create {
        match fs::mkdirat(&profile, DIRECTORY, Mode::RWXU) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(fs::openat(&profile, DIRECTORY, dir_flags(), Mode::empty())?.into())
}

fn open_entry(dir: &File, name: &Path) -> Result<File> {
    let stat = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
    ensure!(
        FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile,
        "待办附件不是普通文件"
    );
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let file = File::from(fs::openat(dir, name, flags, Mode::empty())?);
    check_file(&file.metadata()?)?;
    Ok(file)
}

pub(super) fn open_source(source: &Path) -> Result<File> {
    let name = source.file_name().context("待办附件没有文件名")?;
    let mut parent = File::from(fs::open(
        if source.is_absolute() { "/" } else { "." },
        dir_flags(),
        Mode::empty(),
    )?);
    for component in source.parent().context("待办附件路径无效")?.components() {
        if let Component::Normal(dir) = component {
            parent = fs::openat(parent, dir, dir_flags(), Mode::empty())?.into();
        }
    }
    open_entry(&parent, Path::new(name))
}

pub(super) fn open_asset(data_dir: &Path, key: &str) -> Result<File> {
    open_entry(&directory(data_dir, false)?, Path::new(key))
}

struct Pending<'a> {
    dir: &'a File,
    name: String,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        let _ = fs::unlinkat(self.dir, self.name.as_str(), AtFlags::empty());
    }
}

fn publish(dir: &File, temp: &str, key: &str) -> rustix::io::Result<()> {
    // Prefer rename on filesystems without hard links (e.g. a removable FAT volume).
    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    match fs::renameat_with(dir, temp, dir, key, fs::RenameFlags::NOREPLACE) {
        Err(Errno::NOSYS | Errno::INVAL | Errno::OPNOTSUPP) => {}
        result => return result,
    }
    fs::linkat(dir, temp, dir, key, AtFlags::empty())
}

pub(super) fn store(data_dir: &Path, source: impl Read) -> Result<String> {
    let dir = directory(data_dir, true)?;
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let (temp, mut file) = loop {
        let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let name = format!("{PENDING}{:08x}{id:016x}", std::process::id());
        let flags = OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC;
        match fs::openat(&dir, name.as_str(), flags, Mode::RUSR | Mode::WUSR) {
            Ok(fd) => break (Pending { dir: &dir, name }, File::from(fd)),
            Err(Errno::EXIST) => continue,
            Err(e) => return Err(e.into()),
        }
    };
    let key = copy_hashed(source, &mut file)?.to_hex().to_string();
    file.sync_all()?;
    match publish(&dir, &temp.name, &key) {
        Ok(()) => dir.sync_all()?,
        Err(Errno::EXIST) => copy_verified(open_entry(&dir, Path::new(&key))?, io::sink(), &key)?,
        Err(e) => return Err(e).context("无法保存待办附件"),
    }
    Ok(key)
}

pub(super) fn sweep(data_dir: &Path, discard: impl Fn(&str) -> bool) -> Result<()> {
    let dir = directory(data_dir, false)?;
    for entry in Dir::read_from(&dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        if discard(name) {
            let stat = fs::statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
            if FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile {
                fs::unlinkat(&dir, name, AtFlags::empty())?;
            }
        }
    }
    Ok(())
}

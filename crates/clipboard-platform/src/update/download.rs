use super::{ReleaseInfo, agent, setup_url};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// 每次尝试独享一个任务；重试只共享不可变的发布信息。
#[derive(Debug)]
pub struct DownloadTask {
    pub release: Arc<ReleaseInfo>,
    cancelled: AtomicBool,
}

impl DownloadTask {
    pub fn new(release: Arc<ReleaseInfo>) -> Self {
        Self {
            release,
            cancelled: AtomicBool::new(false),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    fn check_active(&self) -> Result<()> {
        ensure!(!self.cancelled.load(Ordering::Relaxed), "下载已取消");
        Ok(())
    }
}

pub enum DownloadEvent {
    Progress { downloaded: u64 },
    Finished(Result<DownloadedSetup, String>),
}

/// 只有当前任务的完成事件可以发布安装包。丢弃过期事件时先关闭句柄，
/// 再由 TempPath 清理临时文件（Windows 的只读共享会阻止删除）。
pub struct DownloadedSetup {
    file: File,
    temp: tempfile::TempPath,
    task: Arc<DownloadTask>,
}

impl DownloadedSetup {
    pub fn persist(self) -> Result<VerifiedSetup> {
        self.task.check_active()?;
        let path = self.temp.with_file_name("ElegantClipboard-setup.exe");
        drop(self.file);
        self.temp.persist(&path).context("无法保存安装包")?;
        Ok(VerifiedSetup {
            path,
            release: Arc::clone(&self.task.release),
        })
    }
}

/// 只有已校验并发布的下载才能产生安装请求；不接受调用方提供的路径或摘要。
#[derive(Clone, Debug)]
pub struct VerifiedSetup {
    path: PathBuf,
    release: Arc<ReleaseInfo>,
}

impl VerifiedSetup {
    pub fn version(&self) -> &str {
        &self.release.version
    }

    fn open_verified(&self) -> Result<File> {
        let file = setup_options()
            .open(&self.path)
            .context("无法打开已下载的安装包")?;
        let metadata = file.metadata().context("无法读取安装包信息")?;
        ensure!(
            metadata.is_file() && metadata.len() == self.release.download_size,
            "安装包大小不匹配"
        );
        verify_stream(&self.release, &file, |_, _| Ok(()))?;
        Ok(file)
    }
}

fn setup_options() -> OpenOptions {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};

        options
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0);
    }
    options
}

pub(crate) fn download_setup(
    task: &Arc<DownloadTask>,
    dir: &Path,
    progress: impl FnMut(u64),
) -> Result<DownloadedSetup> {
    ensure!(cfg!(windows), "当前平台不支持自动下载");
    task.check_active()?;
    std::fs::create_dir_all(dir).context("无法创建更新目录")?;
    let mut response = agent()
        .get(setup_url(&task.release.version))
        .call()
        .context("无法连接 GitHub 下载安装包")?;
    ensure!(
        response.status() == ureq::http::StatusCode::OK,
        "无法下载完整安装包（HTTP {}）",
        response.status()
    );
    stage_setup(task, dir, response.body_mut().as_reader(), progress)
}

fn stage_setup(
    task: &Arc<DownloadTask>,
    dir: &Path,
    reader: impl Read,
    mut progress: impl FnMut(u64),
) -> Result<DownloadedSetup> {
    task.check_active()?;
    let (file, temp) = tempfile::Builder::new()
        .make_in(dir, |path| {
            setup_options().write(true).create_new(true).open(path)
        })
        .context("无法写入安装包")?
        .into_parts();
    let mut setup = DownloadedSetup {
        file,
        temp,
        task: Arc::clone(task),
    };
    let mut last_progress = Instant::now();
    let total = task.release.download_size;
    progress(0);
    task.check_active()?;
    verify_stream(&task.release, reader, |bytes, downloaded| {
        task.check_active()?;
        setup.file.write_all(bytes).context("写入安装包失败")?;
        if downloaded < total && last_progress.elapsed() >= Duration::from_millis(100) {
            progress(downloaded);
            last_progress = Instant::now();
        }
        task.check_active()
    })?;
    task.check_active()?;
    progress(total);
    task.check_active()?;
    Ok(setup)
}

/// 下载和安装前复验使用同一份签名元数据。最多多读一个字节探测越界，
/// 不信任 HTTP Content-Length，也不把超出签名长度的数据写入临时文件。
fn verify_stream(
    release: &ReleaseInfo,
    reader: impl Read,
    mut consume: impl FnMut(&[u8], u64) -> Result<()>,
) -> Result<()> {
    let total = release.download_size;
    ensure!(total > 0, "安装包大小无效");
    let mut reader = reader.take(total.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    loop {
        let read = reader.read(&mut buffer).context("读取安装包失败")?;
        if read == 0 {
            break;
        }
        downloaded += read as u64;
        ensure!(downloaded <= total, "安装包超出签名大小");
        consume(&buffer[..read], downloaded)?;
        hasher.update(&buffer[..read]);
    }
    ensure!(downloaded == total, "安装包大小不匹配");
    let actual: [u8; 32] = hasher.finalize().into();
    ensure!(actual == release.sha256, "安装包校验失败（SHA-256 不匹配）");
    Ok(())
}

pub(crate) fn run_installer(setup: &VerifiedSetup) -> Result<()> {
    ensure!(cfg!(windows), "当前平台不支持自动安装");
    // 从复验开始一直持有只共享读的句柄，直到系统完成进程创建。
    let _guard = setup.open_verified()?;
    std::process::Command::new(&setup.path)
        .spawn()
        .context("无法启动安装器")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn task(bytes: &[u8]) -> Arc<DownloadTask> {
        Arc::new(DownloadTask::new(Arc::new(ReleaseInfo {
            version: "2.0.1".into(),
            download_size: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
        })))
    }

    #[test]
    fn retry_can_finish_before_cancelled_download_cleans_up() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let dir = directory.path();
        let first = task(b"good");
        let retry = Arc::new(DownloadTask::new(Arc::clone(&first.release)));
        let mut installed = None;
        let result = stage_setup(&first, dir, &b"good"[..], |received| {
            if received == 4 {
                first.cancel();
                let setup = stage_setup(&retry, dir, &b"good"[..], |_| {}).unwrap();
                installed = Some(setup.persist().unwrap());
            }
        });
        assert!(result.is_err());
        assert_eq!(fs::read(installed.unwrap().path)?, b"good");
        assert_eq!(fs::read_dir(dir)?.count(), 1);
        Ok(())
    }

    #[test]
    fn cancelled_queued_completion_cannot_replace_newer_installer() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let dir = directory.path();
        let old = task(b"old");
        let queued = stage_setup(&old, dir, &b"old"[..], |_| {})?;
        old.cancel();
        let latest = stage_setup(&task(b"new"), dir, &b"new"[..], |_| {})?.persist()?;
        assert!(queued.persist().is_err());
        assert_eq!(fs::read(latest.path)?, b"new");
        assert_eq!(fs::read_dir(dir)?.count(), 1);
        Ok(())
    }

    #[test]
    fn cancellation_and_failed_integrity_checks_leave_existing_installer_untouched() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let dir = directory.path();
        let expected = task(b"good");
        let setup = stage_setup(&expected, dir, &b"good"[..], |_| {})?.persist()?;
        for invalid in [b"".as_slice(), b"goo", b"evil", b"<html>"] {
            assert!(stage_setup(&expected, dir, invalid, |_| {}).is_err());
        }
        assert!(stage_setup(&task(b""), dir, &b""[..], |_| {}).is_err());
        let mut oversized = &b"good!unread"[..];
        assert!(stage_setup(&expected, dir, &mut oversized, |_| {}).is_err());
        assert_eq!(oversized, b"unread");
        let mut body = &b"good"[..];
        assert!(stage_setup(&expected, dir, &mut body, |_| expected.cancel()).is_err());
        assert_eq!(body, b"good");
        assert_eq!(fs::read(setup.path)?, b"good");
        assert_eq!(fs::read_dir(dir)?.count(), 1);
        Ok(())
    }

    #[test]
    fn prelaunch_recheck_rejects_missing_replaced_or_resized_installer() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let setup =
            stage_setup(&task(b"good"), directory.path(), &b"good"[..], |_| {})?.persist()?;
        let guard = setup.open_verified()?;
        #[cfg(windows)]
        {
            assert!(File::options().write(true).open(&setup.path).is_err());
            assert!(fs::remove_file(&setup.path).is_err());
        }
        drop(guard);
        fs::remove_file(&setup.path)?;
        assert!(setup.open_verified().is_err());
        for replacement in [b"evil".as_slice(), b"goo", b"good!"] {
            fs::write(&setup.path, replacement)?;
            assert!(setup.open_verified().is_err());
        }
        Ok(())
    }
}

//! GitHub Releases 更新检查与安装包下载。

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

mod github;

const RELEASES_API: &str =
    "https://api.github.com/repos/Y-ASLant/ElegantClipboard/releases?per_page=20";
const SETUP_SUFFIX: &str = "-setup.exe";

/// `CheckUpdate` 的结果：已最新或发现新版本。
#[derive(Debug, Clone)]
pub enum UpdateStatus {
    Current,
    Available(ReleaseInfo),
}

/// 一次可下载的更新：版本号、安装包与可选的校验和地址、发布页链接与更新说明。
#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub version: String,
    pub setup_url: Option<String>,
    pub sha256_url: Option<String>,
    pub notes_url: String,
    pub notes: String,
    pub published_at: String,
    pub download_size: u64,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    body: Option<String>,
    published_at: Option<String>,
    draft: bool,
    prerelease: bool,
    html_url: String,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent(concat!("ElegantClipboard/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// 拉取与当前版本同通道的最新 release；`None` 表示已是最新或无同通道 release。
pub fn fetch_latest(current: &str) -> Result<Option<ReleaseInfo>> {
    let agent = agent();
    let mut response = github::releases(&agent, RELEASES_API, option_env!("UPDATER_GITHUB_TOKEN"))
        .map_err(|error| match error {
            ureq::Error::Timeout(_) => anyhow::anyhow!("连接 GitHub 超时，请检查网络或代理设置"),
            _ => anyhow::anyhow!("无法连接 GitHub，请检查网络或代理设置"),
        })?;
    let status = response.status();
    if !status.is_success() {
        let error = github::api_error(status.as_u16(), response.headers());
        if github::can_use_latest(current, status.as_u16()) {
            drop(response);
            return github::stable_release(&agent, current)
                .with_context(|| format!("{error}；也无法从 GitHub 发布页确认版本"));
        }
        bail!(error);
    }
    let body = response
        .body_mut()
        .read_to_string()
        .context("无法读取 GitHub Releases 响应")?;
    let releases: Vec<GithubRelease> =
        serde_json::from_str(&body).context("无法解析 GitHub Releases 响应")?;
    Ok(latest_release(current, &releases))
}

fn latest_release(current: &str, releases: &[GithubRelease]) -> Option<ReleaseInfo> {
    let current_is_prerelease = current.contains('-');
    let current = parse_version(current);
    let mut candidates: Vec<_> = releases
        .iter()
        .filter(|release| !release.draft && release.prerelease == current_is_prerelease)
        .filter_map(|release| {
            let version = release.tag_name.trim_start_matches('v');
            let parsed = parse_version(version)?;
            (Some(parsed) > current).then_some((parsed, version, release))
        })
        .collect();
    candidates.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    let &(_, latest_version, latest) = candidates.first()?;
    let setup = latest
        .assets
        .iter()
        .find(|asset| asset.name.ends_with(SETUP_SUFFIX));
    let sha256_url = setup.and_then(|setup| {
        let name = format!("{}.sha256", setup.name);
        latest
            .assets
            .iter()
            .find(|asset| asset.name == name)
            .map(|asset| asset.browser_download_url.clone())
    });
    let mut notes = String::new();
    for (_, version, release) in candidates {
        if !notes.is_empty() {
            notes.push_str("\n\n");
        }
        let body = release.body.as_deref().unwrap_or_default().trim();
        if !github::starts_with_version(body, version) {
            notes.push_str("## v");
            notes.push_str(version);
            if !body.is_empty() {
                notes.push_str("\n\n");
            }
        }
        notes.push_str(body);
    }
    Some(ReleaseInfo {
        version: latest_version.to_owned(),
        setup_url: setup.map(|asset| asset.browser_download_url.clone()),
        sha256_url,
        notes_url: latest.html_url.clone(),
        notes,
        published_at: latest.published_at.clone().unwrap_or_default(),
        download_size: setup.map_or(0, |asset| asset.size),
    })
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Channel {
    Beta(u64),
    Stable,
}

type Version = (u64, u64, u64, Channel);

/// `X.Y.Z[-beta.N]` → 可排序元组；非 `beta.N` 后缀按 beta.0 处理。
fn parse_version(version: &str) -> Option<Version> {
    let (core, pre) = version.split_once('-').unwrap_or((version, ""));
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    let channel = if pre.is_empty() {
        Channel::Stable
    } else {
        Channel::Beta(
            pre.strip_prefix("beta.")
                .and_then(|n| n.parse().ok())
                .unwrap_or(0),
        )
    };
    Some((major, minor, patch, channel))
}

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
    Progress { downloaded: u64, total: u64 },
    Finished(Result<DownloadedSetup, String>),
}

/// 只有当前任务的完成事件可以发布安装包，丢弃过期事件会自动删除其临时文件。
pub struct DownloadedSetup(tempfile::TempPath);

impl DownloadedSetup {
    pub fn persist(self) -> Result<PathBuf> {
        let path = self.0.with_file_name("ElegantClipboard-setup.exe");
        self.0.persist(&path).context("无法保存安装包")?;
        Ok(path)
    }
}

pub(crate) fn download_setup(
    task: &DownloadTask,
    dir: &Path,
    progress: impl FnMut(u64, u64),
) -> Result<DownloadedSetup> {
    task.check_active()?;
    let info = &task.release;
    let url = info
        .setup_url
        .as_deref()
        .context("当前更新没有可下载的安装包")?;
    std::fs::create_dir_all(dir).context("无法创建更新目录")?;
    let agent = agent();
    let expected = match &info.sha256_url {
        Some(url) => Some(
            agent
                .get(url)
                .call()
                .context("无法下载校验文件")?
                .body_mut()
                .read_to_string()
                .context("无法读取校验文件")?
                .split_whitespace()
                .next()
                .context("校验文件为空")?
                .to_lowercase(),
        ),
        None => None,
    };
    task.check_active()?;
    let mut response = agent
        .get(url)
        .call()
        .context("无法连接 GitHub 下载安装包")?;
    let total = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok())
        .unwrap_or(info.download_size);
    stage_setup(
        task,
        dir,
        response.body_mut().as_reader(),
        total,
        expected.as_deref(),
        progress,
    )
}

fn stage_setup(
    task: &DownloadTask,
    dir: &Path,
    mut reader: impl Read,
    total: u64,
    expected: Option<&str>,
    mut progress: impl FnMut(u64, u64),
) -> Result<DownloadedSetup> {
    let mut file = tempfile::NamedTempFile::new_in(dir).context("无法写入安装包")?;
    let mut hasher = expected.map(|_| Sha256::new());
    let mut buffer = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    let mut last_progress = Instant::now();
    progress(0, total);
    loop {
        task.check_active()?;
        let read = reader.read(&mut buffer).context("下载中断")?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read]).context("写入安装包失败")?;
        if let Some(hasher) = &mut hasher {
            hasher.update(&buffer[..read]);
        }
        downloaded += read as u64;
        if last_progress.elapsed() >= Duration::from_millis(100) {
            progress(downloaded, total);
            last_progress = Instant::now();
        }
    }
    task.check_active()?;
    ensure!(total == 0 || downloaded == total, "安装包大小不匹配");
    progress(downloaded, total);
    if let (Some(hasher), Some(expected)) = (hasher, expected) {
        let actual = hex::encode(hasher.finalize());
        ensure!(actual == expected, "安装包校验失败（sha256 不匹配）");
    }
    Ok(DownloadedSetup(file.into_temp_path()))
}

/// 启动已下载的 NSIS 安装器（仅 Windows；per-user 安装，无需提权）。
#[cfg(windows)]
pub fn run_installer(path: &Path) -> Result<()> {
    std::process::Command::new(path)
        .spawn()
        .context("无法启动安装器")?;
    Ok(())
}

#[cfg(not(windows))]
pub fn run_installer(_path: &Path) -> Result<()> {
    Err(anyhow::anyhow!("当前平台不支持自动安装"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> GithubRelease {
        GithubRelease {
            tag_name: tag.into(),
            body: None,
            published_at: None,
            draft: false,
            prerelease: tag.contains('-'),
            html_url: String::new(),
            assets: Vec::new(),
        }
    }

    #[test]
    fn latest_release_without_windows_setup_keeps_newer_same_channel_notes() {
        let mut older = release("v2.0.1");
        older.body = Some(" earlier ".into());
        older.assets.push(GithubAsset {
            name: "app-setup.exe".into(),
            browser_download_url: "https://example.org/old".into(),
            size: 1024,
        });
        let mut draft = release("v2.0.3");
        draft.draft = true;
        let releases = [
            older,
            release("v2.0.0"),
            draft,
            release("v3.0.0-beta.1"),
            release("v2.0.2"),
        ];
        let latest = latest_release("2.0.0", &releases).unwrap();
        assert_eq!(latest.version, "2.0.2");
        assert!(latest.setup_url.is_none());
        assert_eq!(latest.notes, "## v2.0.2\n\n## v2.0.1\n\nearlier");
        assert!(latest_release("2.0.2", &releases).is_none());
    }

    #[test]
    fn release_body_with_its_own_version_heading_is_not_prefixed_twice() {
        let mut stable = release("v2.0.1");
        let notes = "## 2.0.1 · Stable\n\n- **Fix**";
        stable.body = Some(notes.into());
        let latest = latest_release("2.0.0", &[stable]).unwrap();
        assert_eq!(latest.notes, notes);
    }

    #[test]
    fn retry_can_finish_before_cancelled_download_cleans_up() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let dir = directory.path();
        let release = Arc::new(latest_release("1.0.0", &[release("v2.0.0")]).unwrap());
        let first = DownloadTask::new(Arc::clone(&release));
        let retry = DownloadTask::new(release);
        let mut installed = None;
        let result = stage_setup(&first, dir, &b"old"[..], 3, None, |received, _| {
            if received == 3 {
                first.cancel();
                let setup = stage_setup(&retry, dir, &b"new"[..], 3, None, |_, _| {}).unwrap();
                installed = Some(setup.persist().unwrap());
            }
        });
        drop(result);
        assert_eq!(std::fs::read(installed.unwrap())?, b"new");
        assert_eq!(std::fs::read_dir(dir)?.count(), 1);
        Ok(())
    }

    #[test]
    fn cancellation_and_failed_integrity_checks_leave_existing_installer_untouched() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let dir = directory.path();
        let release = Arc::new(latest_release("1.0.0", &[release("v2.0.0")]).unwrap());
        let task = DownloadTask::new(release);
        let setup = stage_setup(&task, dir, &b"good"[..], 4, None, |_, _| {})?.persist()?;
        assert!(stage_setup(&task, dir, &b"bad"[..], 4, None, |_, _| {}).is_err());
        assert!(stage_setup(&task, dir, &b"bad"[..], 3, Some("wrong"), |_, _| {}).is_err());
        assert!(stage_setup(&task, dir, &b"bad"[..], 3, None, |_, _| task.cancel()).is_err());
        assert_eq!(std::fs::read(setup)?, b"good");
        assert_eq!(std::fs::read_dir(dir)?.count(), 1);
        Ok(())
    }

    #[test]
    fn version_comparison_handles_beta_channel() {
        let version_is_newer =
            |latest: &str, current: &str| parse_version(latest) > parse_version(current);
        assert!(version_is_newer("2.0.0-beta.20", "2.0.0-beta.19"));
        assert!(version_is_newer("2.0.0", "2.0.0-beta.19"));
        assert!(!version_is_newer("2.0.0-beta.19", "2.0.0-beta.19"));
        assert!(!version_is_newer("2.0.0-beta.19", "2.0.0"));
        assert!(version_is_newer("2.0.1", "2.0.0"));
        assert!(!version_is_newer("garbage", "2.0.0"));
        assert!(version_is_newer("2.0.1", "garbage"));
    }
}

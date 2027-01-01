//! Signed update discovery, release history and Windows installer delivery.

use anyhow::{Context, Result, ensure};
use std::{sync::Arc, time::Duration};
use update_manifest::{Manifest, parse_version};

mod changelog;
mod download;
mod github;
#[cfg(test)]
mod tests;

pub(crate) use changelog::record_version;
pub use changelog::{ReleaseNote, bundled_history};
pub use download::{DownloadEvent, DownloadTask, DownloadedSetup, VerifiedSetup};
pub(crate) use download::{download_setup, run_installer};

const RELEASES: &str = "https://github.com/Y-ASLant/ElegantClipboard/releases";
const PUBLIC_KEY: &str = include_str!("../../../assets/update-public-key.hex");

#[derive(Debug, Clone)]
pub struct UpdateStatus {
    pub available: Option<ReleaseInfo>,
    pub history: Arc<[ReleaseNote]>,
}

/// Installer metadata comes exclusively from the signed inventory. Never take
/// an installer URL, file path or checksum URL from the network.
#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub version: String,
    pub download_size: u64,
    pub sha256: [u8; 32],
}

fn setup_url(version: &str) -> String {
    let name = update_manifest::installer_name(version);
    format!("{RELEASES}/download/v{version}/{name}")
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent(concat!("ElegantClipboard/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

pub fn fetch_latest(current: &str) -> Result<UpdateStatus> {
    check(&agent(), RELEASES, current, PUBLIC_KEY)
}

fn check(
    agent: &ureq::Agent,
    releases: &str,
    current: &str,
    public_key: &str,
) -> Result<UpdateStatus> {
    let installed = parse_version(current).context("无效的本地版本号")?;
    let manifest = github::latest(agent, releases, !installed.pre.is_empty(), public_key)?;
    let available = if let Some(release) = &manifest {
        let next = parse_version(&release.version).context("无效的更新版本号")?;
        ensure!(
            installed.pre.is_empty() == next.pre.is_empty(),
            "更新清单与当前通道不符"
        );
        (next > installed)
            .then(|| release_info(release))
            .transpose()?
    } else {
        None
    };
    Ok(UpdateStatus {
        available,
        history: changelog::history(current, manifest.as_ref()),
    })
}

fn release_info(release: &Manifest) -> Result<ReleaseInfo> {
    let setup = release.installer();
    let mut sha256 = [0; 32];
    hex::decode_to_slice(&setup.sha256, &mut sha256).context("安装包 SHA-256 无效")?;
    Ok(ReleaseInfo {
        version: release.version.clone(),
        download_size: setup.size,
        sha256,
    })
}

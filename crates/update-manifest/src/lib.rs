use anyhow::{Context, Result, ensure};
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;
use serde::{Deserialize, Serialize};

pub const MAX_MANIFEST_BYTES: usize = 2 * 1024 * 1024;
// GitHub Release assets must be smaller than 2 GiB.
pub const MAX_ASSET_BYTES: u64 = (2 << 30) - 1;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub version: String,
    pub channel: String,
    pub changelog: String,
    pub assets: Vec<Asset>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

pub fn parse_version(value: &str) -> Option<Version> {
    let version = Version::parse(value).ok()?;
    if !version.build.is_empty() {
        return None;
    }
    if !version.pre.is_empty() {
        let number = version.pre.as_str().strip_prefix("beta.")?;
        // SemVer already rejects empty numeric identifiers and leading zeroes.
        if !number.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
    }
    Some(version)
}

fn channel(version: &str) -> Result<&'static str> {
    let version = parse_version(version).context("无效的更新版本号")?;
    Ok(if version.pre.is_empty() {
        "stable"
    } else {
        "beta"
    })
}

pub fn installer_name(version: &str) -> String {
    format!("ElegantClipboard-v{version}-windows-x64-setup.exe")
}

pub fn asset_names(version: &str) -> [String; 6] {
    [
        installer_name(version),
        format!("ElegantClipboard-v{version}-windows-x64.zip"),
        format!("ElegantClipboard-v{version}-aarch64-apple-darwin.dmg"),
        format!("ElegantClipboard-v{version}-x86_64-unknown-linux-gnu.tar.gz"),
        format!("ElegantClipboard-v{version}-x86_64-unknown-linux-gnu.deb"),
        format!("ElegantClipboard-v{version}-x86_64-unknown-linux-gnu.rpm"),
    ]
}

fn has_release_notes(changelog: &str, version: &str) -> bool {
    let mut lines = changelog.lines();
    lines.any(|line| {
        line.strip_prefix("## ")
            .and_then(|heading| heading.split_whitespace().next())
            == Some(version)
    }) && lines
        .take_while(|line| !line.starts_with("## "))
        .any(|line| !line.trim().is_empty())
}

impl Manifest {
    pub fn new(version: &str, changelog: String, assets: Vec<Asset>) -> Result<Self> {
        let manifest = Self {
            schema: 1,
            version: version.to_owned(),
            channel: channel(version)?.to_owned(),
            changelog,
            assets,
        };
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<()> {
        ensure!(self.schema == 1, "不支持的更新清单格式");
        ensure!(
            self.channel == channel(&self.version)?,
            "更新通道与版本不符"
        );
        ensure!(
            has_release_notes(&self.changelog, &self.version),
            "更新日志缺少当前版本的内容"
        );
        let names = asset_names(&self.version);
        ensure!(self.assets.len() == names.len(), "更新包数量不符");
        for name in names {
            let asset = self
                .assets
                .iter()
                .find(|asset| asset.name == name)
                .with_context(|| format!("更新清单缺少 {name}"))?;
            ensure!(
                (1..=MAX_ASSET_BYTES).contains(&asset.size),
                "{name} 大小无效"
            );
            ensure!(
                asset.sha256.len() == 64
                    && asset
                        .sha256
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
                "{name} 的 SHA-256 无效"
            );
        }
        Ok(())
    }

    pub fn installer(&self) -> &Asset {
        self.assets
            .iter()
            .find(|asset| asset.name.ends_with("-windows-x64-setup.exe"))
            .expect("validated manifests always contain a Windows installer")
    }
}

pub fn verify(raw: &[u8], signature: &[u8], public_key_hex: &str) -> Result<Manifest> {
    ensure!(raw.len() <= MAX_MANIFEST_BYTES, "更新清单过大");
    let mut bytes = [0; 32];
    hex::decode_to_slice(public_key_hex.trim(), &mut bytes).context("更新公钥格式无效")?;
    let key = VerifyingKey::from_bytes(&bytes).context("更新公钥无效")?;
    let signature = Signature::from_slice(signature).context("更新清单签名长度无效")?;
    key.verify_strict(raw, &signature)
        .context("更新清单签名验证失败")?;
    let manifest: Manifest = serde_json::from_slice(raw).context("更新清单格式无效")?;
    manifest.validate()?;
    Ok(manifest)
}

#[cfg(test)]
mod tests;

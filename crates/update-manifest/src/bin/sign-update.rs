use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use update_manifest::{
    Asset, MAX_ASSET_BYTES, MAX_MANIFEST_BYTES, Manifest, asset_names, installer_name,
    parse_version, verify,
};
use zeroize::Zeroizing;

const JSON: &str = "latest.json";
const SIG: &str = "latest.json.sig";

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [command] if command == "public-key" => {
            let key = read_seed(io::stdin().lock())?;
            println!("{}", hex::encode(key.verifying_key().as_bytes()));
            Ok(())
        }
        [command, version, dir, log, public] if command == "sign" => {
            let key = signing_key(Zeroizing::new(
                env::var("UPDATE_SIGNING_KEY")
                    .ok()
                    .context("缺少 UPDATE_SIGNING_KEY")?,
            ))?;
            sign(
                version,
                Path::new(dir),
                Path::new(log),
                &fs::read_to_string(public)?,
                &key,
            )
        }
        [command, version, dir, public] if command == "verify" => {
            verify_packages(version, Path::new(dir), &fs::read_to_string(public)?)
        }
        _ => anyhow::bail!(
            "usage: sign-update public-key | sign <version> <packages-dir> <changelog-path> <public-key-path> | verify <version> <packages-dir> <public-key-path>"
        ),
    }
}

fn read_seed(mut input: impl Read) -> Result<SigningKey> {
    let mut seed = Zeroizing::new([0; 32]);
    input.read_exact(&mut *seed).context("需要 32 字节的种子")?;
    let mut extra = Zeroizing::new([0; 1]);
    ensure!(input.read(&mut *extra)? == 0, "种子长度超过 32 字节");
    Ok(SigningKey::from_bytes(&seed))
}

fn signing_key(encoded: Zeroizing<String>) -> Result<SigningKey> {
    let mut seed = Zeroizing::new([0; 32]);
    ensure!(
        hex::decode_to_slice(encoded.as_bytes(), &mut *seed).is_ok(),
        "UPDATE_SIGNING_KEY 必须是 64 个十六进制字符"
    );
    Ok(SigningKey::from_bytes(&seed))
}

fn inventory(version: &str, dir: &Path) -> Result<[String; 6]> {
    ensure!(parse_version(version).is_some(), "无效的发布版本");
    let names = asset_names(version);
    let legacy_checksum = format!("{}.sha256", installer_name(version));
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let filename = entry.file_name();
        let name = filename.to_str().context("无效的包文件名")?;
        ensure!(entry.file_type()?.is_file(), "不是普通文件: {name}");
        ensure!(
            matches!(name, JSON | SIG)
                || name == legacy_checksum
                || names.iter().any(|expected| expected == name),
            "意外的发布文件: {name}"
        );
    }
    Ok(names)
}

fn measure(dir: &Path, name: String) -> Result<Asset> {
    let mut file = File::open(dir.join(&name)).with_context(|| format!("无法读取 {name}"))?;
    let size = file.metadata()?.len();
    ensure!((1..=MAX_ASSET_BYTES).contains(&size), "{name} 大小无效");
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    let mut total = 0;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total += count as u64;
        ensure!(total <= size, "{name} 长度发生变化");
        hash.update(&buffer[..count]);
    }
    ensure!(total == size, "{name} 长度发生变化");
    Ok(Asset {
        name,
        size,
        sha256: hex::encode(hash.finalize()),
    })
}

fn read_limited(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "文件过大: {}", path.display());
    Ok(bytes)
}

fn sign(version: &str, dir: &Path, log: &Path, public: &str, key: &SigningKey) -> Result<()> {
    ensure!(
        public
            .trim()
            .eq_ignore_ascii_case(&hex::encode(key.verifying_key().as_bytes())),
        "签名密钥与更新公钥不匹配"
    );
    let changelog = String::from_utf8(read_limited(log, MAX_MANIFEST_BYTES)?)?;
    let assets = inventory(version, dir)?
        .into_iter()
        .map(|name| measure(dir, name))
        .collect::<Result<_>>()?;
    let manifest = Manifest::new(version, changelog, assets)?;
    let raw = serde_json::to_vec(&manifest)?;
    ensure!(raw.len() <= MAX_MANIFEST_BYTES, "更新清单过大");
    let signature = key.sign(&raw);
    // 2.0.0 discovers this optional sidecar through the Releases API. New
    // clients trust only the signed digest, never the contents of this file.
    let installer = manifest.installer();
    fs::write(
        dir.join(format!("{}.sha256", installer.name)),
        format!("{} *{}\n", installer.sha256, installer.name),
    )?;
    fs::write(dir.join(JSON), raw)?;
    fs::write(dir.join(SIG), signature.to_bytes())?;
    Ok(())
}

fn verify_packages(version: &str, dir: &Path, public: &str) -> Result<()> {
    inventory(version, dir)?;
    let raw = read_limited(&dir.join(JSON), MAX_MANIFEST_BYTES)?;
    let signature = read_limited(&dir.join(SIG), 64)?;
    let manifest = verify(&raw, &signature, public)?;
    ensure!(manifest.version == version, "清单与发布版本不符");
    let installer = manifest.installer();
    let sidecar = read_limited(&dir.join(format!("{}.sha256", installer.name)), 1024)?;
    ensure!(
        sidecar == format!("{} *{}\n", installer.sha256, installer.name).as_bytes(),
        "旧版安装包校验文件与清单不符"
    );
    for expected in manifest.assets {
        let actual = measure(dir, expected.name)?;
        ensure!(
            actual.size == expected.size && actual.sha256 == expected.sha256,
            "发布文件与清单不符: {}",
            actual.name
        );
    }
    Ok(())
}

#[cfg(test)]
#[path = "sign-update/tests.rs"]
mod tests;

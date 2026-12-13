//! The marker version fixes the KDF parameters. Never take costs or allocation
//! sizes from the server. The random salt also identifies the vault in each AAD.
use super::check_active;
use anyhow::{Context, Result, anyhow, ensure};
use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::stream::{NewStream, StreamBE32, StreamPrimitive},
};
use std::{
    io::{self, Read, Write},
    sync::atomic::AtomicBool,
};
use zeroize::{Zeroize, Zeroizing};

const VAULT_MAGIC: &[u8; 8] = b"ECLPVLT\x01";
const PREFIX: usize = VAULT_MAGIC.len() + 16; // magic || Argon2 salt
const OBJECT_MAGIC: &[u8; 8] = b"ECLPOBJ\x01";
const HEADER: usize = 8 + 8 + 19; // magic || plaintext size (BE) || STREAM nonce
const CHUNK: usize = 64 * 1024;
const TAG: usize = 16;

pub(super) struct Vault {
    prefix: [u8; PREFIX],
    // Keep the KDF output at a stable address even when the vault moves.
    keys: Box<Zeroizing<[[u8; 32]; 3]>>,
}

enum Operation {
    Seal { size: u64 },
    Open { limit: u64 },
}

impl Vault {
    pub(super) fn create(passphrase: &str) -> Result<(Self, Vec<u8>)> {
        let mut prefix = [0; PREFIX];
        prefix[..VAULT_MAGIC.len()].copy_from_slice(VAULT_MAGIC);
        random(&mut prefix[VAULT_MAGIC.len()..])?;
        let (vault, mac) = Self::derive(passphrase, prefix)?;
        let marker = [prefix.as_slice(), mac.as_bytes()].concat();
        Ok((vault, marker))
    }

    pub(super) fn unlock(passphrase: &str, marker: &[u8]) -> Result<Self> {
        ensure!(
            marker.len() == PREFIX + blake3::OUT_LEN && marker.starts_with(VAULT_MAGIC),
            "WebDAV 加密库标记损坏或版本不受支持"
        );
        let (prefix, mac) = marker.split_at(PREFIX);
        let (vault, expected) = Self::derive(passphrase, prefix.try_into()?)?;
        // Hash equality checks the MAC in constant time.
        ensure!(
            expected == blake3::Hash::from_slice(mac)?,
            "WebDAV 加密口令不正确或加密库标记损坏"
        );
        Ok(vault)
    }

    fn derive(passphrase: &str, prefix: [u8; PREFIX]) -> Result<(Self, blake3::Hash)> {
        // RFC 9106 second recommended profile. Disjoint 32-byte keys for the
        // marker MAC, opaque media names and XChaCha20Poly1305 respectively.
        let memory_kib = if cfg!(test) { 64 } else { 64 * 1024 };
        let params =
            Params::new(memory_kib, 3, 4, Some(96)).map_err(|_| anyhow!("WebDAV 密钥参数无效"))?;
        let mut memory = Zeroizing::new(vec![Block::new(); params.block_count()]);
        let mut keys = Box::new(Zeroizing::new([[0; 32]; 3]));
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into_with_memory(
                passphrase.as_bytes(),
                &prefix[VAULT_MAGIC.len()..],
                keys.as_flattened_mut(),
                memory.as_mut_slice(),
            )
            .map_err(|_| anyhow!("WebDAV 密钥派生失败"))?;
        let mac = blake3::keyed_hash(&keys[0], &prefix);
        keys[0].zeroize();
        Ok((Self { prefix, keys }, mac))
    }

    pub(super) fn object_name(&self, reference: &str) -> String {
        blake3::keyed_hash(&self.keys[1], reference.as_bytes())
            .to_hex()
            .to_string()
    }

    pub(super) fn seal(
        &self,
        purpose: &str,
        input: impl Read,
        size: u64,
        output: impl Write,
        stop: &AtomicBool,
    ) -> Result<u64> {
        self.transfer(purpose, input, Operation::Seal { size }, output, stop)
    }

    /// Write authenticated chunks only to private staging. Discard the staging
    /// file on any error: only success authenticates the entire object and EOF.
    pub(super) fn open(
        &self,
        purpose: &str,
        input: impl Read,
        limit: u64,
        output: impl Write,
        stop: &AtomicBool,
    ) -> Result<u64> {
        self.transfer(purpose, input, Operation::Open { limit }, output, stop)
    }

    fn transfer(
        &self,
        purpose: &str,
        mut input: impl Read,
        operation: Operation,
        mut output: impl Write,
        stop: &AtomicBool,
    ) -> Result<u64> {
        check_active(stop)?;
        let mut header = [0; HEADER];
        let (size, input_tag) = match operation {
            Operation::Seal { size } => {
                header[..8].copy_from_slice(OBJECT_MAGIC);
                header[8..16].copy_from_slice(&size.to_be_bytes());
                random(&mut header[16..])?;
                (size, 0)
            }
            Operation::Open { limit } => {
                input
                    .read_exact(&mut header)
                    .context("WebDAV 加密数据头不完整")?;
                ensure!(header.starts_with(OBJECT_MAGIC), "WebDAV 加密数据格式无效");
                let size = u64::from_be_bytes(header[8..16].try_into()?);
                ensure!(size <= limit, "WebDAV 解密数据超出大小限制");
                (size, TAG)
            }
        };
        // Even an empty object has one final tag. Never let a counter wrap.
        let last = u32::try_from(size.saturating_sub(1) / CHUNK as u64)
            .context("WebDAV 加密数据超出分块限制")?;
        let nonce: &[u8; 19] = header[16..].try_into()?;
        let stream = StreamBE32::<XChaCha20Poly1305>::new((&self.keys[2]).into(), nonce.into());
        let aad = blake3::Hasher::new()
            .update(&self.prefix)
            .update(&header)
            .update(purpose.as_bytes())
            .finalize();
        if matches!(operation, Operation::Seal { .. }) {
            output.write_all(&header)?;
        }
        let mut block = Zeroizing::new(Vec::with_capacity(size.min(CHUNK as u64) as usize + TAG));
        let mut remaining = size;
        for index in 0..=last {
            check_active(stop)?;
            let len = remaining.min(CHUNK as u64) as usize;
            remaining -= len as u64;
            block.resize(len + input_tag, 0);
            input.read_exact(&mut block).context("WebDAV 数据不完整")?;
            check_active(stop)?;
            let final_block = index == last;
            match operation {
                Operation::Seal { .. } => stream
                    .encrypt_in_place(index, final_block, aad.as_bytes(), &mut *block)
                    .map_err(|_| anyhow!("WebDAV 数据加密失败"))?,
                Operation::Open { .. } => stream
                    .decrypt_in_place(index, final_block, aad.as_bytes(), &mut *block)
                    .map_err(|_| anyhow!("WebDAV 加密数据验证失败"))?,
            }
            if final_block {
                ensure_eof(&mut input, stop)?;
            }
            output.write_all(&block)?;
        }
        check_active(stop)?;
        Ok(match operation {
            Operation::Seal { .. } => HEADER as u64 + size + (u64::from(last) + 1) * TAG as u64,
            Operation::Open { .. } => size,
        })
    }
}

fn random(bytes: &mut [u8]) -> Result<()> {
    getrandom::fill(bytes).map_err(|_| anyhow!("无法获取系统安全随机数"))
}

fn ensure_eof(input: &mut impl Read, stop: &AtomicBool) -> Result<()> {
    let mut extra = Zeroizing::new([0]);
    loop {
        check_active(stop)?;
        match input.read(&mut *extra) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => {
                ensure!(result? == 0, "WebDAV 数据长度不符");
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests;

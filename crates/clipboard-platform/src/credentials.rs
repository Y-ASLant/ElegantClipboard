//! One random key per data store, not per path: moving clipboard.db keeps the
//! association, while new stores and restored portable backups get fresh keys.
//! Only the wrapping key goes in the OS vault (WinCred limits entry size).
use anyhow::{Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{AeadInPlace, KeyInit},
};
use clipboard_core::database::SettingsRepository;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;
#[cfg(not(test))]
mod vault;
#[cfg(test)]
#[path = "credentials/test_vault.rs"]
mod vault;

const STORE_ID: &str = "_credential_store_v1";
const NONCE_LEN: usize = 24;
const UNAVAILABLE: &str = "无法访问系统凭据库。请解锁系统钥匙串或启用 Secret Service 后重启应用";
const CORRUPT: &str = "本地凭据缺失或无法验证。请恢复原系统凭据和数据库后重启，或重置应用设置";
const WRITE_FAILED: &str = "无法安全保存凭据，请检查系统凭据库和数据目录的写入权限";
pub(crate) const BLOCKED: &str = "凭据未加载。请解锁系统凭据库后重启应用，或重置应用设置";

type Key = Zeroizing<Vec<u8>>;

#[derive(Clone, Copy)]
pub(crate) enum Profile {
    WebDav,
    Translation,
}

pub(crate) struct Secrets<'a> {
    repo: &'a SettingsRepository,
    saved: Option<HashMap<String, String>>,
    legacy: bool,
}

impl Secrets<'_> {
    pub(crate) fn get(&mut self, name: &str) -> Result<String> {
        if let Some(saved) = &mut self.saved {
            // A downgrade can write plaintext and new enable flags alongside
            // the sealed profile. Detect that save, but never mix credentials.
            self.legacy = self.legacy || self.repo.get(name)?.is_some();
            return Ok(saved.remove(name).unwrap_or_default());
        }
        // A legacy value is only a migration input, never a fallback for a
        // missing key, locked vault, bad tag or intentionally cleared field.
        let value = self.repo.get(name)?;
        self.legacy |= value.is_some();
        Ok(value.unwrap_or_default())
    }

    pub(crate) fn legacy(&self) -> bool {
        self.legacy
    }

    pub(crate) fn has_record(&self) -> bool {
        self.saved.is_some()
    }
}

// Distinguish deliberately empty profiles from a truncated/deleted record.
// Dropping the last encrypted profile also retires its OS wrapping key.
#[derive(Deserialize, Serialize)]
struct Store {
    id: String,
    webdav: bool,
    translation: bool,
}

impl Store {
    fn read(repo: &SettingsRepository) -> Result<Option<Self>> {
        repo.get(STORE_ID)?
            .map(|raw| serde_json::from_str(&raw).map_err(|_| anyhow!(CORRUPT)))
            .transpose()
    }

    fn id(&self) -> Result<Uuid> {
        Uuid::parse_str(&self.id).map_err(|_| anyhow!(CORRUPT))
    }

    fn active(&self, profile: Profile) -> bool {
        match profile {
            Profile::WebDav => self.webdav,
            Profile::Translation => self.translation,
        }
    }
}

fn random(bytes: &mut [u8]) -> Result<()> {
    getrandom::fill(bytes).map_err(|_| anyhow!(WRITE_FAILED))
}

fn cipher(key: &Key) -> Result<XChaCha20Poly1305> {
    XChaCha20Poly1305::new_from_slice(key).map_err(|_| anyhow!(CORRUPT))
}

impl Profile {
    fn slot(self) -> &'static str {
        match self {
            Self::WebDav => "_credential_webdav_v1",
            Self::Translation => "_credential_translation_v1",
        }
    }

    fn context(self, id: Uuid) -> String {
        format!("ElegantClipboard:{}:{id}", self.slot())
    }

    fn decrypt(self, id: Uuid, key: &Key, record: &str) -> Result<Zeroizing<Vec<u8>>> {
        let mut bytes = Zeroizing::new(STANDARD.decode(record).map_err(|_| anyhow!(CORRUPT))?);
        ensure!(bytes.len() >= NONCE_LEN + 16, CORRUPT);
        let offset = bytes.len() - NONCE_LEN;
        let mut nonce = XNonce::default();
        nonce.copy_from_slice(&bytes[offset..]);
        bytes.truncate(offset);
        cipher(key)?
            .decrypt_in_place(&nonce, self.context(id).as_bytes(), &mut *bytes)
            .map_err(|_| anyhow!(CORRUPT))?;
        Ok(bytes)
    }

    fn encrypt(self, id: Uuid, key: &Key, fields: &[(&str, &str)]) -> Result<String> {
        let mut nonce = XNonce::default();
        random(&mut nonce)?;
        let values: HashMap<_, _> = fields.iter().copied().collect();
        let mut bytes =
            Zeroizing::new(serde_json::to_vec(&values).map_err(|_| anyhow!(WRITE_FAILED))?);
        cipher(key)?
            .encrypt_in_place(&nonce, self.context(id).as_bytes(), &mut *bytes)
            .map_err(|_| anyhow!(WRITE_FAILED))?;
        bytes.extend_from_slice(&nonce);
        Ok(STANDARD.encode(bytes.as_slice()))
    }

    fn record(self, repo: &SettingsRepository, store: Option<&Store>) -> Result<Option<String>> {
        let record = repo.get(self.slot())?;
        ensure!(
            record.as_ref().is_some_and(|raw| !raw.is_empty())
                == store.is_some_and(|store| store.active(self)),
            CORRUPT
        );
        Ok(record)
    }

    pub(crate) fn load(self, repo: &SettingsRepository) -> Result<Secrets<'_>> {
        let store = Store::read(repo)?;
        let saved = match self.record(repo, store.as_ref())? {
            None => None,
            Some(raw) if raw.is_empty() => Some(HashMap::new()),
            Some(raw) => {
                let id = store.as_ref().ok_or_else(|| anyhow!(CORRUPT))?.id()?;
                let bytes = self.decrypt(id, &vault::get(id)?, &raw)?;
                Some(serde_json::from_slice(&bytes).map_err(|_| anyhow!(CORRUPT))?)
            }
        };
        Ok(Secrets {
            repo,
            saved,
            legacy: false,
        })
    }

    /// Reauthenticate before using cached credentials, including automatic
    /// uploads and connection tests. A failed read must not send a request.
    pub(crate) fn check(self, repo: &SettingsRepository, fields: &[(&str, &str)]) -> Result<()> {
        let saved = self.load(repo)?.saved;
        for &(name, value) in fields {
            let stored = saved.as_ref().and_then(|fields| fields.get(name));
            ensure!(stored.map_or("", String::as_str) == value, BLOCKED);
        }
        Ok(())
    }

    pub(crate) fn save(
        self,
        repo: &SettingsRepository,
        fields: &[(&str, &str)],
        public: &[(&str, &str)],
        obsolete: &[&str],
    ) -> Result<()> {
        let store = Store::read(repo)?;
        let current = self
            .record(repo, store.as_ref())?
            .filter(|raw| !raw.is_empty());
        let empty = fields.iter().all(|(_, value)| value.is_empty());
        let mut remove: Vec<_> = fields.iter().map(|&(name, _)| name).collect();
        remove.extend_from_slice(obsolete);
        let mut updates = Vec::with_capacity(public.len() + 2);
        updates.extend_from_slice(public);
        if empty && current.is_none() {
            updates.push((self.slot(), ""));
            return repo
                .replace_batch(&updates, &remove)
                .map_err(|_| anyhow!(WRITE_FAILED));
        }

        let fresh = store.is_none();
        let mut store = store.unwrap_or_else(|| Store {
            id: Uuid::new_v4().to_string(),
            webdav: false,
            translation: false,
        });
        let id = store.id()?;
        let key = if fresh {
            let mut key = Zeroizing::new(vec![0; 32]);
            random(&mut key)?;
            key
        } else {
            vault::get(id)?
        };
        if let Some(current) = current {
            self.decrypt(id, &key, &current)?;
        }
        match self {
            Self::WebDav => store.webdav = !empty,
            Self::Translation => store.translation = !empty,
        }
        let retire = !store.webdav && !store.translation;
        let metadata;
        if retire {
            remove.push(STORE_ID);
        } else {
            metadata = serde_json::to_string(&store).map_err(|_| anyhow!(WRITE_FAILED))?;
            updates.push((STORE_ID, &metadata));
        }
        let record = if empty {
            String::new()
        } else {
            self.encrypt(id, &key, fields)?
        };
        updates.push((self.slot(), &record));
        // First verify the OS persisted the key. Until the SQLite transaction
        // commits, no public preference or legacy credential has changed.
        if fresh {
            vault::set(id, &key)?;
        }
        let result = (|| {
            if fresh {
                ensure!(vault::get(id)? == key, WRITE_FAILED);
            }
            repo.replace_batch(&updates, &remove)
                .map_err(|_| anyhow!(WRITE_FAILED))
        })();
        // Cleanup must not report a failed save after a successful commit:
        // callers would otherwise continue using the previous credentials.
        if (fresh && result.is_err()) || (retire && result.is_ok()) {
            let _ = vault::delete(id);
        }
        result
    }
}

pub(crate) fn startup<T: Default>(
    feature: &str,
    result: Result<T>,
    warning: &mut Option<String>,
) -> (T, bool) {
    match result {
        Ok(config) => (config, true),
        Err(error) => {
            let warning = warning.get_or_insert_with(String::new);
            if !warning.is_empty() {
                warning.push('\n');
            }
            let reason = error.to_string();
            let reason = match reason.as_str() {
                UNAVAILABLE | CORRUPT | WRITE_FAILED => reason.as_str(),
                _ => BLOCKED,
            };
            warning.push_str(&format!("{feature} 已停用，原设置已保留。{reason}"));
            (T::default(), false)
        }
    }
}

/// Never remove the wrapping key before SQLite successfully resets. If the
/// vault itself is locked, no credential data survives in the reset profile.
pub(crate) fn reset(repo: &SettingsRepository) -> Result<Option<String>> {
    let id = Store::read(repo).and_then(|store| store.map(|store| store.id()).transpose());
    repo.clear_user_settings()
        .map_err(|_| anyhow!("无法重置应用设置，请检查数据目录的写入权限"))?;
    let forgotten = match id {
        Ok(Some(id)) => vault::delete(id).is_ok(),
        Ok(None) => true,
        Err(_) => false,
    };
    Ok((!forgotten).then(|| "设置已重置，但未能删除系统凭据库中的旧密钥。请在系统凭据管理器中移除对应的 ElegantClipboard 条目".to_string()))
}

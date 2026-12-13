use super::{CORRUPT, Key, UNAVAILABLE};
use anyhow::{Result, anyhow};
use keyring::{Entry, Error};
use uuid::Uuid;
use zeroize::Zeroizing;

fn entry(id: Uuid) -> Result<Entry> {
    Entry::new("ElegantClipboard", &id.to_string()).map_err(|_| anyhow!(UNAVAILABLE))
}

// Never attach raw backend errors: they can contain secret bytes or platform
// account information. Missing keys must not be silently regenerated.
pub(super) fn get(id: Uuid) -> Result<Key> {
    entry(id)?
        .get_secret()
        .map(Zeroizing::new)
        .map_err(|error| {
            if matches!(error, Error::NoEntry) {
                anyhow!(CORRUPT)
            } else {
                anyhow!(UNAVAILABLE)
            }
        })
}

pub(super) fn set(id: Uuid, key: &[u8]) -> Result<()> {
    entry(id)?.set_secret(key).map_err(|_| anyhow!(UNAVAILABLE))
}

pub(super) fn delete(id: Uuid) -> Result<()> {
    match entry(id)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(_) => Err(anyhow!(UNAVAILABLE)),
    }
}

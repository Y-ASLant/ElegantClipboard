//! Service tests load on the startup thread and save on the history worker.
//! Keep keys shared but failure injection local to the current test thread.
use super::{CORRUPT, Key, UNAVAILABLE};
use anyhow::{Result, anyhow, ensure};
use std::{
    cell::Cell,
    collections::HashMap,
    sync::{LazyLock, Mutex},
};
use uuid::Uuid;
use zeroize::Zeroizing;

static KEYS: LazyLock<Mutex<HashMap<Uuid, Key>>> = LazyLock::new(Mutex::default);
thread_local! {
    pub(super) static LOCKED: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn get(id: Uuid) -> Result<Key> {
    ensure!(!LOCKED.get(), UNAVAILABLE);
    KEYS.lock()
        .unwrap()
        .get(&id)
        .cloned()
        .ok_or_else(|| anyhow!(CORRUPT))
}

pub(super) fn set(id: Uuid, key: &[u8]) -> Result<()> {
    ensure!(!LOCKED.get(), UNAVAILABLE);
    KEYS.lock()
        .unwrap()
        .insert(id, Zeroizing::new(key.to_vec()));
    Ok(())
}

pub(super) fn delete(id: Uuid) -> Result<()> {
    ensure!(!LOCKED.get(), UNAVAILABLE);
    KEYS.lock().unwrap().remove(&id);
    Ok(())
}

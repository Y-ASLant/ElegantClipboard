//! WebDAV metadata inside authenticated transport, also used for explicit legacy imports.

use crate::database::{ClipboardItem, ContentType};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod archive;

#[cfg(test)]
mod tests;

pub const MAX_SYNC_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncSelection {
    pub text: bool,
    pub images: bool,
    pub files: bool,
    pub settings: bool,
    pub max_image_kib: u64,
    pub max_file_kib: u64,
}

impl Default for SyncSelection {
    fn default() -> Self {
        Self {
            text: true,
            images: true,
            files: true,
            settings: false,
            max_image_kib: 5120,
            max_file_kib: 5120,
        }
    }
}

impl SyncSelection {
    pub(crate) fn includes_history(&self) -> bool {
        self.text || self.images || self.files
    }

    pub fn allows_kind(&self, kind: ContentType) -> bool {
        match kind {
            ContentType::Image => self.images,
            ContentType::Files => self.files,
            ContentType::Text | ContentType::Html | ContentType::Rtf | ContentType::Url => {
                self.text
            }
        }
    }
}

pub fn limit_bytes(kib: u64) -> u64 {
    if kib == 0 {
        u64::MAX
    } else {
        kib.saturating_mul(1024)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MediaEntry {
    pub hash: String,
    pub ext: String,
    pub media_type: String,
    pub local_path: String,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Default)]
pub struct SyncArchive {
    pub items: Vec<ClipboardItem>,
    pub media_map: Vec<MediaEntry>,
    pub settings: BTreeMap<String, String>,
    /// Wire item ID to custom group name. The default group is not listed.
    pub item_groups: BTreeMap<i64, String>,
    /// Custom groups with no local records, in display order before content filtering.
    pub empty_groups: Vec<String>,
}

impl SyncArchive {
    /// Apply the download selection before looking up media. The platform checks
    /// size against actual media bytes and resolves the remaining path references.
    pub fn apply_selection(&mut self, selection: &SyncSelection) {
        if !selection.includes_history() {
            self.empty_groups.clear();
        }
        if !selection.settings {
            self.settings.clear();
        }
        self.items.retain(|item| {
            let keep = item.kind().is_some_and(|kind| selection.allows_kind(kind));
            if !keep {
                self.item_groups.remove(&item.id);
            }
            keep
        });
    }
}

#[derive(Debug, Default)]
pub struct SyncImportReport {
    pub items: usize,
    pub empty_groups_added: usize,
    pub settings_changed: bool,
}

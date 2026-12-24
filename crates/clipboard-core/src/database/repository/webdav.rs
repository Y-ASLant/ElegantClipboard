use super::{ClipboardItem, ClipboardRepository, query::fill_formats};
use crate::{
    ContentCategory, History,
    captured_formats::validate_captured_formats,
    parse_file_paths_for_display,
    preferences::{WEBDAV_KEYS, valid_webdav_value},
    webdav::{SyncArchive, SyncImportReport, SyncSelection},
};
use anyhow::{Context, Result};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

impl SyncArchive {
    /// Read a consistent snapshot without sharing the history worker's connection.
    pub fn snapshot(database: &Path, selection: &SyncSelection) -> Result<Self> {
        let mut connection =
            Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let tx = connection.transaction()?;
        let mut archive = SyncArchive::default();
        if selection.includes_history() {
            // A group containing only excluded records is not an empty group.
            archive.empty_groups = tx
                .prepare(
                    "SELECT g.name FROM groups g
                     WHERE NOT EXISTS (SELECT 1 FROM clipboard_items i WHERE i.group_id = g.id)
                     ORDER BY g.sort_order, g.created_at, g.id",
                )?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let mut select = tx.prepare(
                "SELECT i.*, g.name AS sync_group_name
                 FROM clipboard_items i LEFT JOIN groups g ON i.group_id = g.id
                 WHERE (?1 AND i.content_type IN ('text', 'url', 'html', 'rtf'))
                    OR (?2 AND i.content_type = 'image')
                    OR (?3 AND i.content_type = 'files')
                 ORDER BY i.sort_order DESC, i.created_at DESC, i.id DESC",
            )?;
            let mut rows =
                select.query(params![selection.text, selection.images, selection.files])?;
            while let Some(row) = rows.next()? {
                let mut item = ClipboardRepository::row_to_item(row)?;
                if let Some(name) = row.get::<_, Option<String>>("sync_group_name")? {
                    archive.item_groups.insert(item.id, name);
                }
                item.group_id = None;
                archive.items.push(item);
            }
            fill_formats(&tx, &mut archive.items)?;
        }
        if selection.settings {
            let mut select = tx.prepare("SELECT value FROM settings WHERE key = ?1")?;
            for &key in WEBDAV_KEYS {
                if let Some(value) = select.query_row([key], |row| row.get(0)).optional()? {
                    archive.settings.insert(key.to_owned(), value);
                }
            }
        }
        tx.commit()?;
        Ok(archive)
    }
}

impl History {
    /// Merge a download after the caller has resolved its media to verified local paths.
    /// Remote item and group IDs must never be used as local database identifiers.
    pub fn merge_webdav(&self, mut archive: SyncArchive) -> Result<SyncImportReport> {
        archive
            .items
            .retain(|item| item.kind().is_some() && !item.content_hash.is_empty());
        let connection = self.db.write_connection();
        let mut connection = connection.lock();
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let empty_groups_added = merge_empty_groups(&tx, &archive.empty_groups)?;
        let items = merge_items(&tx, &mut archive.items, &archive.item_groups)?;
        let settings_changed = merge_settings(&tx, &archive.settings)?;
        tx.commit()?;
        Ok(SyncImportReport {
            items,
            empty_groups_added,
            settings_changed,
        })
    }
}

fn merge_empty_groups(tx: &Transaction<'_>, names: &[String]) -> Result<usize> {
    if names.is_empty() {
        return Ok(0);
    }
    let mut order: i64 = tx.query_row(
        "SELECT COALESCE(MAX(sort_order), -1) FROM groups",
        [],
        |row| row.get(0),
    )?;
    let mut insert = tx.prepare(
        "INSERT INTO groups (name, sort_order)
         SELECT ?1, ?2 WHERE NOT EXISTS (SELECT 1 FROM groups WHERE name = ?1)",
    )?;
    let mut added = 0;
    for name in names {
        let name = History::checked_group_name(name)?;
        let next = order
            .checked_add(1)
            .context("WebDAV 同步分组排序值超过允许范围")?;
        if insert.execute(params![name, next])? != 0 {
            order = next;
            added += 1;
        }
    }
    Ok(added)
}

fn merge_settings(tx: &Transaction<'_>, settings: &BTreeMap<String, String>) -> Result<bool> {
    if settings.is_empty() {
        return Ok(false);
    }
    let mut changed = false;
    let mut upsert = tx.prepare(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = datetime('now', 'localtime')
         WHERE value IS NOT excluded.value",
    )?;
    for &key in WEBDAV_KEYS {
        if let Some(value) = settings.get(key)
            && valid_webdav_value(key, value)
        {
            changed |= upsert.execute(params![key, value])? != 0;
        }
    }
    Ok(changed)
}

fn merge_items(
    tx: &Transaction<'_>,
    items: &mut [ClipboardItem],
    item_groups: &BTreeMap<i64, String>,
) -> Result<usize> {
    if items.is_empty() {
        return Ok(0);
    }
    let max_order: i64 = tx.query_row(
        "SELECT COALESCE(MAX(sort_order), 0) FROM clipboard_items",
        [],
        |row| row.get(0),
    )?;
    // Position new rows before the existing local order without moving the latter.
    // Walk newest first so duplicate archived captures favor the latest copy.
    let mut sort_order = max_order
        .max(0)
        .checked_add(i64::try_from(items.len())?)
        .context("WebDAV 同步记录排序值超过允许范围")?;
    assign_favorite_order(tx, items)?;
    items.sort_unstable_by(|a, b| {
        (b.sort_order, &b.created_at, b.id).cmp(&(a.sort_order, &a.created_at, a.id))
    });

    let mut local_groups = HashMap::new();
    let mut exists_default = tx.prepare(
        "SELECT EXISTS(SELECT 1 FROM clipboard_items
                      WHERE group_id IS NULL AND content_hash = ?1)
             OR EXISTS(SELECT 1 FROM content_hash_aliases AS a JOIN clipboard_items AS i
                       ON i.content_hash = a.canonical_hash
                       WHERE i.group_id IS NULL AND a.alias_hash = ?1 AND i.text_content = ?2)",
    )?;
    let mut exists_in_group = tx.prepare(
        "SELECT 1 FROM clipboard_items WHERE group_id = ?1 AND content_hash = ?2 LIMIT 1",
    )?;
    let mut insert = tx.prepare(
        "INSERT INTO clipboard_items
         (content_type, categories, text_content, html_content, rtf_content, image_path,
          file_paths, file_payload, content_hash, semantic_hash, preview, byte_size,
          image_width, image_height, is_pinned, is_favorite, is_favorite_pinned, favorite_order,
          sort_order, created_at, updated_at, access_count, last_accessed_at, char_count,
          source_app_name, source_app_icon, note, group_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                 ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28)
         RETURNING id",
    )?;
    let mut insert_format = tx.prepare(
        "INSERT INTO captured_formats (item_id, format_name) VALUES (?1, ?2)
         ON CONFLICT(item_id, format_name) DO NOTHING",
    )?;
    let mut inserted = 0;
    for item in items {
        let group = if let Some(name) = item_groups.get(&item.id) {
            let name = History::checked_group_name(name)?;
            Some(match local_groups.get(name) {
                Some(&id) => id,
                None => {
                    let id = resolve_group(tx, name)?;
                    local_groups.insert(name, id);
                    id
                }
            })
        } else {
            None
        };
        let exists = match group {
            Some(group) => exists_in_group.exists(params![group, item.content_hash])?,
            None => exists_default
                .query_row(params![item.content_hash, item.text_content], |row| {
                    row.get(0)
                })?,
        };
        if exists {
            continue;
        }
        validate_captured_formats(&item.formats)?;
        let paths = parse_file_paths_for_display(item.file_paths.as_deref());
        let categories =
            ContentCategory::membership(item.kind(), item.text_content.as_deref(), &paths);
        let id: i64 = insert.query_row(
            params![
                item.content_type,
                categories,
                item.text_content,
                item.html_content,
                item.rtf_content,
                item.image_path,
                item.file_paths,
                item.file_payload,
                item.content_hash,
                item.semantic_hash,
                item.preview,
                item.byte_size,
                item.image_width,
                item.image_height,
                item.is_pinned,
                item.is_favorite,
                item.is_favorite && item.is_favorite_pinned,
                item.favorite_order,
                sort_order,
                item.created_at,
                item.updated_at,
                item.access_count,
                item.last_accessed_at,
                item.char_count,
                item.source_app_name,
                item.source_app_icon,
                item.note,
                group,
            ],
            |row| row.get(0),
        )?;
        for name in &item.formats {
            insert_format.execute(params![id, name])?;
        }
        inserted += 1;
        sort_order -= 1;
    }
    Ok(inserted)
}

fn assign_favorite_order(tx: &Transaction<'_>, items: &mut [ClipboardItem]) -> Result<()> {
    if !items.iter().any(|item| item.is_favorite) {
        return Ok(());
    }
    let max_order: i64 = tx.query_row(
        "SELECT COALESCE(MAX(favorite_order), 0) FROM clipboard_items WHERE is_favorite = 1",
        [],
        |row| row.get(0),
    )?;
    items.sort_unstable_by(|a, b| {
        (a.favorite_order, a.sort_order, a.id).cmp(&(b.favorite_order, b.sort_order, b.id))
    });
    let mut order = max_order.max(0);
    for item in items {
        item.favorite_order = if item.is_favorite {
            order = order
                .checked_add(1)
                .context("WebDAV 同步收藏排序值超过允许范围")?;
            order
        } else {
            0
        };
    }
    Ok(())
}

fn resolve_group(tx: &Transaction<'_>, name: &str) -> Result<i64> {
    if let Some(id) = tx
        .query_row("SELECT id FROM groups WHERE name = ?1", [name], |row| {
            row.get(0)
        })
        .optional()?
    {
        return Ok(id);
    }
    Ok(tx.query_row(
        "INSERT INTO groups (name, sort_order)
         VALUES (?1, (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM groups)) RETURNING id",
        [name],
        |row| row.get(0),
    )?)
}

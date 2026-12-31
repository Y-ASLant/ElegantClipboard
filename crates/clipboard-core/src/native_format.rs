use crate::{History, blob_store::BlobStore};
use anyhow::{Context, Result, bail};
use rusqlite::{OptionalExtension, params};
use std::collections::{HashMap, HashSet, hash_map::Entry};
use std::path::{Path, PathBuf};

/// 单条额外原生格式的字节上限。
pub const MAX_NATIVE_FORMAT_BYTES: usize = 8 * 1024 * 1024;
/// 单次采集额外格式的总字节上限。
pub const MAX_NATIVE_FORMAT_TOTAL_BYTES: usize = 32 * 1024 * 1024;
/// 超过该大小的格式数据转外部 blob 文件。
pub const NATIVE_INLINE_MAX_BYTES: usize = 64 * 1024;

const MAX_FORMAT_NAME_CHARS: usize = 256;

/// 采集到的一条额外原生剪贴板格式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeFormatCapture {
    pub name: String,
    pub data: Vec<u8>,
}

/// 额外格式未入库的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeFormatSkip {
    pub name: String,
    pub reason: &'static str,
}

pub fn valid_format_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_FORMAT_NAME_CHARS
        && !name.chars().any(char::is_control)
}

fn log_save_failure(item_id: i64, format_count: usize, bytes: usize, error: &anyhow::Error) {
    // tempfile 可能把完整路径附在 I/O 错误上。只记录操作、系统原因和批次大小。
    if let Some(io) = error
        .chain()
        .filter_map(|cause| cause.downcast_ref::<std::io::Error>())
        .last()
    {
        let code = io.raw_os_error();
        let reason = code
            .map(std::io::Error::from_raw_os_error)
            .unwrap_or_else(|| io.kind().into());
        tracing::error!(item_id, format_count, bytes, operation = %error, kind = ?io.kind(),
            os_error = code, cause = %reason, "Failed to save native clipboard formats");
    } else {
        tracing::error!(item_id, format_count, bytes, cause = %error, "Failed to save native clipboard formats");
    }
}

/// The 1.x table carries extra payloads, not the complete observed format list.
/// All writes, including large blobs, stay inside the private import directory.
pub(crate) fn import_legacy_formats(tx: &rusqlite::Transaction<'_>, stage: &Path) -> Result<()> {
    let store = BlobStore::new(stage.join("blobs"));
    let mut select = tx.prepare(
        "SELECT clip_id, format_name,
                CASE WHEN length(raw_data) BETWEEN 1 AND ?1 THEN raw_data END
         FROM clipboard_formats ORDER BY clip_id",
    )?;
    let mut rows = select.query([MAX_NATIVE_FORMAT_BYTES as i64])?;
    let mut insert = tx.prepare(
        "INSERT INTO native_formats (item_id, format_name, data, blob_hash, byte_size)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    let mut previous = None;
    let mut total = 0;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let name = row.get_ref(1)?.as_str()?;
        let data = row
            .get_ref(2)?
            .as_blob()
            .context("旧版原生格式数据为空、类型无效或超出大小限制")?;
        if previous != Some(id) {
            previous = Some(id);
            total = 0;
        }
        total += data.len();
        if !valid_format_name(name) || total > MAX_NATIVE_FORMAT_TOTAL_BYTES {
            bail!("历史记录 {id} 的旧版原生格式名称无效或总大小超限");
        }
        let (inline, hash) = if data.len() > NATIVE_INLINE_MAX_BYTES {
            let hash = BlobStore::hash(data);
            store.commit(&hash, store.write_pending(data)?)?;
            (None, Some(hash))
        } else {
            (Some(data), None)
        };
        insert.execute(params![id, name, inline, hash, data.len() as i64])?;
    }
    Ok(())
}

fn insert_rows_in_transaction(
    tx: &rusqlite::Transaction<'_>,
    item_id: i64,
    rows: &[(NativeFormatCapture, Option<String>)],
) -> Result<()> {
    let mut insert = tx.prepare(
        "INSERT OR REPLACE INTO native_formats (item_id, format_name, data, blob_hash, byte_size)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (format, hash) in rows {
        let inline = hash.is_none().then_some(format.data.as_slice());
        insert.execute(params![
            item_id,
            format.name,
            inline,
            hash,
            format.data.len() as i64
        ])?;
    }
    Ok(())
}

/// 事务内按 item_ids 收集并删除额外格式行，返回释放的 blob 哈希。
pub(crate) fn detach_rows_in_transaction(
    tx: &rusqlite::Transaction<'_>,
    item_ids: &[i64],
) -> Result<Vec<String>> {
    let mut hashes = Vec::new();
    if item_ids.is_empty() {
        return Ok(hashes);
    }
    let mut select = tx.prepare(
        "SELECT DISTINCT blob_hash FROM native_formats
         WHERE item_id = ?1 AND blob_hash IS NOT NULL",
    )?;
    let mut delete = tx.prepare("DELETE FROM native_formats WHERE item_id = ?1")?;
    for id in item_ids {
        let rows = select.query_map([id], |row| row.get::<_, String>(0))?;
        hashes.extend(rows.flatten());
        delete.execute([id])?;
    }
    Ok(hashes)
}

/// 事务内删除指定条目（按 id 列表）对应的别名行。
pub(crate) fn delete_aliases_in_transaction(
    tx: &rusqlite::Transaction<'_>,
    content_hashes: &[String],
) -> Result<()> {
    let mut statement = tx.prepare("DELETE FROM content_hash_aliases WHERE canonical_hash = ?1")?;
    for hash in content_hashes {
        statement.execute([hash])?;
    }
    Ok(())
}

/// 清理指向已不存在条目的别名行（保留策略执行后兜底）。
pub(crate) fn purge_stale_aliases(tx: &rusqlite::Transaction<'_>) -> Result<usize> {
    let removed = tx.execute(
        "DELETE FROM content_hash_aliases
         WHERE canonical_hash NOT IN (SELECT content_hash FROM clipboard_items)",
        [],
    )?;
    Ok(removed)
}

impl History {
    /// 把采集到的额外格式挂到条目上；同名格式替换旧数据。
    /// 返回逐条跳过原因；条目不存在时整体报错。
    pub fn attach_native_formats(
        &self,
        item_id: i64,
        formats: Vec<NativeFormatCapture>,
    ) -> Result<Vec<NativeFormatSkip>> {
        let mut skips = Vec::new();
        let mut accepted = Vec::new();
        let mut total = 0usize;
        for capture in formats {
            if !valid_format_name(&capture.name) {
                skips.push(NativeFormatSkip {
                    name: capture.name,
                    reason: "invalid-name",
                });
                continue;
            }
            if capture.data.is_empty() {
                skips.push(NativeFormatSkip {
                    name: capture.name,
                    reason: "empty",
                });
                continue;
            }
            if capture.data.len() > MAX_NATIVE_FORMAT_BYTES
                || total + capture.data.len() > MAX_NATIVE_FORMAT_TOTAL_BYTES
            {
                skips.push(NativeFormatSkip {
                    name: capture.name,
                    reason: "oversize",
                });
                continue;
            }
            total += capture.data.len();
            accepted.push(capture);
        }
        if accepted.is_empty() {
            return Ok(skips);
        }
        let format_count = accepted.len();
        self.save_native_formats(item_id, accepted)
            .inspect_err(|error| {
                log_save_failure(item_id, format_count, total, error);
            })?;
        Ok(skips)
    }

    fn save_native_formats(&self, item_id: i64, formats: Vec<NativeFormatCapture>) -> Result<()> {
        let store = BlobStore::new(self.blob_root()?);
        let mut pending = HashMap::new();
        let mut rows = Vec::with_capacity(formats.len());
        // 不同格式名可能携带完全相同的数据。每个哈希只压缩和暂存一次，保留所有格式行。
        for format in formats {
            let hash = if format.data.len() > NATIVE_INLINE_MAX_BYTES {
                let hash = BlobStore::hash(&format.data);
                if let Entry::Vacant(entry) = pending.entry(hash.clone()) {
                    entry.insert(store.write_pending(&format.data)?);
                }
                Some(hash)
            } else {
                None
            };
            rows.push((format, hash));
        }
        let connection = self.db.write_connection();
        let mut connection = connection.lock();
        let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT id FROM clipboard_items WHERE id = ?1",
                [item_id],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            bail!("记录已不存在，无法保存原生格式");
        }
        // REPLACE 前收集将被覆盖的 blob，提交后再 GC，避免同名大格式替换泄漏文件。
        let mut superseded = Vec::new();
        {
            let mut select = tx.prepare(
                "SELECT blob_hash FROM native_formats
                 WHERE item_id = ?1 AND format_name = ?2 AND blob_hash IS NOT NULL",
            )?;
            for (format, _) in &rows {
                if let Some(hash) = select
                    .query_row(params![item_id, format.name], |row| row.get::<_, String>(0))
                    .optional()?
                {
                    superseded.push(hash);
                }
            }
        }
        insert_rows_in_transaction(&tx, item_id, &rows)?;
        // 先发布文件。任一发布失败时回滚格式行，保留已保存的主内容和旧格式。
        for (hash, path) in pending {
            store.commit(&hash, path)?;
        }
        tx.commit()?;
        drop(connection);
        let _ = self.cleanup_blobs(superseded);
        Ok(())
    }

    /// 写回路径读取全部额外格式；blob 文件缺失的条目降级跳过而不失败。
    pub fn native_formats_for_copy(&self, item_id: i64) -> Result<Vec<(String, Vec<u8>)>> {
        let connection = self.db.read_connection();
        let connection = connection.lock();
        let mut statement = connection.prepare(
            "SELECT format_name, data, blob_hash FROM native_formats
             WHERE item_id = ?1 ORDER BY format_name",
        )?;
        let rows = statement.query_map([item_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<Vec<u8>>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        let store = BlobStore::new(self.blob_root()?);
        let mut formats = Vec::new();
        for row in rows {
            let (name, inline, blob_hash) = row?;
            if let Some(data) = inline {
                formats.push((name, data));
            } else if let Some(hash) = blob_hash
                && let Ok(data) = store.read(&hash)
            {
                formats.push((name, data));
            }
        }
        Ok(formats)
    }

    /// 数据目录下的 blob 存储根目录（数据库文件父目录 + blobs）。
    pub fn blob_root(&self) -> Result<PathBuf> {
        Ok(self
            .db
            .path()
            .parent()
            .context("数据库路径缺少父目录")?
            .join("blobs"))
    }

    /// 全库仍在引用的 blob 哈希集合（GC 的 used 集）。
    pub(crate) fn referenced_blob_hashes(&self) -> Result<HashSet<String>> {
        referenced_blob_hashes(&self.db.read_connection().lock())
    }
}

pub(crate) fn referenced_blob_hashes(connection: &rusqlite::Connection) -> Result<HashSet<String>> {
    let mut statement = connection
        .prepare("SELECT DISTINCT blob_hash FROM native_formats WHERE blob_hash IS NOT NULL")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// clearable 条件与参数：未置顶未收藏，可按分组过滤。清空原生格式与主表必须共用。
pub(crate) fn clearable_condition(group_id: Option<i64>) -> (String, Option<i64>) {
    let (group_cond, group_param) = match group_id {
        Some(id) => ("group_id = ?1", Some(id)),
        None => ("group_id IS NULL", None),
    };
    (
        format!("is_pinned = 0 AND is_favorite = 0 AND {group_cond}"),
        group_param,
    )
}

/// 事务内按 clearable 条件收集删除 blob 与别名。
pub(crate) fn clear_native_in_transaction(
    tx: &rusqlite::Transaction<'_>,
    group_id: Option<i64>,
) -> Result<(Vec<String>, Vec<String>)> {
    let (condition, group_param) = clearable_condition(group_id);
    let blob_sql = format!(
        "SELECT DISTINCT nf.blob_hash FROM native_formats nf
         JOIN clipboard_items ci ON ci.id = nf.item_id
         WHERE nf.blob_hash IS NOT NULL AND {condition}"
    );
    let hash_sql = format!("SELECT DISTINCT content_hash FROM clipboard_items WHERE {condition}");
    let params_ref = rusqlite::params_from_iter(group_param.iter());
    let mut blobs = Vec::new();
    {
        let mut statement = tx.prepare(&blob_sql)?;
        let mut rows = statement.query(params_ref.clone())?;
        while let Some(row) = rows.next()? {
            blobs.push(row.get::<_, String>(0)?);
        }
    }
    let mut hashes = Vec::new();
    {
        let mut statement = tx.prepare(&hash_sql)?;
        let mut rows = statement.query(params_ref.clone())?;
        while let Some(row) = rows.next()? {
            hashes.push(row.get::<_, String>(0)?);
        }
    }
    let delete_sql = format!(
        "DELETE FROM native_formats WHERE item_id IN \
         (SELECT id FROM clipboard_items WHERE {condition})"
    );
    tx.execute(&delete_sql, params_ref)?;
    delete_aliases_in_transaction(tx, &hashes)?;
    Ok((blobs, hashes))
}

/// 事务内删除 clearable 主记录；条件必须与 [`clear_native_in_transaction`] 一致。
pub(crate) fn clear_clearable_items_in_transaction(
    tx: &rusqlite::Transaction<'_>,
    group_id: Option<i64>,
) -> Result<i64> {
    let (condition, group_param) = clearable_condition(group_id);
    let delete_sql = format!("DELETE FROM clipboard_items WHERE {condition}");
    Ok(tx.execute(&delete_sql, rusqlite::params_from_iter(group_param.iter()))? as i64)
}

/// 保留策略路径：事务内按 id 列表收集并删除额外格式行与别名。
/// 有实际删除时才跑一次别名兜底清理（采集热路径绝大多数轮次无删除）。
pub(crate) fn clear_native_by_ids(
    tx: &rusqlite::Transaction<'_>,
    ids: &[i64],
    content_hashes: &[String],
) -> Result<Vec<String>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let blobs = detach_rows_in_transaction(tx, ids)?;
    delete_aliases_in_transaction(tx, content_hashes)?;
    purge_stale_aliases(tx)?;
    Ok(blobs)
}

#[cfg(test)]
mod tests;

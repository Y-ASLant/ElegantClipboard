use super::Database;
use rusqlite::{Connection, OpenFlags, Transaction};
use std::{collections::HashSet, path::Path};
use tracing::info;

const V1_2_10_COLUMNS: &[&str] = &[
    "id",
    "content_type",
    "text_content",
    "html_content",
    "rtf_content",
    "image_path",
    "file_paths",
    "file_payload",
    "content_hash",
    "semantic_hash",
    "preview",
    "byte_size",
    "image_width",
    "image_height",
    "is_pinned",
    "is_favorite",
    "favorite_order",
    "sort_order",
    "created_at",
    "updated_at",
    "access_count",
    "last_accessed_at",
    "char_count",
    "source_app_name",
    "source_app_icon",
    "group_id",
];

fn current_columns(columns: &HashSet<String>) -> bool {
    ["note", "is_favorite_pinned", "categories"]
        .iter()
        .all(|name| columns.contains(*name))
}

// Compare the named 1.2.10 fields, not their positions or the total column
// count. Import and read-only maintenance must agree on upgraded 1.x profiles.
fn legacy_columns(columns: &HashSet<String>) -> bool {
    !current_columns(columns) && V1_2_10_COLUMNS.iter().all(|name| columns.contains(*name))
}

#[derive(PartialEq, Eq)]
enum LegacyTables {
    Standard,
    Extended { has_formats: bool },
    Incompatible,
}

impl Database {
    /// 1.2.10 exports a SQLite snapshot, not a freshly created schema. An
    /// upgraded installation can have extra fields, constraints and indexes.
    /// Normalize only the private import copy, never a live or cleanup candidate DB.
    pub(crate) fn prepare_legacy_import(conn: &mut Connection, stage: &Path) -> anyhow::Result<()> {
        let columns = clipboard_item_columns(conn)?;
        if !legacy_columns(&columns) {
            // The normal open path handles current schemas and reports missing columns.
            return Ok(());
        }
        let has_formats = match legacy_tables(conn)? {
            LegacyTables::Standard if columns.len() == V1_2_10_COLUMNS.len() => return Ok(()),
            LegacyTables::Standard => false,
            LegacyTables::Extended { has_formats } => has_formats,
            LegacyTables::Incompatible => {
                anyhow::bail!("旧版备份含不兼容的表或缺少必要字段");
            }
        };
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;")?;
        let tx = conn.transaction()?;
        // Use only known column names. Copying the old DDL would leave obsolete
        // NOT NULL constraints on future captures. Recompute categories and FTS.
        tx.execute_batch(
            "DROP TABLE IF EXISTS item_tags;
             DROP TABLE IF EXISTS item_groups;
             DROP TABLE IF EXISTS tags;
             ALTER TABLE clipboard_items RENAME TO import_history;
             ALTER TABLE groups RENAME TO import_groups;
             DROP TABLE settings;",
        )?;
        tx.execute_batch(super::SCHEMA_SQL)?;
        // Database::new installs missing indexes/triggers and builds FTS once after import.
        tx.execute_batch(
            "DROP TRIGGER clipboard_fts_ai;
             INSERT INTO groups (id, name, color, sort_order, created_at)
             SELECT id, name, color, sort_order, created_at FROM import_groups;",
        )?;
        let note = if columns.contains("note") {
            "note"
        } else {
            "NULL"
        };
        let pinned = if columns.contains("is_favorite_pinned") {
            "COALESCE(is_favorite_pinned, 0)"
        } else {
            "CASE WHEN is_favorite = 1 AND is_pinned != 0 THEN 1 ELSE 0 END"
        };
        let fields = V1_2_10_COLUMNS.join(", ");
        let mut values = String::with_capacity(fields.len() + 40);
        for &field in V1_2_10_COLUMNS {
            if !values.is_empty() {
                values.push_str(", ");
            }
            values.push_str(match field {
                "semantic_hash" => "COALESCE(NULLIF(semantic_hash, ''), content_hash)",
                _ => field,
            });
        }
        tx.execute_batch(&format!(
            "INSERT INTO clipboard_items ({fields}, note, is_favorite_pinned)
             SELECT {values}, {note}, {pinned} FROM import_history;"
        ))?;
        // RENAME retargeted the old ON DELETE CASCADE to import_history.
        // Transfer the payloads before dropping their original parent.
        if has_formats {
            crate::native_format::import_legacy_formats(&tx, stage)?;
            tx.execute_batch("DROP TABLE clipboard_formats;")?;
        }
        tx.execute_batch(
            "DROP TABLE import_history;
             DROP TABLE import_groups;
             DROP TABLE IF EXISTS categories;",
        )?;
        crate::legacy_migration::mark_cleanup_ui_needed(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Inspect without creating a database or running any migrations.
    pub fn is_legacy_database(path: &Path) -> Result<bool, rusqlite::Error> {
        let mut conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        // Inspect one snapshot, including any uncheckpointed schema changes in the WAL.
        let tx = conn.transaction()?;
        let columns = clipboard_item_columns(&tx)?;
        Ok(legacy_columns(&columns) && legacy_tables(&tx)? != LegacyTables::Incompatible)
    }

    /// 在创建当前索引前升级已发布的旧库。只有 1.2.10 需要提示旧版清理。
    pub(super) fn run_migrations(conn: &Transaction<'_>) -> Result<bool, rusqlite::Error> {
        let columns = clipboard_item_columns(conn)?;
        if columns.is_empty() {
            let empty: bool = conn.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*')",
                [],
                |row| row.get(0),
            )?;
            return if empty {
                Ok(false)
            } else {
                Err(unsupported_database("缺少历史表"))
            };
        }
        let missing: Vec<&str> = V1_2_10_COLUMNS
            .iter()
            .copied()
            .filter(|name| !columns.contains(*name))
            .collect();
        if !missing.is_empty() {
            return Err(unsupported_database(&format!(
                "缺少列：{}",
                missing.join(", ")
            )));
        }
        if current_columns(&columns) {
            return Ok(false);
        }
        let from_1x = columns.len() == V1_2_10_COLUMNS.len()
            && legacy_tables(conn)? == LegacyTables::Standard;
        let note = columns.contains("note");
        let categories = columns.contains("categories");
        if !from_1x
            && (columns.len()
                != V1_2_10_COLUMNS.len() + usize::from(note) + usize::from(categories)
                || !released_gpui_tables(conn, note, categories)?)
        {
            return Err(unsupported_database("不是已发布的 1.2.10 或 GPUI 表结构"));
        }

        info!("Migrating shared clipboard pins");
        // SCHEMA_SQL reinstalls the trigger in this transaction. Backfill metadata
        // before that so the migration does not change the items' edit times.
        conn.execute_batch("DROP TRIGGER IF EXISTS clipboard_items_update_timestamp;")?;
        if !note {
            conn.execute_batch("ALTER TABLE clipboard_items ADD COLUMN note TEXT;")?;
        }
        if !categories {
            conn.execute_batch(
                "ALTER TABLE clipboard_items ADD COLUMN categories INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        conn.execute_batch(
            "ALTER TABLE clipboard_items ADD COLUMN is_favorite_pinned INTEGER NOT NULL DEFAULT 0;
             UPDATE clipboard_items SET is_favorite_pinned = 1
             WHERE is_favorite = 1 AND is_pinned != 0;",
        )?;
        Self::backfill_categories(conn)?;
        Ok(from_1x)
    }
}

// beta.1–4 lack note, beta.5 added it, beta.12 added captured_formats,
// and beta.23–25 added categories and the original completed-based todos.
// Reject partial newer profiles (notably FTS / desk notes without the pin).
fn released_gpui_tables(conn: &Connection, note: bool, categories: bool) -> rusqlite::Result<bool> {
    let mut query = conn.prepare(
        "SELECT s.name, group_concat(c.name, ',' ORDER BY c.cid),
                coalesce(group_concat(c.name, ',' ORDER BY c.pk) FILTER (WHERE c.pk > 0), '')
         FROM sqlite_schema s JOIN pragma_table_info(s.name) c
         WHERE s.type = 'table' AND s.name NOT GLOB 'sqlite_*'
         GROUP BY s.name",
    )?;
    let mut rows = query.query([])?;
    let mut count = 0;
    let mut captured = false;
    while let Some(row) = rows.next()? {
        let table: String = row.get(0)?;
        let fields: String = row.get(1)?;
        let key: String = row.get(2)?;
        match (table.as_str(), fields.as_str(), key.as_str()) {
            ("clipboard_items", _, "id")
            | ("settings", "key,value,updated_at", "key")
            | ("groups", "id,name,color,sort_order,created_at", "id")
            | (
                "native_formats",
                "item_id,format_name,data,blob_hash,byte_size",
                "item_id,format_name",
            )
            | ("content_hash_aliases", "alias_hash,canonical_hash,created_at", "alias_hash") => {}
            ("captured_formats", "item_id,format_name", "item_id,format_name") if note => {
                captured = true;
            }
            ("todos", "id,text,completed,created_at,updated_at", "id") if categories => {}
            _ => return Ok(false),
        }
        count += 1;
    }
    if (categories && !captured) || count != 5 + usize::from(captured) + usize::from(categories) {
        return Ok(false);
    }
    // A partial newer database must not skip a required backfill. Format
    // payloads also depend on the original parent relation for deletion.
    conn.query_row(
        "SELECT NOT EXISTS (
             SELECT 1 FROM settings WHERE key = '_migration_clipboard_fts'
                OR (key = '_migration_categories' AND NOT ?1)
         ) AND NOT EXISTS (
             SELECT 1 FROM sqlite_schema s
             WHERE s.type = 'table' AND s.name IN ('native_formats', 'captured_formats')
               AND NOT EXISTS (
                   SELECT 1 FROM pragma_foreign_key_list(s.name)
                   WHERE [table] = 'clipboard_items' AND [from] = 'item_id'
                     AND [to] = 'id' AND on_delete = 'CASCADE'
               )
         )",
        [categories],
        |row| row.get(0),
    )
}

fn legacy_tables(conn: &Connection) -> rusqlite::Result<LegacyTables> {
    // A partial GPUI schema or a lookalike with unrelated settings is not ours to delete.
    let (standard, has_formats, compatible): (bool, bool, bool) = conn.query_row(
        "SELECT COUNT(*) = 3,
                COUNT(*) FILTER (WHERE name = 'clipboard_formats') = 1,
                COUNT(*) FILTER (WHERE name IN ('clipboard_items','settings','groups')) = 3
            AND COUNT(*) FILTER (WHERE name NOT IN
                ('clipboard_items','settings','groups','tags','item_tags','item_groups',
                 'categories','clipboard_formats')) = 0
            AND (SELECT COUNT(*) FROM pragma_table_info('settings')
                 WHERE name IN ('key','value','updated_at')) = 3
            AND (SELECT COUNT(*) FROM pragma_table_info('groups')
                 WHERE name IN ('id','name','color','sort_order','created_at')) = 5
         FROM sqlite_schema WHERE type = 'table' AND name NOT GLOB 'sqlite_*'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    Ok(
        if !compatible || (has_formats && !legacy_format_schema(conn)?) {
            LegacyTables::Incompatible
        } else if standard {
            LegacyTables::Standard
        } else {
            LegacyTables::Extended { has_formats }
        },
    )
}

// An installation cleanup can delete the entire profile. Do not accept a
// namesake table without the original payload columns and ownership relation.
fn legacy_format_schema(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT COUNT(*) = 6 AND COUNT(*) FILTER (WHERE
             name IN ('id','clip_id','format_name','byte_size','created_at')
             OR (name = 'raw_data' AND type = 'BLOB')) = 6
         AND EXISTS (
             SELECT 1 FROM pragma_foreign_key_list('clipboard_formats')
             WHERE [table] = 'clipboard_items' AND [from] = 'clip_id'
                 AND [to] = 'id' AND on_delete = 'CASCADE'
         ) FROM pragma_table_info('clipboard_formats')",
        [],
        |row| row.get(0),
    )
}

fn clipboard_item_columns(conn: &Connection) -> rusqlite::Result<HashSet<String>> {
    // 一次性读出列名，避免 pragma_table_info 绑定参数在部分 SQLite 上不稳定。
    let mut statement = conn.prepare("PRAGMA table_info(clipboard_items)")?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<HashSet<_>, _>>()?;
    Ok(columns)
}

fn unsupported_database(detail: &str) -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_ERROR),
        Some(format!("数据库结构不兼容，未升级（{detail}）")),
    )
}

#[cfg(test)]
mod tests {
    use crate::database::{Database, V1_2_10_SCHEMA};
    use rusqlite::Connection;

    fn columns(path: &std::path::Path) -> Vec<String> {
        let connection = Connection::open(path).unwrap();
        connection
            .prepare("SELECT name FROM pragma_table_info('clipboard_items') ORDER BY cid")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    fn has_table(path: &std::path::Path, name: &str) -> bool {
        Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [name],
                |row| row.get(0),
            )
            .unwrap()
    }

    #[test]
    fn latest_1x_gains_note_and_other_shapes_stay_unchanged() {
        let directory = tempfile::tempdir().unwrap();
        let latest = directory.path().join("latest.db");
        Connection::open(&latest)
            .unwrap()
            .execute_batch(V1_2_10_SCHEMA)
            .unwrap();
        Database::new(latest.clone()).unwrap();
        assert!(columns(&latest).contains(&"note".to_string()));
        assert!(has_table(&latest, "native_formats"));
        Database::new(latest.clone()).unwrap();

        let older = directory.path().join("older.db");
        Connection::open(&older)
            .unwrap()
            .execute_batch(
                "CREATE TABLE clipboard_items (id INTEGER PRIMARY KEY, content_type TEXT);",
            )
            .unwrap();
        assert!(Database::new(older.clone()).is_err());
        assert_eq!(
            columns(&older),
            vec!["id".to_string(), "content_type".to_string()]
        );
        assert!(!has_table(&older, "native_formats"));

        let hybrid = directory.path().join("hybrid.db");
        let connection = Connection::open(&hybrid).unwrap();
        connection.execute_batch(V1_2_10_SCHEMA).unwrap();
        connection
            .execute_batch("CREATE TABLE native_formats (item_id INTEGER, format_name TEXT);")
            .unwrap();
        drop(connection);
        assert!(Database::new(hybrid.clone()).is_err());
        assert!(!columns(&hybrid).contains(&"note".to_string()));
        assert!(!has_table(&hybrid, "captured_formats"));
    }

    #[test]
    fn published_gpui_upgrade_keeps_notes_pins_and_native_data() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        // macOS 的 /var 是符号链接；与旧库检查入口一样，先解析目录再用 NOFOLLOW 打开文件。
        let path = dir.path().canonicalize()?.join("beta8.db");
        let conn = Connection::open(&path)?;
        conn.execute_batch(crate::database::V2_BETA_8_SCHEMA)?;
        conn.execute_batch(
            "INSERT INTO clipboard_items
                (id, content_type, text_content, content_hash, semantic_hash, note,
                 is_pinned, is_favorite, favorite_order, updated_at) VALUES
                (1, 'text', 'first', 'a', 'aa', 'needle', 1, 1, 1, '2001-01-01 00:00:00'),
                (2, 'text', 'second', 'b', 'bb', NULL, 1, 0, 0, '2001-01-01 00:00:00');
             INSERT INTO native_formats VALUES (1, 'custom', x'CAFE', NULL, 2);
             INSERT INTO content_hash_aliases (alias_hash, canonical_hash) VALUES ('alias', 'a');",
        )?;
        assert!(!Database::is_legacy_database(&path)?);
        let history = crate::History::open(path.clone())?;
        let matches = history.list_filtered_in_group(
            "needle",
            10,
            true,
            None,
            crate::ContentCategory::Text,
        )?;
        assert_eq!(matches.len(), 1);
        assert!(matches[0].is_pinned && matches[0].is_favorite_pinned);
        let other = history.item(2)?;
        assert!(other.is_pinned && !other.is_favorite_pinned);
        let preserved: bool = conn.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM clipboard_items i JOIN native_formats n ON n.item_id = i.id
                JOIN content_hash_aliases a ON a.canonical_hash = i.content_hash
                WHERE i.updated_at = '2001-01-01 00:00:00' AND n.data = x'CAFE'
                  AND a.alias_hash = 'alias'
             )",
            [],
            |row| row.get(0),
        )?;
        assert!(preserved);
        history.toggle_pin(1, true)?;
        drop(history);
        let item = crate::History::open(path)?.item(1)?;
        assert!(item.is_pinned && !item.is_favorite_pinned);
        Ok(())
    }

    #[test]
    fn other_released_shared_pin_schemas_upgrade_without_losing_tasks() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        for beta in [1, 12, 25] {
            let path = dir.path().join(format!("beta{beta}.db"));
            let conn = Connection::open(&path)?;
            conn.execute_batch(crate::database::V2_BETA_8_SCHEMA)?;
            if beta == 1 {
                conn.execute_batch("ALTER TABLE clipboard_items DROP COLUMN note;")?;
            } else {
                conn.execute_batch(
                    "CREATE TABLE captured_formats (
                         item_id INTEGER NOT NULL REFERENCES clipboard_items(id) ON DELETE CASCADE,
                         format_name TEXT NOT NULL, PRIMARY KEY (item_id, format_name)
                     );",
                )?;
            }
            if beta == 25 {
                conn.execute_batch(
                    "ALTER TABLE clipboard_items ADD COLUMN categories INTEGER NOT NULL DEFAULT 0;
                     CREATE TABLE todos (
                         id INTEGER PRIMARY KEY AUTOINCREMENT, text TEXT NOT NULL,
                         completed INTEGER NOT NULL DEFAULT 0,
                         created_at TEXT DEFAULT (datetime('now', 'localtime')),
                         updated_at TEXT DEFAULT (datetime('now', 'localtime'))
                     );
                     INSERT INTO todos (text, completed) VALUES ('done', 1);",
                )?;
            }
            conn.execute_batch(
                "INSERT INTO clipboard_items
                    (content_type, text_content, content_hash, semantic_hash, is_pinned, is_favorite)
                 VALUES ('text', 'saved', 'a', 'aa', 1, 1);",
            )?;
            let history = crate::History::open(path)?;
            assert!(history.item(1)?.is_favorite_pinned);
            if beta == 25 {
                let status: i64 =
                    conn.query_row("SELECT status FROM todos WHERE text = 'done'", [], |row| {
                        row.get(0)
                    })?;
                assert_eq!(status, 2);
            }
        }
        Ok(())
    }

    #[test]
    fn partial_or_unknown_gpui_schemas_are_not_upgraded() -> anyhow::Result<()> {
        for damage in [
            "DROP TABLE content_hash_aliases;",
            "ALTER TABLE native_formats DROP COLUMN data;",
            "INSERT INTO settings (key, value) VALUES ('_migration_categories', '1');",
            "DROP TABLE native_formats;
             CREATE TABLE native_formats (
                 item_id INTEGER, format_name TEXT, data BLOB, blob_hash TEXT, byte_size INTEGER,
                 PRIMARY KEY (item_id, format_name)
             );",
            "ALTER TABLE clipboard_items ADD COLUMN categories INTEGER NOT NULL DEFAULT 0;",
            "CREATE TABLE unrelated (id INTEGER PRIMARY KEY);",
        ] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("incompatible.db");
            let conn = Connection::open(&path)?;
            conn.execute_batch(crate::database::V2_BETA_8_SCHEMA)?;
            conn.execute_batch(damage)?;
            assert!(Database::new(path.clone()).is_err(), "{damage}");
            assert!(!columns(&path).iter().any(|c| c == "is_favorite_pinned"));
            assert!(!has_table(&path, "clipboard_fts"));
        }
        Ok(())
    }

    #[test]
    fn shared_pin_upgrades_only_favorites_and_never_reseeds_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(V1_2_10_SCHEMA).unwrap();
        conn.execute_batch(
            "INSERT INTO clipboard_items (id, content_type, content_hash, semantic_hash,
                                          is_pinned, is_favorite, favorite_order) VALUES
                 (1, 'text', 'a', 'a', 1, 1, 2), (2, 'text', 'b', 'b', 0, 1, 1),
                 (3, 'text', 'c', 'c', 1, 0, 0), (4, 'text', 'd', 'd', 0, 0, 0);",
        )
        .unwrap();
        let pins = || {
            conn.prepare("SELECT is_pinned, is_favorite_pinned FROM clipboard_items ORDER BY id")
                .unwrap()
                .query_map([], |r| Ok((r.get::<_, bool>(0)?, r.get::<_, bool>(1)?)))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        Database::new(path.clone()).unwrap();
        assert_eq!(
            pins(),
            [(true, true), (false, false), (true, false), (false, false)]
        );
        for (index, position) in [
            ("idx_clipboard_favorite_default_list", 0),
            ("idx_clipboard_favorite_group_list", 1),
        ] {
            let column: String = conn
                .query_row(
                    "SELECT name FROM pragma_index_info(?1) WHERE seqno = ?2",
                    rusqlite::params![index, position],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(column, "is_favorite_pinned");
        }
        conn.execute(
            "UPDATE clipboard_items SET is_favorite_pinned = NOT is_favorite_pinned WHERE is_favorite = 1",
            [],
        )
        .unwrap();
        Database::new(path).unwrap();
        assert_eq!(
            pins(),
            [(true, false), (false, true), (true, false), (false, false)]
        );
    }

    #[test]
    fn interrupted_pin_backfill_does_not_commit_its_column() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("interrupted.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(V1_2_10_SCHEMA).unwrap();
        conn.execute_batch(
            "INSERT INTO clipboard_items (content_type, content_hash, semantic_hash, is_pinned, is_favorite)
             VALUES ('text', 'a', 'a', 1, 1);
             CREATE TRIGGER fail_backfill BEFORE UPDATE ON clipboard_items
             BEGIN SELECT RAISE(ABORT, 'interrupted'); END;",
        )
        .unwrap();
        assert!(Database::new(path.clone()).is_err());
        assert!(!columns(&path).iter().any(|c| c == "is_favorite_pinned"));
        conn.execute_batch("DROP TRIGGER fail_backfill").unwrap();
        Database::new(path).unwrap();
        let pin: bool = conn
            .query_row("SELECT is_favorite_pinned FROM clipboard_items", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(pin);
    }

    /// 1.2.10 升上来后仍可能留着 content_type CHECK；回填 URL 前要先去掉它。
    #[test]
    fn latest_1x_check_constraint_gets_url_and_semantic_backfill() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("latest_check.db");
        let legacy = V1_2_10_SCHEMA
            .replace(
                "content_type TEXT NOT NULL,",
                "content_type TEXT NOT NULL CHECK(content_type IN ('text', 'image', 'html', 'rtf', 'files', 'url')),",
            )
            .replace("semantic_hash TEXT NOT NULL,", "semantic_hash TEXT,");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(&legacy).unwrap();
        conn.execute_batch(
            "INSERT INTO clipboard_items (
                content_type, text_content, content_hash, semantic_hash, preview, is_pinned, is_favorite
             ) VALUES
                ('text', 'https://example.com/page', 'hash_u', NULL, 'x', 1, 1),
                ('text', 'hello', 'hash_t', NULL, 'y', 1, 0);",
        )
        .unwrap();
        Database::new(path.clone()).unwrap();
        let conn = Connection::open(&path).unwrap();
        let url_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM clipboard_items WHERE content_type = 'url'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(url_rows, 1);
        let pinned: i64 = conn
            .query_row(
                "SELECT id FROM clipboard_items WHERE is_favorite_pinned = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(pinned, 1);
        assert!(columns(&path).contains(&"file_payload".to_string()));
        assert!(columns(&path).contains(&"note".to_string()));
        let sem: String = conn
            .query_row(
                "SELECT semantic_hash FROM clipboard_items WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(sem, "hash_u");
        let marker: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key = '_migration_url_content_type'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(marker, "done");
        let backfill: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key = '_migration_backfill_semantic_hash'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(backfill, "done");
    }

    /// 有 `note` 但缺 1.2.10 列（如 `file_payload`）的库既非当前也非 1.2.10。
    #[test]
    fn incomplete_schema_with_note_is_rejected_unchanged() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("incomplete_note.db");
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE clipboard_items (
                    id INTEGER PRIMARY KEY,
                    content_type TEXT NOT NULL CHECK(content_type IN ('text', 'image', 'html', 'rtf', 'files')),
                    text_content TEXT,
                    html_content TEXT,
                    rtf_content TEXT,
                    image_path TEXT,
                    file_paths TEXT,
                    content_hash TEXT,
                    semantic_hash TEXT,
                    preview TEXT,
                    byte_size INTEGER,
                    image_width INTEGER,
                    image_height INTEGER,
                    is_pinned INTEGER,
                    is_favorite INTEGER,
                    favorite_order INTEGER,
                    sort_order INTEGER,
                    created_at TEXT,
                    updated_at TEXT,
                    access_count INTEGER,
                    last_accessed_at TEXT,
                    char_count INTEGER,
                    source_app_name TEXT,
                    source_app_icon TEXT,
                    note TEXT,
                    group_id INTEGER
                );
                INSERT INTO clipboard_items (
                    content_type, text_content, content_hash, semantic_hash, preview, note
                ) VALUES ('text', 'https://example.com/plain', 'hash_p', NULL, 'x', 'keep');",
            )
            .unwrap();
        assert!(Database::new(path.clone()).is_err());
        assert!(!columns(&path).contains(&"file_payload".to_string()));
        assert!(!has_table(&path, "native_formats"));
        let conn = Connection::open(&path).unwrap();
        let row: (String, String) = conn
            .query_row(
                "SELECT content_type, note FROM clipboard_items",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(row, ("text".to_string(), "keep".to_string()));
    }
}

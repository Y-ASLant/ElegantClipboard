pub const SCHEMA_SQL: &str = r#"
-- Custom groups table (must be created before clipboard_items due to FK)
CREATE TABLE IF NOT EXISTS groups (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    color TEXT,
    sort_order INTEGER DEFAULT 0,
    created_at TEXT DEFAULT (datetime('now', 'localtime'))
);

-- Clipboard items table
-- group_id IS NULL  => default group (ungrouped)
-- group_id = <id>  => belongs to that custom group
CREATE TABLE IF NOT EXISTS clipboard_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    content_type TEXT NOT NULL,
    categories INTEGER NOT NULL DEFAULT 0,
    text_content TEXT,
    html_content TEXT,
    rtf_content TEXT,
    image_path TEXT,
    file_paths TEXT,
    file_payload TEXT,
    content_hash TEXT NOT NULL,
    semantic_hash TEXT NOT NULL,
    preview TEXT,
    byte_size INTEGER DEFAULT 0,
    image_width INTEGER,
    image_height INTEGER,
    is_pinned INTEGER DEFAULT 0,
    is_favorite INTEGER DEFAULT 0,
    is_favorite_pinned INTEGER NOT NULL DEFAULT 0,
    favorite_order INTEGER DEFAULT 0,
    sort_order INTEGER DEFAULT 0,
    created_at TEXT DEFAULT (datetime('now', 'localtime')),
    updated_at TEXT DEFAULT (datetime('now', 'localtime')),
    access_count INTEGER DEFAULT 0,
    last_accessed_at TEXT,
    char_count INTEGER,
    source_app_name TEXT,
    source_app_icon TEXT,
    note TEXT,
    group_id INTEGER REFERENCES groups(id) ON DELETE CASCADE
);

-- Settings table
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at TEXT DEFAULT (datetime('now', 'localtime'))
);

-- Extra native clipboard formats captured beyond the five high-level kinds.
-- Small payloads stay inline; larger ones point at blobs/<hash> on disk.
-- Rows are deleted explicitly alongside their item (see image.rs GC paths).
CREATE TABLE IF NOT EXISTS native_formats (
    item_id INTEGER NOT NULL REFERENCES clipboard_items(id) ON DELETE CASCADE,
    format_name TEXT NOT NULL,
    data BLOB,
    blob_hash TEXT,
    byte_size INTEGER NOT NULL,
    PRIMARY KEY (item_id, format_name)
);

CREATE INDEX IF NOT EXISTS idx_native_formats_blob
    ON native_formats(blob_hash) WHERE blob_hash IS NOT NULL;

-- Authoritative names from the latest observed clipboard snapshot, not payloads.
-- A 1.2.10 database has no names to recover, so this empty table is created as-is.
CREATE TABLE IF NOT EXISTS captured_formats (
    item_id INTEGER NOT NULL REFERENCES clipboard_items(id) ON DELETE CASCADE,
    format_name TEXT NOT NULL,
    PRIMARY KEY (item_id, format_name)
);

-- Content edits invalidate the observed snapshot; metadata/path relocation does not.
CREATE TRIGGER IF NOT EXISTS clipboard_items_invalidate_captured_formats
AFTER UPDATE OF content_type, content_hash, text_content, html_content, rtf_content, file_paths
ON clipboard_items
WHEN old.content_type IS NOT new.content_type
  OR old.content_hash IS NOT new.content_hash
  OR old.text_content IS NOT new.text_content
  OR old.html_content IS NOT new.html_content
  OR old.rtf_content IS NOT new.rtf_content
  OR old.file_paths IS NOT new.file_paths
BEGIN
    DELETE FROM captured_formats WHERE item_id = new.id;
END;

-- Alternative content hashes that deduplicate to one canonical item after
-- same-text format merges (see same_text.rs).
CREATE TABLE IF NOT EXISTS content_hash_aliases (
    alias_hash TEXT PRIMARY KEY,
    canonical_hash TEXT NOT NULL,
    created_at TEXT DEFAULT (datetime('now', 'localtime'))
);

CREATE INDEX IF NOT EXISTS idx_aliases_canonical
    ON content_hash_aliases(canonical_hash);

-- Update timestamp trigger
CREATE TRIGGER IF NOT EXISTS clipboard_items_update_timestamp 
AFTER UPDATE ON clipboard_items
BEGIN
    UPDATE clipboard_items SET updated_at = datetime('now', 'localtime')
    WHERE id = new.id;
END;

-- Performance indexes
CREATE INDEX IF NOT EXISTS idx_clipboard_created_at ON clipboard_items(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_clipboard_pinned ON clipboard_items(is_pinned) WHERE is_pinned = 1;
CREATE INDEX IF NOT EXISTS idx_clipboard_favorite ON clipboard_items(is_favorite) WHERE is_favorite = 1;
CREATE INDEX IF NOT EXISTS idx_clipboard_type ON clipboard_items(content_type);
-- Per-group hash index: duplicates are allowed when dedup strategy is "always_new"
CREATE INDEX IF NOT EXISTS idx_clipboard_hash_default ON clipboard_items(content_hash) WHERE group_id IS NULL;
CREATE INDEX IF NOT EXISTS idx_clipboard_hash_group ON clipboard_items(group_id, content_hash) WHERE group_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_clipboard_semantic_hash_default ON clipboard_items(semantic_hash) WHERE group_id IS NULL;
CREATE INDEX IF NOT EXISTS idx_clipboard_semantic_hash_group ON clipboard_items(group_id, semantic_hash) WHERE group_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_clipboard_access ON clipboard_items(access_count DESC, last_accessed_at DESC);
CREATE INDEX IF NOT EXISTS idx_clipboard_favorite_order ON clipboard_items(favorite_order DESC) WHERE is_favorite = 1;
CREATE INDEX IF NOT EXISTS idx_clipboard_sort_order ON clipboard_items(sort_order DESC);
CREATE INDEX IF NOT EXISTS idx_clipboard_group ON clipboard_items(group_id);
-- 同文合并查找：默认分组内按纯文本内容精确匹配（部分索引限制在文本类与默认分组）。
CREATE INDEX IF NOT EXISTS idx_clipboard_same_text
    ON clipboard_items(text_content) WHERE group_id IS NULL;
-- 默认列表：WHERE group_id IS NULL ORDER BY is_pinned, sort_order, created_at LIMIT n
CREATE INDEX IF NOT EXISTS idx_clipboard_default_list
    ON clipboard_items (is_pinned DESC, sort_order DESC, created_at DESC)
    WHERE group_id IS NULL;
CREATE INDEX IF NOT EXISTS idx_clipboard_group_list
    ON clipboard_items (group_id, is_pinned DESC, sort_order DESC, created_at DESC)
    WHERE group_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_clipboard_favorite_default_list
    ON clipboard_items (is_favorite_pinned DESC, favorite_order DESC, sort_order DESC, created_at DESC)
    WHERE is_favorite = 1 AND group_id IS NULL;
CREATE INDEX IF NOT EXISTS idx_clipboard_favorite_group_list
    ON clipboard_items (group_id, is_favorite_pinned DESC, favorite_order DESC, sort_order DESC, created_at DESC)
    WHERE is_favorite = 1 AND group_id IS NOT NULL;

-- Substring search. Trigram keeps ASCII case-folding close to SQLite LIKE.
-- Terms shorter than 3 characters stay on LIKE; trigram cannot match them.
CREATE VIRTUAL TABLE IF NOT EXISTS clipboard_fts USING fts5(
    text_content,
    file_paths,
    note,
    content='clipboard_items',
    content_rowid='id',
    tokenize='trigram case_sensitive 0'
);
CREATE TRIGGER IF NOT EXISTS clipboard_fts_ai AFTER INSERT ON clipboard_items BEGIN
    INSERT INTO clipboard_fts(rowid, text_content, file_paths, note)
    VALUES (new.id, new.text_content, new.file_paths, new.note);
END;
CREATE TRIGGER IF NOT EXISTS clipboard_fts_ad AFTER DELETE ON clipboard_items BEGIN
    INSERT INTO clipboard_fts(clipboard_fts, rowid, text_content, file_paths, note)
    VALUES ('delete', old.id, old.text_content, old.file_paths, old.note);
END;
CREATE TRIGGER IF NOT EXISTS clipboard_fts_au
AFTER UPDATE OF text_content, file_paths, note ON clipboard_items
BEGIN
    INSERT INTO clipboard_fts(clipboard_fts, rowid, text_content, file_paths, note)
    VALUES ('delete', old.id, old.text_content, old.file_paths, old.note);
    INSERT INTO clipboard_fts(rowid, text_content, file_paths, note)
    VALUES (new.id, new.text_content, new.file_paths, new.note);
END;

-- User-authored tasks. Not clipboard history, so capture, paste, and retention ignore them.
CREATE TABLE IF NOT EXISTS todos (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL DEFAULT '',
    text TEXT NOT NULL,
    status INTEGER NOT NULL DEFAULT 0,
    created_at TEXT DEFAULT (datetime('now', 'localtime')),
    updated_at TEXT DEFAULT (datetime('now', 'localtime')),
    sort_order INTEGER NOT NULL DEFAULT 0,
    pinned INTEGER NOT NULL DEFAULT 0,
    reminder_at INTEGER,
    reminder_claimed INTEGER NOT NULL DEFAULT 0
);

-- Floating desk notes. Screen origin is the same space as a drag pointer.
CREATE TABLE IF NOT EXISTS todo_desk_notes (
    todo_id INTEGER PRIMARY KEY,
    x INTEGER NOT NULL,
    y INTEGER NOT NULL,
    FOREIGN KEY (todo_id) REFERENCES todos(id) ON DELETE CASCADE
);

-- Insert default settings
INSERT OR IGNORE INTO settings (key, value) VALUES
    ('global_shortcut', 'Alt+C'),
    ('max_history_count', '0'),
    ('max_content_size_kb', '1024'),
    ('max_image_size_kb', '51200'),
    ('dedup_strategy', 'move_to_top'),
    ('text_dedup_mode', 'semantic'),
    ('autostart_enabled', 'false'),
    ('theme', 'system'),
    ('language', 'zh-CN'),
    ('auto_cleanup_days', '0'),
    ('paste_key', 'ctrl_v');
"#;

pub(super) fn migrate_todos(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let columns = {
        let mut query = tx.prepare("SELECT name FROM pragma_table_info('todos')")?;
        query
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<std::collections::HashSet<_>>>()?
    };
    if !columns.contains("updated_at") {
        tx.execute_batch(
            "ALTER TABLE todos ADD COLUMN updated_at TEXT;
             UPDATE todos SET updated_at = created_at;",
        )?;
    }
    if !columns.contains("sort_order") {
        tx.execute_batch(
            "ALTER TABLE todos ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0;
             UPDATE todos SET sort_order = id;",
        )?;
    }
    if !columns.contains("status") {
        tx.execute_batch("ALTER TABLE todos ADD COLUMN status INTEGER NOT NULL DEFAULT 0;")?;
        if columns.contains("completed") {
            tx.execute_batch(
                "UPDATE todos SET status = CASE WHEN completed != 0 THEN 2 ELSE 0 END;",
            )?;
        }
    }
    for (column, alter) in [
        (
            "title",
            "ALTER TABLE todos ADD COLUMN title TEXT NOT NULL DEFAULT '';",
        ),
        (
            "pinned",
            "ALTER TABLE todos ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;",
        ),
        (
            "reminder_at",
            "ALTER TABLE todos ADD COLUMN reminder_at INTEGER;",
        ),
        (
            "reminder_claimed",
            "ALTER TABLE todos ADD COLUMN reminder_claimed INTEGER NOT NULL DEFAULT 0;",
        ),
    ] {
        if !columns.contains(column) {
            tx.execute_batch(alter)?;
        }
    }
    if columns.contains("subtasks") {
        tx.execute_batch(
            "UPDATE todos
             SET text = text || CASE WHEN text = '' THEN '' ELSE char(10, 10) END || (
                 SELECT group_concat(
                     CASE WHEN json_extract(value, '$.done') THEN '- [x] ' ELSE '- [ ] ' END
                     || replace(json_extract(value, '$.text'), char(10), char(10) || '  '),
                     char(10) ORDER BY key
                 )
                 FROM json_each(todos.subtasks)
             )
             WHERE json_array_length(subtasks) > 0;
             ALTER TABLE todos DROP COLUMN subtasks;",
        )?;
    }
    if columns.contains("due_at") {
        if columns.contains("reminder_minutes") {
            tx.execute_batch(
                "UPDATE todos SET reminder_at = due_at - reminder_minutes * 60
                 WHERE due_at IS NOT NULL AND reminder_minutes IS NOT NULL;",
            )?;
        }
        // Include the UTC time too so deadlines near a local clock change stay unambiguous.
        tx.execute_batch(
            "UPDATE todos
             SET text = text || CASE WHEN text = '' THEN '' ELSE char(10, 10) END
                 || 'Original deadline: ' || COALESCE(
                     datetime(due_at, 'unixepoch', 'localtime')
                         || ' (' || datetime(due_at, 'unixepoch') || ' UTC)',
                     datetime(due_at, 'unixepoch') || ' UTC',
                     due_at || ' (Unix seconds)'
                 )
             WHERE due_at IS NOT NULL AND due_at IS NOT reminder_at;
             ALTER TABLE todos DROP COLUMN due_at;",
        )?;
    }
    if columns.contains("reminder_minutes") {
        tx.execute_batch("ALTER TABLE todos DROP COLUMN reminder_minutes;")?;
    }
    if columns.contains("completed") {
        tx.execute_batch("ALTER TABLE todos DROP COLUMN completed;")?;
    }
    // Notes now use the same model as every other row. Do not rewrite their task fields.
    if columns.contains("kind") {
        tx.execute_batch("ALTER TABLE todos DROP COLUMN kind;")?;
    }
    // Keep canceled tasks without marking them done or rearming their reminders.
    tx.execute(
        "UPDATE todos
         SET status = 0,
             reminder_claimed = CASE WHEN status = 3 AND reminder_at IS NOT NULL
                                     THEN 1 ELSE reminder_claimed END
         WHERE status IN (1, 3)",
        [],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentType {
    #[default]
    Text,
    Image,
    Html,
    Rtf,
    Files,
    Url,
}

impl ContentType {
    pub fn as_str(&self) -> &'static str {
        match self {
            ContentType::Text => "text",
            ContentType::Image => "image",
            ContentType::Html => "html",
            ContentType::Rtf => "rtf",
            ContentType::Files => "files",
            ContentType::Url => "url",
        }
    }

    /// 解析存储中的类型串；未知值不授予任何已知类型的操作能力。
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "text" => ContentType::Text,
            "image" => ContentType::Image,
            "html" => ContentType::Html,
            "rtf" => ContentType::Rtf,
            "files" => ContentType::Files,
            "url" => ContentType::Url,
            _ => return None,
        })
    }

    /// 文本类条目：可编辑、可合并、可纯文本化的类型集合。
    pub fn is_text_like(self) -> bool {
        matches!(
            self,
            ContentType::Text | ContentType::Url | ContentType::Html | ContentType::Rtf
        )
    }

    /// 富文本条目：携带 HTML 或 RTF 表示。
    pub fn is_rich(self) -> bool {
        matches!(self, ContentType::Html | ContentType::Rtf)
    }
}

impl std::fmt::Display for ContentType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

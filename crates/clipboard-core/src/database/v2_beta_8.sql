-- Test fixture: v2.0.0-beta.8:crates/clipboard-core/src/database/schema.rs.
CREATE TABLE groups (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    color TEXT,
    sort_order INTEGER DEFAULT 0,
    created_at TEXT DEFAULT (datetime('now', 'localtime'))
);
CREATE TABLE clipboard_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    content_type TEXT NOT NULL,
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
CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at TEXT DEFAULT (datetime('now', 'localtime'))
);
CREATE TABLE native_formats (
    item_id INTEGER NOT NULL REFERENCES clipboard_items(id) ON DELETE CASCADE,
    format_name TEXT NOT NULL,
    data BLOB,
    blob_hash TEXT,
    byte_size INTEGER NOT NULL,
    PRIMARY KEY (item_id, format_name)
);
CREATE INDEX idx_native_formats_blob ON native_formats(blob_hash) WHERE blob_hash IS NOT NULL;
CREATE TABLE content_hash_aliases (
    alias_hash TEXT PRIMARY KEY,
    canonical_hash TEXT NOT NULL,
    created_at TEXT DEFAULT (datetime('now', 'localtime'))
);
CREATE INDEX idx_aliases_canonical ON content_hash_aliases(canonical_hash);
CREATE TRIGGER clipboard_items_update_timestamp AFTER UPDATE ON clipboard_items BEGIN
    UPDATE clipboard_items SET updated_at = datetime('now', 'localtime') WHERE id = new.id;
END;
CREATE INDEX idx_clipboard_created_at ON clipboard_items(created_at DESC);
CREATE INDEX idx_clipboard_pinned ON clipboard_items(is_pinned) WHERE is_pinned = 1;
CREATE INDEX idx_clipboard_favorite ON clipboard_items(is_favorite) WHERE is_favorite = 1;
CREATE INDEX idx_clipboard_type ON clipboard_items(content_type);
CREATE INDEX idx_clipboard_hash_default ON clipboard_items(content_hash) WHERE group_id IS NULL;
CREATE INDEX idx_clipboard_hash_group ON clipboard_items(group_id, content_hash) WHERE group_id IS NOT NULL;
CREATE INDEX idx_clipboard_semantic_hash_default ON clipboard_items(semantic_hash) WHERE group_id IS NULL;
CREATE INDEX idx_clipboard_semantic_hash_group ON clipboard_items(group_id, semantic_hash) WHERE group_id IS NOT NULL;
CREATE INDEX idx_clipboard_access ON clipboard_items(access_count DESC, last_accessed_at DESC);
CREATE INDEX idx_clipboard_favorite_order ON clipboard_items(favorite_order DESC) WHERE is_favorite = 1;
CREATE INDEX idx_clipboard_sort_order ON clipboard_items(sort_order DESC);
CREATE INDEX idx_clipboard_group ON clipboard_items(group_id);
CREATE INDEX idx_clipboard_same_text ON clipboard_items(text_content) WHERE group_id IS NULL;
INSERT INTO settings (key, value) VALUES
    ('global_shortcut', 'Alt+C'), ('max_history_count', '10000'), ('max_content_size_kb', '1024'),
    ('max_image_size_kb', '51200'), ('dedup_strategy', 'move_to_top'), ('text_dedup_mode', 'semantic'),
    ('autostart_enabled', 'false'), ('theme', 'system'), ('language', 'zh-CN'),
    ('auto_cleanup_days', '30'), ('paste_key', 'ctrl_v');

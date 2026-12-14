use crate::{History, database::Database, legacy_backup::import_legacy_backup};
use anyhow::Result;
use rusqlite::{Connection, params};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Write,
    path::PathBuf,
};
use zip::{ZipWriter, write::SimpleFileOptions};

fn legacy_format_database(path: &std::path::Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch(crate::database::V1_2_10_SCHEMA)?;
    db.execute_batch(
        "ALTER TABLE clipboard_items ADD COLUMN note TEXT;
         CREATE TABLE clipboard_formats (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             clip_id INTEGER NOT NULL REFERENCES clipboard_items(id) ON DELETE CASCADE,
             format_name TEXT NOT NULL,
             raw_data BLOB NOT NULL,
             byte_size INTEGER NOT NULL,
             created_at TEXT DEFAULT (datetime('now', 'localtime')),
             UNIQUE(clip_id, format_name)
         );
         CREATE INDEX idx_formats_clip ON clipboard_formats(clip_id);
         INSERT INTO clipboard_items (id, content_type, text_content, content_hash, semantic_hash, note)
            VALUES (41, 'text', 'original', 'a', 'a', 'legacy note'),
                   (52, 'text', 'other', 'b', 'b', NULL);
         INSERT INTO clipboard_formats (clip_id, format_name, raw_data, byte_size)
            VALUES (41, 'Custom', X'00FF01', 3), (52, 'Custom', X'FE', 1);",
    )?;
    Ok(db)
}

#[test]
fn legacy_zip_migrates_inline_and_external_formats_before_parent_cascade() -> Result<()> {
    let dir = tempfile::tempdir()?;
    // macOS 的 /var 是符号链接；NOFOLLOW 检查必须使用 canonical 路径。
    let root = dir.path().canonicalize()?;
    let source = root.join("legacy.db");
    let db = legacy_format_database(&source)?;
    let large = vec![0x87u8; crate::native_format::NATIVE_INLINE_MAX_BYTES + 1];
    db.execute(
        "INSERT INTO clipboard_formats (clip_id, format_name, raw_data, byte_size)
         VALUES (41, 'Large', ?1, ?2)",
        params![large, large.len() as i64],
    )?;
    drop(db);
    assert!(Database::is_legacy_database(&source)?);
    let archive = root.join("legacy.zip");
    let mut zip = ZipWriter::new(File::create(&archive)?);
    zip.start_file("clipboard.db", SimpleFileOptions::default())?;
    std::io::copy(&mut File::open(&source)?, &mut zip)?;
    zip.finish()?;
    let target = root.join("restored");
    fs::create_dir(&target)?;
    let report =
        crate::legacy_backup::replace_with_legacy_backup(&archive, &target, &mut |_, _| {})?;
    assert_eq!(report.items.total_items, 2);
    let path = target.join("clipboard.db");
    assert!(!Database::is_legacy_database(&path)?);
    let history = History::open(path)?;
    let item = history.item(41)?;
    assert_eq!(item.note.as_deref(), Some("legacy note"));
    assert!(item.formats.is_empty());
    assert_eq!(
        history.native_formats_for_copy(41)?,
        vec![("Custom".into(), vec![0, 255, 1]), ("Large".into(), large)]
    );
    assert_eq!(
        history.native_formats_for_copy(52)?,
        vec![("Custom".into(), vec![254])]
    );
    assert_eq!(fs::read_dir(target.join("blobs"))?.count(), 1);
    assert_eq!(
        Connection::open(source)?.query_row(
            "SELECT COUNT(*) FROM clipboard_formats",
            [],
            |row| row.get::<_, i64>(0)
        )?,
        3
    );
    Ok(())
}

#[test]
fn invalid_legacy_format_table_and_payloads_cannot_replace_data() -> Result<()> {
    let dir = tempfile::tempdir()?;
    // macOS 的 /var 是符号链接；NOFOLLOW 检查必须使用 canonical 路径。
    let root = dir.path().canonicalize()?;
    let source = root.join("source.db");
    let db = legacy_format_database(&source)?;
    db.execute(
        "UPDATE clipboard_formats SET raw_data = zeroblob(?1), byte_size = ?1 WHERE clip_id = 41",
        [crate::native_format::NATIVE_INLINE_MAX_BYTES as i64 + 1],
    )?;
    let target = root.join("target");
    let live = target.join("clipboard.db");
    let history = History::open(live.clone())?;
    let id = history.capture("keep original")?.unwrap();
    drop(history);
    for sql in [
        "UPDATE clipboard_formats SET raw_data = zeroblob(0) WHERE clip_id = 52;",
        "UPDATE clipboard_formats SET raw_data = X'FE' WHERE clip_id = 52;
         ALTER TABLE clipboard_formats RENAME COLUMN raw_data TO unrelated;",
    ] {
        db.execute_batch(sql)?;
        let archive = root.join("malformed.zip");
        let mut zip = ZipWriter::new(File::create(&archive)?);
        zip.start_file("clipboard.db", SimpleFileOptions::default())?;
        std::io::copy(&mut File::open(&source)?, &mut zip)?;
        zip.finish()?;
        assert!(
            crate::legacy_backup::replace_with_legacy_backup(&archive, &target, &mut |_, _| {})
                .is_err()
        );
        assert_eq!(History::open(live.clone())?.text(id)?, "keep original");
        assert!(!target.join("blobs").exists());
    }
    assert!(!Database::is_legacy_database(&source)?);
    Ok(())
}

#[test]
fn standalone_legacy_import_never_overwrites_a_neighboring_blob_store() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("source.db");
    let db = legacy_format_database(&source)?;
    db.execute(
        "UPDATE clipboard_formats SET raw_data = zeroblob(?1), byte_size = ?1 WHERE clip_id = 41",
        [crate::native_format::NATIVE_INLINE_MAX_BYTES as i64 + 1],
    )?;
    drop(db);
    let destination = dir.path().join("custom.db");
    let blobs = dir.path().join("blobs");
    fs::create_dir(&blobs)?;
    fs::write(blobs.join("existing"), b"keep")?;
    assert!(crate::import::import_legacy_database(&source, &destination).is_err());
    assert!(!destination.exists());
    assert_eq!(fs::read(blobs.join("existing"))?, b"keep");
    assert_eq!(fs::read_dir(blobs)?.count(), 1);
    Ok(())
}

#[test]
fn old_zip_preserves_unbundled_paths_and_rebases_windows_basename() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source.db");
    let history = History::open(source.clone())?;
    let bundled = history.capture("bundled media")?.unwrap();
    let missing = history.capture("unbundled media")?.unwrap();
    let missing_image = r"C:\old\images\missing.png";
    let missing_icon = r"C:\old\icons\missing.ico";
    let payload = serde_json::json!({
        "staged": [
            {"staged": r"C:\old\STAGED\draft.txt", "size": 7},
            {"staged": r"C:\old\staged\missing.txt", "size": 9}
        ],
        "metadata": "preserved"
    })
    .to_string();
    {
        let connection = history.db.write_connection();
        let connection = connection.lock();
        connection.execute(
            "UPDATE clipboard_items SET image_path = ?1, source_app_icon = ?2,
             file_payload = ?3 WHERE id = ?4",
            params![r"C:\old\IMAGES\photo.png", missing_icon, payload, bundled],
        )?;
        connection.execute(
            "UPDATE clipboard_items SET image_path = ?1 WHERE id = ?2",
            params![missing_image, missing],
        )?;
    }
    crate::import::checkpoint_staged_database(&history.db.write_connection().lock())?;
    drop(history);
    let archive_path = directory.path().join("legacy.zip");
    let mut zip = ZipWriter::new(File::create(&archive_path)?);
    zip.start_file("clipboard.db", SimpleFileOptions::default())?;
    zip.write_all(&fs::read(source)?)?;
    let png = b"\x89PNG\r\n\x1a\nsynthetic";
    zip.start_file("images/photo.png", SimpleFileOptions::default())?;
    zip.write_all(png)?;
    zip.start_file("staged/draft.txt", SimpleFileOptions::default())?;
    zip.write_all(b"draft")?;
    zip.finish()?;

    let target = directory.path().join("restored");
    fs::create_dir_all(&target)?;
    let report = import_legacy_backup(&archive_path, &target)?;
    assert_eq!(report.unbundled_images, 1);
    let restored = History::open(target.join("clipboard.db"))?;
    let item = restored.item(bundled)?;
    let image = PathBuf::from(item.image_path.unwrap());
    assert!(image.starts_with(fs::canonicalize(target.join("images"))?));
    assert_eq!(fs::read(image)?, png);
    assert_eq!(item.source_app_icon.as_deref(), Some(missing_icon));
    assert_eq!(
        restored.item(missing)?.image_path.as_deref(),
        Some(missing_image)
    );
    let mapped: Value = serde_json::from_str(&item.file_payload.unwrap())?;
    assert!(mapped.get("staged").is_none());
    assert!(!target.join("staged").exists());
    assert_eq!(mapped["metadata"], "preserved");
    Ok(())
}

#[test]
fn old_zip_skips_nested_staged_hash_paths() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source.db");
    let history = History::open(source.clone())?;
    let id = history.capture("nested staged legacy")?.unwrap();
    crate::import::checkpoint_staged_database(&history.db.write_connection().lock())?;
    drop(history);

    let archive_path = directory.path().join("legacy-nested-staged.zip");
    let mut zip = ZipWriter::new(File::create(&archive_path)?);
    zip.start_file("clipboard.db", SimpleFileOptions::default())?;
    zip.write_all(&fs::read(&source)?)?;
    zip.add_directory("staged/0188edf8/", SimpleFileOptions::default())?;
    zip.start_file(
        "staged/0188edf8/9a3ab99a_1d2c3749dc328fd1d3600b946ff6630d.png",
        SimpleFileOptions::default(),
    )?;
    zip.write_all(b"\x89PNG\r\n\x1a\nstaged-copy")?;
    zip.finish()?;

    let target = directory.path().join("restored");
    fs::create_dir_all(&target)?;
    let report = import_legacy_backup(&archive_path, &target)?;
    assert_eq!(report.items.total_items, 1);
    assert!(!target.join("staged").exists());
    assert_eq!(
        History::open(target.join("clipboard.db"))?.text(id)?,
        "nested staged legacy"
    );
    Ok(())
}

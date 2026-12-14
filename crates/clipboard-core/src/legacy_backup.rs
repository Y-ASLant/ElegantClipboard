//! Import the ZIP layout written by the Tauri application into an unused GPUI directory.

use crate::backup::hash_token;
use crate::backup_common::{
    MAX_ARCHIVE_BYTES, MAX_ASSET_BYTES, MAX_DATABASE_BYTES, MAX_ENTRIES,
    check_central_directory_names, ensure_destination_unused, install_staged_tree,
    remap_media_rows, verify_staged_database,
};
use crate::import::ImportReport;
use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use std::{
    collections::HashMap,
    fs::{self, File},
    io,
    path::Path,
};
use zip::ZipArchive;

#[derive(Debug, PartialEq, Eq)]
pub struct LegacyBackupReport {
    pub items: ImportReport,
    pub images: usize,
    pub icons: usize,
    pub unbundled_images: usize,
}

#[derive(Default)]
struct Assets {
    images: HashMap<String, String>,
    icons: HashMap<String, String>,
}

impl Assets {
    fn map_mut(&mut self, category: &str) -> &mut HashMap<String, String> {
        match category {
            "images" => &mut self.images,
            "icons" => &mut self.icons,
            _ => unreachable!(),
        }
    }
}

pub fn import_legacy_backup(archive_path: &Path, data_dir: &Path) -> Result<LegacyBackupReport> {
    import_legacy_backup_with_progress(archive_path, data_dir, &mut |_, _| {})
}

pub fn import_legacy_backup_with_progress(
    archive_path: &Path,
    data_dir: &Path,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<LegacyBackupReport> {
    ensure_destination_unused(data_dir, "导入")?;
    import(archive_path, data_dir, false, progress)
}

/// Install a legacy profile only after validation; preserve the current TODOs
/// and their managed attachments if extraction or conversion fails.
pub fn replace_with_legacy_backup(
    archive_path: &Path,
    data_dir: &Path,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<LegacyBackupReport> {
    import(archive_path, data_dir, true, progress)
}

fn import(
    archive_path: &Path,
    data_dir: &Path,
    replace_existing: bool,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<LegacyBackupReport> {
    progress(0.0, "准备导入");
    let data_dir = fs::canonicalize(data_dir).context("无法解析目标数据目录")?;
    let source = File::open(archive_path).context("无法打开旧版备份")?;
    let mut raw_source = source.try_clone()?;
    let mut archive = ZipArchive::new(source).context("所选文件不是有效的 ZIP 备份")?;
    check_central_directory_names(
        &mut raw_source,
        archive.central_directory_start(),
        archive.len(),
        MAX_ENTRIES,
    )?;
    let stage = tempfile::Builder::new()
        .prefix(".clipboard-legacy-restore-")
        .tempdir_in(&data_dir)?;
    let raw_db = stage.path().join("legacy.db");
    let mut seen_db = false;
    let mut assets = Assets::default();
    let mut total_bytes = 0u64;
    let entry_count = archive.len().max(1);
    let mut last_extract_bucket = -1i32;

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let name = entry.name()?.into_owned();
        if name == "manifest.json" {
            bail!("这是 GPUI 格式备份，请在设置中使用「恢复备份」");
        }
        if entry.is_dir() {
            // 1.2.10 副本在 staged/<hash>/ 下，目录项只跳过不落盘。
            if matches!(name.as_str(), "images/" | "icons/" | "staged/")
                || name.starts_with("staged/")
            {
                continue;
            }
            bail!("备份条目过大或类型无效：{name}");
        }
        let limit = if name == "clipboard.db" {
            MAX_DATABASE_BYTES
        } else {
            MAX_ASSET_BYTES
        };
        total_bytes = total_bytes
            .checked_add(entry.size())
            .filter(|sum| *sum <= MAX_ARCHIVE_BYTES)
            .context("备份展开后超过允许大小")?;
        if entry.size() > limit {
            bail!("备份条目过大或类型无效：{name}");
        }
        let destination = if name == "clipboard.db" {
            if seen_db {
                bail!("备份包含重复的数据库文件");
            }
            seen_db = true;
            raw_db.clone()
        } else {
            let (category, filename) = checked_asset_name(&name)?;
            // 旧备份的普通文件副本只做路径/大小校验，不解压或恢复。
            if category == "staged" {
                continue;
            }
            let extension = filename
                .rsplit_once('.')
                .map(|(_, suffix)| suffix)
                .filter(|suffix| {
                    !suffix.is_empty()
                        && suffix.len() <= 8
                        && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
                })
                .unwrap_or("bin");
            let safe_name = format!("{}.{}", hash_token(name.as_bytes()), extension);
            if assets
                .map_mut(category)
                .insert(filename.to_owned(), safe_name.clone())
                .is_some()
            {
                bail!("备份包含重复的媒体文件：{name}");
            }
            let path = stage.path().join(category).join(safe_name);
            fs::create_dir_all(path.parent().unwrap())?;
            path
        };
        let copied = io::copy(&mut entry, &mut File::create(&destination)?)?;
        if copied != entry.size() {
            bail!("备份条目长度不一致：{name}");
        }
        let extract_pct = ((index + 1) as f32 / entry_count as f32) * 100.0;
        let overall = 2.0 + extract_pct * 0.48; // 2..=50
        let bucket = (overall / 1.0).floor() as i32;
        if bucket != last_extract_bucket {
            last_extract_bucket = bucket;
            progress(overall, "解压备份文件");
        }
    }
    if !seen_db {
        bail!("旧版备份缺少 clipboard.db");
    }

    let staged_db = stage.path().join("clipboard.db");
    progress(52.0, "迁移历史数据库");
    let items = crate::import::import_legacy_database_with_progress(
        &raw_db,
        &staged_db,
        &mut |pct, label| {
            progress(52.0 + pct * 0.33, label); // 52..=85
        },
    )?;
    progress(86.0, "整理媒体路径");
    let mut connection = Connection::open(&staged_db)?;
    let mut unbundled_images = 0;
    {
        let tx = connection.transaction()?;
        remap_media_rows(&tx, |image, icon, _payload| {
            let mapped_image =
                image.and_then(|raw| rebase_path(raw, "images", &assets.images, &data_dir));
            if image.is_some() && mapped_image.is_none() {
                unbundled_images += 1;
            }
            let mapped_icon =
                icon.and_then(|raw| rebase_path(raw, "icons", &assets.icons, &data_dir));
            Ok((mapped_image, mapped_icon, None))
        })?;
        tx.commit()?;
    }
    verify_staged_database(&connection, "旧版备份导入校验失败")?;
    crate::import::checkpoint_staged_database(&connection)?;
    drop(connection);

    progress(92.0, "安装到数据目录");
    install_staged_tree(
        stage.path(),
        &staged_db,
        &data_dir,
        replace_existing,
        "无法安装旧版媒体文件",
        "无法安装旧版数据库",
    )?;
    progress(100.0, "导入完成");
    Ok(LegacyBackupReport {
        items,
        images: assets.images.len(),
        icons: assets.icons.len(),
        unbundled_images,
    })
}

fn checked_asset_name(name: &str) -> Result<(&str, &str)> {
    let (category, filename) = name.split_once('/').context("备份包含未知文件")?;
    if !matches!(category, "images" | "icons" | "staged") {
        bail!("备份中的媒体路径无效：{name}");
    }
    // 1.2.10 的 staged 为 staged/<hash>/<file>；images/icons 仍须单层文件名。
    let max_len = if category == "staged" { 512 } else { 255 };
    if filename.is_empty() || filename.len() > max_len {
        bail!("备份中的媒体路径无效：{name}");
    }
    if category != "staged" && filename.contains(['/', '\\']) {
        bail!("备份中的媒体路径无效：{name}");
    }
    for segment in filename.split(['/', '\\']) {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment.ends_with([' ', '.'])
            || segment
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, ':' | '<' | '>' | '"' | '|' | '?' | '*'))
        {
            bail!("备份中的媒体路径无效：{name}");
        }
    }
    Ok((category, filename))
}

fn rebase_path(
    raw: &str,
    category: &str,
    names: &HashMap<String, String>,
    data_dir: &Path,
) -> Option<String> {
    let mut parts = raw.rsplit(['/', '\\']);
    let filename = parts.next()?;
    let parent = parts.next()?;
    if !parent.eq_ignore_ascii_case(category) {
        return None;
    }
    let safe_name = names.get(filename)?;
    Some(
        data_dir
            .join(category)
            .join(safe_name)
            .to_string_lossy()
            .into_owned(),
    )
}

#[cfg(test)]
#[path = "backup/legacy_media_tests.rs"]
mod media_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{History, PreviewContent};
    use rusqlite::{backup::Backup, params};
    use std::{
        io::{Read, Write},
        path::PathBuf,
        time::Duration,
    };
    use zip::{ZipWriter, write::SimpleFileOptions};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nsynthetic";

    #[test]
    fn old_zip_restores_media_metadata_and_groups_without_settings_secrets() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source");
        fs::create_dir_all(&source)?;
        let history = History::open(source.join("clipboard.db"))?;
        let group = history.create_group("旧分组")?;
        let text = history.capture("旧版收藏")?.unwrap();
        history.move_to_group(text, None, Some(group.id))?;
        history.toggle_favorite(text)?;
        let image = history.capture_image(PNG, 3, 2, &source.join("images"))?;
        let image_path = PathBuf::from(history.item(image)?.image_path.unwrap());
        let icon_path = source.join("icons").join("应用.ico");
        fs::create_dir_all(icon_path.parent().unwrap())?;
        fs::write(&icon_path, b"icon bytes")?;
        let staged_path = source.join("staged").join("草稿.txt");
        fs::create_dir_all(staged_path.parent().unwrap())?;
        fs::write(&staged_path, b"draft bytes")?;
        let original_file = "Z:\\ElegantClipboard-QA-missing\\draft.txt".to_owned();
        let file =
            history.capture_files(std::slice::from_ref(&original_file), &source.join("images"))?;
        let payload = serde_json::json!({
            "staged": [{
                "original": original_file,
                "staged": staged_path.to_string_lossy(),
                "size": 11
            }]
        });
        history.db.write_connection().lock().execute(
            "UPDATE clipboard_items SET source_app_icon = ?1 WHERE id = ?2",
            params![icon_path.to_string_lossy().as_ref(), text],
        )?;
        history.db.write_connection().lock().execute(
            "UPDATE clipboard_items SET file_payload = ?1 WHERE id = ?2",
            params![payload.to_string(), file],
        )?;
        history.db.write_connection().lock().execute(
            "INSERT INTO settings (key, value) VALUES ('secret_token', 'keep-out')",
            [],
        )?;
        let archive_path = directory.path().join("old.zip");
        let snapshot_path = directory.path().join("snapshot.db");
        {
            let mut snapshot = Connection::open(&snapshot_path)?;
            let connection = history.db.write_connection();
            let connection = connection.lock();
            Backup::new(&connection, &mut snapshot)?.run_to_completion(
                64,
                Duration::from_millis(1),
                None,
            )?;
        }
        let mut zip = ZipWriter::new(File::create(&archive_path)?);
        for (entry, source) in [
            ("clipboard.db".to_owned(), snapshot_path),
            (
                format!(
                    "images/{}",
                    image_path.file_name().unwrap().to_string_lossy()
                ),
                image_path,
            ),
            ("icons/应用.ico".to_owned(), icon_path),
            ("staged/草稿.txt".to_owned(), staged_path),
        ] {
            zip.start_file(entry, SimpleFileOptions::default())?;
            io::copy(&mut File::open(source)?, &mut zip)?;
        }
        zip.finish()?;

        let target = directory.path().join("restored");
        fs::create_dir_all(&target)?;
        let report = import_legacy_backup(&archive_path, &target)?;
        assert_eq!(report.items.total_items, 3);
        assert_eq!((report.images, report.icons), (1, 1));
        assert!(!target.join("staged").exists());
        assert_eq!(report.unbundled_images, 0);
        let restored = History::open(target.join("clipboard.db"))?;
        assert_eq!(restored.groups()?[0].name, "旧分组");
        assert!(restored.item(text)?.is_favorite);
        assert_eq!(restored.text(text)?, "旧版收藏");
        assert!(
            matches!(restored.preview_content(image)?, PreviewContent::Image(path) if path.starts_with(fs::canonicalize(target.join("images"))?) && fs::read(&path)? == PNG)
        );
        let restored_text = restored.item(text)?;
        let icon = PathBuf::from(restored_text.source_app_icon.unwrap());
        assert!(icon.starts_with(fs::canonicalize(target.join("icons"))?));
        assert_eq!(fs::read(icon)?, b"icon bytes");
        let payload: serde_json::Value =
            serde_json::from_str(&restored.item(file)?.file_payload.unwrap())?;
        assert!(payload.get("staged").is_none());
        assert_eq!(restored.files(file)?, vec![original_file.clone()]);
        let copied = History::file_paths_for_copy(&restored.item(file)?)?;
        assert_eq!(copied, vec![original_file]);
        assert_eq!(
            restored.db.read_connection().lock().query_row(
                "SELECT COUNT(*) FROM settings WHERE key = 'secret_token'",
                [],
                |row| row.get::<_, i64>(0)
            )?,
            0
        );
        assert!(import_legacy_backup(&archive_path, &target).is_err());
        Ok(())
    }

    fn legacy_snapshot(dir: &Path, schema: &str, data: &str) -> Result<PathBuf> {
        let db = dir.join("clipboard.db");
        let conn = Connection::open(&db)?;
        conn.execute_batch(schema)?;
        conn.execute_batch(data)?;
        drop(conn);
        let path = dir.join("ElegantClipboard_backup.zip");
        let mut zip = ZipWriter::new(File::create(&path)?);
        zip.start_file("clipboard.db", SimpleFileOptions::default())?;
        io::copy(&mut File::open(db)?, &mut zip)?;
        zip.start_file("images/photo.png", SimpleFileOptions::default())?;
        zip.write_all(PNG)?;
        zip.finish()?;
        Ok(path)
    }

    #[test]
    fn extended_legacy_zip_restores_named_fields_and_accepts_new_captures() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let schema = crate::database::V1_2_10_SCHEMA
            .replace(
                "file_paths TEXT,",
                "files_valid INTEGER NOT NULL, file_paths TEXT,",
            )
            .replace("semantic_hash TEXT NOT NULL,", "semantic_hash TEXT,");
        let archive = legacy_snapshot(
            temp.path(),
            &schema,
            "
            CREATE INDEX old_validity ON clipboard_items(files_valid);
            INSERT INTO groups (id, name) VALUES (7, 'Work');
            INSERT INTO clipboard_items (id, content_type, text_content, content_hash,
                files_valid, is_pinned, is_favorite, favorite_order, group_id)
                VALUES (21, 'text', 'preserved text', 'a', 1, 1, 1, 5, 7);
            INSERT INTO clipboard_items (id, content_type, image_path, content_hash, files_valid)
                VALUES (22, 'image', 'C:/old/images/photo.png', 'b', 1);
            INSERT INTO settings (key, value) VALUES ('webdav_password', 'obsolete-credential'),
                ('_migration_clipboard_fts', '1'), ('_migration_categories', '1');
        ",
        )?;
        let original = fs::read(&archive)?;
        let target = temp.path().join("restored");
        fs::create_dir(&target)?;
        let report = replace_with_legacy_backup(&archive, &target, &mut |_, _| {})?;
        assert_eq!(report.items.total_items, 2);
        assert_eq!(report.unbundled_images, 0);
        assert_eq!(fs::read(archive)?, original);
        let path = target.join("clipboard.db");
        let history = History::open(path.clone())?;
        let item = history.item(21)?;
        assert_eq!(item.text_content.as_deref(), Some("preserved text"));
        assert_eq!(item.group_id, Some(7));
        assert_eq!(history.groups()?[0].name, "Work");
        assert!(item.is_pinned && item.is_favorite && item.is_favorite_pinned);
        assert_eq!(item.favorite_order, 5);
        assert_eq!(fs::read(history.item(22)?.image_path.unwrap())?, PNG);
        assert!(
            crate::database::SettingsRepository::new(&history.db)
                .get("webdav_password")?
                .is_none()
        );
        let id = history.capture("new capture")?.unwrap();
        drop(history);
        assert_eq!(History::open(path)?.text(id)?, "new capture");
        Ok(())
    }

    #[test]
    fn upgraded_legacy_zip_keeps_notes_and_independent_pins_and_rebuilds_search() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let archive = legacy_snapshot(
            temp.path(),
            crate::database::V1_2_10_SCHEMA,
            "
            CREATE TABLE tags (id INTEGER PRIMARY KEY, name TEXT);
            CREATE TABLE item_tags (item_id INTEGER, tag_id INTEGER);
            ALTER TABLE clipboard_items ADD COLUMN note TEXT;
            ALTER TABLE clipboard_items ADD COLUMN is_favorite_pinned INTEGER DEFAULT 0;
            INSERT INTO clipboard_items (content_type, text_content, content_hash, semantic_hash,
                note, is_favorite, is_pinned, is_favorite_pinned)
                VALUES ('text', 'archived', 'a', 'a', 'searchable note', 1, 1, 0);
        ",
        )?;
        let target = temp.path().join("restored");
        fs::create_dir(&target)?;
        import_legacy_backup(&archive, &target)?;
        let history = History::open(target.join("clipboard.db"))?;
        let rows = history.list("searchable", 10, false)?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].note.as_deref(), Some("searchable note"));
        assert!(rows[0].is_pinned && !rows[0].is_favorite_pinned);
        Ok(())
    }

    #[test]
    fn invalid_extended_zip_does_not_replace_existing_history_or_media() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let target = temp.path().join("active");
        let path = target.join("clipboard.db");
        let history = History::open(path.clone())?;
        let id = history.capture("keep current history")?.unwrap();
        drop(history);
        fs::create_dir_all(target.join("images"))?;
        let photo = target.join("images/photo.png");
        fs::write(&photo, b"current photo")?;
        let archive = legacy_snapshot(
            temp.path(),
            crate::database::V1_2_10_SCHEMA,
            "
            PRAGMA foreign_keys = OFF;
            ALTER TABLE clipboard_items ADD COLUMN files_valid INTEGER;
            INSERT INTO clipboard_items (content_type, content_hash, semantic_hash, group_id)
                VALUES ('text', 'a', 'a', 404);
        ",
        )?;
        assert!(replace_with_legacy_backup(&archive, &target, &mut |_, _| {}).is_err());
        assert_eq!(History::open(path)?.text(id)?, "keep current history");
        assert_eq!(fs::read(photo)?, b"current photo");
        Ok(())
    }

    #[test]
    fn old_zip_rejects_duplicate_database_and_media_without_installing() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source.db");
        let conn = Connection::open(&source)?;
        conn.execute_batch(crate::database::V1_2_10_SCHEMA)?;
        let id = conn.query_row(
            "INSERT INTO clipboard_items (content_type, text_content, content_hash, semantic_hash,
                                          is_pinned, is_favorite)
             VALUES ('text', 'preserved legacy text', 'a', 'a', 1, 1) RETURNING id",
            [],
            |r| r.get::<_, i64>(0),
        )?;
        drop(conn);
        let database = fs::read(source)?;

        let valid = directory.path().join("valid.zip");
        let mut zip = ZipWriter::new(File::create(&valid)?);
        zip.start_file("clipboard.db", SimpleFileOptions::default())?;
        zip.write_all(&database)?;
        for name in ["images/photo.png", "icons/app.ico", "staged/draft.txt"] {
            zip.start_file(name, SimpleFileOptions::default())?;
            zip.write_all(PNG)?;
        }
        zip.finish()?;
        let control = directory.path().join("control");
        fs::create_dir_all(&control)?;
        let report = import_legacy_backup(&valid, &control).context("valid ZIP control failed")?;
        assert_eq!(report.items.total_items, 1);
        let history = History::open(control.join("clipboard.db"))?;
        assert_eq!(history.text(id)?, "preserved legacy text");
        let item = history.item(id)?;
        assert!(item.is_pinned && item.is_favorite_pinned);

        for (index, duplicate) in [
            "clipboard.db",
            "images/photo.png",
            "icons/app.ico",
            "staged/draft.txt",
        ]
        .into_iter()
        .enumerate()
        {
            let archive_path = directory.path().join(format!("duplicate-{index}.zip"));
            let mut zip = ZipWriter::new(File::create(&archive_path)?);
            zip.start_file("clipboard.db", SimpleFileOptions::default())?;
            zip.write_all(&database)?;
            for name in ["images/photo.png", "icons/app.ico", "staged/draft.txt"] {
                zip.start_file(name, SimpleFileOptions::default())?;
                zip.write_all(PNG)?;
            }
            // Rename a same-length placeholder in both ZIP headers: ZipWriter
            // itself rejects duplicate names before writing the archive.
            let placeholder = "Q".repeat(duplicate.len());
            zip.start_file(&placeholder, SimpleFileOptions::default())?;
            zip.write_all(if duplicate == "clipboard.db" {
                &database
            } else {
                PNG
            })?;
            zip.finish()?;
            let mut bytes = fs::read(&archive_path)?;
            let offsets: Vec<_> = bytes
                .windows(placeholder.len())
                .enumerate()
                .filter_map(|(offset, chunk)| (chunk == placeholder.as_bytes()).then_some(offset))
                .collect();
            assert_eq!(offsets.len(), 2);
            for offset in offsets {
                bytes[offset..offset + duplicate.len()].copy_from_slice(duplicate.as_bytes());
            }
            fs::write(&archive_path, bytes)?;
            let mut parsed = ZipArchive::new(File::open(&archive_path)?)?;
            let mut contents = Vec::new();
            parsed.by_name(duplicate)?.read_to_end(&mut contents)?;
            assert_eq!(
                contents.as_slice(),
                if duplicate == "clipboard.db" {
                    database.as_slice()
                } else {
                    PNG
                }
            );
            let target = directory.path().join(format!("restored-{index}"));
            fs::create_dir_all(&target)?;
            let result = import_legacy_backup(&archive_path, &target);
            assert!(result.is_err(), "accepted duplicate {duplicate}");
            assert_eq!(fs::read_dir(&target)?.count(), 0);
        }
        Ok(())
    }

    #[test]
    fn old_zip_rejects_traversal_without_creating_database() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let archive_path = directory.path().join("unsafe.zip");
        let mut zip = ZipWriter::new(File::create(&archive_path)?);
        zip.start_file("images/../outside.png", SimpleFileOptions::default())?;
        zip.write_all(PNG)?;
        zip.finish()?;
        let target = directory.path().join("restored");
        fs::create_dir_all(&target)?;
        assert!(import_legacy_backup(&archive_path, &target).is_err());
        assert!(!target.join("clipboard.db").exists());
        assert!(!target.join("outside.png").exists());
        Ok(())
    }
}

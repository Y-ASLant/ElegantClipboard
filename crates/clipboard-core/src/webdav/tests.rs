use super::*;
use crate::{
    ContentCategory, History,
    database::{ClipboardRepository, Database, NewClipboardItem, SettingsRepository},
    preferences::{NotificationCorner, NotificationPreference, NotificationStyle, Preferences},
};
use anyhow::Result;
use rusqlite::params;
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const LEGACY_ITEMS: &str = r#"[{
    "id": 42, "content_type": "text", "text_content": "legacy note",
    "html_content": null, "rtf_content": null, "image_path": null,
    "file_paths": null, "file_payload": null, "content_hash": "legacy-hash",
    "semantic_hash": "legacy-semantic", "preview": "legacy note", "byte_size": 11,
    "image_width": null, "image_height": null, "is_pinned": true, "is_favorite": true,
    "favorite_order": 2, "sort_order": 9, "created_at": "2025-01-02 03:04:05",
    "updated_at": "2025-02-03 04:05:06", "access_count": 4, "last_accessed_at": null,
    "char_count": 11, "source_app_name": "Editor", "source_app_icon": null, "group_id": 1
}]"#;

fn zip_fixture(entries: &[(&str, &str)]) -> Result<Cursor<Vec<u8>>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for &(name, json) in entries {
        zip.start_file(name, options)?;
        zip.write_all(json.as_bytes())?;
    }
    Ok(zip.finish()?)
}

fn round_trip(archive: &SyncArchive) -> Result<SyncArchive> {
    let mut zip = Cursor::new(Vec::new());
    archive.write(&mut zip)?;
    SyncArchive::read(zip)
}

#[test]
fn legacy_entries_and_new_wire_metadata_are_compatible() -> Result<()> {
    let mut archive = SyncArchive::read(zip_fixture(&[
        ("items.json", LEGACY_ITEMS),
        (
            "media_map.json",
            r#"[{"hash":"icon-hash","ext":"png","media_type":"icon","local_path":"legacy.png","unused":1}]"#,
        ),
    ])?)?;
    let item = &mut archive.items[0];
    assert_eq!(item.created_at, "2025-01-02 03:04:05");
    assert!(item.is_favorite);
    assert!(!item.is_favorite_pinned);
    assert!(item.formats.is_empty());
    assert!(item.note.is_none());
    assert!(item.group_id.is_none());
    assert_eq!(archive.media_map[0].local_path, "legacy.png");
    assert!(archive.media_map[0].device_id.is_empty());
    assert!(archive.media_map[0].file_name.is_empty());
    assert_eq!(archive.media_map[0].size, 0);

    item.group_id = Some(17);
    item.note = Some("remote note".into());
    item.formats = vec!["text/plain".into()];
    item.is_favorite_pinned = true;
    archive.item_groups.insert(42, "Pinned work".into());
    archive.item_groups.insert(88, "Pruned item group".into());
    let mut zip = Cursor::new(Vec::new());
    archive.write(&mut zip)?;
    let mut wire = ZipArchive::new(zip)?;
    let items: serde_json::Value = serde_json::from_reader(wire.by_name("items.json")?)?;
    assert_eq!(items[0].get("group_id"), Some(&serde_json::Value::Null));
    let groups: BTreeMap<i64, String> = serde_json::from_reader(wire.by_name("item_groups.json")?)?;
    assert_eq!(groups, BTreeMap::from([(42, "Pinned work".into())]));
    let archive = SyncArchive::read(wire.into_inner())?;
    assert_eq!(archive.items[0].note.as_deref(), Some("remote note"));
    assert_eq!(archive.items[0].formats, ["text/plain"]);
    assert!(archive.items[0].is_favorite_pinned);
    assert_eq!(archive.item_groups, groups);
    Ok(())
}

fn add_text(
    repo: &ClipboardRepository,
    group_id: Option<i64>,
    hash: &str,
    text: &str,
) -> Result<i64> {
    Ok(repo.insert(NewClipboardItem {
        content_type: ContentType::Text,
        group_id,
        content_hash: hash.into(),
        semantic_hash: hash.into(),
        text_content: Some(text.into()),
        preview: Some(text.into()),
        ..Default::default()
    })?)
}

#[test]
fn imports_by_group_name_and_scoped_hash_without_mutating_existing_items() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let source_db = Database::new(directory.path().join("source.db"))?;
    let dest_db = Database::new(directory.path().join("dest.db"))?;
    let source = History::new(&source_db);
    let dest = History::new(&dest_db);
    let source_work = source.create_group("Work")?.id;
    let source_new = source.create_group("New group")?.id;
    let unrelated = dest.create_group("Unrelated")?.id;
    let dest_work = dest.create_group("Work")?.id;
    assert_eq!((source_work, source_new), (unrelated, dest_work));

    let dest_repo = ClipboardRepository::new(&dest_db);
    let local = add_text(&dest_repo, Some(dest_work), "same-hash", "keep local text")?;
    dest.set_note(local, "keep local note")?;
    dest.set_favorite(local, true)?;
    let local_before = dest.item(local)?;
    let canonical = add_text(&dest_repo, None, "canonical", "local canonical")?;
    dest_db.write_connection().lock().execute(
        "INSERT INTO content_hash_aliases (alias_hash, canonical_hash) VALUES (?1, ?2)",
        params!["alias", "canonical"],
    )?;

    let source_repo = ClipboardRepository::new(&source_db);
    let already_exists = add_text(&source_repo, Some(source_work), "same-hash", "remote text")?;
    assert_eq!(already_exists, local);
    source.set_note(already_exists, "must not overwrite local note")?;
    add_text(
        &source_repo,
        None,
        "same-hash",
        "same hash in the default group",
    )?;
    add_text(&source_repo, None, "alias", "local canonical")?;
    let imported_id = add_text(
        &source_repo,
        Some(source_new),
        "alias",
        "https://example.org",
    )?;
    source.set_note(imported_id, "distinctive needle")?;
    source.set_favorite(imported_id, true)?;
    source.toggle_pin(imported_id, true)?;
    source.toggle_pin(imported_id, false)?;
    source.set_captured_formats(imported_id, &["text/plain".into()])?;
    let sent = source.item(imported_id)?;

    let archive = SyncArchive::snapshot(source_db.path(), &SyncSelection::default())?;
    assert_eq!(dest.merge_webdav(round_trip(&archive)?)?.items, 2);
    assert_eq!(dest.merge_webdav(round_trip(&archive)?)?.items, 0);
    let groups = dest.groups()?;
    let group = groups
        .iter()
        .find(|group| group.name == "New group")
        .unwrap();
    assert_eq!(group.item_count, 1);
    assert!(
        dest.list_in_group("", 10, false, Some(unrelated))?
            .is_empty()
    );
    assert_eq!(dest.list("", 10, false)?.len(), 2);
    assert_eq!(dest.list("canonical", 10, false)?[0].id, canonical);

    let found = dest.list_filtered_in_group(
        "distinctive needle",
        10,
        true,
        Some(group.id),
        ContentCategory::Url,
    )?;
    assert_eq!(found.len(), 1);
    let received = dest.item(found[0].id)?;
    assert_eq!(received.note, sent.note);
    assert_eq!(received.formats, sent.formats);
    assert_eq!(received.created_at, sent.created_at);
    assert_eq!(received.updated_at, sent.updated_at);
    assert!(received.is_favorite && received.is_favorite_pinned && received.is_pinned);
    let local_after = dest.item(local)?;
    assert_eq!(local_after.note, local_before.note);
    assert_eq!(local_after.text_content, local_before.text_content);
    assert_eq!(local_after.sort_order, local_before.sort_order);
    assert_eq!(local_after.favorite_order, local_before.favorite_order);
    assert_eq!(local_after.updated_at, local_before.updated_at);
    Ok(())
}

#[test]
fn an_alias_redirected_by_an_old_editor_cannot_suppress_import_or_capture() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let db = Database::new(directory.path().join("dest.db"))?;
    let dest = History::new(&db);
    let source = History::open(directory.path().join("source.db"))?;
    let edited = dest.capture("edited")?.unwrap();
    let canonical = dest.item(edited)?.content_hash;
    let original = source.capture("before edit")?.unwrap();
    let item = source.item(original)?;
    db.write_connection().lock().execute(
        "INSERT INTO content_hash_aliases (alias_hash, canonical_hash) VALUES (?1, ?2)",
        params![item.content_hash, canonical],
    )?;
    let report = dest.merge_webdav(SyncArchive {
        items: vec![item],
        ..Default::default()
    })?;
    assert_eq!(report.items, 1);
    let imported = dest.list("", 1, false)?[0].id;
    dest.delete(imported)?;
    let captured = dest.capture("before edit")?.unwrap();
    assert_eq!(dest.text(captured)?, "before edit");
    assert_eq!(dest.text(edited)?, "edited");
    Ok(())
}

#[test]
fn item_groups_follow_the_same_name_rules_as_empty_and_local_groups() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let work = history.create_group("Work")?;
    let incoming = |name: &str| -> Result<SyncArchive> {
        let mut archive = SyncArchive::read(zip_fixture(&[("items.json", LEGACY_ITEMS)])?)?;
        archive.item_groups.insert(42, name.into());
        Ok(archive)
    };
    assert_eq!(history.merge_webdav(incoming(" Work ")?)?.items, 1);
    for invalid in ["   ", &"a".repeat(41)] {
        let mut archive = incoming(invalid)?;
        archive.empty_groups.push("Must roll back".into());
        assert!(history.merge_webdav(archive).is_err());
    }
    let groups = history.groups()?;
    assert_eq!(groups.len(), 1);
    assert_eq!((groups[0].id, groups[0].item_count), (work.id, 1));
    Ok(())
}

#[test]
fn passes_only_portable_settings_and_reports_actual_changes() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let db = Database::new(directory.path().join("clipboard.db"))?;
    let history = History::new(&db);
    let settings = SettingsRepository::new(&db);
    let local_only = [
        "webdav_url",
        "webdav_password",
        "webdav_proxy_url",
        "webdav_encryption_passphrase",
        "_credential_store_v1",
        "_credential_webdav_v1",
        "_credential_translation_v1",
        "translate_google_api_key",
        "translate_baidu_secret_key",
        "translate_openai_api_key",
        "translate_openai_responses_api_key",
        "translate_anthropic_api_key",
        "translate_gemini_api_key",
        "translate_proxy_url",
        "translate_deeplx_endpoint",
        "device_id",
        "gpui_run_as_admin",
        "gpui_diagnostics_enabled",
        "gpui_app_filter",
        "gpui_capture_paused",
        "gpui_data_dir",
        "gpui_unknown",
        "_migration_categories",
    ];
    for key in local_only {
        settings.set(key, "local")?;
    }
    settings.set("gpui_theme_mode", "light")?;
    let default_snapshot = SyncArchive::snapshot(db.path(), &SyncSelection::default())?;
    assert!(default_snapshot.settings.is_empty());
    let snapshot = SyncArchive::snapshot(
        db.path(),
        &SyncSelection {
            settings: true,
            ..Default::default()
        },
    )?;
    assert_eq!(
        snapshot.settings,
        BTreeMap::from([("gpui_theme_mode".into(), "light".into())])
    );

    let mut incoming = SyncArchive::default();
    for key in local_only {
        incoming.settings.insert(key.into(), "remote".into());
    }
    incoming
        .settings
        .insert("gpui_theme_mode".into(), "dark".into());
    let raw_settings = serde_json::to_string(&incoming.settings)?;
    let decoded = SyncArchive::read(zip_fixture(&[("settings.json", &raw_settings)])?)?;
    assert_eq!(
        decoded.settings,
        BTreeMap::from([("gpui_theme_mode".into(), "dark".into())])
    );
    let mut written = Cursor::new(Vec::new());
    incoming.write(&mut written)?;
    let mut zip = ZipArchive::new(written)?;
    assert!(zip.index_for_name("items.json").is_none());
    let output: BTreeMap<String, String> = serde_json::from_reader(zip.by_name("settings.json")?)?;
    assert_eq!(output, decoded.settings);
    assert!(history.merge_webdav(incoming)?.settings_changed);
    assert_eq!(settings.get("gpui_theme_mode")?.as_deref(), Some("dark"));
    for key in local_only {
        assert_eq!(settings.get(key)?.as_deref(), Some("local"));
    }
    assert!(!history.merge_webdav(decoded)?.settings_changed);
    let empty = SyncArchive::read(zip_fixture(&[])?)?;
    let report = history.merge_webdav(empty)?;
    assert_eq!(report.items, 0);
    assert!(!report.settings_changed);
    Ok(())
}

#[test]
fn webdav_syncs_notifications_without_overwriting_them_with_invalid_settings() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let db = Database::new(directory.path().join("clipboard.db"))?;
    let history = History::new(&db);
    let preferences = Preferences::new(&db);
    let saved = NotificationPreference {
        enabled: false,
        style: NotificationStyle::Detailed,
        corner_radius: NotificationCorner::Off,
        duration_secs: 2,
        mouse_passthrough: false,
        ..Default::default()
    };
    preferences.set_notifications(saved)?;
    let archive = SyncArchive::snapshot(
        db.path(),
        &SyncSelection {
            settings: true,
            ..Default::default()
        },
    )?;
    preferences.reset_application_settings()?;
    assert!(
        history
            .merge_webdav(round_trip(&archive)?)?
            .settings_changed
    );
    assert_eq!(preferences.notifications()?, saved);

    let mut invalid = SyncArchive::default();
    invalid
        .settings
        .insert("gpui_notifications".into(), r#"{"duration_secs":4}"#.into());
    assert!(!history.merge_webdav(invalid)?.settings_changed);
    assert_eq!(preferences.notifications()?, saved);
    Ok(())
}

#[test]
fn applies_kind_and_settings_selection_both_ways() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let db = Database::new(directory.path().join("clipboard.db"))?;
    let history = History::new(&db);
    let repo = ClipboardRepository::new(&db);
    let media_group = history.create_group("Media")?.id;
    history.create_group("Empty")?;
    repo.insert(NewClipboardItem {
        content_type: ContentType::Image,
        content_hash: "image".into(),
        image_path: Some("not-opened.png".into()),
        group_id: Some(media_group),
        ..Default::default()
    })?;
    repo.insert(NewClipboardItem {
        content_type: ContentType::Files,
        content_hash: "files".into(),
        file_paths: Some(vec!["not-opened.txt".into()]),
        ..Default::default()
    })?;
    let text = repo.insert(NewClipboardItem {
        content_type: ContentType::Html,
        content_hash: "html".into(),
        html_content: Some("<b>Hello</b>".into()),
        ..Default::default()
    })?;
    SettingsRepository::new(&db).set("gpui_theme_mode", "dark")?;
    let selection = SyncSelection {
        images: false,
        files: false,
        settings: false,
        ..Default::default()
    };
    let outgoing = SyncArchive::snapshot(db.path(), &selection)?;
    let mut download = round_trip(&SyncArchive::snapshot(
        db.path(),
        &SyncSelection {
            settings: true,
            ..Default::default()
        },
    )?)?;
    download.apply_selection(&selection);
    for archive in [outgoing, download] {
        assert_eq!(
            archive.items.iter().map(|item| item.id).collect::<Vec<_>>(),
            [text]
        );
        assert!(archive.item_groups.is_empty());
        assert_eq!(archive.empty_groups, ["Empty"]);
        assert!(archive.settings.is_empty());
    }

    let settings_only = SyncSelection {
        text: false,
        images: false,
        files: false,
        settings: true,
        ..SyncSelection::default()
    };
    let outgoing = SyncArchive::snapshot(db.path(), &settings_only)?;
    assert!(outgoing.empty_groups.is_empty());
    let mut incoming = round_trip(&SyncArchive::snapshot(
        db.path(),
        &SyncSelection::default(),
    )?)?;
    incoming.apply_selection(&settings_only);
    assert!(incoming.empty_groups.is_empty());
    Ok(())
}

#[test]
fn snapshot_excludes_uncommitted_history_edits() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let db = Database::new(directory.path().join("clipboard.db"))?;
    let repo = ClipboardRepository::new(&db);
    let id = add_text(&repo, None, "committed", "committed")?;
    let writer = db.write_connection();
    let mut writer = writer.lock();
    let tx = writer.transaction()?;
    tx.execute(
        "UPDATE clipboard_items SET text_content = 'draft' WHERE id = ?1",
        [id],
    )?;

    let archive = SyncArchive::snapshot(db.path(), &SyncSelection::default())?;
    assert_eq!(archive.items[0].text_content.as_deref(), Some("committed"));
    Ok(())
}

#[test]
fn rejects_duplicate_entries_and_malformed_or_oversized_json() -> Result<()> {
    let mut bytes = zip_fixture(&[("items.json", "[]"), ("fake_.json", "[]")])?.into_inner();
    let duplicates: Vec<_> = bytes
        .windows(10)
        .enumerate()
        .filter_map(|(offset, name)| (name == b"fake_.json").then_some(offset))
        .collect();
    assert_eq!(duplicates.len(), 2);
    for offset in duplicates {
        bytes[offset..offset + 10].copy_from_slice(b"items.json");
    }
    assert!(SyncArchive::read(Cursor::new(bytes)).is_err());
    assert!(SyncArchive::read(zip_fixture(&[("items.json", "[]bad")])?).is_err());

    let oversized = format!(r#"{{"gpui_theme_mode":"{}"}}"#, "x".repeat(1024 * 1024));
    let compressed = zip_fixture(&[("settings.json", &oversized)])?;
    assert!(SyncArchive::read(compressed).is_err());
    let archive = SyncArchive {
        settings: BTreeMap::from([("gpui_theme_mode".into(), "x".repeat(1024 * 1024))]),
        ..Default::default()
    };
    assert!(archive.write(Cursor::new(Vec::new())).is_err());
    Ok(())
}

#[test]
fn bad_row_rolls_back_preceding_rows_and_groups() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let db = Database::new(directory.path().join("clipboard.db"))?;
    let history = History::new(&db);
    let mut archive = SyncArchive::read(zip_fixture(&[("items.json", LEGACY_ITEMS)])?)?;
    let mut invalid = archive.items[0].clone();
    invalid.id = 43;
    invalid.sort_order -= 1;
    invalid.content_hash = "different hash".into();
    invalid.formats = vec!["invalid\nformat".into()];
    archive.items.push(invalid);
    archive.empty_groups.push("Empty".into());
    archive.item_groups.insert(42, "Temporary group".into());
    archive.item_groups.insert(43, "Temporary group".into());
    assert!(history.merge_webdav(archive).is_err());
    assert!(history.groups()?.is_empty());
    Ok(())
}

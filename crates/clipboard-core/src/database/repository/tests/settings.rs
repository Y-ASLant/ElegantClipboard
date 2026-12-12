use super::*;

#[test]
fn setting_reads_follow_insert_and_overwrite() {
    let (_dir, db) = temp_db();
    let repo = SettingsRepository::new(&db);
    assert_eq!(repo.get("key").unwrap(), None);
    for value in ["first", "second"] {
        repo.set("key", value).unwrap();
        assert_eq!(repo.get("key").unwrap().as_deref(), Some(value));
    }
}

#[test]
fn clear_user_settings_keeps_migration_markers() {
    let (_dir, db) = temp_db();
    let settings = SettingsRepository::new(&db);
    settings.set("gpui_theme_mode", "dark").unwrap();
    settings.set("_migration_example", "done").unwrap();
    settings.clear_user_settings().unwrap();
    assert!(settings.get("gpui_theme_mode").unwrap().is_none());
    assert_eq!(
        settings.get("_migration_example").unwrap().as_deref(),
        Some("done")
    );
}

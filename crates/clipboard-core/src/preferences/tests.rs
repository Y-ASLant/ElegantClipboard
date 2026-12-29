use super::*;

#[test]
fn theme_persists_and_recovers_unknown_values() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("clipboard.db");
    {
        let db = Database::new(path.clone())?;
        let preferences = Preferences::new(&db);
        assert_eq!(preferences.theme()?, ThemePreference::default());
        for theme in [
            ThemePreference::Light,
            ThemePreference::System,
            ThemePreference::Dark,
        ] {
            preferences.set_theme(theme)?;
            assert_eq!(preferences.theme()?, theme);
        }
    }
    let db = Database::new(path)?;
    let preferences = Preferences::new(&db);
    assert_eq!(preferences.theme()?, ThemePreference::Dark);
    SettingsRepository::new(&db).set(THEME_KEY, "unknown")?;
    assert_eq!(preferences.theme()?, ThemePreference::default());
    Ok(())
}

#[test]
fn theme_color_roundtrips_and_falls_back_on_unknown_values() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let db = Database::new(directory.path().join("clipboard.db"))?;
    let preferences = Preferences::new(&db);
    assert_eq!(preferences.theme_color()?, ThemeColor::default());
    let repository = SettingsRepository::new(&db);
    for (color, stored) in [
        (ThemeColor::Cyan, "cyan"),
        (ThemeColor::VibrantOrange, "orange"),
        (ThemeColor::Rouge, "rouge"),
        (ThemeColor::GoogleBlue, "google_blue"),
        (ThemeColor::Custom([0, 0, 0]), "#000000"),
        (ThemeColor::Custom([0x01, 0x23, 0xab]), "#0123AB"),
        (ThemeColor::Custom([255, 255, 255]), "#FFFFFF"),
    ] {
        preferences.set_theme_color(color)?;
        assert_eq!(repository.get(THEME_COLOR_KEY)?.as_deref(), Some(stored));
        assert_eq!(preferences.theme_color()?, color);
    }
    repository.set(THEME_COLOR_KEY, "#aBcD00")?;
    assert_eq!(
        preferences.theme_color()?,
        ThemeColor::Custom([0xab, 0xcd, 0])
    );
    for invalid in [
        "unknown",
        "112233",
        "#123",
        "#GG0000",
        "#+45678",
        "#12345678",
    ] {
        repository.set(THEME_COLOR_KEY, invalid)?;
        assert_eq!(preferences.theme_color()?, ThemeColor::default());
    }
    Ok(())
}

#[test]
fn hotkey_preference_persists_independently_of_legacy_setting() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("clipboard.db");
    let db = Database::new(path.clone())?;
    let preferences = Preferences::new(&db);
    assert_eq!(preferences.hotkey()?, HotkeyPreference::default());
    SettingsRepository::new(&db).set("global_shortcut", "Ctrl+Alt+V")?;
    assert_eq!(preferences.hotkey()?, HotkeyPreference::default());
    preferences.set_hotkey(HotkeyPreference::Shortcut("Ctrl+Alt+F9".into()))?;
    drop(preferences);
    drop(db);
    let db = Database::new(path)?;
    let preferences = Preferences::new(&db);
    assert_eq!(
        preferences.hotkey()?,
        HotkeyPreference::Shortcut("Ctrl+Alt+F9".into())
    );
    preferences.set_hotkey(HotkeyPreference::Disabled)?;
    assert_eq!(preferences.hotkey()?, HotkeyPreference::Disabled);
    for stored in ["ctrl_shift_v", "alt_c", "ctrl_alt_v", "unknown"] {
        SettingsRepository::new(&db).set(HOTKEY_KEY, stored)?;
        assert_eq!(preferences.hotkey()?, HotkeyPreference::default());
        assert_eq!(
            SettingsRepository::new(&db).get(HOTKEY_KEY)?.as_deref(),
            Some(stored)
        );
    }
    SettingsRepository::new(&db).set(HOTKEY_KEY, "disabled")?;
    assert_eq!(preferences.hotkey()?, HotkeyPreference::Disabled);
    Ok(())
}

#[test]
fn language_survives_restart_and_falls_back_on_unknown_values() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("clipboard.db");
    let db = Database::new(path.clone())?;
    let preferences = Preferences::new(&db);
    assert_eq!(preferences.language()?, LanguagePreference::default());
    preferences.set_language(LanguagePreference::English)?;
    drop(preferences);
    drop(db);

    let db = Database::new(path)?;
    let preferences = Preferences::new(&db);
    assert_eq!(preferences.language()?, LanguagePreference::English);
    SettingsRepository::new(&db).set(LANGUAGE_KEY, "unknown")?;
    assert_eq!(preferences.language()?, LanguagePreference::default());
    Ok(())
}

#[test]
fn paused_capture_survives_restart_and_unknown_values_stay_paused() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("clipboard.db");
    let db = Database::new(path.clone())?;
    let preferences = Preferences::new(&db);
    assert!(!preferences.capture_paused()?);
    preferences.set_capture_paused(true)?;
    drop(preferences);
    drop(db);
    let db = Database::new(path)?;
    let preferences = Preferences::new(&db);
    assert!(preferences.capture_paused()?);
    preferences.set_capture_paused(false)?;
    assert!(!preferences.capture_paused()?);
    SettingsRepository::new(&db).set(CAPTURE_PAUSED_KEY, "unknown")?;
    assert!(preferences.capture_paused()?);
    Ok(())
}

#[test]
fn window_size_persists_and_invalid_values_fall_back() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("clipboard.db");
    let db = Database::new(path.clone())?;
    let preferences = Preferences::new(&db);
    assert_eq!(preferences.window_size()?, None);
    let size = WindowSizePreference::new(900, 700).unwrap();
    preferences.set_window_size(size)?;
    drop(preferences);
    drop(db);

    let db = Database::new(path)?;
    let preferences = Preferences::new(&db);
    assert_eq!(preferences.window_size()?, Some(size));
    for invalid in ["319x700", "900x479", "4097x700", "900x2161", "broken"] {
        SettingsRepository::new(&db).set(WINDOW_SIZE_KEY, invalid)?;
        assert_eq!(preferences.window_size()?, None, "{invalid}");
    }
    SettingsRepository::new(&db).set(WINDOW_SIZE_KEY, "320x480")?;
    assert_eq!(
        preferences.window_size()?,
        WindowSizePreference::new(320, 480)
    );
    SettingsRepository::new(&db).set(WINDOW_SIZE_KEY, "4096x2160")?;
    assert_eq!(
        preferences.window_size()?,
        WindowSizePreference::new(4096, 2160)
    );
    Ok(())
}

#[test]
fn window_behavior_defaults_and_persists_without_restoring_disabled_size() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("clipboard.db");
    let db = Database::new(path.clone())?;
    let preferences = Preferences::new(&db);
    assert!(preferences.persist_window_size()?);
    assert!(!preferences.auto_reset_state()?);
    assert!(!preferences.search_auto_focus()?);
    assert!(preferences.search_auto_clear()?);
    assert!(preferences.paste_close_window()?);
    assert_eq!(preferences.paste_key()?, PasteKeyPreference::CtrlV);
    assert!(preferences.paste_move_to_top()?);
    let size = WindowSizePreference::new(900, 700).unwrap();
    preferences.set_window_size(size)?;
    preferences.set_persist_window_size(false)?;
    preferences.set_auto_reset_state(true)?;
    preferences.set_search_auto_focus(true)?;
    preferences.set_search_auto_clear(false)?;
    preferences.set_paste_close_window(false)?;
    preferences.set_paste_key(PasteKeyPreference::ShiftInsert)?;
    preferences.set_plain_text_paste(true)?;
    preferences.set_paste_move_to_top(false)?;
    assert_eq!(preferences.window_size()?, None);
    drop(preferences);
    drop(db);
    let db = Database::new(path)?;
    let preferences = Preferences::new(&db);
    assert!(!preferences.persist_window_size()?);
    SettingsRepository::new(&db).set(DRAG_AUTO_HIDE_KEY, "invalid")?;
    assert!(!preferences.drag_auto_hide()?);
    assert!(preferences.auto_reset_state()?);
    assert!(preferences.search_auto_focus()?);
    assert!(!preferences.search_auto_clear()?);
    assert!(!preferences.paste_close_window()?);
    assert_eq!(preferences.paste_key()?, PasteKeyPreference::ShiftInsert);
    assert!(preferences.snapshot()?.plain_text_paste);
    SettingsRepository::new(&db).set(PLAIN_TEXT_PASTE_KEY, "invalid")?;
    assert!(!preferences.plain_text_paste()?);
    assert!(!preferences.paste_move_to_top()?);
    preferences.set_persist_window_size(true)?;
    assert_eq!(preferences.window_size()?, None);
    preferences.set_window_size(size)?;
    assert_eq!(preferences.window_size()?, Some(size));
    Ok(())
}

#[test]
fn paste_delivery_mode_defaults_to_controlled_and_persists() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("clipboard.db");
    let db = Database::new(path.clone())?;
    let preferences = Preferences::new(&db);
    assert_eq!(
        preferences.paste_delivery_mode()?,
        PasteDeliveryMode::Controlled
    );
    preferences.set_paste_delivery_mode(PasteDeliveryMode::Rapid)?;
    assert_eq!(preferences.paste_delivery_mode()?, PasteDeliveryMode::Rapid);
    assert_eq!(
        Preferences::new(&Database::new(path)?).paste_delivery_mode()?,
        PasteDeliveryMode::Rapid
    );
    Ok(())
}

#[test]
fn quick_paste_is_opt_in_and_explicit_choice_survives_restart() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("clipboard.db");
    let db = Database::new(path.clone())?;
    let preferences = Preferences::new(&db);
    assert!(!preferences.quick_paste_enabled()?);
    preferences.set_quick_paste_enabled(true)?;
    drop(preferences);
    drop(db);

    let db = Database::new(path.clone())?;
    let preferences = Preferences::new(&db);
    assert!(preferences.quick_paste_enabled()?);
    preferences.set_quick_paste_enabled(false)?;
    drop(preferences);
    drop(db);

    let db = Database::new(path)?;
    assert!(!Preferences::new(&db).quick_paste_enabled()?);
    Ok(())
}

#[test]
fn paste_shortcut_slots_persist_and_invalid_stored_json_uses_defaults() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("clipboard.db");
    let db = Database::new(path.clone())?;
    let preferences = Preferences::new(&db);
    let mut shortcuts = preferences.paste_shortcuts()?;
    assert_slots_unbound(&shortcuts);
    assert_eq!(shortcuts.slot(true, 11), None);
    shortcuts.set_slot(true, 10, "Ctrl+Shift+Z".into())?;
    shortcuts.set_slot(false, 1, "Alt+1".into())?;
    assert!(shortcuts.set_slot(true, 0, String::new()).is_err());
    preferences.set_paste_shortcuts(&shortcuts)?;
    drop(preferences);
    drop(db);
    let db = Database::new(path)?;
    let preferences = Preferences::new(&db);
    assert_eq!(preferences.paste_shortcuts()?, shortcuts);
    SettingsRepository::new(&db).set(PASTE_SHORTCUTS_KEY, "invalid")?;
    assert_slots_unbound(&preferences.paste_shortcuts()?);
    Ok(())
}

fn assert_slots_unbound(shortcuts: &PasteShortcutConfig) {
    for favorite in [false, true] {
        for slot in 1..=10 {
            assert_eq!(shortcuts.slot(favorite, slot), Some(""));
        }
    }
}

#[test]
fn window_position_survives_restart_and_falls_back_on_unknown_values() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("clipboard.db");
    let db = Database::new(path.clone())?;
    let preferences = Preferences::new(&db);
    assert_eq!(
        preferences.window_position()?,
        WindowPositionPreference::default()
    );
    preferences.set_window_position(WindowPositionPreference::ScreenCenter)?;
    drop(preferences);
    drop(db);
    let db = Database::new(path)?;
    let preferences = Preferences::new(&db);
    assert_eq!(
        preferences.window_position()?,
        WindowPositionPreference::ScreenCenter
    );
    preferences.set_window_position(WindowPositionPreference::FixedPosition)?;
    assert_eq!(
        preferences.window_position()?,
        WindowPositionPreference::FixedPosition
    );
    SettingsRepository::new(&db).set(WINDOW_POSITION_KEY, "unknown")?;
    assert_eq!(
        preferences.window_position()?,
        WindowPositionPreference::default()
    );
    Ok(())
}

#[test]
fn reset_application_settings_preserves_history() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = crate::History::open(directory.path().join("clipboard.db"))?;
    let id = history.capture("keep me")?.expect("captured");
    Preferences::new(&history.db).set_theme(ThemePreference::Dark)?;
    assert_eq!(
        Preferences::new(&history.db).theme()?,
        ThemePreference::Dark
    );
    history.reset_application_settings()?;
    assert_eq!(
        Preferences::new(&history.db).theme()?,
        ThemePreference::default()
    );
    assert_eq!(history.item(id)?.text_content.as_deref(), Some("keep me"));
    Ok(())
}

use super::*;
use crate::{preferences::*, retention::RetentionPolicy};
use std::fs;
use zip::ZipArchive;

#[test]
fn backup_roundtrips_all_non_default_preferences() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let history = History::open(dir.path().join("source.db"))?;
    let preferences = Preferences::new(&history.db);
    let mut expected = PreferenceSnapshot {
        theme: ThemePreference::Dark,
        theme_color: ThemeColor::VibrantOrange,
        corner_radius: CornerRadiusPreference::Fixed(12),
        card_corner: CardCornerPreference::Off,
        fonts: FontPreference {
            ui_font: "Segoe UI".into(),
            ui_font_size: 16,
            card_font: "Consolas".into(),
            card_font_size: 15,
            preview_font: String::new(),
            preview_font_size: 13,
        },
        language: LanguagePreference::English,
        global_shortcuts_enabled: false,
        hotkey: HotkeyPreference::Shortcut("Ctrl+Shift+F8".into()),
        panel_keyboard_capture: !preferences.panel_keyboard_capture()?,
        paused: true,
        window_size: Some(WindowSizePreference::new(900, 700).unwrap()),
        persist_window_size: true,
        auto_reset_state: true,
        drag_auto_hide: true,
        search_auto_focus: true,
        search_auto_clear: false,
        paste_close_window: false,
        paste_key: PasteKeyPreference::ShiftInsert,
        plain_text_paste: true,
        paste_move_to_top: false,
        dedup_strategy: DedupStrategy::AlwaysNew,
        restore_clipboard: true,
        sequence_hotkey: "Ctrl+Alt+F9".into(),
        batch_hotkey: "Ctrl+Alt+F10".into(),
        quick_paste_enabled: true,
        paste_delivery_mode: PasteDeliveryMode::Controlled,
        paste_shortcuts: PasteShortcutConfig {
            recent: std::array::from_fn(|index| format!("Ctrl+Shift+F{}", index + 1)),
            favorites: std::array::from_fn(|index| format!("Ctrl+Alt+F{}", index + 1)),
        },
        window_position: WindowPositionPreference::ScreenCenter,
        hover_preview: HoverPreviewPreference {
            image: false,
            text: false,
            files: true,
            expanded_image: true,
            delay_ms: 750,
            position: HoverPreviewPosition::Left,
            zoom_step: 25,
            ..HoverPreviewPreference::default()
        },
        display: DisplayPreference {
            category_tabs: CategoryTabVisibility::default(),
            groups_enabled: false,
            show_paste_target: false,
            show_item_count: false,
            layout_mode: HistoryLayoutMode::List,
            masonry_columns: 2,
            card_density: CardDensity::Spacious,
            card_max_lines: 5,
            large_image: true,
            pin_marker_style: PinMarkerStyle::FoldedCorner,
            action_bar_position: CardActionBarPosition::TopRight,
            show_time: false,
            time_format: TimeFormat::Relative,
            show_char_count: false,
            show_byte_size: false,
            show_source_app: false,
            source_app_display: SourceAppDisplay::Name,
            show_card_number: false,
            show_content_type: false,
            show_image_filename: false,
        },
        audio: AudioPreference {
            copy_enabled: true,
            copy_timing: SoundTiming::AfterSuccess,
            paste_enabled: true,
            paste_timing: SoundTiming::AfterSuccess,
        },
        notifications: NotificationPreference {
            enabled: false,
            copy: false,
            paste: false,
            activity: false,
            errors: false,
            reminders: false,
            startup: false,
            capture: false,
            shortcuts: false,
            deletion: false,
            export: false,
            translation: false,
            updates: false,
            style: NotificationStyle::Detailed,
            position: NotificationPosition::BottomRight,
            corner_radius: NotificationCorner::Card,
            duration_secs: 5,
            mouse_passthrough: false,
        },
        todo: TodoPreference {
            enabled: false,
            density: TodoDensity::Compact,
            show_created: false,
            show_edited: true,
            show_completed: false,
        },
        retention: RetentionPolicy {
            days: 30,
            max_count: 500,
        },
        retention_saved: true,
        monitor_types: MonitorTypesPreference {
            text: true,
            url: false,
            html: false,
            rtf: false,
            image: false,
            files: false,
        },
        capture_formats: CaptureFormatPreference {
            all: true,
            names: vec!["Biff12".into()],
        },
        app_filter: AppFilterPreference {
            enabled: true,
            mode: AppFilterMode::Whitelist,
            rules: vec!["*editor*".into()],
        },
        window_effect: WindowEffectPreference {
            effect: WindowEffect::Frosted,
            opacity: 45,
        },
        diagnostics_enabled: true,
        run_as_admin: cfg!(windows),
        auto_check_update: false,
        onboarding_completed: true,
    };
    preferences.set_theme(expected.theme)?;
    preferences.set_theme_color(expected.theme_color)?;
    preferences.set_corner_radius(expected.corner_radius)?;
    preferences.set_card_corner(expected.card_corner)?;
    preferences.set_fonts(expected.fonts.clone())?;
    preferences.set_language(expected.language)?;
    preferences.set_global_shortcuts_enabled(expected.global_shortcuts_enabled)?;
    preferences.set_hotkey(expected.hotkey.clone())?;
    preferences.set_panel_keyboard_capture(expected.panel_keyboard_capture)?;
    preferences.set_capture_paused(expected.paused)?;
    preferences.set_window_size(expected.window_size.unwrap())?;
    preferences.set_persist_window_size(expected.persist_window_size)?;
    preferences.set_auto_reset_state(expected.auto_reset_state)?;
    preferences.set_drag_auto_hide(expected.drag_auto_hide)?;
    preferences.set_search_auto_focus(expected.search_auto_focus)?;
    preferences.set_search_auto_clear(expected.search_auto_clear)?;
    preferences.set_paste_close_window(expected.paste_close_window)?;
    preferences.set_paste_key(expected.paste_key)?;
    preferences.set_plain_text_paste(expected.plain_text_paste)?;
    preferences.set_paste_move_to_top(expected.paste_move_to_top)?;
    preferences.set_dedup_strategy(expected.dedup_strategy)?;
    preferences.set_restore_clipboard(expected.restore_clipboard)?;
    preferences.set_sequence_paste_hotkey(&expected.sequence_hotkey)?;
    preferences.set_batch_mode_hotkey(&expected.batch_hotkey)?;
    preferences.set_quick_paste_enabled(expected.quick_paste_enabled)?;
    preferences.set_paste_delivery_mode(expected.paste_delivery_mode)?;
    preferences.set_paste_shortcuts(&expected.paste_shortcuts)?;
    preferences.set_window_position(expected.window_position)?;
    preferences.set_hover_preview(expected.hover_preview)?;
    preferences.set_display(expected.display)?;
    preferences.set_audio(expected.audio)?;
    preferences.set_notifications(expected.notifications)?;
    preferences.set_todo_preference(expected.todo)?;
    history.save_retention(expected.retention, true, &dir.path().join("images"))?;
    preferences.set_monitor_types(expected.monitor_types)?;
    preferences.set_capture_formats(expected.capture_formats.clone())?;
    preferences.set_app_filter(&expected.app_filter)?;
    preferences.set_window_effect(expected.window_effect)?;
    preferences.set_diagnostics_enabled(expected.diagnostics_enabled)?;
    preferences.set_run_as_admin(expected.run_as_admin)?;
    preferences.set_auto_check_update(expected.auto_check_update)?;
    preferences.set_onboarding_completed()?;

    // Both a saved size and disabling size persistence must survive a backup.
    for persist_window_size in [true, false] {
        preferences.set_persist_window_size(persist_window_size)?;
        if !persist_window_size {
            expected.persist_window_size = false;
            expected.window_size = None;
        }
        let backup = dir
            .path()
            .join(format!("preferences-{persist_window_size}.zip"));
        history.export_backup(&backup)?;
        let target = dir.path().join(format!("restored-{persist_window_size}"));
        fs::create_dir(&target)?;
        restore_backup(&backup, &target)?;
        let restored = History::open(target.join("clipboard.db"))?;
        assert_eq!(Preferences::new(&restored.db).snapshot()?, expected);
    }
    Ok(())
}

#[test]
fn exported_settings_exclude_unknown_and_obsolete_keys_without_mutating_source() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let history = History::open(dir.path().join("source.db"))?;
    history.db.write_connection().lock().execute_batch(
        "INSERT INTO settings (key, value) VALUES
         ('secret_token', 'private'), ('gpui_toolbar', 'obsolete'),
         ('gpui_hostile_unknown', 'untrusted'),
         ('webdav_password', 'secret-from-an-unmigrated-profile');
         PRAGMA secure_delete = OFF;
         INSERT INTO settings (key, value)
         VALUES ('translate_google_api_key', 'previously-cleared-secret' || hex(zeroblob(8192)));
         DELETE FROM settings WHERE key = 'translate_google_api_key';",
    )?;
    let backup = dir.path().join("preferences.zip");
    history.export_backup(&backup)?;
    let mut archive = ZipArchive::new(File::open(backup)?)?;
    let snapshot_path = dir.path().join("snapshot.db");
    io::copy(
        &mut archive.by_name("clipboard.db")?,
        &mut File::create(&snapshot_path)?,
    )?;
    let snapshot_bytes = std::fs::read(&snapshot_path)?;
    for secret in [
        "secret-from-an-unmigrated-profile",
        "previously-cleared-secret",
    ] {
        assert!(
            !snapshot_bytes
                .windows(secret.len())
                .any(|w| w == secret.as_bytes())
        );
    }
    let snapshot = Connection::open(snapshot_path)?;
    let unknown_count = |connection: &Connection| -> rusqlite::Result<i64> {
        connection.query_row(
            "SELECT COUNT(*) FROM settings
             WHERE key IN ('secret_token', 'gpui_toolbar', 'gpui_hostile_unknown')",
            [],
            |row| row.get(0),
        )
    };
    assert_eq!(unknown_count(&snapshot)?, 0);
    assert_eq!(unknown_count(&history.db.read_connection().lock())?, 3);
    Ok(())
}

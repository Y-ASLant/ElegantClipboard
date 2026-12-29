use super::*;
use rusqlite::{Connection, params_from_iter};
use std::sync::LazyLock;

// Remote downloads must not change device state, capture policy, system
// integration, retention, or the next connection's credentials and destination.
pub(crate) const WEBDAV_KEYS: &[&str] = &[
    THEME_KEY,
    THEME_COLOR_KEY,
    CORNER_RADIUS_KEY,
    CARD_CORNER_KEY,
    LANGUAGE_KEY,
    AUTO_RESET_STATE_KEY,
    SEARCH_AUTO_FOCUS_KEY,
    SEARCH_AUTO_CLEAR_KEY,
    HOVER_PREVIEW_KEY,
    DISPLAY_KEY,
    FONT_KEY,
    AUDIO_KEY,
    NOTIFICATIONS_KEY,
    TODO_KEY,
    WINDOW_EFFECT_KEY,
];

pub(crate) fn valid_webdav_value(key: &str, value: &str) -> bool {
    key != NOTIFICATIONS_KEY
        || serde_json::from_str::<NotificationPreference>(value).is_ok_and(|pref| pref.valid())
}

// Only consumed preferences belong in portable backups.
// A gpui_ prefix alone does not authorize an obsolete or unknown key.
const BACKUP_KEYS: &[&str] = &[
    THEME_KEY,
    THEME_COLOR_KEY,
    CORNER_RADIUS_KEY,
    CARD_CORNER_KEY,
    LANGUAGE_KEY,
    GLOBAL_SHORTCUTS_KEY,
    HOTKEY_KEY,
    PANEL_KEYBOARD_CAPTURE_KEY,
    CAPTURE_PAUSED_KEY,
    WINDOW_SIZE_KEY,
    PERSIST_WINDOW_SIZE_KEY,
    AUTO_RESET_STATE_KEY,
    DRAG_AUTO_HIDE_KEY,
    SEARCH_AUTO_FOCUS_KEY,
    SEARCH_AUTO_CLEAR_KEY,
    PASTE_CLOSE_WINDOW_KEY,
    PASTE_KEY_KEY,
    PLAIN_TEXT_PASTE_KEY,
    PASTE_MOVE_TO_TOP_KEY,
    QUICK_PASTE_ENABLED_KEY,
    PASTE_DELIVERY_MODE_KEY,
    PASTE_SHORTCUTS_KEY,
    WINDOW_POSITION_KEY,
    HOVER_PREVIEW_KEY,
    DISPLAY_KEY,
    FONT_KEY,
    MONITOR_TYPES_KEY,
    CAPTURE_FORMATS_KEY,
    APP_FILTER_KEY,
    ONBOARDING_COMPLETED_KEY,
    AUDIO_KEY,
    NOTIFICATIONS_KEY,
    TODO_KEY,
    WINDOW_EFFECT_KEY,
    RETENTION_KEY,
    DEDUP_STRATEGY_KEY,
    RESTORE_CLIPBOARD_KEY,
    SEQUENCE_HOTKEY_KEY,
    BATCH_HOTKEY_KEY,
    DIAGNOSTICS_KEY,
    RUN_AS_ADMIN_KEY,
    AUTO_CHECK_UPDATE_KEY,
];

pub(crate) fn prune_non_gpui_settings(connection: &Connection) -> Result<()> {
    static SQL: LazyLock<String> = LazyLock::new(|| {
        // Keep one-shot data-migration markers (`_migration_*`) so restores/imports do not replay them.
        let mut sql = String::from(
            "DELETE FROM settings WHERE key NOT LIKE '\\_migration%' ESCAPE '\\' AND key NOT IN (",
        );
        for index in 0..BACKUP_KEYS.len() {
            if index > 0 {
                sql.push(',');
            }
            sql.push('?');
        }
        sql.push(')');
        sql
    });
    connection.execute(&SQL, params_from_iter(BACKUP_KEYS.iter()))?;
    Ok(())
}

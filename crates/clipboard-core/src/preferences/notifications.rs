use super::{NOTIFICATIONS_KEY, Preferences};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationStyle {
    System,
    #[default]
    Compact,
    Detailed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationPosition {
    TopLeft,
    #[default]
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationCorner {
    #[default]
    System,
    Card,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationPreference {
    pub enabled: bool,
    pub copy: bool,
    pub paste: bool,
    pub activity: bool,
    pub errors: bool,
    pub reminders: bool,
    pub startup: bool,
    pub capture: bool,
    pub shortcuts: bool,
    pub deletion: bool,
    pub export: bool,
    pub translation: bool,
    pub updates: bool,
    pub style: NotificationStyle,
    pub position: NotificationPosition,
    pub corner_radius: NotificationCorner,
    pub duration_secs: u8,
    pub mouse_passthrough: bool,
}

impl Default for NotificationPreference {
    fn default() -> Self {
        Self {
            enabled: true,
            copy: false,
            paste: true,
            activity: true,
            errors: true,
            reminders: true,
            startup: false,
            capture: false,
            shortcuts: false,
            deletion: false,
            export: false,
            translation: false,
            updates: false,
            style: NotificationStyle::default(),
            position: NotificationPosition::default(),
            corner_radius: NotificationCorner::default(),
            duration_secs: 3,
            mouse_passthrough: true,
        }
    }
}

impl NotificationPreference {
    pub(super) fn valid(&self) -> bool {
        matches!(self.duration_secs, 2 | 3 | 5)
    }
}

impl Preferences {
    pub fn notifications(&self) -> Result<NotificationPreference> {
        self.read_json(NOTIFICATIONS_KEY, NotificationPreference::valid)
    }

    pub fn set_notifications(&self, preference: NotificationPreference) -> Result<()> {
        ensure!(preference.valid(), "通知显示时长须为 2、3 或 5 秒");
        self.write_json(NOTIFICATIONS_KEY, &preference)
    }
}

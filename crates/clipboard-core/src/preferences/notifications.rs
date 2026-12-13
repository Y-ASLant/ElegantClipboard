use super::{NOTIFICATIONS_KEY, Preferences};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationStyle {
    #[default]
    System,
    Compact,
    Detailed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationPosition {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    #[default]
    BottomRight,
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
    pub style: NotificationStyle,
    pub position: NotificationPosition,
    pub duration_secs: u8,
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
            style: NotificationStyle::default(),
            position: NotificationPosition::default(),
            duration_secs: 3,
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

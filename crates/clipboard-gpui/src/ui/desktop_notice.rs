use super::*;
use clipboard_core::preferences::{NotificationPreference, NotificationStyle};

/// Detached editors can report errors while the main view is already borrowed.
/// Publish only acknowledged settings, never an in-flight change.
pub(super) struct DesktopNotices(pub(super) NotificationPreference);

impl Global for DesktopNotices {}

impl DesktopNotices {
    pub(super) fn new(mut settings: NotificationPreference, language: LanguagePreference) -> Self {
        if crate::capabilities::positioning_unavailable_reason(language).is_some() {
            settings.style = NotificationStyle::System;
        }
        Self(settings)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Notice {
    Copy,
    Paste,
    Activity,
    Error,
    Reminder(LanguagePreference),
    Startup,
    Capture,
    Shortcuts,
    Deletion,
    Export,
    Translation,
    Updates,
    Preview,
}

impl Notice {
    fn enabled(self, settings: NotificationPreference) -> bool {
        settings.enabled
            && match self {
                Self::Copy => settings.copy,
                Self::Paste => settings.paste,
                Self::Activity => settings.activity,
                Self::Error => settings.errors,
                Self::Reminder(_) => settings.reminders,
                Self::Startup => settings.startup,
                Self::Capture => settings.capture,
                Self::Shortcuts => settings.shortcuts,
                Self::Deletion => settings.deletion,
                Self::Export => settings.export,
                Self::Translation => settings.translation,
                Self::Updates => settings.updates,
                Self::Preview => true,
            }
    }

    pub(super) fn show_desktop_notice(self, message: impl Into<String>, cx: &App) {
        let settings = cx.global::<DesktopNotices>().0;
        if !self.enabled(settings) {
            return;
        }
        let message = message.into();
        if message.is_empty() {
            return;
        }
        let title = match self {
            Self::Reminder(language) => tr(language, "待办提醒", "TODO reminder"),
            _ => "ElegantClipboard",
        };
        if settings.style != NotificationStyle::System {
            desktop_popup::show(self, title, message, settings, cx);
            return;
        }
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = clipboard_platform::notification::show(title, &message) {
                    tracing::error!(%error, "Sending system notification failed");
                }
            })
            .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{LanguagePreference, Notice, NotificationPreference};

    #[test]
    fn muting_success_keeps_errors_and_reminders_but_master_mutes_everything() {
        let reminder = Notice::Reminder(LanguagePreference::Chinese);
        let mut settings = NotificationPreference {
            enabled: true,
            copy: false,
            paste: false,
            activity: false,
            errors: true,
            reminders: true,
            export: false,
            translation: false,
            ..Default::default()
        };
        assert!(!Notice::Copy.enabled(settings));
        assert!(!Notice::Paste.enabled(settings));
        assert!(!Notice::Activity.enabled(settings));
        assert!(Notice::Error.enabled(settings));
        assert!(reminder.enabled(settings));
        assert!(Notice::Preview.enabled(settings));
        settings.copy = true;
        settings.errors = false;
        assert!(Notice::Copy.enabled(settings));
        assert!(!Notice::Paste.enabled(settings));
        assert!(!Notice::Error.enabled(settings));
        assert!(reminder.enabled(settings));
        settings.translation = true;
        assert!(Notice::Translation.enabled(settings));
        assert!(!Notice::Activity.enabled(settings));
        assert!(!Notice::Export.enabled(settings));
        settings.enabled = false;
        assert!(!Notice::Translation.enabled(settings));
        assert!(!Notice::Copy.enabled(settings));
        assert!(!reminder.enabled(settings));
        assert!(!Notice::Preview.enabled(settings));
    }
}

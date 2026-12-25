use super::super::Notice;
use std::time::Instant;

#[derive(Clone, Copy)]
pub(super) enum Priority {
    Idle,
    Protected {
        generation: u64,
        // The display interval starts at playback, not at the request.
        deadline: Option<Instant>,
    },
}

impl Priority {
    pub(super) fn opening(notice: Notice, generation: u64) -> Self {
        match notice {
            Notice::Error | Notice::Reminder(_) => Self::Protected {
                generation,
                deadline: None,
            },
            _ => Self::Idle,
        }
    }

    pub(super) fn allows(self, notice: Notice, now: Instant) -> bool {
        match self {
            Self::Idle => true,
            Self::Protected { deadline, .. } => {
                matches!(
                    notice,
                    Notice::Error | Notice::Reminder(_) | Notice::Preview
                ) || deadline.is_some_and(|end| now >= end)
            }
        }
    }

    pub(super) fn started(mut self, generation: u64, end: Instant) -> Self {
        if let Self::Protected {
            generation: current,
            ref mut deadline,
            ..
        } = self
            && current == generation
        {
            *deadline = Some(end);
        }
        self
    }

    pub(super) fn closed(self, generation: u64) -> Self {
        match self {
            Self::Protected {
                generation: current,
                ..
            } if current == generation => Self::Idle,
            _ => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::LanguagePreference;
    use std::time::Duration;

    #[test]
    fn opening_and_renewed_errors_hold_until_their_own_playback_deadline() {
        let now = Instant::now();
        let first_end = now + Duration::from_secs(4);
        let error = Priority::opening(Notice::Error, 1);
        assert!(!error.allows(Notice::Copy, first_end));
        let error = error.started(1, first_end);
        assert!(error.allows(Notice::Error, now));
        let renewed = Priority::opening(Notice::Error, 2)
            .started(1, first_end)
            .closed(1);
        assert!(!renewed.allows(Notice::Paste, first_end));
        let end = first_end + Duration::from_secs(3);
        let renewed = renewed.started(2, end).closed(1);
        let before = end - Duration::from_nanos(1);
        assert!(!renewed.allows(Notice::Activity, before));
        assert!(renewed.allows(Notice::Copy, end));
        assert!(renewed.closed(2).allows(Notice::Copy, before));
    }

    #[test]
    fn important_notices_and_explicit_preview_can_interrupt_success_feedback() {
        let now = Instant::now();
        let reminder = Notice::Reminder(LanguagePreference::English);
        let ordinary = Priority::opening(Notice::Copy, 1);
        assert!(ordinary.allows(Notice::Error, now));
        assert!(ordinary.allows(Notice::Activity, now));
        let error = Priority::opening(Notice::Error, 2);
        assert!(error.allows(reminder, now));
        assert!(error.allows(Notice::Preview, now));
        let pending = Priority::opening(reminder, 3);
        assert!(pending.allows(Notice::Error, now));
        assert!(!pending.allows(Notice::Copy, now));
    }
}

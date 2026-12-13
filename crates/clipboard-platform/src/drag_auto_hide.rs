use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default)]
pub(crate) enum AutoHide {
    #[default]
    Visible,
    OutsideSince(Instant),
    Hidden,
}

impl AutoHide {
    /// Report only visibility transitions. A pending drop can take arbitrarily
    /// long: after mouse-up keep the panel as-is until the native outcome.
    pub(crate) fn observe(&mut self, outside: bool, held: bool, now: Instant) -> Option<bool> {
        if !outside {
            let hidden = matches!(self, Self::Hidden);
            *self = Self::Visible;
            return hidden.then_some(false);
        }
        if !held {
            return None;
        }
        match self {
            Self::Visible => *self = Self::OutsideSince(now),
            Self::OutsideSince(since)
                if now.duration_since(*since) >= Duration::from_millis(500) =>
            {
                *self = Self::Hidden;
                return Some(true);
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reentry_restarts_dwell_and_restores_even_on_simultaneous_release() {
        let start = Instant::now();
        let mut panel = AutoHide::default();
        let mut observe =
            |ms, outside, held| panel.observe(outside, held, start + Duration::from_millis(ms));
        assert_eq!(observe(0, true, true), None);
        assert_eq!(observe(490, false, true), None);
        assert_eq!(observe(510, true, true), None);
        assert_eq!(observe(1009, true, true), None);
        assert_eq!(observe(1010, true, true), Some(true));
        assert_eq!(observe(1500, true, true), None);
        assert_eq!(observe(1600, false, false), Some(false));
    }

    #[test]
    fn waiting_for_drop_confirmation_does_not_start_or_reverse_hiding() {
        let start = Instant::now();
        let mut panel = AutoHide::default();
        panel.observe(true, true, start);
        let mut already_hidden = panel;
        let later = start + Duration::from_secs(1);
        assert_eq!(already_hidden.observe(true, true, later), Some(true));
        assert_eq!(panel.observe(true, false, later), None);
        assert_eq!(already_hidden.observe(true, false, later), None);
        assert!(matches!(already_hidden, AutoHide::Hidden));
    }
}

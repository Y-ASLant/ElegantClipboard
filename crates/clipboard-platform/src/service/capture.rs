use super::{
    Command, Event,
    queue::{CaptureFeedback, CommandQueue},
    read_content::ClipboardSnapshot,
};
use crate::sequence::current_sequence;
use anyhow::{Result, anyhow, bail};
use clipboard_core::preferences::CaptureFormatPreference;
use clipboard_rs::{ClipboardContext, ClipboardHandler};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    thread,
    time::Instant,
};

const SEQUENCE_OBSERVATION_LIMIT: usize = 32;

pub(super) fn uses_content_identity(clipboard: &ClipboardContext) -> bool {
    #[cfg(target_os = "linux")]
    {
        matches!(clipboard, ClipboardContext::Wayland(_))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = clipboard;
        false
    }
}

#[derive(Default)]
pub(super) struct CaptureState {
    pub(super) paused: bool,
    pub(super) ignored_sequence: u32,
    last_sequence: u32,
    pub(super) formats: CaptureFormatPreference,
    sequence_observations: VecDeque<(u32, Instant)>,
}

impl CaptureState {
    pub(super) fn new(paused: bool, formats: CaptureFormatPreference) -> Self {
        Self {
            paused,
            formats,
            ..Default::default()
        }
    }

    fn sample_sequence(&mut self, clipboard: &ClipboardContext) -> Result<u32> {
        let sequence = current_sequence(clipboard)?;
        if cfg!(target_os = "macos") {
            self.observe_pasteboard_count(sequence);
            Ok(sequence)
        } else {
            checked_sequence(sequence)
        }
    }

    // After a pboard restart the counter may already be nonzero by the next poll.
    fn observe_pasteboard_count(&mut self, count: u32) {
        if count < self.last_sequence || count < self.ignored_sequence {
            self.last_sequence = 0;
            self.ignored_sequence = 0;
            self.sequence_observations.clear();
        }
        if self.paused {
            self.last_sequence = count;
        }
    }

    #[cfg(any(unix, test))]
    pub(super) fn record_write(&mut self, sequence: u32, content_identity: bool) {
        #[cfg(target_os = "macos")]
        if sequence != 0 {
            self.observe_pasteboard_count(sequence);
        }
        self.ignored_sequence = sequence;
        // Wayland may never poll the intermediate B in A → self-write B → A.
        if content_identity && sequence != 0 {
            self.last_sequence = sequence;
        }
    }

    pub(super) fn set_baseline(&mut self, sequence: u32, content_identity: bool) {
        #[cfg(target_os = "macos")]
        self.observe_pasteboard_count(sequence);
        self.last_sequence = sequence;
        // An identical payload can be copied again after any intervening change.
        if content_identity && sequence != self.ignored_sequence {
            self.ignored_sequence = 0;
        }
    }

    fn note_sequence_observation(&mut self, sequence: u32, at: Instant) {
        if let Some(index) = self
            .sequence_observations
            .iter()
            .position(|(known, _)| *known == sequence)
        {
            self.sequence_observations.remove(index);
        }
        self.sequence_observations.push_back((sequence, at));
        while self.sequence_observations.len() > SEQUENCE_OBSERVATION_LIMIT {
            self.sequence_observations.pop_front();
        }
    }

    pub(super) fn sequence_observed_at(&self, sequence: u32) -> Option<Instant> {
        self.sequence_observations
            .iter()
            .rev()
            .find_map(|(known, at)| (*known == sequence).then_some(*at))
    }
}

pub(super) fn lock_capture_state(
    state: &Mutex<CaptureState>,
) -> Result<std::sync::MutexGuard<'_, CaptureState>> {
    state.lock().map_err(|_| anyhow!("剪贴板状态异常"))
}

pub(super) struct WatchHandler {
    pub(super) clipboard: ClipboardContext,
    pub(super) startup_sequence: Option<u32>,
    pub(super) state: Arc<Mutex<CaptureState>>,
    pub(super) commands: Arc<CommandQueue>,
    pub(super) events: async_channel::Sender<Event>,
    pub(super) feedback: Arc<CaptureFeedback>,
}

impl ClipboardHandler for WatchHandler {
    fn on_clipboard_change(&mut self) {
        if let Err(error) = self.read_change() {
            self.feedback.error(error.to_string());
        }
        self.feedback.flush(&self.events);
    }
}

fn checked_sequence(sequence: u32) -> Result<u32> {
    if sequence == 0 {
        bail!("无法确认剪贴板序列号，本次复制未保存");
    }
    Ok(sequence)
}

fn read_stable_capture(
    state: &mut CaptureState,
    mut sequence: impl FnMut(&mut CaptureState) -> Result<u32>,
    mut read: impl FnMut(&CaptureFormatPreference) -> Result<ClipboardSnapshot>,
) -> Result<Option<(u32, ClipboardSnapshot)>> {
    for _ in 0..4 {
        let before = sequence(state)?;
        if state.paused || before == state.ignored_sequence || before == state.last_sequence {
            return Ok(None);
        }
        let snapshot = read(&state.formats);
        // A failed post-read sample cannot confirm the snapshot. Retry the whole read.
        if sequence(state).is_ok_and(|after| after == before) {
            return snapshot.map(|snapshot| Some((before, snapshot)));
        }
        thread::yield_now();
    }
    bail!("读取过程中剪贴板持续变化，本次复制未保存，请重新复制")
}

impl WatchHandler {
    pub(super) fn read_change(&self) -> Result<()> {
        let observed_at = Instant::now();
        // Keep our own writes serialized with the entire snapshot, including retries.
        let mut state = lock_capture_state(&self.state)?;
        // macOS must still sample the counter to detect a restart during pause.
        #[cfg(not(target_os = "macos"))]
        if state.paused {
            return Ok(());
        }
        let Some((sequence, snapshot)) = read_stable_capture(
            &mut state,
            |state| state.sample_sequence(&self.clipboard),
            |formats| super::read_formats::read_clipboard(&self.clipboard, formats),
        )?
        else {
            return Ok(());
        };
        let content_identity = uses_content_identity(&self.clipboard);
        state.note_sequence_observation(sequence, observed_at);
        if let Some(content) = snapshot.content {
            // Only Wayland takes its startup baseline from the first payload.
            let startup = state.last_sequence == 0
                && (content_identity || self.startup_sequence == Some(sequence));
            self.commands.try_send(Command::ObservedCapture {
                sequence,
                content,
                source: snapshot.source,
                extra: snapshot.extra,
                formats: snapshot.formats,
                deferred: true,
                silent: startup || snapshot.warning.is_some(),
            })?;
        }
        state.set_baseline(sequence, content_identity);
        drop(state);
        if let Some(warning) = snapshot.warning {
            self.feedback.status(warning.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CapturedClipboard, source_app};

    fn rich_snapshot(label: &str) -> ClipboardSnapshot {
        ClipboardSnapshot {
            content: Some(CapturedClipboard::Rich {
                html: Some(format!("<b>{label}</b>")),
                rtf: Some(format!("{{\\rtf1 {label}}}").into_bytes()),
                text: Some(label.into()),
            }),
            source: Some(source_app::SourceApp {
                name: label.into(),
                executable: None,
                detail: None,
            }),
            warning: None,
            extra: Vec::new(),
            formats: vec![format!("native/{label}")],
        }
    }

    #[test]
    fn changed_clipboard_retries_all_formats_and_source_together() -> Result<()> {
        let mut sequences = [1, 2, 2, 2].into_iter();
        let mut reads = 0;
        let (sequence, snapshot) = read_stable_capture(
            &mut CaptureState::default(),
            |_| Ok(sequences.next().unwrap()),
            |_| {
                reads += 1;
                Ok(rich_snapshot(if reads == 1 { "mixed" } else { "stable" }))
            },
        )?
        .unwrap();
        assert_eq!(reads, 2);
        assert_eq!(sequence, 2);
        assert_eq!(snapshot.source.unwrap().name, "stable");
        assert_eq!(snapshot.formats, ["native/stable"]);
        let Some(CapturedClipboard::Rich { html, rtf, text }) = snapshot.content else {
            panic!("expected rich snapshot");
        };
        assert_eq!(html.as_deref(), Some("<b>stable</b>"));
        assert_eq!(rtf.as_deref(), Some(b"{\\rtf1 stable}".as_slice()));
        assert_eq!(text.as_deref(), Some("stable"));
        Ok(())
    }

    #[test]
    fn changed_clipboard_retries_a_read_error_but_stable_errors_are_reported() -> Result<()> {
        let mut sequences = [1, 2, 2, 2].into_iter();
        let mut reads = 0;
        assert!(
            read_stable_capture(
                &mut CaptureState::default(),
                |_| Ok(sequences.next().unwrap()),
                |_| {
                    reads += 1;
                    if reads == 1 {
                        bail!("old clipboard disappeared");
                    }
                    Ok(rich_snapshot("new"))
                },
            )?
            .is_some()
        );
        let result = read_stable_capture(
            &mut CaptureState::default(),
            |_| Ok(3),
            |_| bail!("stable read failure"),
        );
        assert_eq!(result.err().unwrap().to_string(), "stable read failure");
        Ok(())
    }

    #[test]
    fn continuously_changing_clipboard_is_rejected_after_bounded_retries() {
        let mut sequence = 0;
        let mut reads = 0;
        let result = read_stable_capture(
            &mut CaptureState::default(),
            |_| {
                sequence += 1;
                Ok(sequence)
            },
            |_| {
                reads += 1;
                Ok(rich_snapshot("unstable"))
            },
        );
        assert!(result.is_err());
        assert_eq!(reads, 4);
    }

    #[test]
    fn paused_duplicate_self_written_and_unknown_sequences_are_not_read() {
        for mut state in [
            CaptureState {
                paused: true,
                ..Default::default()
            },
            CaptureState {
                last_sequence: 7,
                ..Default::default()
            },
            CaptureState {
                ignored_sequence: 7,
                ..Default::default()
            },
        ] {
            assert!(
                read_stable_capture(&mut state, |_| Ok(7), |_| panic!("must not read"))
                    .unwrap()
                    .is_none()
            );
        }
        assert!(
            read_stable_capture(
                &mut CaptureState::default(),
                |_| checked_sequence(0),
                |_| panic!("must not read"),
            )
            .is_err()
        );
    }

    fn poll_pasteboard(state: &mut CaptureState, count: u32) -> Result<Option<u32>> {
        let capture = read_stable_capture(
            state,
            |state| {
                state.observe_pasteboard_count(count);
                Ok(count)
            },
            |_| Ok(rich_snapshot("copy")),
        )?;
        Ok(capture.map(|(sequence, _)| {
            state.set_baseline(sequence, false);
            sequence
        }))
    }

    #[test]
    fn pasteboard_skips_startup_contents_but_captures_the_first_change_once() -> Result<()> {
        for initial in [0, 7] {
            let mut state = CaptureState::default();
            state.set_baseline(initial, false);
            assert_eq!(poll_pasteboard(&mut state, initial)?, None);
            assert_eq!(poll_pasteboard(&mut state, initial + 1)?, Some(initial + 1));
            assert_eq!(poll_pasteboard(&mut state, initial + 1)?, None);
            assert_eq!(poll_pasteboard(&mut state, initial + 4)?, Some(initial + 4));
        }
        Ok(())
    }

    #[test]
    fn pasteboard_restart_releases_reused_counts_even_if_zero_was_missed() -> Result<()> {
        for saw_zero in [false, true] {
            let mut state = CaptureState::default();
            state.record_write(1, false);
            state.set_baseline(9, false);
            state.note_sequence_observation(9, Instant::now());
            if saw_zero {
                assert_eq!(poll_pasteboard(&mut state, 0)?, None);
            }
            assert_eq!(poll_pasteboard(&mut state, 1)?, Some(1));
            assert_eq!(state.sequence_observed_at(9), None);
            assert_eq!(poll_pasteboard(&mut state, 1)?, None);
        }
        Ok(())
    }

    #[test]
    fn paused_pasteboard_consumes_reset_and_suppresses_only_the_paused_copy() -> Result<()> {
        let mut state = CaptureState::default();
        state.record_write(2, false);
        state.paused = true;
        assert_eq!(poll_pasteboard(&mut state, 0)?, None);
        assert_eq!(poll_pasteboard(&mut state, 1)?, None);
        state.paused = false;
        assert_eq!(poll_pasteboard(&mut state, 1)?, None);
        assert_eq!(poll_pasteboard(&mut state, 2)?, Some(2));
        Ok(())
    }

    #[test]
    fn pasteboard_read_failure_does_not_consume_the_new_generation() -> Result<()> {
        let mut state = CaptureState::default();
        state.set_baseline(9, false);
        let failed = read_stable_capture(
            &mut state,
            |state| {
                state.observe_pasteboard_count(1);
                Ok(1)
            },
            |_| bail!("temporarily unavailable"),
        );
        assert!(failed.is_err());
        assert_eq!(poll_pasteboard(&mut state, 1)?, Some(1));
        Ok(())
    }

    #[test]
    fn wayland_recaptures_both_payloads_after_an_intervening_self_write() -> Result<()> {
        for poll_own_write in [false, true] {
            let mut state = CaptureState::default();
            state.set_baseline(10, true);
            state.record_write(20, true);
            if poll_own_write {
                assert!(
                    read_stable_capture(&mut state, |_| Ok(20), |_| panic!("self write"))?
                        .is_none()
                );
            }
            for sequence in [10, 20] {
                let captured = read_stable_capture(
                    &mut state,
                    |_| Ok(sequence),
                    |_| Ok(rich_snapshot("user")),
                )?;
                let (observed, _) = captured.expect("user copy must be captured");
                state.set_baseline(observed, true);
                assert!(
                    read_stable_capture(&mut state, |_| Ok(sequence), |_| panic!("duplicate"))?
                        .is_none()
                );
            }
        }
        Ok(())
    }

    #[test]
    fn generation_based_capture_keeps_the_last_observation_and_own_write_distinct() -> Result<()> {
        let mut state = CaptureState::default();
        state.set_baseline(10, false);
        state.record_write(20, false);
        for sequence in [10, 20] {
            assert!(
                read_stable_capture(&mut state, |_| Ok(sequence), |_| panic!("duplicate"))?
                    .is_none()
            );
        }
        assert!(
            read_stable_capture(&mut state, |_| Ok(21), |_| Ok(rich_snapshot("new")))?.is_some()
        );
        Ok(())
    }

    #[test]
    fn sequence_observations_keep_latest_time_within_bounded_history() {
        let mut state = CaptureState::default();
        let start = Instant::now();
        state.note_sequence_observation(7, start);
        state.note_sequence_observation(8, start + std::time::Duration::from_millis(1));
        state.note_sequence_observation(7, start + std::time::Duration::from_millis(2));
        assert_eq!(
            state.sequence_observed_at(7),
            Some(start + std::time::Duration::from_millis(2))
        );
        for sequence in 100..150 {
            state.note_sequence_observation(sequence, start);
        }
        assert!(state.sequence_observations.len() <= SEQUENCE_OBSERVATION_LIMIT);
        assert_eq!(state.sequence_observed_at(7), None);
    }
}

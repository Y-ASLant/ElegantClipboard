use super::{
    Command, Event,
    queue::{CaptureFeedback, CommandQueue},
    read_content::ClipboardSnapshot,
};
use crate::sequence::current_sequence;
use anyhow::{Result, anyhow, bail};
use clipboard_rs::{ClipboardContext, ClipboardHandler};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    thread,
    time::Instant,
};

const SEQUENCE_OBSERVATION_LIMIT: usize = 32;

#[derive(Default)]
pub(super) struct CaptureState {
    pub(super) paused: bool,
    pub(super) ignored_sequence: u32,
    pub(super) last_sequence: u32,
    pub(super) formats: clipboard_core::preferences::CaptureFormatPreference,
    sequence_observations: VecDeque<(u32, Instant)>,
}

impl CaptureState {
    pub(super) fn new(
        paused: bool,
        formats: clipboard_core::preferences::CaptureFormatPreference,
    ) -> Self {
        Self {
            paused,
            formats,
            ..Default::default()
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

    /// macOS pasteboard restarts restart `changeCount` from zero, so all older
    /// sequence identities become ambiguous and must not suppress new copies.
    #[cfg(target_os = "macos")]
    pub(super) fn reset_sequences(&mut self) {
        self.ignored_sequence = 0;
        self.last_sequence = 0;
        self.sequence_observations.clear();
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

enum StableCapture {
    Skipped {
        sequence: u32,
    },
    Snapshot {
        sequence: u32,
        snapshot: Box<ClipboardSnapshot>,
    },
}

fn read_stable_capture(
    state: &CaptureState,
    mut sequence: impl FnMut() -> u32,
    mut read: impl FnMut() -> Result<ClipboardSnapshot>,
) -> Result<StableCapture> {
    for _ in 0..4 {
        let before = sequence();
        if before == 0 {
            bail!("无法确认剪贴板序列号，本次复制未保存");
        }
        if state.paused || before == state.ignored_sequence || before == state.last_sequence {
            return Ok(StableCapture::Skipped { sequence: before });
        }
        let snapshot = read();
        if sequence() == before {
            return snapshot.map(|snapshot| StableCapture::Snapshot {
                sequence: before,
                snapshot: Box::new(snapshot),
            });
        }
        thread::yield_now();
    }
    bail!("读取过程中剪贴板持续变化，本次复制未保存，请重新复制")
}

#[cfg(target_os = "macos")]
fn consume_paused_macos_sequence(state: &mut CaptureState, sequence: u32) -> u32 {
    // The caller holds the CaptureState lock, so a resume/copy cannot be
    // interleaved between the paused check and this sequence sample. A zero
    // sample is a pasteboard restart and must invalidate the old identities.
    if sequence == 0 {
        state.reset_sequences();
    }
    sequence
}

impl WatchHandler {
    /// macOS polling needs the generation that was actually consumed.
    #[cfg(target_os = "macos")]
    pub(super) fn read_change(&mut self) -> Result<u32> {
        self.read_change_impl()
    }

    /// Other platforms use event/content-driven watchers and do not consume a
    /// returned generation; keep paused reads from touching clipboard payloads.
    #[cfg(not(target_os = "macos"))]
    pub(super) fn read_change(&mut self) -> Result<()> {
        self.read_change_impl().map(|_| ())
    }

    /// Reads and consumes the clipboard generation that is current when the
    /// snapshot is taken. The sequence can differ from one observed by an
    /// outer poller when a copy lands in that boundary.
    fn read_change_impl(&mut self) -> Result<u32> {
        let observed_at = Instant::now();
        // Keep our own writes serialized with the entire snapshot, including retries.
        let mut state = lock_capture_state(&self.state)?;
        if state.paused {
            #[cfg(target_os = "macos")]
            {
                let sequence = current_sequence(&self.clipboard)?;
                return Ok(consume_paused_macos_sequence(&mut state, sequence));
            }
            // Non-macOS wrappers discard the generation; do not read clipboard
            // payloads merely to produce a value their watchers cannot use.
            #[cfg(not(target_os = "macos"))]
            return Ok(0);
        }
        let capture = read_stable_capture(
            &state,
            || current_sequence(&self.clipboard).unwrap_or(0),
            || super::read_formats::read_clipboard(&self.clipboard, &state.formats),
        )?;
        let (sequence, snapshot) = match capture {
            StableCapture::Skipped { sequence } => return Ok(sequence),
            StableCapture::Snapshot { sequence, snapshot } => (sequence, *snapshot),
        };
        state.note_sequence_observation(sequence, observed_at);
        if let Some(content) = snapshot.content {
            // Wayland 无事件序号，首次轮询读到的是启动基线。
            let startup = state.last_sequence == 0
                && self
                    .startup_sequence
                    .is_none_or(|initial| initial == sequence);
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
        state.last_sequence = sequence;
        drop(state);
        if let Some(warning) = snapshot.warning {
            self.feedback.status(warning.into());
        }
        Ok(sequence)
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
        let StableCapture::Snapshot { sequence, snapshot } = read_stable_capture(
            &CaptureState::default(),
            || sequences.next().unwrap(),
            || {
                reads += 1;
                Ok(rich_snapshot(if reads == 1 { "mixed" } else { "stable" }))
            },
        )?
        else {
            panic!("expected a clipboard snapshot");
        };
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
        assert!(matches!(
            read_stable_capture(
                &CaptureState::default(),
                || sequences.next().unwrap(),
                || {
                    reads += 1;
                    if reads == 1 {
                        bail!("old clipboard disappeared");
                    }
                    Ok(rich_snapshot("new"))
                },
            )?,
            StableCapture::Snapshot { .. }
        ));
        let result = read_stable_capture(
            &CaptureState::default(),
            || 3,
            || bail!("stable read failure"),
        );
        assert_eq!(result.err().unwrap().to_string(), "stable read failure");
        Ok(())
    }

    #[test]
    fn continuously_changing_clipboard_is_rejected_after_bounded_retries() {
        let mut sequence = 0;
        let mut reads = 0;
        let result = read_stable_capture(
            &CaptureState::default(),
            || {
                sequence += 1;
                sequence
            },
            || {
                reads += 1;
                Ok(rich_snapshot("unstable"))
            },
        );
        assert!(result.is_err());
        assert_eq!(reads, 4);
    }

    #[test]
    fn paused_duplicate_self_written_and_unknown_sequences_are_not_read() {
        for state in [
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
            assert!(matches!(
                read_stable_capture(&state, || 7, || panic!("must not read")).unwrap(),
                StableCapture::Skipped { sequence: 7 }
            ));
        }
        assert!(
            read_stable_capture(&CaptureState::default(), || 0, || panic!("must not read"))
                .is_err()
        );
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

    #[cfg(target_os = "macos")]
    #[test]
    fn sequence_reset_clears_stale_macos_change_count_identities() {
        let mut state = CaptureState {
            ignored_sequence: 7,
            last_sequence: 7,
            ..Default::default()
        };
        state.note_sequence_observation(7, Instant::now());
        state.reset_sequences();
        assert_eq!(state.ignored_sequence, 0);
        assert_eq!(state.last_sequence, 0);
        assert_eq!(state.sequence_observed_at(7), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn paused_macos_zero_sequence_resets_stale_change_count_identities() {
        let mut state = CaptureState {
            ignored_sequence: 7,
            last_sequence: 7,
            ..Default::default()
        };
        state.note_sequence_observation(7, Instant::now());
        assert_eq!(consume_paused_macos_sequence(&mut state, 0), 0);
        assert_eq!(state.ignored_sequence, 0);
        assert_eq!(state.last_sequence, 0);
        assert_eq!(state.sequence_observed_at(7), None);

        let mut state = CaptureState {
            ignored_sequence: 7,
            last_sequence: 7,
            ..Default::default()
        };
        assert_eq!(consume_paused_macos_sequence(&mut state, 8), 8);
        assert_eq!(state.ignored_sequence, 7);
        assert_eq!(state.last_sequence, 7);
    }
}

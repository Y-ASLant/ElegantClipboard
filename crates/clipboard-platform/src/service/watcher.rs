#[cfg(target_os = "macos")]
use super::capture::ReadChangeOutcome;
use super::capture::WatchHandler;
use anyhow::Result;
use clipboard_rs::WatcherShutdown;
#[cfg(not(target_os = "macos"))]
use clipboard_rs::{ClipboardWatcher, ClipboardWatcherContext};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub(super) fn start(
    mut handler: WatchHandler,
    stop: Arc<AtomicBool>,
) -> Result<(Option<WatcherShutdown>, JoinHandle<()>)> {
    #[cfg(target_os = "linux")]
    if matches!(
        &handler.clipboard,
        clipboard_rs::ClipboardContext::Wayland(_)
    ) {
        return start_wayland(handler, stop).map(|worker| (None, worker));
    }
    #[cfg(target_os = "macos")]
    {
        let startup_sequence = crate::sequence::current_sequence(&handler.clipboard)?;
        handler.startup_sequence = Some(startup_sequence);
        start_macos(handler, stop, startup_sequence).map(|worker| (None, worker))
    }
    #[cfg(not(target_os = "macos"))]
    {
        handler.startup_sequence = Some(crate::sequence::current_sequence(&handler.clipboard)?);
        let mut watcher = ClipboardWatcherContext::new()
            .map_err(|error| anyhow::anyhow!("初始化监听失败：{error}"))?;
        #[cfg(target_os = "linux")]
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            && !matches!(&watcher, ClipboardWatcherContext::Wayland(_))
        {
            anyhow::bail!("Wayland 剪贴板监听不可用，拒绝退回仅能读取 X11 应用的监听器");
        }
        let events = handler.events.clone();
        let feedback = handler.feedback.clone();
        watcher.add_handler(handler);
        let shutdown = watcher.get_shutdown_channel();
        let worker = thread::Builder::new()
            .name("clipboard-watcher".into())
            .spawn(move || {
                watcher.start_watch();
                if !stop.load(Ordering::Acquire) {
                    feedback.error("剪贴板监听已停止，请重启应用".into());
                    feedback.flush(&events);
                }
            })?;
        Ok((Some(shutdown), worker))
    }
}

#[cfg(target_os = "macos")]
#[derive(Debug, PartialEq, Eq)]
enum MacosSequenceChange {
    Unchanged,
    EmptyBaseline,
    Capture,
}

#[cfg(target_os = "macos")]
fn macos_sequence_change(last: u32, current: u32) -> MacosSequenceChange {
    if current == last {
        MacosSequenceChange::Unchanged
    } else if current == 0 {
        MacosSequenceChange::EmptyBaseline
    } else {
        MacosSequenceChange::Capture
    }
}

/// `changeCount` is a generation counter, not a queue. Polling cannot recover
/// values overwritten within the same interval; a shorter interval only shrinks
/// that loss window. 150 ms keeps the latency well below the 300 ms transient
/// confirmation window while limiting polling wakeups.
#[cfg(target_os = "macos")]
const MACOS_POLL_INTERVAL: Duration = Duration::from_millis(150);

#[cfg(target_os = "macos")]
#[derive(Debug, PartialEq, Eq)]
struct MacosSequenceTracker {
    last_sequence: u32,
}

#[cfg(target_os = "macos")]
impl MacosSequenceTracker {
    fn initialize(startup_sequence: u32) -> Self {
        Self {
            last_sequence: startup_sequence,
        }
    }

    fn change(&self, current: u32) -> MacosSequenceChange {
        macos_sequence_change(self.last_sequence, current)
    }

    fn commit(&mut self, sequence: u32) {
        self.last_sequence = sequence;
    }
}

/// Advance only to the sequence that was actually read. A copy can land after
/// the poll read `changeCount` but before the snapshot is taken; committing the
/// stale polled sequence would otherwise cause one redundant read, while a read
/// failure must leave the generation pending for the next poll.
#[cfg(target_os = "macos")]
fn commit_macos_read(tracker: &mut MacosSequenceTracker, read: Result<u32>) -> Result<()> {
    let sequence = read?;
    tracker.commit(sequence);
    Ok(())
}

#[cfg(target_os = "macos")]
fn finish_macos_read(
    handler: &mut WatchHandler,
    tracker: &mut MacosSequenceTracker,
    last_error: &mut Option<String>,
) {
    let read = handler.read_change().and_then(|outcome| match outcome {
        ReadChangeOutcome::Observed { sequence } => Ok(sequence),
        ReadChangeOutcome::Paused => crate::sequence::current_sequence(&handler.clipboard),
    });
    if let Err(error) = commit_macos_read(tracker, read) {
        let error = error.to_string();
        if last_error.as_ref() != Some(&error) {
            handler.feedback.error(error.clone());
            *last_error = Some(error);
        }
    } else {
        *last_error = None;
    }
}

#[cfg(target_os = "macos")]
fn start_macos(
    mut handler: WatchHandler,
    stop: Arc<AtomicBool>,
    startup_sequence: u32,
) -> Result<JoinHandle<()>> {
    let mut last_error = None;
    // clipboard-rs 的 macOS watcher 在启动计数为 0 时，会把第一次非 0 变化当成初始化基线，
    // 因而稳定漏掉系统登录/粘贴板服务重启后的第一次复制。这里先在启动时固定当前计数，
    // 之后只把启动后的计数变化视为用户复制。
    Ok(thread::Builder::new()
        .name("clipboard-watcher".into())
        .spawn(move || {
            let mut tracker = MacosSequenceTracker::initialize(startup_sequence);
            while !stop.load(Ordering::Acquire) {
                thread::sleep(MACOS_POLL_INTERVAL);
                match crate::sequence::current_sequence(&handler.clipboard) {
                    Ok(sequence) => {
                        match tracker.change(sequence) {
                            MacosSequenceChange::Unchanged => last_error = None,
                            MacosSequenceChange::EmptyBaseline => {
                                let mut read_needed = false;
                                if let Ok(mut state) =
                                    super::capture::lock_capture_state(&handler.state)
                                {
                                    // 归零读取与状态重置必须在同一临界区内确认；否则复位后的
                                    // 自身写回可能在加锁前完成，新的 ignored_sequence 会被误清。
                                    let rechecked =
                                        crate::sequence::current_sequence(&handler.clipboard)
                                            .unwrap_or(0);
                                    if rechecked == 0 {
                                        state.reset_sequences();
                                        tracker.commit(0);
                                    } else {
                                        read_needed = true;
                                    }
                                }
                                if read_needed {
                                    finish_macos_read(&mut handler, &mut tracker, &mut last_error);
                                }
                            }
                            MacosSequenceChange::Capture => {
                                finish_macos_read(&mut handler, &mut tracker, &mut last_error);
                            }
                        }
                    }
                    Err(error) => {
                        let error = error.to_string();
                        if last_error.as_ref() != Some(&error) {
                            handler.feedback.error(error.clone());
                            last_error = Some(error);
                        }
                    }
                }
                handler.feedback.flush(&handler.events);
            }
        })?)
}

#[cfg(target_os = "linux")]
fn start_wayland(mut handler: WatchHandler, stop: Arc<AtomicBool>) -> Result<JoinHandle<()>> {
    let mut last_error = None;
    // clipboard-rs' Wayland watcher compares only MIME names and plain text, which
    // misses repeated image/file/RTF copies. CaptureState compares every offered payload.
    Ok(thread::Builder::new()
        .name("clipboard-watcher".into())
        .spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match handler.read_change() {
                    Ok(_) => last_error = None,
                    Err(error) => {
                        let error = error.to_string();
                        if last_error.as_ref() != Some(&error) {
                            handler.feedback.error(error.clone());
                            last_error = Some(error);
                        }
                    }
                }
                handler.feedback.flush(&handler.events);
                thread::sleep(Duration::from_millis(250));
            }
        })?)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::{MacosSequenceChange, MacosSequenceTracker, commit_macos_read};
    use anyhow::anyhow;

    #[test]
    fn startup_initialization_uses_existing_change_count_as_baseline() {
        let tracker = MacosSequenceTracker::initialize(7);
        assert_eq!(tracker.change(7), MacosSequenceChange::Unchanged);
        assert_eq!(tracker.change(8), MacosSequenceChange::Capture);
    }

    #[test]
    fn single_copy_after_zero_baseline_is_captured_once() {
        let mut tracker = MacosSequenceTracker::initialize(0);
        assert_eq!(tracker.change(0), MacosSequenceChange::Unchanged);
        assert_eq!(tracker.change(1), MacosSequenceChange::Capture);
        commit_macos_read(&mut tracker, Ok(1)).unwrap();
        assert_eq!(tracker.change(1), MacosSequenceChange::Unchanged);
    }

    #[test]
    fn rapid_copies_seen_on_successive_polls_are_each_consumed() {
        let mut tracker = MacosSequenceTracker::initialize(0);
        for sequence in 1..=3 {
            assert_eq!(tracker.change(sequence), MacosSequenceChange::Capture);
            commit_macos_read(&mut tracker, Ok(sequence)).unwrap();
            assert_eq!(tracker.change(sequence), MacosSequenceChange::Unchanged);
        }
        assert_eq!(tracker.last_sequence, 3);
    }

    #[test]
    fn count_jump_reads_only_the_current_generation() {
        let mut tracker = MacosSequenceTracker::initialize(1);
        assert_eq!(tracker.change(4), MacosSequenceChange::Capture);
        commit_macos_read(&mut tracker, Ok(4)).unwrap();
        assert_eq!(tracker.last_sequence, 4);
        assert_eq!(tracker.change(4), MacosSequenceChange::Unchanged);
        assert_eq!(tracker.change(5), MacosSequenceChange::Capture);
    }

    #[test]
    fn polling_boundary_race_commits_the_sequence_actually_read() {
        let mut tracker = MacosSequenceTracker::initialize(4);
        assert_eq!(tracker.change(5), MacosSequenceChange::Capture);
        // A newer copy lands after the poller sees 5 but before the snapshot read.
        commit_macos_read(&mut tracker, Ok(6)).unwrap();
        assert_eq!(tracker.last_sequence, 6);
        assert_eq!(tracker.change(6), MacosSequenceChange::Unchanged);
    }

    #[test]
    fn read_failure_leaves_the_generation_pending_for_the_next_poll() {
        let mut tracker = MacosSequenceTracker::initialize(4);
        assert_eq!(tracker.change(5), MacosSequenceChange::Capture);
        assert!(commit_macos_read(&mut tracker, Err(anyhow!("read failed"))).is_err());
        assert_eq!(tracker.last_sequence, 4);
        assert_eq!(tracker.change(5), MacosSequenceChange::Capture);
        commit_macos_read(&mut tracker, Ok(5)).unwrap();
        assert_eq!(tracker.change(5), MacosSequenceChange::Unchanged);
    }

    #[test]
    fn zero_baseline_reset_does_not_swallow_the_next_clipboard_change() {
        let mut tracker = MacosSequenceTracker::initialize(7);
        assert_eq!(tracker.change(0), MacosSequenceChange::EmptyBaseline);
        tracker.commit(0);
        assert_eq!(tracker.change(1), MacosSequenceChange::Capture);
    }
}

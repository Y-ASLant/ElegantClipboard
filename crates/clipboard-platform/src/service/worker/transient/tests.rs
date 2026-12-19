use super::*;
use crate::source_app;
use std::time::{Duration, Instant};

fn text_capture(value: &str) -> CapturedClipboard {
    CapturedClipboard::Text(value.to_owned())
}

fn entry(sequence: u32, value: &str, now: Instant) -> PendingCapture {
    new_pending(
        sequence,
        text_capture(value),
        Vec::new(),
        vec!["original/native".into()],
        Some(source_app::SourceApp {
            name: "Test".into(),
            executable: None,
            detail: None,
        }),
        false,
        now,
    )
}

#[test]
fn pending_deadline_uses_watcher_observation_time_after_queue_delay() {
    let observed_at = Instant::now();
    let queued_at = observed_at + Duration::from_secs(2);
    let pending = entry(7, "delayed", observed_at);

    assert_eq!(pending.due, observed_at + TRANSIENT_WINDOW);
    assert!(pending.due < queued_at);
}

fn ok_read(
    sequence: u32,
    content: Option<CapturedClipboard>,
    formats: Vec<String>,
) -> Result<(u32, Option<CapturedClipboard>, Vec<String>, bool)> {
    Ok((sequence, content, formats, false))
}

fn never_observed(_: u32) -> Option<Instant> {
    None
}

fn delivered(outcomes: &[(PendingCapture, PollOutcome)]) -> usize {
    outcomes
        .iter()
        .filter(|(_, outcome)| matches!(outcome, PollOutcome::Deliver))
        .count()
}

#[test]
fn due_entry_with_unchanged_sequence_is_delivered() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    assert!(window.push(entry(7, "stable", now)).is_empty());
    let results = window.poll_due(now + TRANSIENT_WINDOW, 0, &never_observed, &mut || {
        ok_read(7, Some(text_capture("stable")), Vec::new())
    });
    assert_eq!(delivered(&results), 1);
    assert_eq!(results[0].0.formats, ["original/native"]);
}

#[test]
fn unchanged_sequence_adopts_format_names_from_the_confirmation_read() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    let mut pending = entry(7, "stable", now);
    pending.formats.clear();
    assert!(window.push(pending).is_empty());
    let results = window.poll_due(now + TRANSIENT_WINDOW, 0, &never_observed, &mut || {
        ok_read(7, Some(text_capture("stable")), vec!["CF_HDROP".into()])
    });
    assert_eq!(delivered(&results), 1);
    assert_eq!(results[0].0.formats, ["CF_HDROP"]);
}

#[test]
fn replaced_by_empty_content_is_discarded() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    window.push(entry(7, "flash", now));
    // 序列号变化且当前剪贴板为空（划词工具还原）。
    let results = window.poll_due(now + TRANSIENT_WINDOW, 0, &never_observed, &mut || {
        ok_read(8, None, Vec::new())
    });
    assert_eq!(delivered(&results), 0);
}

#[test]
fn replaced_by_different_content_is_discarded() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    window.push(entry(7, "old", now));
    let results = window.poll_due(now + TRANSIENT_WINDOW, 0, &never_observed, &mut || {
        ok_read(8, Some(text_capture("new content")), Vec::new())
    });
    assert_eq!(delivered(&results), 0);
}

#[test]
fn replaced_by_identical_content_uses_latest_formats_even_when_empty() {
    for formats in [vec!["replacement/native".into()], Vec::new()] {
        let mut window = TransientWindow::new();
        let now = Instant::now();
        window.push(entry(7, "same", now));
        let results = window.poll_due(now + TRANSIENT_WINDOW, 0, &never_observed, &mut || {
            ok_read(8, Some(text_capture("same")), formats.clone())
        });
        assert_eq!(delivered(&results), 1);
        assert_eq!(results[0].0.formats, formats);
    }
}

#[test]
fn undecidable_replacement_keeps_the_entry() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    window.push(entry(7, "user copy", now));
    // 序列号变化、内容读为空但标记为不可判定（图片格式不可读）：不能当作被取代丢弃。
    let results = window.poll_due(now + TRANSIENT_WINDOW, 0, &never_observed, &mut || {
        Ok((8, None, vec!["CF_DIBV5".into()], true))
    });
    assert_eq!(delivered(&results), 1);
    assert_eq!(results[0].0.formats, ["original/native"]);
}

#[test]
fn replaced_by_own_paste_is_still_delivered() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    window.push(entry(7, "user copy", now));
    // 序列号 9 是自身写回（ignored_sequence=9）。
    let results = window.poll_due(now + TRANSIENT_WINDOW, 9, &never_observed, &mut || {
        ok_read(
            9,
            Some(text_capture("pasted item")),
            vec!["own/paste".into()],
        )
    });
    assert_eq!(delivered(&results), 1);
    assert_eq!(results[0].0.formats, ["original/native"]);
}

#[test]
fn repeated_read_failures_eventually_discard() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    window.push(entry(7, "flaky", now));
    for round in 0..3u64 {
        let results = window.poll_due(
            now + TRANSIENT_WINDOW + Duration::from_millis(250 * round),
            0,
            &never_observed,
            &mut || Err(anyhow::anyhow!("clipboard busy")),
        );
        if round < 2 {
            assert!(results.is_empty(), "前两轮应顺延重试");
        } else {
            assert_eq!(delivered(&results), 0, "第三次失败后放弃");
        }
    }
    assert!(window.is_empty());
}

#[test]
fn overflow_flushes_oldest_entry() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    for sequence in 1..=MAX_PENDING as u32 {
        assert!(window.push(entry(sequence, "fill", now)).is_empty());
    }
    let flushed = window.push(entry(99, "newest", now));
    assert_eq!(flushed.len(), 1, "最旧条目应被挤出立即入库");
    assert_eq!(flushed[0].sequence, 1);
    assert_eq!(flushed[0].formats, ["original/native"]);
    assert_eq!(window.next_deadline().unwrap(), now + TRANSIENT_WINDOW);
}

#[test]
fn queued_captures_keep_their_own_sequence_and_only_the_final_content_survives() {
    let now = Instant::now();
    let mut window = TransientWindow::new();
    window.push(entry(101, "brief", now));
    window.push(entry(102, "final", now + Duration::from_millis(100)));
    let first = window.poll_due(now + TRANSIENT_WINDOW, 0, &never_observed, &mut || {
        ok_read(102, Some(text_capture("final")), Vec::new())
    });
    assert_eq!(first.len(), 1);
    assert!(matches!(first[0].1, PollOutcome::Discard));
    let second = window.poll_due(
        now + TRANSIENT_WINDOW + Duration::from_millis(100),
        0,
        &never_observed,
        &mut || ok_read(102, Some(text_capture("final")), Vec::new()),
    );
    assert_eq!(second.len(), 1);
    assert!(matches!(second[0].1, PollOutcome::Deliver));
    assert_eq!(second[0].0.sequence, 102);
    assert_eq!(second[0].0.content, text_capture("final"));
}

#[test]
fn replacement_first_observed_after_the_window_does_not_discard_the_entry() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    window.push(entry(7, "alpha", now));
    let replacement_seen = now + TRANSIENT_WINDOW + Duration::from_millis(10);
    let observed_at = |sequence| (sequence == 8).then_some(replacement_seen);
    let results = window.poll_due(
        now + TRANSIENT_WINDOW + Duration::from_millis(20),
        0,
        &observed_at,
        &mut || ok_read(8, Some(text_capture("beta")), Vec::new()),
    );
    assert_eq!(delivered(&results), 1);
    assert_eq!(results[0].0.content, text_capture("alpha"));
}

#[test]
fn much_delayed_confirmation_keeps_a_changed_clipboard_when_timing_is_unknown() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    window.push(entry(7, "alpha", now));
    let results = window.poll_due(
        now + TRANSIENT_WINDOW + Duration::from_secs(2),
        0,
        &never_observed,
        &mut || ok_read(8, Some(text_capture("beta")), Vec::new()),
    );
    assert_eq!(delivered(&results), 1);
    assert_eq!(results[0].0.content, text_capture("alpha"));
}

#[test]
fn retry_delay_does_not_extend_the_original_transient_window() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    window.push(entry(7, "alpha", now));
    assert!(
        window
            .poll_due(now + TRANSIENT_WINDOW, 0, &never_observed, &mut || Err(
                anyhow::anyhow!("clipboard busy")
            ),)
            .is_empty()
    );
    let results = window.poll_due(
        now + TRANSIENT_WINDOW + RETRY_DELAY,
        0,
        &never_observed,
        &mut || ok_read(8, Some(text_capture("beta")), Vec::new()),
    );
    assert_eq!(delivered(&results), 1);
    assert_eq!(results[0].0.content, text_capture("alpha"));
}

#[test]
fn replacement_first_observed_inside_the_window_is_discarded_even_after_a_late_confirmation() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    window.push(entry(7, "flash", now));
    let replacement_seen = now + TRANSIENT_WINDOW - Duration::from_millis(10);
    let observed_at = |sequence| (sequence == 8).then_some(replacement_seen);
    let results = window.poll_due(
        now + TRANSIENT_WINDOW + Duration::from_secs(2),
        0,
        &observed_at,
        &mut || ok_read(8, Some(text_capture("replacement")), Vec::new()),
    );
    assert_eq!(delivered(&results), 0);
}

#[test]
fn drain_clears_all_pending() {
    let mut window = TransientWindow::new();
    let now = Instant::now();
    window.push(entry(1, "a", now));
    window.push(entry(2, "b", now));
    window.drain();
    assert!(window.is_empty());
}

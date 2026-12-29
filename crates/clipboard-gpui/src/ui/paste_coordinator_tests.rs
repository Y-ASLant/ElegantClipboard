use clipboard_platform::paste_delivery::PasteWaitPolicy;

use super::*;

fn wait() -> PasteWaitPolicy {
    PasteWaitPolicy::controlled()
}

fn recv(state: &mut PasteCoordinator, id: u64) -> Option<(isize, u32)> {
    state.receive(id).map(|(target, _)| target)
}

fn request(command: &Command) -> u64 {
    match command {
        Command::Copy {
            purpose: CopyPurpose::Paste { request_id },
            ..
        } => *request_id,
        _ => panic!("expected a sequence paste copy"),
    }
}

#[test]
fn cancellation_and_reentry_reject_late_receipts_failures_and_delivery() {
    let mut state = PasteCoordinator::default();
    let old = state.begin_copy((1, 2), wait());
    assert_eq!(recv(&mut state, old), Some((1, 2)));
    assert_eq!(state.interrupt(None).request_id, Some(old));
    let current = state.begin_copy((3, 4), wait());
    assert_eq!(recv(&mut state, old), None);
    assert!(state.fail(old).is_none());
    assert_eq!(state.complete_delivery(old), None);
    assert!(state.pending());
    assert_eq!(recv(&mut state, current), Some((3, 4)));
    assert_eq!(recv(&mut state, current), None);
    assert!(state.delivering(current));
    state.complete_delivery(current);
    assert!(!state.pending());
}

#[test]
fn sequence_commands_preserve_queue_order_and_wait_for_delivery() {
    let mut state = PasteCoordinator::default();
    assert!(state.start_sequence(vec![20, 10], (1, 2), CopyMode::Original));
    let first = state.advance_sequence(wait()).unwrap();
    assert!(matches!(first, Command::Copy { id: 20, .. }));
    let first_request = request(&first);
    let interrupted = state.replace(&first).unwrap();
    assert!(!interrupted.sequence);
    assert_eq!(interrupted.request_id, None);
    assert_eq!(state.sequence_remaining(), Some(2));
    assert!(state.advance_sequence(wait()).is_none());
    assert_eq!(state.complete_delivery(first_request), None);
    assert!(state.pending());
    assert_eq!(recv(&mut state, first_request), Some((1, 2)));
    assert!(state.advance_sequence(wait()).is_none());
    assert_eq!(state.complete_delivery(first_request), None);
    assert_eq!(state.sequence_remaining(), Some(1));
    let second = state.advance_sequence(wait()).unwrap();
    assert!(matches!(second, Command::Copy { id: 10, .. }));
    let second_request = request(&second);
    state.replace(&second);
    assert_eq!(recv(&mut state, first_request), None);
    assert_eq!(recv(&mut state, second_request), Some((1, 2)));
    assert_eq!(state.complete_delivery(first_request), None);
    assert_eq!(state.sequence_remaining(), Some(1));
    assert_eq!(state.complete_delivery(second_request), Some(2));
    assert_eq!(state.sequence_remaining(), None);
    assert_eq!(state.target(), None);
    assert!(state.advance_sequence(wait()).is_none());
}

#[test]
fn plain_text_sequence_keeps_its_mode_after_hiding() {
    let target = (1, 2);
    let mut state = PasteCoordinator::default();
    state.set_target(Some(target));
    assert!(state.start_sequence(vec![10, 20], target, CopyMode::PreferPlainText));
    let first = state.advance_sequence(wait()).unwrap();
    assert!(!state.replace(&first).unwrap().sequence);
    let id = request(&first);
    assert_eq!(recv(&mut state, id), Some(target));
    assert!(state.hide().is_none());
    state.complete_delivery(id);
    let second = state.advance_sequence(wait()).unwrap();
    assert!(matches!(
        second,
        Command::Copy {
            id: 20,
            mode: CopyMode::PreferPlainText,
            ..
        }
    ));
    assert!(!state.replace(&second).unwrap().sequence);
}

#[test]
fn automatic_hide_and_target_activation_preserve_inflight_sequence() {
    let mut state = PasteCoordinator::default();
    state.set_target(Some((1, 2)));
    state.start_sequence(vec![10, 20], (1, 2), CopyMode::Original);
    let command = state.advance_sequence(wait()).unwrap();
    let id = request(&command);
    state.replace(&command);
    state.receive(id);
    assert!(state.deactivate(Some((1, 2))).is_none());
    assert!(state.hide().is_none());
    assert_eq!(state.target(), None);
    assert!(state.delivering(id));
    state.complete_delivery(id);
    assert!(state.deactivate(Some((1, 2))).is_none());
    assert_eq!(state.sequence_remaining(), Some(1));
    let (interrupted, was_active) = state.deactivate(Some((3, 4))).unwrap();
    assert!(was_active);
    assert!(interrupted.sequence);
    assert!(state.advance_sequence(wait()).is_none());
}

#[test]
fn ordinary_delivery_and_reopening_preserve_only_new_target() {
    let mut state = PasteCoordinator::default();
    state.set_target(Some((1, 2)));
    let old = state.begin_copy((1, 2), wait());
    state.receive(old);
    assert!(state.deactivate(Some((1, 2))).is_none());
    assert!(state.hide().is_none());
    state.set_target(Some((3, 4)));
    assert_eq!(state.show().request_id, Some(old));
    assert_eq!(state.target(), Some((3, 4)));
    assert_eq!(recv(&mut state, old), None);
    let current = state.begin_copy((3, 4), wait());
    state.receive(current);
    state.complete_delivery(current);
    assert_eq!(state.target(), None);
    assert!(!state.pending());
}

#[test]
fn same_app_window_and_focus_handoff_do_not_cancel_paste() {
    let mut state = PasteCoordinator::default();
    state.set_target(Some((10, 20)));
    assert!(state.deactivate(Some((99, 20))).is_none());
    assert_eq!(state.target(), Some((10, 20)));
    let request = state.begin_copy((10, 20), wait());
    state.receive(request);
    assert!(state.deactivate(Some((77, 20))).is_none());
    assert!(state.delivering(request));
    state.set_handoff(true);
    assert!(state.deactivate(Some((1, 2))).is_none());
    state.set_handoff(false);
    let (interrupted, was_active) = state.deactivate(Some((1, 2))).unwrap();
    assert!(was_active);
    assert_eq!(interrupted.request_id, Some(request));
}

#[test]
fn quick_failure_and_late_resolution_cannot_consume_a_new_slot_request() {
    let mut state = PasteCoordinator::default();
    let old = state.begin_quick((1, 2), 1, false);
    state.show();
    let current = state.begin_quick((3, 4), 2, false);
    state.replace(&Command::ResolveQuickPaste {
        request_id: current,
        slot: 1,
        favorite: false,
        group_id: Some(9),
    });
    assert_eq!(state.resolve_quick(old), None);
    assert!(state.quick_pending());
    assert_eq!(
        state.resolve_quick(current).map(|quick| quick.target),
        Some((3, 4))
    );
    assert!(!state.quick_pending());
    assert!(!state.pending());
    let retry = state.begin_quick((5, 6), 3, false);
    assert_eq!(state.resolve_quick(current), None);
    let target = state.resolve_quick(retry).unwrap().target;
    let paste_request = state.begin_copy(target, wait());
    assert_eq!(recv(&mut state, paste_request), Some((5, 6)));
}

#[test]
fn merge_completion_and_failure_release_batch_and_request_ownership() {
    let mut state = PasteCoordinator::default();
    let old = state.begin_copy((1, 2), wait());
    state.replace(&Command::Merge {
        ids: vec![10, 20],
        purpose: CopyPurpose::Paste { request_id: old },
    });
    state.mark_merge_started();
    let interrupted = state.fail(old).unwrap();
    assert!(interrupted.merge);
    assert_eq!(interrupted.request_id, Some(old));
    let current = state.begin_copy((3, 4), wait());
    state.mark_merge_started();
    assert!(state.fail(old).is_none());
    assert!(state.merging());
    assert_eq!(recv(&mut state, current), Some((3, 4)));
    state.finish_merge();
    assert!(!state.merging());
    assert!(state.delivering(current));
    state.complete_delivery(current);
    assert!(!state.pending());
}

#[test]
fn clipboard_replacement_cancels_sequence_and_quick_resolution() {
    let mut state = PasteCoordinator::default();
    state.start_sequence(vec![10, 20], (1, 2), CopyMode::Original);
    let first = state.advance_sequence(wait()).unwrap();
    let id = request(&first);
    state.replace(&first);
    state.receive(id);
    let replacement = Command::Copy {
        id: 30,
        mode: CopyMode::Transform(clipboard_core::TextTransform::Trim),
        purpose: CopyPurpose::Copy,
    };
    let interrupted = state.replace(&replacement).unwrap();
    assert_eq!(interrupted.request_id, Some(id));
    assert!(interrupted.sequence);
    assert!(!state.delivering(id));
    assert_eq!(state.complete_delivery(id), None);
    let quick = state.begin_quick((3, 4), 1, false);
    state.replace(&replacement);
    assert_eq!(state.resolve_quick(quick), None);
}

#[test]
fn sequence_copy_failure_cancels_queue_without_accepting_old_failure_on_retry() {
    let mut state = PasteCoordinator::default();
    state.start_sequence(vec![10, 20], (1, 2), CopyMode::Original);
    let command = state.advance_sequence(wait()).unwrap();
    let old = request(&command);
    state.replace(&command);
    assert!(state.fail(old).unwrap().sequence);
    assert!(state.start_sequence(vec![30, 40], (3, 4), CopyMode::Original));
    let retry = state.advance_sequence(wait()).unwrap();
    let current = request(&retry);
    state.replace(&retry);
    assert!(state.fail(old).is_none());
    assert_eq!(state.sequence_remaining(), Some(2));
    assert_eq!(recv(&mut state, current), Some((3, 4)));
}

#[test]
fn restore_grace_period_blocks_the_next_sequence_request() {
    let mut state = PasteCoordinator::default();
    assert!(state.start_sequence(vec![10, 20], (1, 2), CopyMode::Original));
    let first = state.advance_sequence(wait()).unwrap();
    let request_id = request(&first);
    state.replace(&first);
    assert_eq!(recv(&mut state, request_id), Some((1, 2)));
    state.begin_restore(request_id, 31);
    assert_eq!(state.complete_delivery(request_id), None);
    assert!(state.pending());
    assert!(state.advance_sequence(wait()).is_none());

    assert!(state.finish_restore(request_id).is_some());
    assert!(!state.pending());
    assert!(state.advance_sequence(wait()).is_some());
}

#[test]
fn reopening_after_delivery_preserves_one_restore_and_the_new_target() {
    let mut state = PasteCoordinator::default();
    let id = state.begin_copy((1, 2), wait());
    state.receive(id);
    state.begin_restore(id, 31);
    state.complete_delivery(id);

    let (interrupted, _) = state.deactivate(Some((3, 4))).unwrap();
    assert_eq!(interrupted.request_id, None);
    state.set_target(Some((3, 4)));
    assert_eq!(state.show().request_id, None);
    assert!(state.pending());
    assert!(matches!(
        state.finish_restore(id),
        Some(Command::RestoreStashedClipboard {
            request_id,
            clipboard_sequence: 31,
        }) if request_id == id
    ));
    assert!(state.finish_restore(id).is_none());
    assert!(!state.pending());
    assert_eq!(state.target(), Some((3, 4)));
}

#[test]
fn clipboard_replacement_revokes_restore_and_late_timer_cannot_finish_the_next_one() {
    let mut state = PasteCoordinator::default();
    let old = state.begin_copy((1, 2), wait());
    state.receive(old);
    state.begin_restore(old, 31);
    state.complete_delivery(old);
    let replacement = Command::Copy {
        id: 30,
        mode: CopyMode::Original,
        purpose: CopyPurpose::Copy,
    };
    assert_eq!(state.replace(&replacement).unwrap().request_id, Some(old));
    assert!(!state.pending());

    let current = state.begin_copy((3, 4), wait());
    state.receive(current);
    state.begin_restore(current, 32);
    state.complete_delivery(current);
    assert!(state.finish_restore(old).is_none());
    assert!(state.pending());
    assert!(matches!(
        state.finish_restore(current),
        Some(Command::RestoreStashedClipboard {
            request_id,
            clipboard_sequence: 32,
        }) if request_id == current
    ));
}

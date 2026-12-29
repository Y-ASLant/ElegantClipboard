use super::paste_requests::PendingRequest;
use clipboard_platform::{Command, CopyMode, CopyPurpose, paste_delivery::PasteWaitPolicy};
use gpui_kit::Task;

type Target = (isize, u32);

#[derive(Debug, PartialEq, Eq)]
pub(super) struct QuickPaste {
    pub(super) target: Target,
    pub(super) slot: u8,
    pub(super) favorite: bool,
}

struct Delivery {
    target: Target,
    /// 复制回执到达后取走等待策略，`None` 表示已进入投递阶段。
    wait: Option<PasteWaitPolicy>,
}

struct Sequence {
    ids: Vec<i64>,
    target: Target,
    mode: CopyMode,
    delivered: usize,
    request: Option<(u64, i64)>,
}

#[derive(Default)]
pub(super) struct PasteCoordinator {
    target: Option<Target>,
    /// Resolved once when the target is set; empty when unknown.
    target_label: Option<String>,
    pending: PendingRequest<Delivery>,
    quick: PendingRequest<QuickPaste>,
    sequence: Option<Sequence>,
    merging: bool,
    handoff: bool,
    /// A delivered paste owns its restore independently of panel focus.
    restore_pending: Option<(u64, u32)>,
    delivery_task: Option<Task<()>>,
}

#[derive(Default)]
pub(super) struct Interrupted {
    pub request_id: Option<u64>,
    pub merge: bool,
    pub sequence: bool,
}

impl PasteCoordinator {
    pub fn target(&self) -> Option<Target> {
        self.target
    }

    pub fn target_label(&self) -> Option<&str> {
        self.target_label.as_deref()
    }

    pub fn set_target(&mut self, target: Option<Target>) {
        self.target = target;
        self.target_label = target.and_then(clipboard_platform::source_app::label_for_target);
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some() || self.restore_pending.is_some()
    }

    pub fn set_delivery_task(&mut self, task: Task<()>) {
        self.delivery_task = Some(task);
    }

    pub fn clear_delivery_task(&mut self) {
        self.delivery_task = None;
    }

    pub fn begin_restore(&mut self, request_id: u64, clipboard_sequence: u32) {
        self.restore_pending = Some((request_id, clipboard_sequence));
    }

    pub fn finish_restore(&mut self, request_id: u64) -> Option<Command> {
        let (_, clipboard_sequence) = self.restore_pending.take_if(|(id, _)| *id == request_id)?;
        Some(Command::RestoreStashedClipboard {
            request_id,
            clipboard_sequence,
        })
    }

    pub fn quick_pending(&self) -> bool {
        self.quick.is_some()
    }

    pub fn merging(&self) -> bool {
        self.merging
    }

    pub fn sequence_remaining(&self) -> Option<usize> {
        self.sequence
            .as_ref()
            .map(|queue| queue.ids.len() - queue.delivered)
    }

    pub fn sequence_target(&self) -> Option<Target> {
        self.sequence.as_ref().map(|queue| queue.target)
    }

    pub fn begin_copy(&mut self, target: Target, wait: PasteWaitPolicy) -> u64 {
        self.pending.begin(Delivery {
            target,
            wait: Some(wait),
        })
    }

    pub fn mark_merge_started(&mut self) {
        self.merging = true;
    }

    pub fn finish_merge(&mut self) {
        self.merging = false;
    }

    pub fn begin_quick(&mut self, target: Target, slot: u8, favorite: bool) -> u64 {
        self.quick.begin(QuickPaste {
            target,
            slot,
            favorite,
        })
    }

    pub fn resolve_quick(&mut self, request_id: u64) -> Option<QuickPaste> {
        self.quick.complete(request_id)
    }

    pub fn cancel_quick(&mut self) {
        self.quick.take();
    }

    pub fn fail(&mut self, request_id: u64) -> Option<Interrupted> {
        self.pending.get(request_id)?;
        Some(self.interrupt(None))
    }

    pub fn receive(&mut self, request_id: u64) -> Option<(Target, PasteWaitPolicy)> {
        let pending = self.pending.get_mut(request_id)?;
        Some((pending.target, pending.wait.take()?))
    }

    pub fn delivering(&self, request_id: u64) -> bool {
        self.pending
            .get(request_id)
            .is_some_and(|pending| pending.wait.is_none())
    }

    pub fn complete_delivery(&mut self, request_id: u64) -> Option<usize> {
        if !self.delivering(request_id) {
            return None;
        }
        self.pending.complete(request_id);
        let mut finished = None;
        if let Some(queue) = &mut self.sequence
            && queue.request.map(|(request, _)| request) == Some(request_id)
        {
            queue.request = None;
            queue.delivered += 1;
            if queue.delivered == queue.ids.len() {
                finished = Some(queue.delivered);
                self.sequence = None;
            }
        }
        if self.sequence.is_none() {
            self.target = None;
        }
        finished
    }

    pub fn start_sequence(&mut self, ids: Vec<i64>, target: Target, mode: CopyMode) -> bool {
        if self.pending() || self.quick_pending() || self.sequence.is_some() || ids.len() < 2 {
            return false;
        }
        self.sequence = Some(Sequence {
            ids,
            target,
            mode,
            delivered: 0,
            request: None,
        });
        true
    }

    pub fn advance_sequence(&mut self, wait: PasteWaitPolicy) -> Option<Command> {
        if self.pending() || self.quick_pending() {
            return None;
        }
        let queue = self.sequence.as_ref()?;
        if queue.request.is_some() {
            return None;
        }
        let id = *queue.ids.get(queue.delivered)?;
        let mode = queue.mode;
        let request_id = self.begin_copy(queue.target, wait);
        self.sequence.as_mut()?.request = Some((request_id, id));
        Some(Command::Copy {
            id,
            mode,
            purpose: CopyPurpose::Paste { request_id },
        })
    }

    pub fn sequence_keeps_target(&self, target: Option<Target>) -> bool {
        self.sequence_target()
            .is_some_and(|owned| Some(owned) == target)
    }

    pub fn keeps_foreground(&self, foreground: Option<Target>) -> bool {
        if self.handoff {
            return true;
        }
        let same_destination = |owned: Target| {
            Some(owned) == foreground
                || foreground.is_some_and(|current| current.1 != 0 && current.1 == owned.1)
        };
        self.sequence_target().is_some_and(same_destination)
            || self
                .pending
                .request_id()
                .and_then(|id| self.pending.get(id))
                .is_some_and(|pending| same_destination(pending.target))
            || self
                .quick
                .request_id()
                .and_then(|id| self.quick.get(id))
                .is_some_and(|pending| same_destination(pending.target))
            || self.target.is_some_and(same_destination)
    }

    pub fn set_handoff(&mut self, active: bool) {
        self.handoff = active;
    }

    pub fn deactivate(&mut self, foreground: Option<Target>) -> Option<(Interrupted, bool)> {
        if self.keeps_foreground(foreground) {
            return None;
        }
        let was_active = self.target.take().is_some()
            || self.pending()
            || self.quick_pending()
            || self.sequence.is_some();
        self.cancel_quick();
        Some((self.interrupt(None), was_active))
    }

    pub fn hide(&mut self) -> Option<Interrupted> {
        self.target = None;
        if self.pending() {
            return None;
        }
        self.cancel_quick();
        Some(self.interrupt(None))
    }

    pub fn show(&mut self) -> Interrupted {
        self.cancel_quick();
        self.interrupt(None)
    }

    pub fn replace(&mut self, command: &Command) -> Option<Interrupted> {
        let keep_request = match command {
            Command::Copy { purpose, .. } | Command::Merge { purpose, .. } => purpose.request_id(),
            Command::ResolveQuickPaste { .. } => None,
            _ => return None,
        };
        let sequence_owned = matches!(command,
             Command::Copy { id, mode, purpose: CopyPurpose::Paste { request_id } }
                 if self.sequence.as_ref().is_some_and(|queue| queue.mode == *mode && queue.request == Some((*request_id, *id))));
        let mut interrupted = if sequence_owned {
            Interrupted::default()
        } else {
            self.interrupt(keep_request)
        };
        if !matches!(command, Command::ResolveQuickPaste { .. }) {
            self.cancel_quick();
            if let Some((request_id, _)) = self.restore_pending.take() {
                interrupted.request_id = Some(request_id);
            }
        }
        Some(interrupted)
    }

    pub fn interrupt(&mut self, keep_request: Option<u64>) -> Interrupted {
        let request_id = self
            .pending
            .request_id()
            .filter(|id| Some(*id) != keep_request);
        if request_id.is_some() {
            self.pending.take();
        }
        Interrupted {
            request_id,
            merge: std::mem::take(&mut self.merging),
            sequence: self.sequence.take().is_some(),
        }
    }
}

#[cfg(test)]
#[path = "paste_coordinator_tests.rs"]
mod tests;

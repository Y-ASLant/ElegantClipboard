use super::{
    DragPointerState, ExternalDragOptions, ExternalDragOutcome, contains, foreground_changed,
    move_drag_preview, poll_drag_pointer,
};
use parking_lot::Mutex;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use windows::{
    Win32::{
        Foundation::{
            DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, RECT, S_OK,
        },
        System::{
            Ole::{DROPEFFECT, IDropSource, IDropSource_Impl},
            SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
        },
    },
    core::{BOOL, HRESULT, implement},
};

#[implement(IDropSource)]
pub(super) struct DragSource {
    // Window-handle bits. `HWND` is `*mut c_void` in windows 0.101 and is not
    // `Send`, but `#[implement]` requires `Send + Sync`.
    pub foreground: isize,
    pub cancelled: Arc<AtomicBool>,
    pub rect: RECT,
    pub has_left: AtomicBool,
    pub returned: Arc<Mutex<Option<ExternalDragOutcome>>>,
    pub failed: Arc<AtomicBool>,
    pub last_preview_position: Mutex<Option<(i32, i32)>>,
    pub options: ExternalDragOptions,
}

impl DragSource {
    fn update_visuals(&self, pointer: DragPointerState) -> bool {
        // Keep native window updates from unwinding through the COM ABI.
        let result = catch_unwind(AssertUnwindSafe(|| {
            if self.options.auto_hide {
                super::auto_hide::observe(pointer);
            }
            if let Some(hwnd) = self.options.preview_window {
                let position = (
                    pointer.x.saturating_sub(self.options.preview_offset.0),
                    pointer.y.saturating_sub(self.options.preview_offset.1),
                );
                let mut last = self.last_preview_position.lock();
                if *last != Some(position) {
                    move_drag_preview(hwnd, position.0, position.1)?;
                    *last = Some(position);
                }
            }
            anyhow::Ok(())
        }));
        let ok = matches!(result, Ok(Ok(())));
        if !ok {
            self.failed.store(true, Ordering::Relaxed);
        }
        ok
    }

    pub(super) fn continue_at(&self, escape: bool, pointer: DragPointerState) -> HRESULT {
        if escape || self.cancelled.load(Ordering::Relaxed) || self.failed.load(Ordering::Relaxed) {
            return DRAGDROP_S_CANCEL;
        }
        let inside = contains(self.rect, pointer);
        // Re-entry wins over release: never drop into the source window even
        // when release and the final move arrive in the same OLE iteration.
        if inside && (self.has_left.load(Ordering::Relaxed) || !pointer.left_button_down) {
            *self.returned.lock() = Some(if pointer.left_button_down {
                ExternalDragOutcome::ReturnedToSource
            } else {
                ExternalDragOutcome::ReleasedInSource
            });
            return DRAGDROP_S_CANCEL;
        }
        if !inside {
            self.has_left.store(true, Ordering::Relaxed);
        }
        if !pointer.left_button_down {
            return DRAGDROP_S_DROP;
        }
        S_OK
    }
}

impl IDropSource_Impl for DragSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool()
            || super::drag_escape_pressed()
            || self.failed.load(Ordering::Relaxed)
            || foreground_changed(HWND(self.foreground as *mut _))
        {
            return DRAGDROP_S_CANCEL;
        }
        let Ok(mut pointer) = poll_drag_pointer() else {
            self.failed.store(true, Ordering::Relaxed);
            return DRAGDROP_S_CANCEL;
        };
        pointer.left_button_down = keys.0 & MK_LBUTTON.0 != 0;
        if !self.update_visuals(pointer) {
            return DRAGDROP_S_CANCEL;
        }
        self.continue_at(false, pointer)
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        if let Ok(pointer) = poll_drag_pointer() {
            self.update_visuals(pointer);
        }
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

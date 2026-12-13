use super::{
    DragPointerState, contains, drag_escape_pressed, foreground_changed, poll_drag_pointer,
};
use crate::drag_auto_hide::AutoHide;
use anyhow::{Result, bail};
use std::{cell::Cell, panic::catch_unwind, time::Instant};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute},
    UI::WindowsAndMessaging::{
        KillTimer, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetTimer,
        SetWindowPos,
    },
};

#[derive(Clone, Copy)]
struct Tracking {
    timer: usize,
    source: HWND,
    foreground: HWND,
    bounds: RECT,
    panel: AutoHide,
}

thread_local! {
    // DoDragDrop dispatches thread timers on this UI thread. Never put a
    // borrowed stack address in a timer: WM_TIMER can outlive KillTimer.
    static ACTIVE: Cell<Option<Tracking>> = const { Cell::new(None) };
}

pub(super) struct SourceGuard {
    pub(super) dropped: bool,
}

impl SourceGuard {
    pub(super) fn start(
        source: HWND,
        foreground: HWND,
        bounds: RECT,
        pointer: DragPointerState,
    ) -> Result<Self> {
        if ACTIVE.get().is_some() {
            bail!("拖放源窗口已在跟踪中");
        }
        let timer = unsafe { SetTimer(None, 0, 20, Some(tick)) };
        if timer == 0 {
            bail!("无法启动拖放自动隐藏计时器");
        }
        let guard = Self { dropped: false };
        ACTIVE.set(Some(Tracking {
            timer,
            source,
            foreground,
            bounds,
            panel: AutoHide::default(),
        }));
        observe(pointer);
        Ok(guard)
    }
}

unsafe extern "system" fn tick(_: HWND, _: u32, timer: usize, _: u32) {
    let _ = catch_unwind(|| {
        if let Some(active) = ACTIVE.get()
            && active.timer == timer
            && !foreground_changed(active.foreground)
            && !drag_escape_pressed()
            && let Ok(pointer) = poll_drag_pointer()
        {
            observe(pointer);
        }
    });
}

pub(super) fn observe(pointer: DragPointerState) {
    let Some(mut active) = ACTIVE.get() else {
        return;
    };
    let change = active.panel.observe(
        !contains(active.bounds, pointer),
        pointer.left_button_down,
        Instant::now(),
    );
    ACTIVE.set(Some(active));
    if let Some(hide) = change {
        cloak(active.source, hide);
    }
}

fn cloak(source: HWND, hidden: bool) {
    // Unlike SW_HIDE, cloaking doesn't deactivate a focused source (which
    // would cancel OLE) or change the source's logical visibility or bounds.
    let value = i32::from(hidden);
    unsafe {
        let _ = DwmSetWindowAttribute(
            source,
            DWMWA_CLOAK,
            (&raw const value).cast(),
            size_of_val(&value) as u32,
        );
    }
}

impl Drop for SourceGuard {
    fn drop(&mut self) {
        let Some(active) = ACTIVE.take() else {
            return;
        };
        unsafe {
            let _ = KillTimer(None, active.timer);
        }
        if matches!(active.panel, AutoHide::Hidden) {
            if self.dropped {
                // Avoid a flash before the caller completes normal panel teardown.
                unsafe {
                    let _ = SetWindowPos(
                        active.source,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_HIDEWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
                    );
                }
            }
            cloak(active.source, false);
        }
    }
}

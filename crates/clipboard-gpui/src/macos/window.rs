use anyhow::Context;
use gpui_kit::{Bounds, Pixels, Window};
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSPoint, NSRect};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub fn window_id(window: &Window) -> Option<isize> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    let view = handle.ns_view.as_ptr().cast::<AnyObject>();
    let native: *mut AnyObject = unsafe { msg_send![view, window] };
    (!native.is_null()).then_some(native as isize)
}

/// Configure only the menu host, outside GPUI borrows and before it is shown.
/// `NSPopUpWindowLevel` is 101: the parent menu floats above the history panel,
/// and its independently hosted submenu floats above the parent menu.
pub(crate) fn prepare_menu_window(native: isize, submenu: bool) {
    let native = native as *mut AnyObject;
    unsafe {
        // GPUI's titlebar: None still uses Titled | FullSizeContentView.
        // Borderless is zero; NonactivatingPanel (1 << 7) keeps popup focus behavior.
        const NONACTIVATING_PANEL: usize = 1 << 7;
        const MENU_WINDOW_LEVEL: isize = 102;
        const SUBMENU_WINDOW_LEVEL: isize = 103;
        let _: () = msg_send![native, setStyleMask: NONACTIVATING_PANEL];
        let _: () = msg_send![
            native,
            setLevel: if submenu { SUBMENU_WINDOW_LEVEL } else { MENU_WINDOW_LEVEL }
        ];
        let _: () = msg_send![native, setHasShadow: false];
        let _: () = msg_send![native, setOpaque: false];
        let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
        let _: () = msg_send![native, setBackgroundColor: clear];
    }
}

pub(crate) struct NotificationMotion {
    window: Retained<AnyObject>,
    top_left: NSPoint,
}

impl NotificationMotion {
    pub(crate) fn new(native: isize) -> anyhow::Result<Self> {
        // SAFETY: GPUI supplied a live NSWindow on the AppKit thread after placement.
        let window = unsafe { Retained::retain(native as *mut AnyObject) }
            .context("Missing notification NSWindow")?;
        let frame: NSRect = unsafe { msg_send![&window, frame] };
        Ok(Self {
            window,
            top_left: NSPoint::new(frame.origin.x, frame.origin.y + frame.size.height),
        })
    }

    pub(crate) fn apply(&self, dx: i32, dy: i32, opacity: f32) -> anyhow::Result<()> {
        // AppKit screen points increase upwards; the driver's offsets increase downwards.
        let point = NSPoint::new(
            self.top_left.x + f64::from(dx),
            self.top_left.y - f64::from(dy),
        );
        let alpha = f64::from(opacity.clamp(0., 1.));
        // SAFETY: the retained NSWindow is animated only on the AppKit thread.
        unsafe {
            let _: () = msg_send![&self.window, setFrameTopLeftPoint: point];
            let _: () = msg_send![&self.window, setAlphaValue: alpha];
        }
        Ok(())
    }
}

pub fn set_window_visible(window: &Window, visible: bool) {
    if let Some(native) = window_id(window) {
        let native = native as *mut AnyObject;
        unsafe {
            if visible {
                let _: () = msg_send![native, deminiaturize: std::ptr::null::<AnyObject>()];
                let _: () = msg_send![native, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
            } else {
                let _: () = msg_send![native, orderOut: std::ptr::null::<AnyObject>()];
            }
        }
        if visible {
            window.activate_window();
        }
    }
}

pub fn is_window_shown(window: &Window) -> bool {
    window_id(window)
        .is_some_and(|native| unsafe { msg_send![native as *mut AnyObject, isVisible] })
}

pub fn is_window_minimized(window: &Window) -> bool {
    window_id(window)
        .is_some_and(|native| unsafe { msg_send![native as *mut AnyObject, isMiniaturized] })
}

/// The non-activating panel already takes key focus when shown.
pub fn activate_for_input(window: &Window) {
    window.activate_window();
}

/// No-op on macOS: the non-activating panel takes key focus natively on click.
pub fn set_click_activate_bounds(_window: &Window, _bounds: Option<Bounds<Pixels>>) {}

const NORMAL_WINDOW_LEVEL: isize = 0;
const FLOATING_WINDOW_LEVEL: isize = 3;
/// Matches `NSPopUpWindowLevel`, the level GPUI assigns to `WindowKind::PopUp`.
const POPUP_WINDOW_LEVEL: isize = 101;

/// Keep a normal window above other apps, or return it to the normal level.
pub fn set_above(window: &Window, above: bool) {
    set_level(
        window,
        if above {
            FLOATING_WINDOW_LEVEL
        } else {
            NORMAL_WINDOW_LEVEL
        },
    );
}

#[derive(Clone, Copy)]
pub struct MainWindowLevel(isize);

pub fn lower_for_editor(window: &Window) -> Option<MainWindowLevel> {
    let native = window_id(window)? as *mut AnyObject;
    unsafe {
        let level: isize = msg_send![native, level];
        if level <= NORMAL_WINDOW_LEVEL {
            return None;
        }
        let _: () = msg_send![native, setLevel: NORMAL_WINDOW_LEVEL];
        Some(MainWindowLevel(level))
    }
}

pub fn restore_after_editor(window: &Window, level: MainWindowLevel) {
    set_level(window, level.0);
}

/// Restore the floating panel level used when the history window was created.
pub fn raise_above(window: &Window) {
    set_level(window, POPUP_WINDOW_LEVEL);
}

/// Order the window in front without changing its level.
pub fn raise_front(window: &Window) {
    let Some(native) = window_id(window) else {
        return;
    };
    let native = native as *mut AnyObject;
    // SAFETY: native is the live NSWindow for this GPUI window.
    unsafe {
        let _: () = msg_send![native, orderFrontRegardless];
    }
}

fn set_level(window: &Window, level: isize) {
    if let Some(native) = window_id(window) {
        unsafe {
            let _: () = msg_send![native as *mut AnyObject, setLevel: level];
        }
    }
}

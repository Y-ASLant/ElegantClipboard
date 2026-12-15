use super::{MAX_TRANSLATION_BYTES, TranslationError, too_long};
use crate::desktop;
use objc2::{MainThreadMarker, class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::NSString;
use std::{
    ffi::c_void,
    ptr::{NonNull, null, null_mut},
    sync::mpsc,
    time::{Duration, Instant},
};

const AX_ATTRIBUTE_UNSUPPORTED: i32 = -25205;
const AX_NOT_IMPLEMENTED: i32 = -25208;
const AX_NO_VALUE: i32 = -25212;
const AX_VALUE_CF_RANGE: u32 = 4;
const UTF8: u32 = 0x0800_0100;
const MAIN_THREAD_WAIT: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C)]
struct CFRange {
    location: isize,
    length: isize,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> *const c_void;
    fn AXUIElementCopyAttributeValue(
        element: *const c_void,
        attribute: *const c_void,
        value: *mut *const c_void,
    ) -> i32;
    fn AXUIElementGetPid(element: *const c_void, pid: *mut i32) -> i32;
    fn AXUIElementGetTypeID() -> usize;
    fn AXUIElementSetMessagingTimeout(element: *const c_void, timeout: f32) -> i32;
    fn AXValueGetTypeID() -> usize;
    fn AXValueGetValue(value: *const c_void, kind: u32, result: *mut c_void) -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFEqual(left: *const c_void, right: *const c_void) -> u8;
    fn CFGetTypeID(value: *const c_void) -> usize;
    fn CFRelease(value: *const c_void);
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetLength(string: *const c_void) -> isize;
    fn CFStringGetBytes(
        string: *const c_void,
        range: CFRange,
        encoding: u32,
        loss_byte: u8,
        external_representation: u8,
        buffer: *mut u8,
        capacity: isize,
        written: *mut isize,
    ) -> isize;
}

unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: unsafe extern "C" fn(*mut c_void),
    );
}

struct OwnedCf(NonNull<c_void>);

impl OwnedCf {
    fn ptr(&self) -> *const c_void {
        self.0.as_ptr()
    }

    fn attribute(&self, name: &str) -> Result<Option<Self>, i32> {
        let name = NSString::from_str(name);
        let mut value = null();
        let status = unsafe {
            AXUIElementCopyAttributeValue(
                self.ptr(),
                (&*name as *const NSString).cast(),
                &mut value,
            )
        };
        let owned = NonNull::new(value.cast_mut()).map(Self);
        match status {
            0 => Ok(owned),
            AX_NO_VALUE => Ok(None),
            error => Err(error),
        }
    }

    fn element_attribute(&self, name: &str, pid: u32) -> Result<Self, TranslationError> {
        let element =
            available(self.attribute(name))?.ok_or(TranslationError::SelectionUnavailable)?;
        if unsafe { CFGetTypeID(element.ptr()) } != unsafe { AXUIElementGetTypeID() } {
            return Err(TranslationError::SelectionUnavailable);
        }
        let mut owner = 0;
        if unsafe { AXUIElementGetPid(element.ptr(), &mut owner) } != 0 || owner as u32 != pid {
            return Err(TranslationError::SelectionChanged);
        }
        Ok(element)
    }

    fn set_timeout(&self) -> Result<(), TranslationError> {
        if unsafe { AXUIElementSetMessagingTimeout(self.ptr(), 0.25) } != 0 {
            return Err(TranslationError::SelectionUnavailable);
        }
        Ok(())
    }

    fn same(&self, other: &Self) -> bool {
        unsafe { CFEqual(self.ptr(), other.ptr()) != 0 }
    }
}

impl Drop for OwnedCf {
    fn drop(&mut self) {
        unsafe { CFRelease(self.ptr()) };
    }
}

pub(super) fn read(
    target: (isize, u32),
    copy: impl FnOnce(&dyn Fn() -> bool) -> Result<String, TranslationError>,
) -> Result<String, TranslationError> {
    // Keep these AX proxies on the translation thread, including across Copy.
    // Only the desktop's captured window token requires the main queue.
    objc2::rc::autoreleasepool(|_| {
        validate_target(target)?;
        let app = NonNull::new(unsafe { AXUIElementCreateApplication(target.1 as i32) }.cast_mut())
            .map(OwnedCf)
            .ok_or(TranslationError::SelectionUnavailable)?;
        app.set_timeout()?;
        let window = app.element_attribute("AXFocusedWindow", target.1)?;
        let element = app.element_attribute("AXFocusedUIElement", target.1)?;
        element.set_timeout()?;
        let editor = validate_element(&element, &window, target.1)?;
        validate_target(target)?;
        let check_focus = || {
            let current = app.element_attribute("AXFocusedUIElement", target.1)?;
            if !element.same(&current) || validate_element(&element, &window, target.1)? != editor {
                return Err(TranslationError::SelectionChanged);
            }
            validate_target(target)
        };
        let selection = match element.attribute("AXSelectedText") {
            Ok(Some(value)) => decode_string(&value)?,
            Ok(None) | Err(AX_ATTRIBUTE_UNSUPPORTED | AX_NOT_IMPLEMENTED) => String::new(),
            Err(_) => return Err(TranslationError::SelectionUnavailable),
        };
        check_focus()?;
        if !selection.is_empty() {
            return Ok(selection);
        }
        if MainThreadMarker::new().is_some() {
            return Err(TranslationError::NoText);
        }
        // An editor may copy a whole line at a collapsed caret. Document views
        // often omit the text and range even when their Copy command works.
        let range = editor.then(|| editor_range(&element)).transpose()?;
        let focused = || {
            check_focus().is_ok() && range.is_none_or(|range| editor_range(&element) == Ok(range))
        };
        copy(&focused)
    })
}

fn editor_range(element: &OwnedCf) -> Result<CFRange, TranslationError> {
    let value = match element.attribute("AXSelectedTextRange") {
        Ok(Some(value)) => value,
        Ok(None) | Err(AX_ATTRIBUTE_UNSUPPORTED | AX_NOT_IMPLEMENTED) => {
            return Err(TranslationError::NoText);
        }
        Err(_) => return Err(TranslationError::SelectionUnavailable),
    };
    let mut range = CFRange {
        location: 0,
        length: 0,
    };
    if unsafe { CFGetTypeID(value.ptr()) } != unsafe { AXValueGetTypeID() }
        || !unsafe { AXValueGetValue(value.ptr(), AX_VALUE_CF_RANGE, (&raw mut range).cast()) }
    {
        return Err(TranslationError::SelectionUnavailable);
    }
    if range.location < 0 || range.length <= 0 {
        return Err(TranslationError::NoText);
    }
    Ok(range)
}

fn validate_target(target: (isize, u32)) -> Result<(), TranslationError> {
    if MainThreadMarker::new().is_some() {
        return validate_on_main(target);
    }
    // AX window tokens are owned by the desktop target slot on the main thread.
    // Queue instead of blocking that queue during worker shutdown.
    let (sender, receiver) = mpsc::sync_channel(1);
    let request = Box::new(Request {
        target,
        expires: Instant::now() + MAIN_THREAD_WAIT,
        sender,
    });
    unsafe {
        dispatch_async_f(
            (&raw const _dispatch_main_q).cast(),
            Box::into_raw(request).cast(),
            run_request,
        );
    }
    receiver
        .recv_timeout(MAIN_THREAD_WAIT)
        .unwrap_or(Err(TranslationError::SelectionUnavailable))
}

struct Request {
    target: (isize, u32),
    expires: Instant,
    sender: mpsc::SyncSender<Result<(), TranslationError>>,
}

unsafe extern "C" fn run_request(context: *mut c_void) {
    let request = unsafe { Box::from_raw(context.cast::<Request>()) };
    if Instant::now() < request.expires {
        let result = objc2::rc::autoreleasepool(|_| validate_on_main(request.target));
        let _ = request.sender.send(result);
    }
}

fn validate_on_main(target: (isize, u32)) -> Result<(), TranslationError> {
    if desktop::unavailable_reason().is_some() {
        return Err(TranslationError::SelectionUnavailable);
    }
    let workspace: Retained<AnyObject> = unsafe { msg_send![class!(NSWorkspace), sharedWorkspace] };
    let application: Option<Retained<AnyObject>> =
        unsafe { msg_send![&workspace, frontmostApplication] };
    let application = application.ok_or(TranslationError::SelectionChanged)?;
    let pid: i32 = unsafe { msg_send![&application, processIdentifier] };
    if pid as u32 != target.1 || !desktop::target_alive(target) {
        return Err(TranslationError::SelectionChanged);
    }
    Ok(())
}

fn validate_element(
    element: &OwnedCf,
    window: &OwnedCf,
    pid: u32,
) -> Result<bool, TranslationError> {
    if !element.same(window) && !element.element_attribute("AXWindow", pid)?.same(window) {
        return Err(TranslationError::SelectionChanged);
    }
    let role =
        available(element.attribute("AXRole"))?.ok_or(TranslationError::SelectionUnavailable)?;
    let subrole = match element.attribute("AXSubrole") {
        Err(AX_ATTRIBUTE_UNSUPPORTED) => None,
        result => available(result)?,
    };
    let role = decode_string(&role)?;
    let subrole = subrole.as_ref().map(decode_string).transpose()?;
    editor_role(&role, subrole.as_deref())
}

fn editor_role(role: &str, subrole: Option<&str>) -> Result<bool, TranslationError> {
    if role == "AXSecureTextField" || subrole == Some("AXSecureTextField") {
        return Err(TranslationError::SelectionUnavailable);
    }
    Ok(matches!(role, "AXTextField" | "AXTextArea" | "AXComboBox"))
}

fn available<T>(result: Result<T, i32>) -> Result<T, TranslationError> {
    result.map_err(|_| TranslationError::SelectionUnavailable)
}

fn decode_string(value: &OwnedCf) -> Result<String, TranslationError> {
    if unsafe { CFGetTypeID(value.ptr()) } != unsafe { CFStringGetTypeID() } {
        return Err(TranslationError::SelectionUnavailable);
    }
    let length = unsafe { CFStringGetLength(value.ptr()) };
    if length as usize > MAX_TRANSLATION_BYTES {
        return Err(too_long());
    }
    let range = || CFRange {
        location: 0,
        length,
    };
    let mut size = 0;
    let measured =
        unsafe { CFStringGetBytes(value.ptr(), range(), UTF8, 0, 0, null_mut(), 0, &mut size) };
    if measured != length {
        return Err(TranslationError::SelectionUnavailable);
    }
    if size as usize > MAX_TRANSLATION_BYTES {
        return Err(too_long());
    }
    let mut text = vec![0; size as usize];
    let mut written = 0;
    let converted = unsafe {
        CFStringGetBytes(
            value.ptr(),
            range(),
            UTF8,
            0,
            0,
            text.as_mut_ptr(),
            size,
            &mut written,
        )
    };
    if converted != length || written != size {
        return Err(TranslationError::SelectionUnavailable);
    }
    String::from_utf8(text).map_err(|_| TranslationError::SelectionUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_views_can_copy_without_an_ax_range_but_editors_cannot() {
        for role in ["AXWebArea", "AXGroup", "AXStaticText", "AXWindow"] {
            assert_eq!(editor_role(role, None), Ok(false));
        }
        for role in ["AXTextField", "AXTextArea", "AXComboBox"] {
            assert_eq!(editor_role(role, None), Ok(true));
        }
    }

    #[test]
    fn secure_role_or_subrole_blocks_both_selection_paths() {
        let denied = Err(TranslationError::SelectionUnavailable);
        assert_eq!(editor_role("AXSecureTextField", None), denied);
        assert_eq!(
            editor_role("AXTextField", Some("AXSecureTextField")),
            denied
        );
    }
}

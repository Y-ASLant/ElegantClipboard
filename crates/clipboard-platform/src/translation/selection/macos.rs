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
const AX_NO_VALUE: i32 = -25212;
const UTF8: u32 = 0x0800_0100;
const MAIN_THREAD_WAIT: Duration = Duration::from_secs(2);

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

pub(super) fn read(target: (isize, u32)) -> Result<String, TranslationError> {
    if MainThreadMarker::new().is_some() {
        return read_on_main(target);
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
    sender: mpsc::SyncSender<Result<String, TranslationError>>,
}

unsafe extern "C" fn run_request(context: *mut c_void) {
    let request = unsafe { Box::from_raw(context.cast::<Request>()) };
    if Instant::now() < request.expires {
        let _ = request.sender.send(read_on_main(request.target));
    }
}

fn read_on_main(target: (isize, u32)) -> Result<String, TranslationError> {
    if desktop::unavailable_reason().is_some() {
        return Err(TranslationError::SelectionUnavailable);
    }
    objc2::rc::autoreleasepool(|_| {
        validate_target(target)?;
        let app = NonNull::new(unsafe { AXUIElementCreateApplication(target.1 as i32) }.cast_mut())
            .map(OwnedCf)
            .ok_or(TranslationError::SelectionUnavailable)?;
        app.set_timeout()?;
        let window = app.element_attribute("AXFocusedWindow", target.1)?;
        let focused = app.element_attribute("AXFocusedUIElement", target.1)?;
        focused.set_timeout()?;
        validate_element(&focused, &window, target.1)?;
        validate_target(target)?;

        let selection = focused.attribute("AXSelectedText");
        let current = app.element_attribute("AXFocusedUIElement", target.1)?;
        if !focused.same(&current) {
            return Err(TranslationError::SelectionChanged);
        }
        current.set_timeout()?;
        validate_element(&current, &window, target.1)?;
        validate_target(target)?;
        decode_string(&available(selection)?.ok_or(TranslationError::NoText)?)
    })
}

fn validate_target(target: (isize, u32)) -> Result<(), TranslationError> {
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

fn validate_element(element: &OwnedCf, window: &OwnedCf, pid: u32) -> Result<(), TranslationError> {
    if !element.element_attribute("AXWindow", pid)?.same(window) {
        return Err(TranslationError::SelectionChanged);
    }
    let role =
        available(element.attribute("AXRole"))?.ok_or(TranslationError::SelectionUnavailable)?;
    let subrole = match element.attribute("AXSubrole") {
        Err(AX_ATTRIBUTE_UNSUPPORTED) => None,
        result => available(result)?,
    };
    let secure = NSString::from_str("AXSecureTextField");
    let secure = (&*secure as *const NSString).cast();
    if unsafe { CFEqual(role.ptr(), secure) } != 0
        || subrole.is_some_and(|subrole| unsafe { CFEqual(subrole.ptr(), secure) } != 0)
    {
        return Err(TranslationError::SelectionUnavailable);
    }
    Ok(())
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

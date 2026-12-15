use crate::{
    desktop,
    service::{
        capture::{CaptureState, lock_capture_state},
        read_formats::PRIVATE_FORMATS,
    },
    translation::{
        MAX_TRANSLATION_BYTES,
        TranslationError::{self, NoText, SelectionChanged, SelectionUnavailable},
    },
};
use clipboard_core::{MAX_IMAGE_BYTES, MAX_NATIVE_FORMAT_TOTAL_BYTES};
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSArray, NSData, NSMutableArray, NSString, ns_string};
use std::{
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

const MAX_ITEMS: usize = 128;
const MAX_TYPES: usize = 64;
const COPY_WAIT: Duration = Duration::from_millis(650);
const POLL_INTERVAL: Duration = Duration::from_millis(8);

pub(super) fn read(
    (_, pid): (isize, u32),
    capture: &Mutex<CaptureState>,
    shortcut: &str,
    focused: impl Fn() -> bool,
) -> Result<String, TranslationError> {
    super::translation::wait_for_copy_keys(shortcut, &focused)?;
    objc2::rc::autoreleasepool(|_| {
        let board: Option<Retained<AnyObject>> =
            unsafe { msg_send![class!(NSPasteboard), generalPasteboard] };
        let board = board.ok_or(SelectionUnavailable)?;
        // The watcher cannot observe the temporary selection or recapture the restore.
        let mut state = lock_capture_state(capture).map_err(|_| SelectionUnavailable)?;
        let before = change_count(&board);
        let saved = snapshot(&board)?;
        let input = desktop::copy_input_counts();
        if !focused() || change_count(&board) != before {
            return Err(SelectionChanged);
        }
        desktop::send_copy(pid, shortcut).map_err(|_| SelectionUnavailable)?;
        let copied = wait_for_copy(&board, before)?;
        let unchanged = focused() && desktop::copy_input_counts() == input;
        let text = finish_copy(&board, &saved, copied, pid, &mut state, unchanged);
        drop(state);
        let text = text?;
        if !focused() {
            return Err(SelectionChanged);
        }
        Ok(text)
    })
}

fn finish_copy(
    board: &AnyObject,
    saved: &NSArray<AnyObject>,
    copied: isize,
    pid: u32,
    state: &mut CaptureState,
    focused: bool,
) -> Result<String, TranslationError> {
    if change_count(board) != copied {
        return Err(SelectionChanged);
    }
    let contents = items(board);
    // NSPasteboard has no public owner PID. Reject explicit foreign sources
    // before touching the payload or replacing the current clipboard.
    let identified = match &contents {
        Ok(items) => check_source(items, pid)?,
        Err(_) => false,
    };
    state.ignored_sequence = copied as u32;
    let text = if focused {
        contents.and_then(|items| copied_text(&items))
    } else if identified {
        Err(SelectionChanged)
    } else {
        return Err(SelectionChanged);
    };
    // Restore even when the new selection is private, unreadable or not text.
    restore(board, saved, copied, state)?;
    text
}

fn change_count(board: &AnyObject) -> isize {
    unsafe { msg_send![board, changeCount] }
}

fn wait_for_copy(board: &AnyObject, before: isize) -> Result<isize, TranslationError> {
    let deadline = Instant::now() + COPY_WAIT;
    loop {
        let current = change_count(board);
        if current != before {
            if before.checked_add(1) != Some(current) {
                return Err(SelectionChanged);
            }
            // clearContents changes ownership before the app publishes its items.
            while items(board).is_ok_and(|items| items.is_empty()) && Instant::now() < deadline {
                thread::sleep(POLL_INTERVAL);
                if change_count(board) != current {
                    return Err(SelectionChanged);
                }
            }
            return Ok(current);
        }
        if Instant::now() >= deadline {
            return Err(NoText);
        }
        thread::sleep(POLL_INTERVAL);
    }
}

fn items(board: &AnyObject) -> Result<Retained<NSArray<AnyObject>>, TranslationError> {
    let items: Option<Retained<NSArray<AnyObject>>> = unsafe { msg_send![board, pasteboardItems] };
    items.ok_or(SelectionUnavailable)
}

fn check_source(items: &NSArray<AnyObject>, pid: u32) -> Result<bool, TranslationError> {
    if items.len() > MAX_ITEMS {
        return Err(SelectionChanged);
    }
    let source = ns_string!("org.nspasteboard.source");
    let mut identified = false;
    for item in items.iter() {
        let types: Retained<NSArray<NSString>> = unsafe { msg_send![&item, types] };
        if types.containsObject(ns_string!("com.apple.is-remote-clipboard")) {
            return Err(SelectionChanged);
        }
        if types.containsObject(source) {
            let app: Option<Retained<AnyObject>> = unsafe {
                msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid as i32]
            };
            let app = app.ok_or(SelectionChanged)?;
            let bundle: Option<Retained<NSString>> = unsafe { msg_send![&app, bundleIdentifier] };
            let writer: Option<Retained<NSString>> =
                unsafe { msg_send![&item, stringForType: source] };
            if bundle.is_none() || bundle != writer {
                return Err(SelectionChanged);
            }
            identified = true;
        }
    }
    Ok(identified)
}

fn checked_types(item: &AnyObject) -> Result<Retained<NSArray<NSString>>, TranslationError> {
    let types: Retained<NSArray<NSString>> = unsafe { msg_send![item, types] };
    if types.is_empty() || types.len() > MAX_TYPES {
        return Err(SelectionUnavailable);
    }
    for kind in types.iter() {
        if kind.len() > 1024 {
            return Err(SelectionUnavailable);
        }
        let name = kind.to_string();
        if PRIVATE_FORMATS.contains(&name.as_str())
            || matches!(
                name.as_str(),
                "com.agilebits.onepassword"
                    | "de.petermaurer.TransientPasteboardType"
                    | "com.typeit4me.clipping"
                    | "Pasteboard generator type"
                    | "com.apple.pasteboard.promised-file-content-type"
                    | "com.apple.pasteboard.promised-file-url"
            )
        {
            return Err(SelectionUnavailable);
        }
        if name == "CanIncludeInClipboardHistory" {
            let value = data(item, &kind)?;
            // The retained pasteboard data is immutable for this comparison.
            if unsafe { value.as_bytes_unchecked() } != 1u32.to_le_bytes() {
                return Err(SelectionUnavailable);
            }
        }
    }
    Ok(types)
}

fn data(item: &AnyObject, kind: &NSString) -> Result<Retained<NSData>, TranslationError> {
    let data: Option<Retained<NSData>> = unsafe { msg_send![item, dataForType: kind] };
    data.ok_or(SelectionUnavailable)
}

fn copied_text(items: &NSArray<AnyObject>) -> Result<String, TranslationError> {
    // Multiple items can represent Finder files with display names, not a text range.
    if items.len() != 1 {
        return Err(NoText);
    }
    let item = items.firstObject().ok_or(NoText)?;
    let types = checked_types(&item)?;
    let plain = ns_string!("public.utf8-plain-text");
    if types.containsObject(ns_string!("public.file-url")) || !types.containsObject(plain) {
        return Err(NoText);
    }
    let bytes = data(&item, plain)?;
    if bytes.len() > MAX_TRANSLATION_BYTES {
        return Err(TranslationError::TooLong {
            limit: MAX_TRANSLATION_BYTES,
            bytes: true,
        });
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| SelectionUnavailable)
}

// Pasteboard items are bound to their source pasteboard. Materialize every
// representation in fresh items before sending Copy, including zero-byte data.
fn snapshot(board: &AnyObject) -> Result<Retained<NSMutableArray<AnyObject>>, TranslationError> {
    let original = items(board)?;
    if original.len() > MAX_ITEMS {
        return Err(SelectionUnavailable);
    }
    let saved = NSMutableArray::<AnyObject>::arrayWithCapacity(original.len());
    let mut remaining = MAX_NATIVE_FORMAT_TOTAL_BYTES + MAX_IMAGE_BYTES;
    for item in original.iter() {
        let detached: Retained<AnyObject> = unsafe { msg_send![class!(NSPasteboardItem), new] };
        for kind in checked_types(&item)?.iter() {
            let bytes = data(&item, &kind)?;
            remaining = remaining
                .checked_sub(bytes.len())
                .ok_or(SelectionUnavailable)?;
            let ok: bool = unsafe { msg_send![&detached, setData: &*bytes, forType: &*kind] };
            if !ok {
                return Err(SelectionUnavailable);
            }
        }
        saved.addObject(&detached);
    }
    Ok(saved)
}

fn restore(
    board: &AnyObject,
    saved: &NSArray<AnyObject>,
    copied: isize,
    state: &mut CaptureState,
) -> Result<(), TranslationError> {
    if change_count(board) != copied {
        return Err(SelectionChanged);
    }
    let cleared: isize = unsafe { msg_send![board, clearContents] };
    if copied.checked_add(1) != Some(cleared) || change_count(board) != cleared {
        return Err(SelectionChanged);
    }
    state.ignored_sequence = cleared as u32;
    if !saved.is_empty() {
        let written: bool = unsafe { msg_send![board, writeObjects: saved] };
        if !written {
            return Err(SelectionUnavailable);
        }
    }
    if change_count(board) != cleared {
        return Err(SelectionChanged);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestBoard(Retained<AnyObject>);

    impl Drop for TestBoard {
        fn drop(&mut self) {
            unsafe { msg_send![&self.0, releaseGlobally] }
        }
    }

    fn with_board(test: impl FnOnce(&AnyObject)) {
        objc2::rc::autoreleasepool(|_| {
            let board =
                TestBoard(unsafe { msg_send![class!(NSPasteboard), pasteboardWithUniqueName] });
            test(&board.0);
        });
    }

    fn publish(board: &AnyObject, values: &[&[u8]], marker: Option<&NSString>) -> isize {
        let plain = ns_string!("public.utf8-plain-text");
        let entries = NSMutableArray::<AnyObject>::new();
        for value in values {
            let entry: Retained<AnyObject> = unsafe { msg_send![class!(NSPasteboardItem), new] };
            let data = NSData::with_bytes(value);
            let ok: bool = unsafe { msg_send![&entry, setData: &*data, forType: plain] };
            assert!(ok);
            if let Some(kind) = marker {
                let data = NSData::with_bytes(&[0, 255, 0]);
                let ok: bool = unsafe { msg_send![&entry, setData: &*data, forType: kind] };
                assert!(ok);
            }
            entries.addObject(&entry);
        }
        let _: isize = unsafe { msg_send![board, clearContents] };
        let ok: bool = unsafe { msg_send![board, writeObjects: &*entries] };
        assert!(ok);
        change_count(board)
    }

    #[test]
    fn rejected_private_copy_restores_all_formats_and_item_order() {
        with_board(|board| {
            let custom = ns_string!("org.example.binary");
            let original = publish(board, &[b"one", b"two"], Some(custom));
            let saved = snapshot(board).unwrap();
            let private = ns_string!("org.nspasteboard.ConcealedType");
            publish(board, &[b"private"], Some(private));
            let copied = wait_for_copy(board, original).unwrap();
            let mut state = CaptureState::default();
            let result = finish_copy(board, &saved, copied, 1, &mut state, true);
            assert_eq!(result, Err(SelectionUnavailable));
            assert_eq!(state.ignored_sequence, change_count(board) as u32);
            let restored = items(board).unwrap();
            assert_eq!(restored.len(), 2);
            for (item, text) in restored.iter().zip([b"one", b"two"]) {
                let plain = ns_string!("public.utf8-plain-text");
                assert_eq!(data(&item, plain).unwrap().to_vec(), *text);
                assert_eq!(data(&item, custom).unwrap().to_vec(), [0, 255, 0]);
            }
        });
    }

    #[test]
    fn empty_pasteboard_is_restored_after_reading_text() {
        with_board(|board| {
            let saved = snapshot(board).unwrap();
            let copied = publish(board, &[b"selected"], None);
            let mut state = CaptureState::default();
            let result = finish_copy(board, &saved, copied, 1, &mut state, true);
            assert_eq!(result.as_deref(), Ok("selected"));
            assert!(items(board).unwrap().is_empty());
        });
    }

    #[test]
    fn a_remote_copy_is_neither_returned_nor_overwritten() {
        with_board(|board| {
            let saved = snapshot(board).unwrap();
            let remote = ns_string!("com.apple.is-remote-clipboard");
            let copied = publish(board, &[b"handoff"], Some(remote));
            let mut state = CaptureState::default();
            let result = finish_copy(board, &saved, copied, 1, &mut state, true);
            assert_eq!(result, Err(SelectionChanged));
            assert_eq!(change_count(board), copied);
        });
    }

    #[test]
    fn concurrent_copy_survives_restore() {
        with_board(|board| {
            let saved = snapshot(board).unwrap();
            let copied = publish(board, &[b"selected"], None);
            publish(board, &[b"later"], None);
            let mut state = CaptureState::default();
            assert_eq!(
                restore(board, &saved, copied, &mut state),
                Err(SelectionChanged)
            );
            let current = copied_text(&items(board).unwrap()).unwrap();
            assert_eq!(current, "later");
        });
    }
}

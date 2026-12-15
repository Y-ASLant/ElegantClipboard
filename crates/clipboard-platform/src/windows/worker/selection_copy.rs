use crate::{
    service::{
        capture::{CaptureState, lock_capture_state},
        clipboard_window::ClipboardWindow,
        privacy,
        read_content::retry_clipboard_read,
    },
    translation::{
        MAX_TRANSLATION_BYTES,
        TranslationError::{self, NoText, SelectionChanged, SelectionUnavailable},
    },
};
use std::{
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND,
    System::DataExchange::{GetClipboardOwner, GetClipboardSequenceNumber},
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
            KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_C, VK_CONTROL, VK_INSERT, VK_LWIN, VK_MENU,
            VK_RWIN, VK_SHIFT,
        },
        WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId},
    },
};

#[path = "selection_snapshot.rs"]
mod snapshot;

pub(super) fn read(
    (handle, pid): (isize, u32),
    capture: &Mutex<CaptureState>,
    shortcut: &str,
    focused: impl Fn() -> bool,
) -> Result<String, TranslationError> {
    let target = HWND(handle as *mut _);
    let key = copy_key(target, shortcut);
    if key == VK_INSERT && shortcut.eq_ignore_ascii_case("Ctrl+Insert") {
        return Err(SelectionUnavailable);
    }
    let trigger =
        crate::shortcut_parse::parse_shortcut(shortcut, true).map_err(|_| SelectionUnavailable)?;
    let held = || {
        keys_down(key)
            || unsafe { GetAsyncKeyState(trigger.key as i32) } < 0
            || trigger
                .numpad_key
                .is_some_and(|vk| unsafe { GetAsyncKeyState(vk as i32) } < 0)
    };
    let deadline = Instant::now() + Duration::from_millis(800);
    while held() {
        if unsafe { GetForegroundWindow() } != target || Instant::now() >= deadline {
            return Err(SelectionChanged);
        }
        thread::sleep(Duration::from_millis(10));
    }
    let window = ClipboardWindow::new().map_err(|_| SelectionUnavailable)?;
    let open = || retry_clipboard_read(|| window.open()).map_err(|_| SelectionUnavailable);
    // Keep our watcher and all other application writes outside the entire exchange.
    let mut state = lock_capture_state(capture).map_err(|_| SelectionUnavailable)?;
    let session = open()?;
    let saved = snapshot::Snapshot::capture(&session)?;
    let before = unsafe { GetClipboardSequenceNumber() };
    drop(session);
    if before == 0 || !focused() || held() || unsafe { GetClipboardSequenceNumber() } != before {
        return Err(SelectionChanged);
    }
    send_copy(key)?;

    let deadline = Instant::now() + Duration::from_millis(650);
    while unsafe { GetClipboardSequenceNumber() } == before {
        if Instant::now() >= deadline {
            return Err(NoText);
        }
        thread::sleep(Duration::from_millis(8));
    }
    // A different process may have copied in the meantime. Check and restore
    // under one OS lock, even for a non-text copy or a rejected selection.
    let session = open()?;
    let owner = unsafe { GetClipboardOwner() }.map_err(|_| SelectionChanged)?;
    let mut writer = 0;
    unsafe { GetWindowThreadProcessId(owner, Some(&mut writer)) };
    let sequence = unsafe { GetClipboardSequenceNumber() };
    if !is_target_copy(pid, before, writer, sequence) {
        return Err(SelectionChanged);
    }
    let text = copied_text();
    let restored = saved.restore(&session);
    state.ignored_sequence = unsafe { GetClipboardSequenceNumber() };
    restored?;
    text
}

fn is_target_copy(target: u32, before: u32, writer: u32, sequence: u32) -> bool {
    writer == target && sequence != 0 && sequence != before
}

fn copied_text() -> Result<String, TranslationError> {
    if privacy::excludes_history_locked().map_err(|_| SelectionUnavailable)? {
        return Err(SelectionUnavailable);
    }
    // Editors use these formats to distinguish an implicit whole-line copy
    // from text explicitly selected by the user.
    for name in [
        "MSDEVLineSelect",
        "VisualStudioEditorOperationsLineCutCopyClipboardTag",
    ] {
        let format = clipboard_win::register_format(name).ok_or(SelectionUnavailable)?;
        if clipboard_win::is_format_avail(format.get()) {
            return Err(NoText);
        }
    }
    let size = clipboard_win::size(clipboard_win::formats::CF_UNICODETEXT).ok_or(NoText)?;
    // Allow the UTF-16 terminator and the allocator's trailing alignment bytes.
    if size.get() > (MAX_TRANSLATION_BYTES + 1) * 2 + 16 {
        return Err(TranslationError::TooLong {
            limit: MAX_TRANSLATION_BYTES,
            bytes: true,
        });
    }
    clipboard_win::get(clipboard_win::formats::Unicode).map_err(|_| SelectionUnavailable)
}

fn copy_key(target: HWND, shortcut: &str) -> VIRTUAL_KEY {
    // Ctrl+C can interrupt a running command, or retrigger the translation hotkey.
    let mut class = [0u16; 128];
    let len = unsafe { GetClassNameW(target, &mut class) } as usize;
    let terminal = ["ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"]
        .iter()
        .any(|name| class[..len].iter().copied().eq(name.encode_utf16()));
    if terminal || shortcut.eq_ignore_ascii_case("Ctrl+C") {
        VK_INSERT
    } else {
        VK_C
    }
}

fn keys_down(key: VIRTUAL_KEY) -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, key]
        .into_iter()
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
}

fn send_copy(key: VIRTUAL_KEY) -> Result<(), TranslationError> {
    let input = |key, up| {
        let mut flags = if up {
            KEYEVENTF_KEYUP
        } else {
            Default::default()
        };
        if key == VK_INSERT {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        }
    };
    let keys = [
        input(VK_CONTROL, false),
        input(key, false),
        input(key, true),
        input(VK_CONTROL, true),
    ];
    let size = size_of::<INPUT>() as i32;
    match unsafe { SendInput(&keys, size) } {
        4 => Ok(()),
        sent => {
            if sent != 0 {
                let release = if sent == 2 { 2 } else { 3 };
                unsafe { SendInput(&keys[release..], size) };
            }
            Err(SelectionUnavailable)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_target_copy;

    #[test]
    fn stale_or_foreign_clipboard_must_neither_translate_nor_be_overwritten() {
        assert!(!is_target_copy(10, 42, 10, 42));
        assert!(!is_target_copy(10, 42, 11, 43));
        assert!(!is_target_copy(10, 42, 10, 0));
        // One copy can publish multiple formats and the sequence can wrap.
        assert!(is_target_copy(10, u32::MAX, 10, 3));
    }
}

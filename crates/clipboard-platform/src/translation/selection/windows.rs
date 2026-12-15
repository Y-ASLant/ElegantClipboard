use super::{MAX_TRANSLATION_BYTES, TranslationError, too_long};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{E_NOINTERFACE, HWND, LPARAM, POINT, WPARAM},
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::{
        Accessibility::{
            CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement,
            IUIAutomationTextPattern, TextPatternRangeEndpoint_End as End,
            TextPatternRangeEndpoint_Start as Start, UIA_CustomControlTypeId,
            UIA_DocumentControlTypeId, UIA_E_NOTSUPPORTED, UIA_EditControlTypeId,
            UIA_GroupControlTypeId, UIA_PaneControlTypeId, UIA_TextPatternId,
            UIA_WindowControlTypeId,
        },
        WindowsAndMessaging::{
            GA_ROOT, GUITHREADINFO, GetAncestor, GetClassNameW, GetForegroundWindow,
            GetGUIThreadInfo, GetPhysicalCursorPos, GetWindowThreadProcessId, SMTO_ABORTIFHUNG,
            SMTO_BLOCK, SendMessageTimeoutW, WindowFromPhysicalPoint,
        },
    },
};

struct ComApartment;

impl ComApartment {
    fn enter() -> Result<Self, TranslationError> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|_| TranslationError::SelectionUnavailable)?;
        Ok(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub(super) fn read(
    target: (isize, u32),
    copy: impl FnOnce(&dyn Fn() -> bool) -> Result<String, TranslationError>,
) -> Result<String, TranslationError> {
    let focus = window_focus(target)?;
    // UI Automation clients without a window belong on a dedicated MTA thread.
    let _apartment = ComApartment::enter()?;
    let ui: IUIAutomation2 =
        available(unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) })?;
    available(unsafe { ui.SetConnectionTimeout(1_000) })?;
    available(unsafe { ui.SetTransactionTimeout(1_000) })?;

    let root = available(unsafe { ui.ElementFromHandle(HWND(target.0 as *mut _)) })?;
    let (element, mut provider) = focused_provider(&ui, &root, target, focus)?;
    let mut source = element.clone();
    let mut point = None;
    if provider.is_none() && is_container(&element)? {
        // A reader may keep focus on the host. Only trust ranges under the
        // pointer inside that host. Copy itself always targets keyboard focus.
        let mut cursor = POINT::default();
        if unsafe { GetPhysicalCursorPos(&mut cursor) }.is_ok()
            && unsafe { GetAncestor(WindowFromPhysicalPoint(cursor), GA_ROOT) }.0 as isize
                == target.0
            && let Ok(hit) = unsafe { ui.ElementFromPoint(cursor) }
        {
            source = hit;
            provider = text_provider(&ui, &root, &source, target.1, Some(&element))?;
            point = Some(cursor);
        }
    }
    let focused = || {
        unsafe { ui.GetFocusedElement() }.is_ok_and(|current| {
            unsafe { ui.CompareElements(&element, &current) }.is_ok_and(|same| same.as_bool())
                && unsafe { current.CurrentIsPassword() }.is_ok_and(|value| !value.as_bool())
                && window_focus(target) == Ok(focus)
        })
    };
    if window_focus(target)? != focus {
        return Err(TranslationError::SelectionChanged);
    }
    if let Some(provider) = provider {
        let edit =
            available(unsafe { provider.element.CurrentControlType() })? == UIA_EditControlTypeId;
        if edit && point.is_some() {
            return Err(TranslationError::SelectionUnavailable);
        }
        let selected = selected_text(&provider.pattern, point);
        let checked = text_provider(&ui, &root, &source, target.1, point.map(|_| &element))?
            .ok_or(TranslationError::SelectionChanged)?;
        if !available(unsafe { ui.CompareElements(&provider.element, &checked.element) })?.as_bool()
            || !focused()
        {
            return Err(TranslationError::SelectionChanged);
        }
        match selected {
            // Editors can copy the entire line for a collapsed caret.
            Ok(text) if !text.is_empty() || edit => return Ok(text),
            Ok(_) | Err(TranslationError::SelectionUnavailable | TranslationError::NoText) => {}
            Err(error) => return Err(error),
        }
    }
    check_editor_selection(focus)?;
    let selected = copy(&focused)?;
    if !focused() {
        return Err(TranslationError::SelectionChanged);
    }
    Ok(selected)
}

// Scintilla can implement Ctrl+C as CopyAllowLine even in read-only documents.
// Query the empty-selection flag without requesting any cross-process text buffer.
fn check_editor_selection(focus: HWND) -> Result<(), TranslationError> {
    const SCI_GETSELECTIONEMPTY: u32 = 2650;
    let mut class = [0u16; 32];
    let len = unsafe { GetClassNameW(focus, &mut class) } as usize;
    if class[..len].iter().copied().eq("Scintilla".encode_utf16()) {
        let mut empty = 0;
        let sent = unsafe {
            SendMessageTimeoutW(
                focus,
                SCI_GETSELECTIONEMPTY,
                WPARAM(0),
                LPARAM(0),
                SMTO_BLOCK | SMTO_ABORTIFHUNG,
                100,
                Some(&mut empty),
            )
        };
        if sent.0 == 0 {
            return Err(TranslationError::SelectionUnavailable);
        }
        if empty != 0 {
            return Err(TranslationError::NoText);
        }
    }
    Ok(())
}

fn window_focus((handle, pid): (isize, u32)) -> Result<HWND, TranslationError> {
    let window = unsafe { GetForegroundWindow() };
    if window.0 as isize != handle {
        return Err(TranslationError::SelectionChanged);
    }
    let mut owner = 0;
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
    if owner != pid || thread == 0 {
        return Err(TranslationError::SelectionChanged);
    }
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    available(unsafe { GetGUIThreadInfo(thread, &mut info) })?;
    if info.hwndFocus.0.is_null() || unsafe { GetAncestor(info.hwndFocus, GA_ROOT) } != window {
        return Err(TranslationError::SelectionChanged);
    }
    Ok(info.hwndFocus)
}

fn focused_provider(
    ui: &IUIAutomation,
    root: &IUIAutomationElement,
    target: (isize, u32),
    focus: HWND,
) -> Result<(IUIAutomationElement, Option<TextProvider>), TranslationError> {
    let initial = available(unsafe { ui.GetFocusedElement() })?;
    let provider = text_provider(ui, root, &initial, target.1, None)?;
    // Chromium can return an unfocused host pane while it starts exposing the
    // renderer. Only accept its own descendant, never a different focus branch.
    if provider.is_none()
        && is_container(&initial)?
        && !available(unsafe { initial.CurrentHasKeyboardFocus() })?.as_bool()
    {
        let deadline = Instant::now() + Duration::from_millis(100);
        while Instant::now() < deadline {
            if window_focus(target)? != focus {
                return Err(TranslationError::SelectionChanged);
            }
            let next = available(unsafe { ui.GetFocusedElement() })?;
            if !available(unsafe { ui.CompareElements(&initial, &next) })?.as_bool() {
                let provider = text_provider(ui, root, &next, target.1, Some(&initial))?;
                return Ok((next, provider));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    Ok((initial, provider))
}

fn is_container(element: &IUIAutomationElement) -> Result<bool, TranslationError> {
    let role = available(unsafe { element.CurrentControlType() })?;
    Ok([
        UIA_PaneControlTypeId,
        UIA_WindowControlTypeId,
        UIA_GroupControlTypeId,
        UIA_CustomControlTypeId,
    ]
    .contains(&role))
}

struct TextProvider {
    element: IUIAutomationElement,
    pattern: IUIAutomationTextPattern,
}

fn text_provider(
    ui: &IUIAutomation,
    root: &IUIAutomationElement,
    element: &IUIAutomationElement,
    pid: u32,
    mut required: Option<&IUIAutomationElement>,
) -> Result<Option<TextProvider>, TranslationError> {
    let walker = available(unsafe { ui.RawViewWalker() })?;
    let mut ancestor = element.clone();
    let mut provider = None;
    let mut boundary = false;
    // A focused article or link can delegate selection to the enclosing document.
    // Validate the whole path before reading any text, even after finding a pattern.
    for _ in 0..128 {
        if available(unsafe { ancestor.CurrentProcessId() })? as u32 != pid {
            return Err(TranslationError::SelectionChanged);
        }
        if available(unsafe { ancestor.CurrentIsPassword() })?.as_bool() {
            return Err(TranslationError::SelectionUnavailable);
        }
        if let Some(host) = required
            && available(unsafe { ui.CompareElements(host, &ancestor) })?.as_bool()
        {
            required = None;
        }
        if provider.is_none() && !boundary {
            match unsafe { ancestor.GetCurrentPatternAs(UIA_TextPatternId) } {
                Ok(pattern) => {
                    provider = Some(TextProvider {
                        element: ancestor.clone(),
                        pattern,
                    })
                }
                // A null pattern returned with S_OK is represented as an error by windows-rs.
                Err(error)
                    if error.code().is_ok()
                        || error.code() == E_NOINTERFACE
                        || error.code().0 as u32 == UIA_E_NOTSUPPORTED =>
                {
                    // Never borrow a parent document's selection across this boundary.
                    // Still validate every ancestor before allowing a focused copy.
                    let role = available(unsafe { ancestor.CurrentControlType() })?;
                    boundary = role == UIA_EditControlTypeId || role == UIA_DocumentControlTypeId;
                }
                // Broken pattern providers can still implement native Copy. Never
                // let a pattern failure skip the remaining password and root checks.
                Err(_) => boundary = true,
            }
        }
        if available(unsafe { ui.CompareElements(root, &ancestor) })?.as_bool() {
            if required.is_some() {
                return Err(TranslationError::SelectionChanged);
            }
            return Ok(provider);
        }
        ancestor = available(unsafe { walker.GetParentElement(&ancestor) })?;
    }
    Err(TranslationError::SelectionUnavailable)
}

fn selected_text(
    pattern: &IUIAutomationTextPattern,
    point: Option<POINT>,
) -> Result<String, TranslationError> {
    let ranges = available(unsafe { pattern.GetSelection() })?;
    let count = available(unsafe { ranges.Length() })?;
    if !(0..=128).contains(&count) {
        return Err(TranslationError::SelectionUnavailable);
    }
    let cursor = point
        .map(|p| available(unsafe { pattern.RangeFromPoint(p) }))
        .transpose()?;
    let mut hit = cursor.is_none();
    let mut text = String::new();
    for index in 0..count {
        let range = available(unsafe { ranges.GetElement(index) })?;
        if let Some(cursor) = &cursor
            && available(unsafe { range.CompareEndpoints(Start, cursor, Start) })? <= 0
            && available(unsafe { range.CompareEndpoints(End, cursor, Start) })? >= 0
            && available(unsafe { range.CompareEndpoints(Start, &range, End) })? < 0
        {
            hit = true;
        }
        // A request for just the remaining capacity could silently truncate the text.
        let limit = MAX_TRANSLATION_BYTES - text.len();
        let wide = available(unsafe { range.GetText((limit + 1) as i32) })?;
        append_range(&mut text, &wide)?;
    }
    if !hit {
        return Err(TranslationError::NoText);
    }
    Ok(text)
}

fn append_range(text: &mut String, wide: &[u16]) -> Result<(), TranslationError> {
    if wide.is_empty() {
        return Ok(());
    }
    if wide.len() + usize::from(!text.is_empty()) > MAX_TRANSLATION_BYTES - text.len() {
        return Err(too_long());
    }
    if !text.is_empty() {
        text.push('\n');
    }
    for scalar in char::decode_utf16(wide.iter().copied()) {
        let scalar = scalar.map_err(|_| TranslationError::SelectionUnavailable)?;
        if scalar.len_utf8() > MAX_TRANSLATION_BYTES - text.len() {
            return Err(too_long());
        }
        text.push(scalar);
    }
    Ok(())
}

fn available<T>(result: windows::core::Result<T>) -> Result<T, TranslationError> {
    result.map_err(|_| TranslationError::SelectionUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_range_cannot_exceed_the_utf8_byte_budget() {
        let mut text = "x".repeat(MAX_TRANSLATION_BYTES - 4);
        assert_eq!(append_range(&mut text, &[0xd83d, 0xde42]), Err(too_long()));
    }

    #[test]
    fn disjoint_ranges_keep_selection_boundaries_without_carets() {
        let mut text = String::new();
        append_range(&mut text, &[b'a'.into()]).unwrap();
        append_range(&mut text, &[]).unwrap();
        append_range(&mut text, &[0x4e2d]).unwrap();
        assert_eq!(text, "a\n中");
    }
}

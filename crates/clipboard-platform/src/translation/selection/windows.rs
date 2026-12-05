use super::{MAX_TRANSLATION_BYTES, TranslationError, too_long};
use windows::Win32::{
    Foundation::HWND,
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::{
        Accessibility::{
            CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement,
            IUIAutomationTextPattern, UIA_TextPatternId,
        },
        WindowsAndMessaging::{
            GA_ROOT, GUITHREADINFO, GetAncestor, GetForegroundWindow, GetGUIThreadInfo,
            GetWindowThreadProcessId,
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

pub(super) fn read(target: (isize, u32)) -> Result<String, TranslationError> {
    let focus = window_focus(target)?;
    // UI Automation clients without a window belong on a dedicated MTA thread.
    let _apartment = ComApartment::enter()?;
    let ui: IUIAutomation2 =
        available(unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) })?;
    available(unsafe { ui.SetConnectionTimeout(1_000) })?;
    available(unsafe { ui.SetTransactionTimeout(1_000) })?;

    let root = available(unsafe { ui.ElementFromHandle(HWND(target.0 as *mut _)) })?;
    let element = available(unsafe { ui.GetFocusedElement() })?;
    validate_element(&ui, &root, &element, target.1)?;
    if window_focus(target)? != focus {
        return Err(TranslationError::SelectionChanged);
    }

    let selected = selected_text(&element);
    let current = available(unsafe { ui.GetFocusedElement() })?;
    if !available(unsafe { ui.CompareElements(&element, &current) })?.as_bool()
        || window_focus(target)? != focus
    {
        return Err(TranslationError::SelectionChanged);
    }
    validate_element(&ui, &root, &current, target.1)?;
    if window_focus(target)? != focus {
        return Err(TranslationError::SelectionChanged);
    }
    selected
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

fn validate_element(
    ui: &IUIAutomation,
    root: &IUIAutomationElement,
    element: &IUIAutomationElement,
    pid: u32,
) -> Result<(), TranslationError> {
    if available(unsafe { element.CurrentProcessId() })? as u32 != pid {
        return Err(TranslationError::SelectionChanged);
    }
    let walker = available(unsafe { ui.RawViewWalker() })?;
    let mut ancestor = element.clone();
    // Virtual controls often have no HWND. Their raw UIA tree must still lead
    // back to the captured window; also check the hosting controls for passwords.
    for _ in 0..128 {
        if available(unsafe { ancestor.CurrentIsPassword() })?.as_bool() {
            return Err(TranslationError::SelectionUnavailable);
        }
        if available(unsafe { ui.CompareElements(root, &ancestor) })?.as_bool() {
            return Ok(());
        }
        ancestor = available(unsafe { walker.GetParentElement(&ancestor) })?;
    }
    Err(TranslationError::SelectionUnavailable)
}

fn selected_text(element: &IUIAutomationElement) -> Result<String, TranslationError> {
    let pattern: IUIAutomationTextPattern =
        available(unsafe { element.GetCurrentPatternAs(UIA_TextPatternId) })?;
    let ranges = available(unsafe { pattern.GetSelection() })?;
    let count = available(unsafe { ranges.Length() })?;
    if !(0..=128).contains(&count) {
        return Err(TranslationError::SelectionUnavailable);
    }
    let mut text = String::new();
    for index in 0..count {
        let range = available(unsafe { ranges.GetElement(index) })?;
        // A request for just the remaining capacity could silently truncate the text.
        let limit = MAX_TRANSLATION_BYTES - text.len();
        let wide = available(unsafe { range.GetText((limit + 1) as i32) })?;
        append_range(&mut text, &wide)?;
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

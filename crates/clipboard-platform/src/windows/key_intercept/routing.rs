use super::{PanelInput, PanelKeyboardScope};
use crate::hotkey::HotkeyBinding;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL,
    MOD_SHIFT, MOD_WIN, ToUnicodeEx, VIRTUAL_KEY, VK_A, VK_BACK, VK_BROWSER_BACK, VK_CAPITAL,
    VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F, VK_F1, VK_F24, VK_HOME, VK_INSERT,
    VK_LAUNCH_APP2, VK_LEFT, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NEXT, VK_NUMLOCK, VK_PAUSE, VK_PRIOR,
    VK_RETURN, VK_RIGHT, VK_RMENU, VK_RWIN, VK_SCROLL, VK_SHIFT, VK_SNAPSHOT, VK_TAB, VK_UP,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeyRoute {
    PassThrough,
    CaptureAll,
    Navigation,
    SearchEdit,
    SearchText,
}

pub(super) fn modifiers() -> HOT_KEY_MODIFIERS {
    let key_down = |vk: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(vk.0)) } < 0;
    let mut modifiers = HOT_KEY_MODIFIERS::default();
    for (vk, flag) in [
        (VK_CONTROL, MOD_CONTROL),
        (VK_SHIFT, MOD_SHIFT),
        (VK_MENU, MOD_ALT),
    ] {
        if key_down(vk) {
            modifiers |= flag;
        }
    }
    if key_down(VK_LWIN) || key_down(VK_RWIN) {
        modifiers |= MOD_WIN;
    }
    modifiers
}

pub(super) fn route_key(
    scope: PanelKeyboardScope,
    vk: VIRTUAL_KEY,
    modifiers: HOT_KEY_MODIFIERS,
    global_hotkeys: &[HotkeyBinding],
) -> KeyRoute {
    use KeyRoute::*;

    let control = modifiers.0 & MOD_CONTROL.0 != 0;
    let shift = modifiers.0 & MOD_SHIFT.0 != 0;
    // System navigation and registered hotkeys take precedence in either mode.
    if modifiers.0 & (MOD_ALT | MOD_WIN).0 != 0
        || (vk == VK_ESCAPE && control)
        || matches!(
            vk,
            VK_SHIFT
                | VK_CONTROL
                | VK_MENU
                | VK_LWIN
                | VK_RWIN
                | VK_CAPITAL
                | VK_NUMLOCK
                | VK_SCROLL
                | VK_SNAPSHOT
                | VK_PAUSE
        )
        || (VK_LSHIFT.0..=VK_RMENU.0).contains(&vk.0)
        || (VK_BROWSER_BACK.0..=VK_LAUNCH_APP2.0).contains(&vk.0)
        || global_hotkeys.contains(&(modifiers, u32::from(vk.0)))
    {
        return PassThrough;
    }
    if scope == PanelKeyboardScope::Full {
        return CaptureAll;
    }

    match vk {
        VK_UP | VK_DOWN | VK_HOME | VK_END | VK_ESCAPE if !control && !shift => Navigation,
        VK_PRIOR | VK_NEXT if !control && !shift && scope == PanelKeyboardScope::Navigation => {
            Navigation
        }
        VK_LEFT | VK_RIGHT if !shift => Navigation,
        VK_RETURN if !(control && shift) => Navigation,
        VK_F if control => Navigation,
        _ if scope != PanelKeyboardScope::Search => PassThrough,
        VK_BACK if !shift => SearchEdit,
        VK_DELETE if !control && !shift => SearchEdit,
        VK_A if control && !shift => SearchEdit,
        _ if !control => SearchText,
        _ => PassThrough,
    }
}

pub(super) fn panel_input(
    route: KeyRoute,
    vk: VIRTUAL_KEY,
    scan_code: u32,
    thread: u32,
    modifiers: HOT_KEY_MODIFIERS,
) -> Option<PanelInput> {
    let control = modifiers.0 & MOD_CONTROL.0 != 0;
    let shift = modifiers.0 & MOD_SHIFT.0 != 0;
    if matches!(route, KeyRoute::CaptureAll | KeyRoute::SearchText)
        && !control
        && let Some(text) = translated_text(vk, scan_code, thread, shift)
    {
        return Some(PanelInput::Text {
            unmodified_space: !shift && text == " ",
            text,
        });
    }
    if route == KeyRoute::SearchText {
        return None;
    }
    Some(PanelInput::Shortcut {
        key: shortcut_key(vk)?,
        control,
        shift,
    })
}

fn shortcut_key(vk: VIRTUAL_KEY) -> Option<String> {
    let key = match vk {
        VK_UP => "up",
        VK_DOWN => "down",
        VK_LEFT => "left",
        VK_RIGHT => "right",
        VK_HOME => "home",
        VK_END => "end",
        VK_PRIOR => "pageup",
        VK_NEXT => "pagedown",
        VK_RETURN => "enter",
        VK_ESCAPE => "escape",
        VK_BACK => "backspace",
        VK_DELETE => "delete",
        VK_TAB => "tab",
        VK_INSERT => "insert",
        _ if (VK_F1.0..=VK_F24.0).contains(&vk.0) => {
            return Some(format!("f{}", vk.0 - VK_F1.0 + 1));
        }
        _ => {
            let ascii = u8::try_from(vk.0).ok()?;
            if ascii.is_ascii_uppercase() || ascii.is_ascii_digit() {
                return Some(char::from(ascii.to_ascii_lowercase()).into());
            }
            crate::shortcut_parse::OEM_KEYS
                .iter()
                .find_map(|&(label, code)| (vk == code).then_some(label))?
        }
    };
    Some(key.into())
}

fn translated_text(vk: VIRTUAL_KEY, scan_code: u32, thread: u32, shift: bool) -> Option<String> {
    let mut state = [0; 256];
    state[usize::from(VK_SHIFT.0)] = if shift { 0x80 } else { 0 };
    state[usize::from(VK_CAPITAL.0)] = (unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1) as u8;
    state[usize::from(VK_NUMLOCK.0)] = (unsafe { GetKeyState(i32::from(VK_NUMLOCK.0)) } & 1) as u8;
    let layout = unsafe { GetKeyboardLayout(thread) };
    let mut units = [0; 8];
    // Bit 2 prevents ToUnicodeEx from changing the OS dead-key state.
    let count = unsafe {
        ToUnicodeEx(
            u32::from(vk.0),
            scan_code,
            &state,
            &mut units,
            4,
            Some(layout),
        )
    };
    if count <= 0 {
        return None;
    }
    let text = String::from_utf16(units.get(..count as usize)?).ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::{
        KeyRoute::{self, CaptureAll, PassThrough, SearchEdit, SearchText},
        PanelKeyboardScope::{self, Full, Search},
        route_key, shortcut_key,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_A, VK_DELETE, VK_END, VK_ESCAPE,
        VK_F, VK_HOME, VK_NEXT, VK_PRIOR, VK_V,
    };

    #[test]
    fn punctuation_bindings_round_trip_through_the_passive_panel() {
        use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;
        for (key, code) in "`-=[]\\;',./".chars().zip([
            0xc0, 0xbd, 0xbb, 0xdb, 0xdd, 0xdc, 0xba, 0xde, 0xbc, 0xbe, 0xbf,
        ]) {
            let vk = VIRTUAL_KEY(code);
            let parsed =
                crate::shortcut_parse::parse_paste_shortcut(&format!("Ctrl+Shift+{key}")).unwrap();
            let mods = MOD_CONTROL | MOD_SHIFT;
            assert_eq!(parsed.modifiers, mods);
            assert_eq!(parsed.key, u32::from(code));
            assert_eq!(
                route_key(Full, vk, mods, &[(parsed.modifiers, parsed.key)]),
                PassThrough
            );
            let Some(super::PanelInput::Shortcut {
                key: forwarded,
                control: true,
                shift: true,
            }) = super::panel_input(CaptureAll, vk, 0, 0, mods)
            else {
                panic!("missing panel shortcut for {key}");
            };
            assert_eq!(forwarded, key.to_string());
        }
    }

    #[test]
    fn system_and_registered_hotkeys_take_precedence_in_both_modes() {
        let registered = [(MOD_CONTROL, u32::from(VK_F.0))];
        for scope in [Full, PanelKeyboardScope::Navigation, Search] {
            assert_eq!(
                route_key(scope, VK_F, MOD_CONTROL, &registered),
                PassThrough
            );
            assert_eq!(
                route_key(scope, VK_ESCAPE, MOD_CONTROL | MOD_SHIFT, &registered),
                PassThrough,
            );
            assert_eq!(
                route_key(scope, VK_PRIOR, MOD_ALT, &registered),
                PassThrough
            );
        }
    }

    #[test]
    fn limited_mode_routes_ordinary_text_only_while_search_is_focused() {
        let no_modifiers = HOT_KEY_MODIFIERS::default();
        let nav = PanelKeyboardScope::Navigation;
        assert_eq!(route_key(Full, VK_A, no_modifiers, &[]), CaptureAll);
        assert_eq!(route_key(nav, VK_A, no_modifiers, &[]), PassThrough);
        assert_eq!(route_key(Search, VK_A, no_modifiers, &[]), SearchText);
        assert_eq!(route_key(nav, VK_DELETE, no_modifiers, &[]), PassThrough);
        assert_eq!(route_key(Search, VK_DELETE, no_modifiers, &[]), SearchEdit);
        assert_eq!(route_key(Search, VK_A, MOD_CONTROL, &[]), SearchEdit);
        assert_eq!(route_key(Search, VK_V, MOD_CONTROL, &[]), PassThrough);
        assert_eq!(route_key(Full, VK_V, MOD_CONTROL, &[]), CaptureAll);
        assert_eq!(route_key(nav, VK_F, MOD_CONTROL, &[]), KeyRoute::Navigation);
        assert_eq!(
            route_key(nav, VK_F, MOD_CONTROL | MOD_SHIFT, &[]),
            KeyRoute::Navigation
        );
    }

    #[test]
    fn passive_navigation_reaches_the_history_bindings() {
        for (vk, expected) in [
            (VK_PRIOR, "pageup"),
            (VK_NEXT, "pagedown"),
            (VK_HOME, "home"),
            (VK_END, "end"),
        ] {
            assert_eq!(
                route_key(
                    PanelKeyboardScope::Navigation,
                    vk,
                    HOT_KEY_MODIFIERS::default(),
                    &[]
                ),
                KeyRoute::Navigation,
            );
            assert_eq!(shortcut_key(vk).as_deref(), Some(expected));
        }
        assert_eq!(shortcut_key(VK_DELETE).as_deref(), Some("delete"));
    }
}

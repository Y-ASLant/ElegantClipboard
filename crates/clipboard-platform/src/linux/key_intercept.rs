//! Passive grabs let the visible history panel handle keys without taking X11 focus.
use super::x11::X11;
pub use crate::key_intercept_types::PanelKeyboardScope;
use anyhow::Result;
use async_channel::Sender;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{
            Allow, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, GrabMode, MapState,
            ModMask,
        },
    },
};
use xkeysym::{Keysym, key};

const SHIFT: u16 = 1;
const CAPS_LOCK: u16 = 2;
const CONTROL: u16 = 4;

pub struct InterceptedKey {
    pub input: PanelInput,
    pub is_held: bool,
    pub search_only: bool,
}

pub enum PanelInput {
    Shortcut {
        key: String,
        control: bool,
        shift: bool,
    },
    Text {
        character: char,
        unmodified_space: bool,
    },
}

fn shortcut(symbol: u32) -> Option<&'static str> {
    Some(match symbol {
        key::Up | key::KP_Up => "up",
        key::Down | key::KP_Down => "down",
        key::Left | key::KP_Left => "left",
        key::Right | key::KP_Right => "right",
        key::Home | key::KP_Home => "home",
        key::End | key::KP_End => "end",
        key::Prior | key::KP_Prior => "pageup",
        key::Next | key::KP_Next => "pagedown",
        key::Return | key::KP_Enter => "enter",
        key::Delete | key::KP_Delete => "delete",
        key::Escape => "escape",
        key::BackSpace => "backspace",
        key::Tab | key::ISO_Left_Tab => "tab",
        key::Insert | key::KP_Insert => "insert",
        key::F1..=key::F24 => {
            const NAMES: [&str; 24] = [
                "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12", "f13",
                "f14", "f15", "f16", "f17", "f18", "f19", "f20", "f21", "f22", "f23", "f24",
            ];
            NAMES[(symbol - key::F1) as usize]
        }
        _ => return None,
    })
}

fn printable(symbol: u32) -> Option<char> {
    Keysym::new(symbol)
        .key_char()
        .filter(|character| !character.is_control())
}

fn classify(
    scope: PanelKeyboardScope,
    symbols: &[u32],
    state: u16,
    locks: u16,
    num_lock: u16,
    is_held: bool,
) -> Option<InterceptedKey> {
    let modifiers = state & 0xff & !locks;
    if modifiers & !(SHIFT | CONTROL) != 0 {
        return None;
    }
    let shift = modifiers & SHIFT != 0;
    let control = modifiers & CONTROL != 0;
    let group = usize::from(state >> 13) * 2;
    let symbol = |index: usize| symbols.get(index).copied().filter(|&value| value != 0);
    let group = if symbol(group).is_some() { group } else { 0 };
    let base = symbol(group)?;
    let shifted = symbol(group + 1);
    let full = scope == PanelKeyboardScope::Full;
    let search = scope == PanelKeyboardScope::Search;
    let shortcut_input = |name: &str, search_only| InterceptedKey {
        input: PanelInput::Shortcut {
            key: name.to_owned(),
            control,
            shift,
        },
        is_held,
        search_only,
    };
    let caps = state & CAPS_LOCK != 0 && printable(base).is_some_and(char::is_alphabetic);
    let alternate = if shifted.is_some_and(|value| (key::KP_Space..=key::KP_Equal).contains(&value))
    {
        (state & num_lock != 0) ^ shift
    } else {
        shift ^ caps
    };
    let effective = if alternate {
        shifted.unwrap_or(base)
    } else {
        base
    };
    if control {
        if let Some(character) = printable(base) {
            let character = character.to_ascii_lowercase();
            if character == 'f' || full || (search && character == 'a' && !shift) {
                return Some(shortcut_input(
                    character.encode_utf8(&mut [0; 4]),
                    !full && character != 'f',
                ));
            }
        }
    } else if let Some(character) = printable(effective)
        && (full || search)
    {
        let character = if alternate && shifted.is_none() {
            let mut uppercase = character.to_uppercase();
            uppercase
                .next()
                .filter(|_| uppercase.next().is_none())
                .unwrap_or(character)
        } else {
            character
        };
        return Some(InterceptedKey {
            input: PanelInput::Text {
                character,
                unmodified_space: !shift && character == ' ',
            },
            is_held,
            search_only: !full,
        });
    }
    let navigation = shortcut(effective)?;
    let common = match navigation {
        "up" | "down" | "home" | "end" | "escape" => !control && !shift,
        "pageup" | "pagedown" => !search && !control && !shift,
        "left" | "right" => !shift,
        "enter" => !(control && shift),
        _ => false,
    };
    if (control && navigation == "escape")
        || !(common
            || full
            || (search
                && ((navigation == "backspace" && !shift)
                    || (navigation == "delete" && !control && !shift))))
    {
        return None;
    }
    Some(shortcut_input(navigation, !full && !common))
}

struct KeyboardMapping {
    first: u8,
    width: usize,
    symbols: Vec<u32>,
    locks: Vec<u16>,
    num_lock: u16,
}

impl KeyboardMapping {
    fn load(x: &X11) -> Result<Self> {
        let setup = x.connection.setup();
        let first = setup.min_keycode;
        let mapping = x
            .connection
            .get_keyboard_mapping(first, setup.max_keycode - first + 1)?
            .reply()?;
        let locks = super::hotkey::lock_masks(x)?;
        let modifiers = x.connection.get_modifier_mapping()?.reply()?;
        let num_lock = x
            .keycode(key::Num_Lock)
            .ok()
            .and_then(|keycode| {
                modifiers
                    .keycodes
                    .chunks((modifiers.keycodes.len() / 8).max(1))
                    .position(|keys| keys.contains(&keycode))
            })
            .map_or(0, |index| 1 << index);
        Ok(Self {
            first,
            width: usize::from(mapping.keysyms_per_keycode).max(1),
            symbols: mapping.keysyms,
            locks,
            num_lock,
        })
    }

    fn row(&self, keycode: u8) -> &[u32] {
        keycode
            .checked_sub(self.first)
            .and_then(|index| {
                let start = usize::from(index) * self.width;
                self.symbols.get(start..start + self.width)
            })
            .unwrap_or_default()
    }

    fn grab_keys(&self, x: &X11) -> Result<()> {
        for (index, symbols) in self.symbols.chunks(self.width).enumerate() {
            if !symbols
                .iter()
                .any(|&symbol| shortcut(symbol).is_some() || printable(symbol).is_some())
            {
                continue;
            }
            let keycode = self.first + index as u8;
            for modifier in [0, SHIFT, CONTROL, CONTROL | SHIFT] {
                for lock in &self.locks {
                    // Another client's registered hotkey retains its grab.
                    let _ = x.connection.grab_key(
                        false,
                        x.root,
                        ModMask::from(modifier | lock),
                        keycode,
                        GrabMode::ASYNC,
                        GrabMode::SYNC,
                    )?;
                }
            }
        }
        x.connection.flush()?;
        Ok(())
    }
}

fn external_focus(x: &X11, window: u32) -> Result<Option<u32>> {
    let focus = x.connection.get_input_focus()?.reply()?.focus;
    Ok(
        (focus > 1 && focus != window && !x.pid(focus).is_ok_and(|pid| pid == std::process::id()))
            .then_some(focus),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ForwardingFocus {
    Idle,
    Origin(u32),
    Panel(u32),
}

impl ForwardingFocus {
    fn observe(&mut self, focus: u32, panel: u32) {
        let (Self::Origin(origin) | Self::Panel(origin)) = *self else {
            return;
        };
        *self = if focus == origin {
            Self::Origin(origin)
        } else if focus == panel {
            Self::Panel(origin)
        } else {
            Self::Idle
        };
    }

    fn is_passive(self) -> bool {
        matches!(self, Self::Origin(_))
    }
}

struct Grabs {
    x: X11,
    installed: Mutex<bool>,
}

impl Grabs {
    fn release(&self) -> Result<()> {
        // Wait for the server: paste injection uses a different X11 connection.
        let passive = self.x.connection.ungrab_key(0, self.x.root, ModMask::ANY)?;
        let active = self.x.connection.ungrab_keyboard(x11rb::CURRENT_TIME)?;
        passive.check()?;
        active.check()?;
        Ok(())
    }
}

pub struct KeyInterceptor {
    scope: Arc<Mutex<PanelKeyboardScope>>,
    grabs: Arc<Grabs>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl KeyInterceptor {
    pub fn start(
        events: Sender<InterceptedKey>,
        window_handle: isize,
        capture_keyboard: bool,
    ) -> Result<Self> {
        let x = X11::connect_events()?;
        let window = window_handle as u32;
        x.connection
            .change_window_attributes(
                window,
                &ChangeWindowAttributesAux::new()
                    .event_mask(EventMask::STRUCTURE_NOTIFY | EventMask::FOCUS_CHANGE),
            )?
            .check()?;
        let mapping = KeyboardMapping::load(&x)?;
        let ignored_locks = mapping
            .locks
            .iter()
            .copied()
            .fold(0, |mask, bit| mask | bit);
        let scope = Arc::new(Mutex::new(if capture_keyboard {
            PanelKeyboardScope::Full
        } else {
            PanelKeyboardScope::Navigation
        }));
        let input_scope = scope.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let grabs = Arc::new(Grabs {
            x,
            installed: Mutex::new(false),
        });
        let worker_grabs = grabs.clone();
        let worker = thread::Builder::new()
            .name("x11-key-intercept".into())
            .spawn(move || {
                let x = &worker_grabs.x;
                let result = (|| -> Result<()> {
                    let mut focus = if x
                        .connection
                        .get_window_attributes(window)?
                        .reply()?
                        .map_state
                        == MapState::VIEWABLE
                    {
                        external_focus(x, window)?
                            .map_or(ForwardingFocus::Idle, ForwardingFocus::Origin)
                    } else {
                        ForwardingFocus::Idle
                    };
                    let mut last_release = None;
                    while !stopping.load(Ordering::Acquire) {
                        while let Some(event) = x.connection.poll_for_event()? {
                            match event {
                                Event::MapNotify(event) if event.window == window => {
                                    focus = external_focus(x, window)?
                                        .map_or(ForwardingFocus::Idle, ForwardingFocus::Origin);
                                    last_release = None;
                                }
                                Event::UnmapNotify(event) if event.window == window => {
                                    focus = ForwardingFocus::Idle;
                                    last_release = None;
                                }
                                Event::FocusIn(event) if event.event == window => {
                                    focus.observe(
                                        x.connection.get_input_focus()?.reply()?.focus,
                                        window,
                                    );
                                }
                                Event::FocusOut(event) if event.event == window => {
                                    focus.observe(
                                        x.connection.get_input_focus()?.reply()?.focus,
                                        window,
                                    );
                                }
                                Event::KeyRelease(event) => {
                                    last_release = Some((event.detail, event.time));
                                    x.connection
                                        .allow_events(Allow::SYNC_KEYBOARD, event.time)?;
                                    x.connection.flush()?;
                                }
                                Event::KeyPress(event) => {
                                    focus.observe(
                                        x.connection.get_input_focus()?.reply()?.focus,
                                        window,
                                    );
                                    let is_held =
                                        last_release.take() == Some((event.detail, event.time));
                                    let installed = worker_grabs
                                        .installed
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner());
                                    let input = if focus.is_passive() && *installed {
                                        classify(
                                            *input_scope.lock().unwrap_or_else(|e| e.into_inner()),
                                            mapping.row(event.detail),
                                            u16::from(event.state),
                                            ignored_locks,
                                            mapping.num_lock,
                                            is_held,
                                        )
                                    } else {
                                        None
                                    };
                                    let allow = if let Some(input) = input {
                                        let _ = events.try_send(input);
                                        Allow::SYNC_KEYBOARD
                                    } else {
                                        // Deliver the real event to the focus owner, bypassing our passive grab.
                                        Allow::REPLAY_KEYBOARD
                                    };
                                    x.connection.allow_events(allow, event.time)?;
                                    x.connection.flush()?;
                                }
                                _ => {}
                            }
                        }
                        let mut installed = worker_grabs
                            .installed
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        if focus.is_passive() != *installed {
                            if focus.is_passive() {
                                mapping.grab_keys(x)?;
                            } else {
                                worker_grabs.release()?;
                            }
                            *installed = focus.is_passive();
                        }
                        drop(installed);
                        thread::sleep(Duration::from_millis(5));
                    }
                    Ok(())
                })();
                let cleanup = {
                    let mut installed = worker_grabs
                        .installed
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    *installed = false;
                    worker_grabs.release()
                };
                if let Err(error) = result.and(cleanup) {
                    eprintln!("X11 key forwarding stopped: {error:#}");
                }
            })?;
        Ok(Self {
            scope,
            grabs,
            stop,
            worker: Some(worker),
        })
    }

    /// Deliver XTEST keys past this interceptor's own grabs.
    pub fn without_grabs<T>(&self, deliver: impl FnOnce() -> Result<T>) -> Result<T> {
        let mut installed = self
            .grabs
            .installed
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if *installed {
            *installed = false;
            self.grabs.release()?;
        }
        deliver()
    }

    pub fn set_keyboard_scope(&self, scope: PanelKeyboardScope) {
        *self.scope.lock().unwrap_or_else(|e| e.into_inner()) = scope;
    }
}

impl Drop for KeyInterceptor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_panel_focus_pauses_capture_until_focus_returns_to_the_origin() {
        let mut focus = ForwardingFocus::Origin(42);
        focus.observe(73, 73);
        assert_eq!(focus, ForwardingFocus::Panel(42));
        focus.observe(42, 73);
        assert!(focus.is_passive());
        focus.observe(99, 73);
        focus.observe(42, 73);
        assert_eq!(focus, ForwardingFocus::Idle);
    }

    #[test]
    fn limited_mode_leaves_typing_with_origin_until_search_is_focused() {
        let symbols = [key::a, key::A];
        assert!(
            classify(
                PanelKeyboardScope::Navigation,
                &symbols,
                0,
                CAPS_LOCK,
                0,
                false
            )
            .is_none()
        );
        for (scope, state, expected, search_only) in [
            (PanelKeyboardScope::Full, 0, 'a', false),
            (PanelKeyboardScope::Search, SHIFT, 'A', true),
            (PanelKeyboardScope::Search, CAPS_LOCK, 'A', true),
            (PanelKeyboardScope::Search, SHIFT | CAPS_LOCK, 'a', true),
        ] {
            let input = classify(scope, &symbols, state, CAPS_LOCK, 0, false).unwrap();
            assert!(
                matches!(input.input, PanelInput::Text { character, .. } if character == expected)
            );
            assert_eq!(input.search_only, search_only);
        }
    }

    #[test]
    fn ctrl_a_reaches_search_without_claiming_it_in_limited_list_mode() {
        let symbols = [key::a, key::A];
        assert!(
            classify(
                PanelKeyboardScope::Navigation,
                &symbols,
                CONTROL,
                0,
                0,
                false
            )
            .is_none()
        );
        let input = classify(PanelKeyboardScope::Search, &symbols, CONTROL, 0, 0, false).unwrap();
        assert!(input.search_only);
        assert!(
            matches!(input.input, PanelInput::Shortcut { key, control: true, shift: false } if key == "a")
        );
    }

    #[test]
    fn unmodified_function_keys_are_only_captured_in_full_mode() {
        let on = classify(PanelKeyboardScope::Full, &[key::F1], 0, 0, 0, false).unwrap();
        assert!(matches!(on.input, PanelInput::Shortcut { key, .. } if key == "f1"));
        assert!(classify(PanelKeyboardScope::Navigation, &[key::F1], 0, 0, 0, false).is_none());
    }

    #[test]
    fn limited_navigation_can_enter_search_without_reserving_list_delete() {
        for (symbol, state, expected) in [
            (key::Prior, 0, "pageup"),
            (key::Up, 0, "up"),
            (key::Escape, 0, "escape"),
            (key::f, CONTROL, "f"),
            (key::f, CONTROL | SHIFT, "f"),
        ] {
            let input = classify(
                PanelKeyboardScope::Navigation,
                &[symbol],
                state,
                CAPS_LOCK,
                0,
                false,
            )
            .unwrap();
            assert!(matches!(input.input, PanelInput::Shortcut { key, .. } if key == expected));
        }
        assert!(
            classify(
                PanelKeyboardScope::Navigation,
                &[key::Delete],
                0,
                0,
                0,
                false
            )
            .is_none()
        );
        assert!(
            classify(PanelKeyboardScope::Search, &[key::Delete], 0, 0, 0, false)
                .unwrap()
                .search_only
        );
    }
}

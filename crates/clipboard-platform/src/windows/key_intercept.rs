//! Keyboard forwarding is scoped to the current history panel session.

#[path = "key_intercept/routing.rs"]
mod routing;

use crate::hotkey::{Hotkey, HotkeyBinding, PasteHotkeys};
use anyhow::{Context, Result, anyhow};
use async_channel::Sender;
use routing::{KeyRoute, modifiers, panel_input, route_key};
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{SystemInformation::GetTickCount, Threading::GetCurrentThreadId},
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_ESCAPE},
        WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetForegroundWindow,
            GetMessageW, GetWindowThreadProcessId, HC_ACTION, IsIconic, IsWindowVisible,
            KBDLLHOOKSTRUCT, LLKHF_LOWER_IL_INJECTED, MSG, PM_NOREMOVE, PeekMessageW,
            PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
            WINEVENT_OUTOFCONTEXT, WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN,
        },
    },
};

type Target = (isize, u32);
const MAX_QUEUED_INPUTS: usize = 32;

pub enum PanelInputEvent {
    Input {
        session: u64,
        input: PanelInput,
        is_held: bool,
        search_only: bool,
    },
    Dismiss(u64),
}

pub enum PanelInput {
    Shortcut {
        key: String,
        control: bool,
        shift: bool,
    },
    Text {
        text: String,
        unmodified_space: bool,
    },
}

pub use crate::key_intercept_types::PanelKeyboardScope;

#[derive(Clone, Copy, Default)]
enum Focus {
    #[default]
    Off,
    Passive(Target),
    Focused,
    Returning(Target),
    Left,
}

#[derive(Default)]
struct Session {
    id: u64,
    started: u32,
    focus: Focus,
    keyboard_scope: PanelKeyboardScope,
    global_hotkeys: Vec<HotkeyBinding>,
    drag_escape: Option<(isize, Weak<AtomicBool>)>,
}

impl Session {
    fn cancel_drag(&self, foreground: isize) -> bool {
        let Some((origin, flag)) = &self.drag_escape else {
            return false;
        };
        if *origin != foreground {
            return false;
        }
        let Some(cancelled) = flag.upgrade() else {
            return false;
        };
        cancelled.store(true, Ordering::Relaxed);
        true
    }

    fn observe(&mut self, target: Target, panel: isize, own_pid: u32) -> bool {
        let ours = target.1 == own_pid;
        self.focus = match self.focus {
            Focus::Off | Focus::Left => return false,
            Focus::Passive(origin) if target == origin => return false,
            Focus::Passive(_) if target.0 == panel && ours => Focus::Focused,
            // Satellite menus and editors may activate and naturally return to
            // the origin without ever giving keyboard focus to the panel.
            Focus::Passive(_) | Focus::Focused | Focus::Returning(_) if ours => return false,
            Focus::Returning(origin) if target == origin => Focus::Passive(origin),
            _ => Focus::Left,
        };
        matches!(self.focus, Focus::Left)
    }

    fn forwarding_thread(&self, panel: isize) -> Option<u32> {
        let Focus::Passive((origin, pid)) = self.focus else {
            return None;
        };
        let foreground = unsafe { GetForegroundWindow() };
        let panel = HWND(panel as *mut _);
        // WinEvents can lag. Check the live foreground before routing each key.
        if foreground.0 as isize != origin
            || !unsafe { IsWindowVisible(panel).as_bool() && !IsIconic(panel).as_bool() }
        {
            return None;
        }
        let mut current_pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(foreground, Some(&mut current_pid)) };
        (thread != 0 && current_pid == pid).then_some(thread)
    }
}

#[derive(Clone, Copy, Default)]
enum KeyPress {
    #[default]
    Released,
    PassedThrough,
    DragEscape,
    Captured(u64),
}

impl KeyPress {
    // Repeats and release belong to the side that received the first key-down.
    fn press(&mut self, session: u64, capture: impl FnOnce(bool) -> bool) -> bool {
        match *self {
            Self::Released => {
                let swallowed = capture(false);
                *self = if swallowed {
                    Self::Captured(session)
                } else {
                    Self::PassedThrough
                };
                swallowed
            }
            Self::PassedThrough => false,
            Self::DragEscape => true,
            Self::Captured(owner) => {
                if owner == session {
                    capture(true);
                }
                true
            }
        }
    }

    fn release(&mut self) -> bool {
        matches!(std::mem::take(self), Self::Captured(_) | Self::DragEscape)
    }
}

struct HookTarget {
    sender: Sender<PanelInputEvent>,
    hwnd: isize,
    own_pid: u32,
    session: Arc<Mutex<Session>>,
    keys: [KeyPress; 256],
}

impl HookTarget {
    fn intercept(&mut self, info: &KBDLLHOOKSTRUCT, pressed: bool) -> bool {
        let Some(key) = self.keys.get_mut(info.vkCode as usize) else {
            return false;
        };
        if !pressed {
            return key.release();
        }
        let session = self
            .session
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let vk = VIRTUAL_KEY(info.vkCode as u16);
        // DoDragDrop runs a nested loop. Queuing Escape for GPUI can deliver it
        // after the drop; a passive source may never receive a key message.
        if vk == VK_ESCAPE
            && matches!(key, KeyPress::Released)
            && session.cancel_drag(unsafe { GetForegroundWindow() }.0 as isize)
        {
            *key = KeyPress::DragEscape;
            return true;
        }
        key.press(session.id, |is_held| {
            let Some(thread) = session.forwarding_thread(self.hwnd) else {
                return false;
            };
            let modifiers = modifiers();
            let route = route_key(
                session.keyboard_scope,
                vk,
                modifiers,
                &session.global_hotkeys,
            );
            if route == KeyRoute::PassThrough {
                return false;
            }
            let queue_has_space = self.sender.len() < MAX_QUEUED_INPUTS;
            let input = if queue_has_space || route == KeyRoute::SearchText {
                panel_input(route, vk, info.scanCode, thread, modifiers)
            } else {
                None
            };
            if route == KeyRoute::SearchText && input.is_none() {
                return false;
            }
            if queue_has_space && let Some(input) = input {
                let _ = self.sender.try_send(PanelInputEvent::Input {
                    session: session.id,
                    input,
                    is_held,
                    search_only: matches!(route, KeyRoute::SearchEdit | KeyRoute::SearchText),
                });
            }
            // A full queue or an unbound key must not leak through to the original editor.
            true
        })
    }
}

thread_local! {
    static HOOK_TARGET: RefCell<Option<HookTarget>> = const { RefCell::new(None) };
}

fn window_target(hwnd: HWND) -> Option<Target> {
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (pid != 0).then_some((hwnd.0 as isize, pid))
}

unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    when: u32,
) {
    HOOK_TARGET.with(|slot| {
        let target = slot.borrow();
        let Some(target) = target.as_ref() else {
            return;
        };
        let mut session = target.session.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(session.focus, Focus::Off | Focus::Left) {
            return;
        }
        // A queued switch from a previous invocation cannot close a new one.
        let now = unsafe { GetTickCount() };
        if now.wrapping_sub(when) <= now.wrapping_sub(session.started)
            && let Some(current) = window_target(hwnd)
            && session.observe(current, target.hwnd, target.own_pid)
        {
            let _ = target.sender.try_send(PanelInputEvent::Dismiss(session.id));
        }
    });
}

unsafe extern "system" fn keyboard_hook(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: WH_KEYBOARD_LL supplies this structure for the duration of HC_ACTION.
        let info = unsafe { &*(data.0 as *const KBDLLHOOKSTRUCT) };
        let pressed = matches!(message.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if info.flags.0 & LLKHF_LOWER_IL_INJECTED.0 == 0
            && HOOK_TARGET.with(|slot| {
                slot.borrow_mut()
                    .as_mut()
                    .is_some_and(|target| target.intercept(info, pressed))
            })
        {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, message, data) }
}

pub struct KeyInterceptor {
    events: Sender<PanelInputEvent>,
    session: Arc<Mutex<Session>>,
    hwnd: isize,
    thread_id: u32,
    worker: Option<JoinHandle<()>>,
}

impl KeyInterceptor {
    pub fn start(events: Sender<PanelInputEvent>, window_handle: isize) -> Result<Self> {
        let session = Arc::new(Mutex::new(Session::default()));
        let hook_session = session.clone();
        let sender = events.clone();
        let (ready, receiver) = mpsc::sync_channel::<Result<u32>>(1);
        let worker = thread::Builder::new()
            .name("key-intercept".into())
            .spawn(move || {
                let mut message = MSG::default();
                unsafe {
                    let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                }
                let thread_id = unsafe { GetCurrentThreadId() };
                HOOK_TARGET.with(|slot| {
                    *slot.borrow_mut() = Some(HookTarget {
                        sender,
                        hwnd: window_handle,
                        own_pid: std::process::id(),
                        session: hook_session,
                        keys: [KeyPress::Released; 256],
                    });
                });
                let foreground_hook = unsafe {
                    SetWinEventHook(
                        EVENT_SYSTEM_FOREGROUND,
                        EVENT_SYSTEM_FOREGROUND,
                        None,
                        Some(foreground_changed),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT,
                    )
                };
                if foreground_hook.0.is_null() {
                    let error = windows::core::Error::from_thread();
                    let _ = ready.send(Err(error).context("无法监听前台窗口切换"));
                    return;
                }
                let hook =
                    unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), None, 0) };
                let hook = match hook {
                    Ok(hook) => hook,
                    Err(error) => {
                        let _ = unsafe { UnhookWinEvent(foreground_hook) };
                        let _ = ready.send(Err(error.into()));
                        return;
                    }
                };
                let _ = ready.send(Ok(thread_id));
                while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
                    let _ = unsafe { DispatchMessageW(&message) };
                }
                unsafe {
                    let _ = UnhookWindowsHookEx(hook);
                    let _ = UnhookWinEvent(foreground_hook);
                }
                HOOK_TARGET.with(|slot| *slot.borrow_mut() = None);
            })
            .context("无法启动键盘转发线程")?;
        match receiver.recv().context("键盘转发线程未响应")? {
            Ok(thread_id) => Ok(Self {
                events,
                session,
                hwnd: window_handle,
                thread_id,
                worker: Some(worker),
            }),
            Err(error) => {
                let _ = worker.join();
                Err(anyhow!("键盘转发注册失败：{error}"))
            }
        }
    }

    pub(crate) fn track_drag_escape(&self, foreground: isize, cancelled: &Arc<AtomicBool>) {
        self.session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drag_escape = Some((foreground, Arc::downgrade(cancelled)));
    }

    pub fn begin_session(
        &self,
        origin: Option<Target>,
        capture_keyboard: bool,
        main: Option<&Hotkey>,
        paste: Option<&PasteHotkeys>,
    ) {
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        session.id = session.id.wrapping_add(1);
        session.started = unsafe { GetTickCount() };
        session.keyboard_scope = if capture_keyboard {
            PanelKeyboardScope::Full
        } else {
            PanelKeyboardScope::Navigation
        };
        session.global_hotkeys.clear();
        if let Some(main) = main {
            session.global_hotkeys.push(main.binding);
        }
        if let Some(paste) = paste {
            session.global_hotkeys.extend_from_slice(&paste.bindings);
        }
        let own_pid = std::process::id();
        session.focus = match origin {
            Some((hwnd, _)) if hwnd == self.hwnd => Focus::Focused,
            Some(target) if target.1 != own_pid => Focus::Passive(target),
            _ => Focus::Off,
        };
        if let Some(current) = window_target(unsafe { GetForegroundWindow() })
            && session.observe(current, self.hwnd, own_pid)
        {
            let _ = self.events.try_send(PanelInputEvent::Dismiss(session.id));
        }
    }

    pub fn end_session(&self) {
        self.session.lock().unwrap_or_else(|e| e.into_inner()).focus = Focus::Off;
    }

    pub fn set_keyboard_scope(&self, scope: PanelKeyboardScope) {
        self.session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keyboard_scope = scope;
    }

    pub fn accepts_input(&self, id: u64) -> bool {
        let session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        session.id == id && session.forwarding_thread(self.hwnd).is_some()
    }

    pub fn has_left(&self, id: u64) -> bool {
        let session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        session.id == id && matches!(session.focus, Focus::Left)
    }

    pub fn expect_paste_return(&self, target: Target) {
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        let current = window_target(unsafe { GetForegroundWindow() });
        if (matches!(session.focus, Focus::Focused)
            && current.is_some_and(|(_, pid)| pid == std::process::id()))
            || (matches!(session.focus, Focus::Passive(_))
                && current.is_some_and(|(hwnd, _)| hwnd == self.hwnd))
        {
            session.focus = Focus::Returning(target);
        }
    }

    pub fn cancel_paste_return(&self) {
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(session.focus, Focus::Returning(_)) {
            session.focus = Focus::Focused;
        }
    }
}

impl Drop for KeyInterceptor {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Focus, KeyPress, Session};

    const ORIGIN: (isize, u32) = (10, 2);
    const PANEL: (isize, u32) = (20, 3);

    #[test]
    fn escape_only_cancels_the_live_drag_in_its_original_foreground() {
        use super::{Arc, AtomicBool, Ordering};
        let cancel = Arc::new(AtomicBool::new(false));
        let session = Session {
            drag_escape: Some((ORIGIN.0, Arc::downgrade(&cancel))),
            ..Default::default()
        };
        assert!(!session.cancel_drag(PANEL.0));
        assert!(!cancel.load(Ordering::Relaxed));
        assert!(session.cancel_drag(ORIGIN.0));
        assert!(cancel.load(Ordering::Relaxed));
        drop(cancel);
        assert!(!session.cancel_drag(ORIGIN.0));
    }

    #[test]
    fn a_key_passed_to_the_original_app_stays_there_when_search_gains_focus() {
        let mut key = KeyPress::Released;
        assert!(!key.press(1, |_| false));
        assert!(!key.press(1, |_| panic!("passed-through repeat reached the panel")));
        assert!(!key.release());
        assert!(key.press(1, |is_held| !is_held));
    }

    #[test]
    fn a_captured_key_cannot_repeat_into_a_new_panel_session() {
        let mut key = KeyPress::Released;
        assert!(key.press(1, |_| true));
        // The new session still swallows the repeat, but never dispatches it.
        assert!(key.press(2, |_| panic!("stale repeat reached the new session")));
        assert!(key.release());
        assert!(key.press(2, |is_held| !is_held));
    }

    #[test]
    fn switching_to_another_window_of_the_same_app_ends_the_session() {
        let mut session = Session {
            focus: Focus::Passive(ORIGIN),
            ..Default::default()
        };
        assert!(session.observe((11, ORIGIN.1), PANEL.0, PANEL.1));
        assert!(!session.observe(ORIGIN, PANEL.0, PANEL.1));
        assert!(matches!(session.focus, Focus::Left));
    }

    #[test]
    fn switching_back_from_focused_search_dismisses_the_panel() {
        let mut session = Session {
            focus: Focus::Passive(ORIGIN),
            ..Default::default()
        };
        assert!(!session.observe(PANEL, PANEL.0, PANEL.1));
        assert!(session.observe(ORIGIN, PANEL.0, PANEL.1));
    }

    #[test]
    fn intentional_paste_return_keeps_the_panel_until_leaving_the_origin() {
        let mut session = Session {
            focus: Focus::Returning(ORIGIN),
            ..Default::default()
        };
        assert!(!session.observe(ORIGIN, PANEL.0, PANEL.1));
        assert!(session.observe((30, 4), PANEL.0, PANEL.1));
    }
}

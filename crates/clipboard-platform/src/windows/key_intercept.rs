//! Keyboard forwarding is scoped to the current history panel session.

use crate::hotkey::{Hotkey, HotkeyBinding, PasteHotkeys};
use anyhow::{Context, Result, anyhow};
use async_channel::Sender;
use std::{
    cell::RefCell,
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{SystemInformation::GetTickCount, Threading::GetCurrentThreadId},
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetKeyState, GetKeyboardLayout, HOT_KEY_MODIFIERS, MOD_ALT,
            MOD_CONTROL, MOD_SHIFT, MOD_WIN, ToUnicodeEx, VIRTUAL_KEY, VK_BACK, VK_BROWSER_BACK,
            VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F24, VK_HOME,
            VK_INSERT, VK_LAUNCH_APP2, VK_LEFT, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NEXT, VK_NUMLOCK,
            VK_PAUSE, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RWIN, VK_SCROLL, VK_SHIFT,
            VK_SNAPSHOT, VK_TAB, VK_UP,
        },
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
    global_hotkeys: Vec<HotkeyBinding>,
}

impl Session {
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

struct HookTarget {
    sender: Sender<PanelInputEvent>,
    hwnd: isize,
    own_pid: u32,
    session: Arc<Mutex<Session>>,
    swallowed: [bool; 256],
}

thread_local! {
    static HOOK_TARGET: RefCell<Option<HookTarget>> = const { RefCell::new(None) };
}

fn key_down(key: VIRTUAL_KEY) -> bool {
    (unsafe { GetAsyncKeyState(i32::from(key.0)) }) < 0
}

fn window_target(hwnd: HWND) -> Option<Target> {
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (pid != 0).then_some((hwnd.0 as isize, pid))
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
            return (ascii.is_ascii_uppercase() || ascii.is_ascii_digit())
                .then(|| char::from(ascii.to_ascii_lowercase()).into());
        }
    };
    Some(key.into())
}

fn modifiers() -> HOT_KEY_MODIFIERS {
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

fn pass_to_system(
    vk: VIRTUAL_KEY,
    modifiers: HOT_KEY_MODIFIERS,
    global_hotkeys: &[HotkeyBinding],
) -> bool {
    // Keep system navigation and actual registered shortcuts available while the panel is visible.
    modifiers.0 & (MOD_ALT | MOD_WIN).0 != 0
        || (vk == VK_ESCAPE && modifiers.0 & MOD_CONTROL.0 != 0)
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
}

fn translated_text(key: &KBDLLHOOKSTRUCT, thread: u32, shift: bool) -> Option<String> {
    let mut state = [0; 256];
    state[usize::from(VK_SHIFT.0)] = if shift { 0x80 } else { 0 };
    state[usize::from(VK_CAPITAL.0)] = (unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1) as u8;
    state[usize::from(VK_NUMLOCK.0)] = (unsafe { GetKeyState(i32::from(VK_NUMLOCK.0)) } & 1) as u8;
    let layout = unsafe { GetKeyboardLayout(thread) };
    let mut units = [0; 8];
    // Bit 2 prevents ToUnicodeEx from changing the OS dead-key state.
    let count = unsafe {
        ToUnicodeEx(
            key.vkCode,
            key.scanCode,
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

fn classify_input(
    info: &KBDLLHOOKSTRUCT,
    vk: VIRTUAL_KEY,
    thread: u32,
    modifiers: HOT_KEY_MODIFIERS,
) -> Option<PanelInput> {
    let control = modifiers.0 & MOD_CONTROL.0 != 0;
    let shift = modifiers.0 & MOD_SHIFT.0 != 0;
    if !control && let Some(text) = translated_text(info, thread, shift) {
        return Some(PanelInput::Text {
            unmodified_space: !shift && text == " ",
            text,
        });
    }
    Some(PanelInput::Shortcut {
        key: shortcut_key(vk)?,
        control,
        shift,
    })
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
    let mut swallow = false;
    if code == HC_ACTION as i32 {
        let info = unsafe { *(data.0 as *const KBDLLHOOKSTRUCT) };
        let pressed = matches!(message.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if info.flags.0 & LLKHF_LOWER_IL_INJECTED.0 == 0 {
            HOOK_TARGET.with(|target| {
                let mut target = target.borrow_mut();
                let Some(target) = target.as_mut() else {
                    return;
                };
                let Some(previous) = target.swallowed.get_mut(info.vkCode as usize) else {
                    return;
                };
                if !pressed {
                    swallow = std::mem::take(previous);
                    return;
                }
                let is_held = *previous;
                swallow = is_held;
                let session = target.session.lock().unwrap_or_else(|e| e.into_inner());
                let Some(thread) = session.forwarding_thread(target.hwnd) else {
                    return;
                };
                let vk = VIRTUAL_KEY(info.vkCode as u16);
                let modifiers = modifiers();
                if pass_to_system(vk, modifiers, &session.global_hotkeys) {
                    return;
                }
                // A key with no panel binding must not leak into the original editor.
                *previous = true;
                swallow = true;
                if target.sender.len() < MAX_QUEUED_INPUTS
                    && let Some(input) = classify_input(&info, vk, thread, modifiers)
                {
                    let _ = target.sender.try_send(PanelInputEvent::Input {
                        session: session.id,
                        input,
                        is_held,
                    });
                }
            });
        }
    }
    if swallow {
        LRESULT(1)
    } else {
        unsafe { CallNextHookEx(None, code, message, data) }
    }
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
                        swallowed: [false; 256],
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

    pub fn begin_session(
        &self,
        origin: Option<Target>,
        main: Option<&Hotkey>,
        paste: Option<&PasteHotkeys>,
    ) {
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        session.id = session.id.wrapping_add(1);
        session.started = unsafe { GetTickCount() };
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
    use super::{Focus, Session, pass_to_system, shortcut_key};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_DELETE, VK_END, VK_ESCAPE, VK_F,
        VK_HOME, VK_NEXT, VK_PRIOR, VK_V,
    };

    const ORIGIN: (isize, u32) = (10, 2);
    const PANEL: (isize, u32) = (20, 3);

    #[test]
    fn passive_session_keeps_system_and_registered_hotkeys_available() {
        let registered = [(MOD_CONTROL, u32::from(VK_F.0))];
        assert!(pass_to_system(VK_F, MOD_CONTROL, &registered));
        assert!(!pass_to_system(VK_F, MOD_CONTROL | MOD_SHIFT, &registered));
        assert!(pass_to_system(
            VK_ESCAPE,
            MOD_CONTROL | MOD_SHIFT,
            &registered
        ));
        assert!(pass_to_system(VK_PRIOR, MOD_ALT, &registered));
        assert!(!pass_to_system(VK_V, MOD_CONTROL, &registered));
        assert!(!pass_to_system(
            VK_DELETE,
            HOT_KEY_MODIFIERS::default(),
            &registered
        ));
    }

    #[test]
    fn passive_navigation_reaches_the_history_bindings() {
        for (vk, expected) in [
            (VK_PRIOR, "pageup"),
            (VK_NEXT, "pagedown"),
            (VK_HOME, "home"),
            (VK_END, "end"),
            (VK_DELETE, "delete"),
        ] {
            assert_eq!(shortcut_key(vk).as_deref(), Some(expected));
        }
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

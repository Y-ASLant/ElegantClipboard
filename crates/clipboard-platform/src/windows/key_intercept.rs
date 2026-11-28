//! Keyboard forwarding is scoped to the current history panel session.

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
            GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_F, VK_LEFT, VK_LWIN,
            VK_MENU, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_UP,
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
const MAX_QUEUED_SHORTCUTS: usize = 32;

pub enum PanelInputEvent {
    Shortcut {
        session: u64,
        key: &'static str,
        control: bool,
        shift: bool,
    },
    Dismiss(u64),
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

    fn can_forward(&self, panel: isize) -> bool {
        let Focus::Passive((origin, pid)) = self.focus else {
            return false;
        };
        let foreground = unsafe { GetForegroundWindow() };
        let panel = HWND(panel as *mut _);
        // WinEvents are queued; don't swallow a key for the next foreground
        // window while its dismissal event is still in flight.
        foreground.0 as isize == origin
            && window_target(foreground) == Some((origin, pid))
            && unsafe { IsWindowVisible(panel).as_bool() && !IsIconic(panel).as_bool() }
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

fn classify(vk: u32) -> Option<(&'static str, bool, bool)> {
    let key = match VIRTUAL_KEY(u16::try_from(vk).ok()?) {
        VK_UP => "up",
        VK_DOWN => "down",
        VK_LEFT => "left",
        VK_RIGHT => "right",
        VK_RETURN => "enter",
        VK_ESCAPE => "escape",
        VK_F => "f",
        _ => return None,
    };
    if key_down(VK_MENU) || key_down(VK_LWIN) || key_down(VK_RWIN) {
        return None;
    }
    let control = key_down(VK_CONTROL);
    let shift = key_down(VK_SHIFT);
    let supported = match key {
        "left" | "right" => !shift,
        "enter" => !(control && shift),
        "f" => control && !shift,
        _ => !control && !shift,
    };
    supported.then_some((key, control, shift))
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
                let Some((key, control, shift)) = classify(info.vkCode) else {
                    *previous = false;
                    return;
                };
                let session = target.session.lock().unwrap_or_else(|e| e.into_inner());
                swallow = session.can_forward(target.hwnd)
                    && target.sender.len() < MAX_QUEUED_SHORTCUTS
                    && target
                        .sender
                        .try_send(PanelInputEvent::Shortcut {
                            session: session.id,
                            key,
                            control,
                            shift,
                        })
                        .is_ok();
                *previous = swallow;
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

    pub fn begin_session(&self, origin: Option<Target>) {
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        session.id = session.id.wrapping_add(1);
        session.started = unsafe { GetTickCount() };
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

    pub fn accepts_shortcut(&self, id: u64) -> bool {
        let session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        session.id == id && session.can_forward(self.hwnd)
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
    use super::{Focus, Session};

    const ORIGIN: (isize, u32) = (10, 2);
    const PANEL: (isize, u32) = (20, 3);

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

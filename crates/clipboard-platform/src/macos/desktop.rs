use anyhow::{Context, Result, bail};
use clipboard_core::preferences::PasteKeyPreference;
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use std::ffi::c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn CGEventSourceFlagsState(state: i32) -> u64;
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    fn CGEventSourceCounterForEventType(state: i32, event_type: u32) -> u32;
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
    fn CGPreflightPostEventAccess() -> bool;
    fn CGEventPostToPid(pid: i32, event: *mut c_void);
    fn CFRelease(object: *const c_void);
}

#[path = "desktop_target.rs"]
mod target;
#[path = "virtual_key.rs"]
mod virtual_key;
pub use target::{activate_target, foreground_target, target_alive};

pub fn require_accessibility() -> Result<()> {
    if unsafe { AXIsProcessTrusted() } == 0 {
        bail!(
            "自动粘贴需要 macOS 系统设置 → 隐私与安全性 → 辅助功能权限；请允许 ElegantClipboard 后重试"
        );
    }
    Ok(())
}

pub fn unavailable_reason() -> Option<&'static str> {
    (unsafe { AXIsProcessTrusted() } == 0)
        .then_some("自动粘贴需要 macOS 系统设置 → 隐私与安全性 → 辅助功能权限")
}

pub fn modifiers_pressed() -> bool {
    unsafe { CGEventSourceFlagsState(1) & ((1 << 17) | (1 << 18) | (1 << 19) | (1 << 20)) != 0 }
}

pub fn shortcut_trigger_held(shortcut: &str) -> bool {
    let Some(codes) = shortcut_main_key_code(shortcut) else {
        return false;
    };
    // 与 Windows/Linux 一致：数字键同时轮询主键区与小键盘别名。
    // Zero is kVK_ANSI_A in the primary slot and a sentinel only for the alias.
    unsafe {
        CGEventSourceKeyState(0, codes.0) || (codes.1 != 0 && CGEventSourceKeyState(0, codes.1))
    }
}

fn shortcut_main_key_code(shortcut: &str) -> Option<(u16, u16)> {
    let key = crate::shortcut_key::ShortcutParts::parse(shortcut)
        .map_or_else(|| shortcut.trim(), |parts| parts.key);
    virtual_key::code_for_shortcut_key(key)
}

pub fn shift_pressed() -> bool {
    unsafe { CGEventSourceFlagsState(1) & (1 << 17) != 0 }
}

pub fn send_paste(preference: PasteKeyPreference, allow_modifiers: bool) -> Result<()> {
    require_accessibility()?;
    if preference == PasteKeyPreference::ShiftInsert {
        bail!("macOS 不支持 Shift+Insert 自动粘贴，请选择 Command+V");
    }
    if !allow_modifiers && modifiers_pressed() {
        bail!("请松开修饰键后再粘贴")
    }
    send_command_key(9, |event| unsafe { CGEventPost(0, event) })
}

pub(crate) fn copy_input_counts() -> [u32; 3] {
    // HID counters exclude the PID-targeted events we synthesize. A physical
    // key down or mouse click could have issued a concurrent Copy command.
    const HID_SYSTEM: i32 = 1;
    const KEY_DOWN: u32 = 10;
    const LEFT_DOWN: u32 = 1;
    const RIGHT_DOWN: u32 = 3;
    [KEY_DOWN, LEFT_DOWN, RIGHT_DOWN]
        .map(|event| unsafe { CGEventSourceCounterForEventType(HID_SYSTEM, event) })
}

pub(crate) fn send_copy(pid: u32, shortcut: &str) -> Result<()> {
    if unavailable_reason().is_some() || !unsafe { CGPreflightPostEventAccess() } {
        bail!("无法发送 macOS 复制键盘事件");
    }
    if modifiers_pressed() || shortcut_trigger_held(shortcut) || shortcut_trigger_held("C") {
        bail!("请松开快捷键后再复制");
    }
    // Posting directly to the app also bypasses the global shortcut handler.
    send_command_key(8, |event| unsafe { CGEventPostToPid(pid as i32, event) })
}

fn send_command_key(key: u16, post: impl Fn(*mut c_void)) -> Result<()> {
    // Explicit Command flags avoid releasing user-owned keys.
    let down = unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), key, true) };
    let up = unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), key, false) };
    if down.is_null() || up.is_null() {
        unsafe {
            if !down.is_null() {
                CFRelease(down)
            }
            if !up.is_null() {
                CFRelease(up)
            }
        }
        bail!("无法创建 macOS 键盘事件");
    }
    unsafe {
        CGEventSetFlags(down, 1 << 20);
        CGEventSetFlags(up, 1 << 20);
        post(down);
        post(up);
        CFRelease(down);
        CFRelease(up);
    }
    Ok(())
}

pub fn clipboard_sequence() -> Result<u32> {
    objc2::rc::autoreleasepool(|_| {
        let pasteboard: Option<Retained<AnyObject>> =
            unsafe { msg_send![class!(NSPasteboard), generalPasteboard] };
        let pasteboard = pasteboard.context("无法访问 macOS 系统剪贴板")?;
        let count: isize = unsafe { msg_send![&pasteboard, changeCount] };
        Ok(count as u32)
    })
}

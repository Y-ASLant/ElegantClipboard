use super::x11::X11;
pub use super::x11::unavailable_reason;
use anyhow::{Result, bail};
use clipboard_core::preferences::PasteKeyPreference;
use x11rb::{
    connection::Connection,
    protocol::{xproto::*, xtest::ConnectionExt as _},
};

#[path = "selection_transfer.rs"]
pub(crate) mod selection_transfer;

pub fn foreground_target() -> Option<(isize, u32)> {
    X11::connect().ok()?.foreground().ok()
}

pub fn target_alive(target: (isize, u32)) -> bool {
    X11::connect()
        .and_then(|x| x.pid(target.0 as u32))
        .is_ok_and(|pid| pid == target.1)
}

pub fn activate_target(target: (isize, u32)) -> Result<()> {
    let x = X11::connect()?;
    if x.pid(target.0 as u32)? != target.1 {
        bail!("The paste target no longer exists");
    }
    let event = ClientMessageEvent::new(
        32,
        target.0 as u32,
        x.atom("_NET_ACTIVE_WINDOW")?,
        [2, 0, 0, 0, 0],
    );
    x.connection
        .send_event(
            false,
            x.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            event,
        )?
        .check()?;
    x.connection.flush()?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    while std::time::Instant::now() < deadline {
        if x.foreground().is_ok_and(|active| active == target) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    bail!("The window manager refused to activate the paste target")
}

pub fn send_paste(preference: PasteKeyPreference, allow_modifiers: bool) -> Result<()> {
    let x = X11::connect()?;
    x.connection.xtest_get_version(2, 2)?.reply()?;
    if !allow_modifiers && modifiers(&x)? & 0xcd != 0 {
        bail!("Release shortcut modifiers before pasting");
    }
    let (modifier, key) = match preference {
        PasteKeyPreference::CtrlV => (0xffe3, u32::from(b'v')),
        PasteKeyPreference::ShiftInsert => (0xffe1, 0xff63),
    };
    send_chord(&x, x.keycode(modifier)?, x.keycode(key)?)
}

// Embedded terminals cannot be identified reliably by WM_CLASS. Ctrl+Insert
// copies without risking an interrupt in a shell running in the focused pane.
pub(crate) struct CopyKeys {
    control: u8,
    insert: u8,
    locks: u16,
}

impl CopyKeys {
    pub(crate) fn prepare(x: &X11, shortcut: &str) -> Result<Self> {
        if super::shortcut::parse(shortcut, true)?.canonical == "Ctrl+Insert" {
            bail!("Copy would retrigger the translation shortcut");
        }
        x.connection.xtest_get_version(2, 2)?.reply()?;
        Ok(Self {
            control: x.keycode(0xffe3)?,
            insert: x.keycode(0xff63)?,
            locks: super::hotkey::lock_masks(x)?
                .into_iter()
                .fold(0, |a, b| a | b),
        })
    }

    // Called under a short server grab, on the same dedicated connection.
    pub(crate) fn send(&self, x: &X11) -> Result<()> {
        let mask = modifiers(x)?;
        let keys = x.connection.query_keymap()?.reply()?.keys;
        if mask & !self.locks != 0
            || keymap_key_down(&keys, self.control)
            || keymap_key_down(&keys, self.insert)
        {
            bail!("Release copy keys before copying");
        }
        // Probe the actual lock combination for passive grabs (including our
        // other shortcuts) before the synthetic event can trigger one.
        let chord = ModMask::from(mask | 4);
        x.connection
            .grab_key(
                false,
                x.root,
                chord,
                self.insert,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
            )?
            .check()?;
        x.connection
            .ungrab_key(self.insert, x.root, chord)?
            .check()?;
        send_chord(x, self.control, self.insert)
    }
}

fn send_chord(x: &X11, modifier: u8, key: u8) -> Result<()> {
    let result = (|| -> Result<()> {
        x.connection
            .xtest_fake_input(KEY_PRESS_EVENT, modifier, 0, x.root, 0, 0, 0)?
            .check()?;
        x.connection
            .xtest_fake_input(KEY_PRESS_EVENT, key, 0, x.root, 0, 0, 0)?
            .check()?;
        Ok(())
    })();
    // Always release our synthetic keys, including after a failed press.
    let release_key = x
        .connection
        .xtest_fake_input(KEY_RELEASE_EVENT, key, 0, x.root, 0, 0, 0)?
        .check();
    let release_modifier = x
        .connection
        .xtest_fake_input(KEY_RELEASE_EVENT, modifier, 0, x.root, 0, 0, 0)?
        .check();
    x.connection.flush()?;
    result?;
    release_key?;
    release_modifier?;
    Ok(())
}

fn modifiers(x: &X11) -> Result<u16> {
    Ok(u16::from(x.connection.query_pointer(x.root)?.reply()?.mask))
}

pub fn modifiers_pressed() -> bool {
    X11::connect()
        .and_then(|x| modifiers(&x))
        .map_or(true, |mask| mask & 0xcd != 0)
}

pub fn shift_pressed() -> bool {
    X11::connect()
        .and_then(|x| modifiers(&x))
        .is_ok_and(|mask| mask & 1 != 0)
}

pub fn shortcut_trigger_held(shortcut: &str) -> bool {
    let Ok(parsed) = super::shortcut::parse(shortcut, true) else {
        return false;
    };
    let Ok(x) = X11::connect() else {
        return false;
    };
    // 一次 query_keymap 覆盖主键与小键盘别名两个 symbol，避免每 tick 两次 X 往返。
    // query_keymap 的连接错误和 reply 的协议错误不是同一类型，不能 and_then。
    let Ok(cookie) = x.connection.query_keymap() else {
        return false;
    };
    let Ok(keys) = cookie.reply() else {
        return false;
    };
    [parsed.key, parsed.numpad.unwrap_or(0)]
        .into_iter()
        .filter(|symbol| *symbol != 0)
        .any(|symbol| {
            x.keycode(symbol)
                .ok()
                .is_some_and(|keycode| keymap_key_down(&keys.keys, keycode))
        })
}

/// `query_keymap` 返回的 32 字节位图里读一个 keycode：byte = keycode/8，bit = keycode%8。
/// external_drag.rs 的 Esc 检测同用此布局。
pub(super) fn keymap_key_down(keys: &[u8], keycode: u8) -> bool {
    keys.get(usize::from(keycode / 8))
        .is_some_and(|value| value & (1 << (keycode % 8)) != 0)
}

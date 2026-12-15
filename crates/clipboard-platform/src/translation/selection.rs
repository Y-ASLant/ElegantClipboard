use super::{MAX_TRANSLATION_BYTES, TranslationError};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod x11;

/// Desktop support for requesting a shortcut. Wayland approval is asynchronous.
pub fn selection_supported() -> bool {
    #[cfg(target_os = "linux")]
    return std::env::var_os("WAYLAND_DISPLAY").is_some()
        || crate::desktop::unavailable_reason().is_none();

    #[cfg(not(target_os = "linux"))]
    cfg!(any(windows, target_os = "macos"))
}

pub(crate) fn read_selection(
    target: (isize, u32),
    copy: impl FnOnce(&dyn Fn() -> bool) -> Result<String, TranslationError>,
) -> Result<String, TranslationError> {
    // A portal activation carries no window identity. Never send keys or read CLIPBOARD here.
    #[cfg(target_os = "linux")]
    if crate::linux::x11::wayland_session() {
        return wayland::read();
    }
    if !selection_supported() || target.0 == 0 || target.1 == 0 || target.1 == std::process::id() {
        return Err(TranslationError::SelectionUnavailable);
    }

    #[cfg(target_os = "macos")]
    use macos::read;
    #[cfg(windows)]
    use windows::read;
    #[cfg(target_os = "linux")]
    use x11::read;
    read(target, copy)
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn too_long() -> TranslationError {
    TranslationError::TooLong {
        limit: MAX_TRANSLATION_BYTES,
        bytes: true,
    }
}

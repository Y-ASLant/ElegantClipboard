use super::{MAX_TRANSLATION_BYTES, TranslationError};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod x11;

/// Whether this desktop can register an external selection shortcut.
pub fn selection_supported() -> bool {
    #[cfg(target_os = "linux")]
    return crate::desktop::unavailable_reason().is_none();

    #[cfg(not(target_os = "linux"))]
    cfg!(any(windows, target_os = "macos"))
}

pub(crate) fn read_selection(
    target: (isize, u32),
    #[cfg(windows)] copy: impl FnOnce(&dyn Fn() -> bool) -> Result<String, TranslationError>,
) -> Result<String, TranslationError> {
    if !selection_supported() || target.0 == 0 || target.1 == 0 || target.1 == std::process::id() {
        return Err(TranslationError::SelectionUnavailable);
    }

    #[cfg(windows)]
    let text = windows::read(target, copy)?;
    #[cfg(target_os = "macos")]
    let text = macos::read(target)?;
    #[cfg(target_os = "linux")]
    let text = x11::read(target)?;
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    return Err(TranslationError::SelectionUnavailable);

    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    if text.trim().is_empty() {
        Err(TranslationError::NoText)
    } else {
        Ok(text)
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn too_long() -> TranslationError {
    TranslationError::TooLong {
        limit: MAX_TRANSLATION_BYTES,
        bytes: true,
    }
}

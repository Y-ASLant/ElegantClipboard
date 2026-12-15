use super::TranslationError;
use crate::linux::desktop::selection_transfer::{Transfer, owns};

pub(super) fn read(
    target: (isize, u32),
    copy: impl FnOnce(&dyn Fn() -> bool) -> Result<String, TranslationError>,
) -> Result<String, TranslationError> {
    let primary = Transfer::new("PRIMARY")?;
    let focus = primary.focus(target)?;
    let client = primary.active_client(target, focus)?;
    let owner = primary.owner()?;
    let focused = || primary.focus(target) == Ok(focus) && primary.stable(owner).is_ok();
    if !focused() {
        return Err(TranslationError::SelectionChanged);
    }
    // PRIMARY can still belong to a previous application. Never request its data.
    if owns(&client, &[owner]) {
        let selection = primary.text();
        if !focused() {
            return Err(TranslationError::SelectionChanged);
        }
        match selection {
            Ok(text) if text.trim().is_empty() => (),
            Err(TranslationError::SelectionUnavailable) => (),
            result => return result,
        }
    }
    copy(&focused)
}

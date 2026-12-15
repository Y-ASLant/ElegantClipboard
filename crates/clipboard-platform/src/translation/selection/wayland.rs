use super::{MAX_TRANSLATION_BYTES, TranslationError, too_long};
use crate::service::read_formats::PRIVATE_FORMATS;
use async_io::{Async, Timer};
use futures_lite::{AsyncRead, AsyncReadExt, future};
use std::{collections::HashSet, fs::File, os::fd::OwnedFd, time::Duration};
use wl_clipboard_rs::paste::{self, ClipboardType::Primary, MimeType, Seat::Unspecified};

pub(super) fn read() -> Result<String, TranslationError> {
    let formats = paste::get_mime_types(Primary, Unspecified).map_err(selection_error)?;
    check_public(&formats)?;
    let (pipe, mime) =
        paste::get_contents(Primary, Unspecified, MimeType::Text).map_err(selection_error)?;
    if !formats.contains(&mime) {
        return Err(TranslationError::SelectionChanged);
    }
    let pipe = Async::new(File::from(OwnedFd::from(pipe)))
        .map_err(|_| TranslationError::SelectionUnavailable)?;
    let text = future::block_on(future::or(read_text(pipe), async {
        Timer::after(Duration::from_millis(750)).await;
        Err(TranslationError::SelectionUnavailable)
    }))?;
    // The protocol has no foreground identity. Never auto-submit even when the
    // offered formats match, since another app may have selected similar text.
    if paste::get_mime_types(Primary, Unspecified).map_err(selection_error)? != formats {
        return Err(TranslationError::SelectionChanged);
    }
    Ok(text)
}

fn selection_error(error: paste::Error) -> TranslationError {
    match error {
        paste::Error::ClipboardEmpty | paste::Error::NoMimeType => TranslationError::NoText,
        _ => TranslationError::SelectionUnavailable,
    }
}

fn check_public(formats: &HashSet<String>) -> Result<(), TranslationError> {
    if formats.contains("CanIncludeInClipboardHistory")
        || PRIVATE_FORMATS.iter().any(|name| formats.contains(*name))
    {
        return Err(TranslationError::SelectionUnavailable);
    }
    Ok(())
}

async fn read_text(reader: impl AsyncRead + Unpin) -> Result<String, TranslationError> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_TRANSLATION_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| TranslationError::SelectionUnavailable)?;
    if bytes.len() > MAX_TRANSLATION_BYTES {
        return Err(too_long());
    }
    String::from_utf8(bytes).map_err(|_| TranslationError::SelectionUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_publishes_a_truncated_selection_or_invalid_utf8() {
        let text = "é".repeat(MAX_TRANSLATION_BYTES / 2);
        assert_eq!(
            future::block_on(read_text(text.as_bytes())),
            Ok(text.clone())
        );
        let longer = format!("{text}界");
        assert_eq!(
            future::block_on(read_text(longer.as_bytes())),
            Err(too_long())
        );
        assert_eq!(
            future::block_on(read_text(&[0xff][..])),
            Err(TranslationError::SelectionUnavailable)
        );
    }

    #[test]
    fn private_marker_overrides_offered_plain_text() {
        let mut formats = HashSet::from(["text/plain".to_owned()]);
        assert_eq!(check_public(&formats), Ok(()));
        formats.insert("application/x-kde-passwordManagerHint".into());
        assert_eq!(
            check_public(&formats),
            Err(TranslationError::SelectionUnavailable)
        );
    }
}

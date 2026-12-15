use crate::translation::TranslationError::{self, SelectionUnavailable};
use clipboard_core::{MAX_IMAGE_BYTES, MAX_NATIVE_FORMAT_TOTAL_BYTES};
use clipboard_win::formats::{
    CF_BITMAP, CF_ENHMETAFILE, CF_LOCALE, CF_METAFILEPICT, CF_PALETTE, CF_TEXT,
};
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, GetLastError, HANDLE, HGLOBAL, SetLastError},
        Graphics::Gdi::{CopyEnhMetaFileW, HENHMETAFILE},
        System::{
            Com::{STGMEDIUM, STGMEDIUM_0, TYMED_GDI, TYMED_HGLOBAL, TYMED_MFPICT},
            DataExchange::{
                EmptyClipboard, EnumClipboardFormats, GetClipboardData, SetClipboardData,
            },
            Memory::GMEM_MOVEABLE,
            Ole::{CLIPBOARD_FORMAT, OleDuplicateData, ReleaseStgMedium},
        },
    },
    core::PCWSTR,
};

/// Own every format before sending Copy. A history capture may intentionally
/// filter or convert formats, which would lose data during a temporary copy.
pub(super) struct Snapshot(Vec<Format>);

struct Format {
    id: u32,
    handle: HANDLE,
}

impl Drop for Format {
    fn drop(&mut self) {
        let medium = match self.id {
            CF_BITMAP | CF_PALETTE => TYMED_GDI,
            CF_METAFILEPICT => TYMED_MFPICT,
            CF_ENHMETAFILE => windows::Win32::System::Com::TYMED_ENHMF,
            _ => TYMED_HGLOBAL,
        };
        // STGMEDIUM's handle fields share the same pointer representation.
        unsafe {
            ReleaseStgMedium(&mut STGMEDIUM {
                tymed: medium.0 as u32,
                u: STGMEDIUM_0 {
                    hGlobal: HGLOBAL(self.handle.0),
                },
                ..Default::default()
            });
        }
    }
}

impl Snapshot {
    pub(super) fn capture(_session: &clipboard_win::Clipboard) -> Result<Self, TranslationError> {
        let mut formats = Vec::new();
        let mut remaining = MAX_NATIVE_FORMAT_TOTAL_BYTES + MAX_IMAGE_BYTES;
        let mut id = 0;
        loop {
            unsafe { SetLastError(ERROR_SUCCESS) };
            id = unsafe { EnumClipboardFormats(id) };
            if id == 0 {
                return if unsafe { GetLastError() } == ERROR_SUCCESS {
                    Ok(Self(formats))
                } else {
                    Err(SelectionUnavailable)
                };
            }
            // Owner-display, private handles and application-managed GDI objects
            // cannot safely be copied as global memory.
            match id {
                CF_BITMAP | CF_PALETTE | CF_METAFILEPICT | CF_ENHMETAFILE => {}
                CF_TEXT..=CF_LOCALE | clipboard_win::formats::CF_DIBV5 | 0xc000..=0xffff => {
                    let bytes = clipboard_win::size(id).ok_or(SelectionUnavailable)?;
                    remaining = remaining
                        .checked_sub(bytes.get())
                        .ok_or(SelectionUnavailable)?;
                }
                _ => return Err(SelectionUnavailable),
            }
            let src = unsafe { GetClipboardData(id) }.map_err(|_| SelectionUnavailable)?;
            let handle = if id == CF_ENHMETAFILE {
                HANDLE(unsafe { CopyEnhMetaFileW(HENHMETAFILE(src.0), PCWSTR::null()) }.0)
            } else {
                unsafe { OleDuplicateData(src, CLIPBOARD_FORMAT(id as u16), GMEM_MOVEABLE) }
            };
            if handle.is_invalid() {
                return Err(SelectionUnavailable);
            }
            formats.push(Format { id, handle });
        }
    }

    pub(super) fn restore(
        self,
        _session: &clipboard_win::Clipboard,
    ) -> Result<(), TranslationError> {
        unsafe { EmptyClipboard() }.map_err(|_| SelectionUnavailable)?;
        let mut result = Ok(());
        for format in self.0 {
            if unsafe { SetClipboardData(format.id, Some(format.handle)) }.is_ok() {
                // Windows now owns the duplicate. Keep restoring other formats on failure.
                std::mem::forget(format);
            } else {
                result = Err(SelectionUnavailable);
            }
        }
        result
    }
}

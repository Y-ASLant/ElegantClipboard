use super::*;
use anyhow::Result;
use clipboard_core::{History, database::ClipboardItem};
use parking_lot::Mutex;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use windows::{
    Win32::{
        Foundation::{
            DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DV_E_DVASPECT, DV_E_FORMATETC, DV_E_LINDEX,
            DV_E_TYMED, E_POINTER, S_FALSE, S_OK,
        },
        System::{
            Com::{DATADIR_GET, FORMATETC, IDataObject, STGMEDIUM, TYMED_ISTREAM},
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT, ReleaseStgMedium},
        },
        UI::Shell::{DragQueryFileW, HDROP},
    },
    core::Interface,
};

struct Medium(STGMEDIUM);
impl Medium {
    fn paths(&self) -> Result<Vec<String>> {
        let drop = HDROP(unsafe { self.0.u.hGlobal }.0);
        let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
        (0..count)
            .map(|index| {
                let mut name = vec![0; unsafe { DragQueryFileW(drop, index, None) } as usize + 1];
                let len = unsafe { DragQueryFileW(drop, index, Some(&mut name)) } as usize;
                Ok(String::from_utf16(&name[..len])?)
            })
            .collect()
    }

    fn bytes(&self) -> Vec<u8> {
        unsafe {
            let handle = self.0.u.hGlobal;
            let pointer = GlobalLock(handle);
            assert!(!pointer.is_null());
            let bytes =
                std::slice::from_raw_parts(pointer.cast::<u8>(), GlobalSize(handle)).to_vec();
            let _ = GlobalUnlock(handle);
            bytes
        }
    }
}
impl Drop for Medium {
    fn drop(&mut self) {
        unsafe {
            ReleaseStgMedium(&mut self.0);
        }
    }
}
fn get(object: &IDataObject, format: u16) -> Medium {
    Medium(unsafe { object.GetData(&data_object::format_etc(format)) }.unwrap())
}
fn text_item(text: &str) -> Result<ClipboardItem> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let id = history.capture(text)?.unwrap();
    history.item(id)
}

#[test]
fn plain_text_offers_one_utf8_file_after_unicode_text() -> Result<()> {
    use windows::Win32::UI::Shell::FILEGROUPDESCRIPTORW;

    let text = "中文 😀\r\nsecond line\nend";
    let object = data_object::data_object(prepare_external_drag(&text_item(text)?)?);
    let enumeration = unsafe { object.EnumFormatEtc(DATADIR_GET.0 as u32) }?;
    let mut formats = [FORMATETC::default(); 3];
    let mut fetched = 0;
    assert_eq!(
        unsafe { enumeration.Next(&mut formats, Some(&mut fetched)) },
        S_OK
    );
    assert_eq!(formats[0].cfFormat, CF_UNICODETEXT.0);
    let descriptor = clipboard_win::register_format("FileGroupDescriptorW").unwrap();
    let bytes = get(&object, descriptor.get() as u16).bytes();
    assert!(bytes.len() >= size_of::<FILEGROUPDESCRIPTORW>());
    let group = unsafe {
        bytes
            .as_ptr()
            .cast::<FILEGROUPDESCRIPTORW>()
            .read_unaligned()
    };
    let count = group.cItems;
    assert_eq!(count, 1);
    let file = group.fgd[0];
    let name = file.cFileName;
    let name = String::from_utf16(&name[..name.iter().position(|&unit| unit == 0).unwrap()])?;
    assert!(name.ends_with(".txt") && !name.contains(['/', '\\', ':']));
    let size = (u64::from(file.nFileSizeHigh) << 32) | u64::from(file.nFileSizeLow);
    assert_eq!(size, text.len() as u64);

    let contents = clipboard_win::register_format("FileContents").unwrap();
    let mut request = formats
        .into_iter()
        .find(|f| f.cfFormat == contents.get() as u16)
        .unwrap();
    assert_eq!(request.lindex, 0);
    assert_eq!(unsafe { object.QueryGetData(&request) }, S_OK);
    let medium = Medium(unsafe { object.GetData(&request) }?);
    request.lindex = 1;
    assert_eq!(unsafe { object.QueryGetData(&request) }, DV_E_LINDEX);
    drop(object);
    assert_eq!(medium.0.tymed, TYMED_ISTREAM.0 as u32);
    let stream = unsafe { &medium.0.u.pstm }.as_ref().unwrap();
    let mut bytes = vec![0u8; text.len() + 1];
    let mut read = 0;
    unsafe {
        stream.Read(
            bytes.as_mut_ptr().cast(),
            bytes.len() as u32,
            Some(&mut read),
        )
    }
    .ok()?;
    assert_eq!(&bytes[..read as usize], text.as_bytes());
    Ok(())
}

#[test]
fn data_medium_outlives_object_and_repeated_requests_are_independent() -> Result<()> {
    let item = text_item("文本 😀\r\nsecond line")?;
    let payload = prepare_external_drag(&item)?;
    let object = data_object::data_object(payload);
    let first = get(&object, CF_UNICODETEXT.0);
    let second = get(&object, CF_UNICODETEXT.0);
    assert_ne!(unsafe { first.0.u.hGlobal }, unsafe { second.0.u.hGlobal });
    drop(object);
    let expected: Vec<u8> = item
        .text_content
        .unwrap()
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(&first.bytes()[..expected.len()], expected);
    drop(first); // ReleaseStgMedium must not invalidate the other allocation.
    assert_eq!(&second.bytes()[..expected.len()], expected);
    Ok(())
}

#[test]
fn com_requests_reject_unsupported_aspects_indices_media_and_formats() -> Result<()> {
    let object = data_object::data_object(prepare_external_drag(&text_item("hello")?)?);
    for (field, expected) in [
        (0, DV_E_DVASPECT),
        (1, DV_E_LINDEX),
        (2, DV_E_TYMED),
        (3, DV_E_FORMATETC),
    ] {
        let mut format = data_object::format_etc(CF_UNICODETEXT.0);
        match field {
            0 => format.dwAspect = 2,
            1 => format.lindex = 0,
            2 => format.tymed = TYMED_ISTREAM.0 as u32,
            _ => format.cfFormat = CF_HDROP.0,
        }
        assert_eq!(unsafe { object.QueryGetData(&format) }, expected);
        assert_eq!(
            unsafe { object.GetData(&format) }.err().unwrap().code(),
            expected
        );
    }
    assert_eq!(unsafe { object.QueryGetData(std::ptr::null()) }, E_POINTER);
    Ok(())
}

#[test]
fn enumeration_clones_position_and_preserves_partial_fetch_and_skip_results() -> Result<()> {
    let object = data_object::data_object(PreparedExternalDrag::formats_only(vec![
        (CF_UNICODETEXT.0, vec![0, 0]),
        (CF_DIB.0, vec![1]),
    ]));
    let enumeration = unsafe { object.EnumFormatEtc(DATADIR_GET.0 as u32) }?;
    let mut one = [FORMATETC::default()];
    assert_eq!(unsafe { enumeration.Next(&mut one, None) }, S_OK);
    assert_eq!(one[0].cfFormat, CF_UNICODETEXT.0);
    let clone = unsafe { enumeration.Clone() }?;
    assert_eq!(unsafe { enumeration.Next(&mut one, None) }, S_OK);
    let mut many = [FORMATETC::default(); 3];
    let mut fetched = 99;
    assert_eq!(
        unsafe { clone.Next(&mut many, Some(&mut fetched)) },
        S_FALSE
    );
    assert_eq!(fetched, 1);
    assert_eq!(many[0].cfFormat, CF_DIB.0);
    assert!(many[0].ptd.is_null());
    assert_eq!(unsafe { object.QueryGetData(&many[0]) }, S_OK);
    assert_eq!(unsafe { clone.Next(&mut many, None) }, E_POINTER);
    unsafe {
        clone.Reset()?;
    }
    // The generated wrapper maps S_FALSE to Ok; verify the ABI return directly.
    assert_eq!(unsafe { (clone.vtable().Skip)(clone.as_raw(), 3) }, S_FALSE);
    assert_eq!(unsafe { clone.Next(&mut one, None) }, S_FALSE);
    Ok(())
}

#[test]
fn rich_payload_preserves_utf8_fragment_boundaries_and_rtf_bytes() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let fragment = "<b>中文 😀</b>";
    let id = history.capture_rich(
        Some(fragment),
        Some(b"{\\rtf1\\ansi text}"),
        Some("中文 😀"),
        directory.path(),
    )?;
    let item = history.item(id)?;
    let object = data_object::data_object(prepare_external_drag(&item)?);
    let descriptor = clipboard_win::register_format("FileGroupDescriptorW").unwrap();
    assert_eq!(
        unsafe { object.QueryGetData(&data_object::format_etc(descriptor.get() as u16)) },
        DV_E_FORMATETC
    );
    let html_id = clipboard_win::register_format("HTML Format").unwrap().get() as u16;
    let html = get(&object, html_id).bytes();
    let text = std::str::from_utf8(&html)?.trim_end_matches('\0');
    let offset = |key: &str| -> usize {
        text.lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap()
            .parse()
            .unwrap()
    };
    assert_eq!(
        &html[offset("StartFragment:")..offset("EndFragment:")],
        fragment.as_bytes()
    );
    assert_eq!(offset("EndHTML:"), text.len());
    assert!(text[offset("StartHTML:")..].starts_with("<html>"));
    let rtf_id = clipboard_win::register_format("Rich Text Format")
        .unwrap()
        .get() as u16;
    assert!(
        get(&object, rtf_id)
            .bytes()
            .starts_with(b"{\\rtf1\\ansi text}\0")
    );
    Ok(())
}

#[test]
fn image_drop_offers_a_retained_png_copy_before_bitmap_bytes() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("图像.png");
    image::RgbaImage::from_pixel(3, 2, image::Rgba([20, 40, 60, 255])).save(&path)?;
    let stored = std::fs::read(&path)?;
    let mut item = text_item("image fixture")?;
    item.content_type = "image".into();
    item.image_path = Some(path.to_string_lossy().into_owned());
    let prepared = prepare_external_drag(&item)?;
    let formats: Vec<_> = prepared.formats.iter().map(|(id, _)| *id).collect();
    let png_id = clipboard_win::register_format("PNG").unwrap().get() as u16;
    assert_eq!(formats, [CF_HDROP.0, CF_DIB.0, png_id]);
    let object = data_object::data_object(prepared.clone());
    let medium = get(&object, CF_HDROP.0);
    let [offered] = medium
        .paths()?
        .try_into()
        .unwrap_or_else(|paths: Vec<String>| panic!("expected one dropped image, got {paths:?}"));
    assert_ne!(offered, path.to_string_lossy());
    assert!(offered.contains("elegant-clipboard-drag-"));
    assert!(offered.ends_with(".png"));
    assert_eq!(std::fs::read(&offered)?, stored);
    let png = get(&object, png_id).bytes();
    assert_eq!(png, stored);
    let (leases, owner) = std::sync::mpsc::channel();
    prepared.dropped_files().unwrap().retain(&leases);
    drop(prepared);
    let decoded = image::codecs::bmp::BmpDecoder::new_without_file_header(std::io::Cursor::new(
        get(&object, CF_DIB.0).bytes(),
    ))?;
    let decoded = image::DynamicImage::from_decoder(decoded)?.to_rgba8();
    assert_eq!(decoded.dimensions(), (3, 2));
    assert_eq!(decoded.get_pixel(2, 1).0[..3], [20, 40, 60]);
    std::fs::remove_file(&path)?;
    let first = get(&object, png_id);
    let second = get(&object, png_id);
    assert_ne!(unsafe { first.0.u.hGlobal }, unsafe { second.0.u.hGlobal });
    assert_eq!(first.bytes(), second.bytes());
    drop(object);
    assert_eq!(std::fs::read(&offered)?, stored);
    drop(owner);
    assert!(!std::path::Path::new(&offered).exists());
    assert!(prepare_external_drag(&item).is_err());
    Ok(())
}

#[test]
fn escape_release_and_source_reentry_have_distinct_drag_transitions() {
    let source = source::DragSource {
        foreground: 0,
        cancelled: Arc::new(AtomicBool::new(false)),
        rect: RECT {
            left: 0,
            top: 0,
            right: 100,
            bottom: 100,
        },
        has_left: AtomicBool::new(false),
        returned: Arc::new(Mutex::new(None)),
        failed: Arc::new(AtomicBool::new(false)),
        last_preview_position: Mutex::new(None),
        options: ExternalDragOptions {
            source_window: 0,
            preview_window: None,
            preview_offset: (0, 0),
            auto_hide: false,
        },
    };
    let inside = DragPointerState {
        x: 20,
        y: 20,
        left_button_down: true,
    };
    let outside = DragPointerState { x: 100, ..inside };
    assert_eq!(source.continue_at(false, inside), S_OK);
    assert_eq!(source.continue_at(false, outside), S_OK);
    assert_eq!(
        source.continue_at(
            false,
            DragPointerState {
                left_button_down: false,
                ..outside
            }
        ),
        DRAGDROP_S_DROP
    );
    assert_eq!(*source.returned.lock(), None);
    assert_eq!(source.continue_at(true, inside), DRAGDROP_S_CANCEL);
    source.cancelled.store(true, Ordering::Relaxed);
    assert_eq!(
        source.continue_at(
            false,
            DragPointerState {
                left_button_down: false,
                ..outside
            }
        ),
        DRAGDROP_S_CANCEL
    );
    source.cancelled.store(false, Ordering::Relaxed);
    assert_eq!(*source.returned.lock(), None);
    assert_eq!(
        source.continue_at(
            false,
            DragPointerState {
                left_button_down: false,
                ..inside
            }
        ),
        DRAGDROP_S_CANCEL
    );
    assert_eq!(
        *source.returned.lock(),
        Some(ExternalDragOutcome::ReleasedInSource)
    );
    *source.returned.lock() = None;
    assert_eq!(source.continue_at(false, inside), DRAGDROP_S_CANCEL);
    assert_eq!(
        *source.returned.lock(),
        Some(ExternalDragOutcome::ReturnedToSource)
    );
    *source.returned.lock() = None;
    source.has_left.store(false, Ordering::Relaxed);
    assert_eq!(
        source.continue_at(
            false,
            DragPointerState {
                left_button_down: false,
                ..inside
            }
        ),
        DRAGDROP_S_CANCEL
    );
    assert_eq!(
        *source.returned.lock(),
        Some(ExternalDragOutcome::ReleasedInSource)
    );
}

#[test]
fn worker_preparation_loads_full_rich_data_and_correlates_missing_item_failure() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let fragment = format!("<b>{}</b>", "中文😀".repeat(600));
    let full_text = "中文😀 beyond preview ".repeat(600);
    let id = history.capture_rich(Some(&fragment), None, Some(&full_text), directory.path())?;
    let (service, events) = crate::Service::start(Some(directory.path().to_owned()), false)?;
    loop {
        if let crate::Event::Snapshot { items, .. } = events.recv_blocking()? {
            assert!(items[0].html_content.is_none());
            assert!(items[0].text_content.is_none());
            break;
        }
    }
    for (requested, token) in [(id, 41), (i64::MAX, 42)] {
        service.send(crate::Command::PrepareExternalDrag {
            ids: vec![requested],
            files_only: false,
            token,
        })?;
        let crate::Event::ExternalDragPrepared {
            token: actual_token,
            result,
        } = events.recv_blocking()?
        else {
            panic!("preparation must send a correlated completion event");
        };
        assert_eq!(actual_token, token);
        if requested == id {
            let object = data_object::data_object(result.map_err(anyhow::Error::msg)?);
            let expected: Vec<u8> = full_text
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect();
            assert_eq!(
                &get(&object, CF_UNICODETEXT.0).bytes()[..expected.len()],
                expected
            );
            let html_id = clipboard_win::register_format("HTML Format").unwrap().get() as u16;
            assert!(
                get(&object, html_id)
                    .bytes()
                    .windows(fragment.len())
                    .any(|bytes| bytes == fragment.as_bytes())
            );
        } else {
            assert!(result.is_err());
        }
    }
    Ok(())
}

#[test]
fn file_drop_encodes_multiple_paths_and_rejects_partial_missing_batches() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let paths = [
        directory.path().join("first.txt"),
        directory.path().join("目录"),
    ];
    std::fs::write(&paths[0], b"sample")?;
    std::fs::create_dir(&paths[1])?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let names: Vec<String> = paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    let id = history.capture_files(&names, directory.path())?;
    let item = history.item(id)?;
    let object = data_object::data_object(prepare_external_drag(&item)?);
    let medium = get(&object, CF_HDROP.0);
    assert_eq!(medium.paths()?, names);
    std::fs::remove_file(&paths[0])?;
    assert!(prepare_external_drag(&item).is_err());
    Ok(())
}

#[test]
fn batch_text_keeps_order_and_whitespace_unless_exporting_individual_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let history = History::open(dir.path().join("clipboard.db"))?;
    let first = history.capture("  开头")?.unwrap();
    let last = history.capture_rich(Some("<b>end</b>"), None, Some("end  "), dir.path())?;
    let prepare = |files_only| {
        crate::drag_content::DragContent::load(&history, &[last, first], files_only)
            .and_then(prepare_content)
            .map(data_object::data_object)
    };
    let text = prepare(false)?;
    assert!(
        get(&text, CF_UNICODETEXT.0)
            .bytes()
            .starts_with(&crate::instance::to_wide_bytes("end  \n  开头"))
    );
    let files = prepare(true)?;
    assert_eq!(
        unsafe { files.QueryGetData(&data_object::format_etc(CF_UNICODETEXT.0)) },
        DV_E_FORMATETC
    );
    let paths = get(&files, CF_HDROP.0).paths()?;
    assert_eq!(get(&files, CF_HDROP.0).paths()?, paths);
    assert_eq!(
        paths
            .iter()
            .map(std::fs::read_to_string)
            .collect::<std::io::Result<Vec<_>>>()?,
        ["end  ", "  开头"]
    );
    drop(files);
    assert!(
        paths
            .iter()
            .all(|path| !std::path::Path::new(path).exists())
    );
    Ok(())
}

#[test]
fn mixed_drop_exports_distinct_images_and_never_owns_original_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let history = History::open(dir.path().join("clipboard.db"))?;
    let source = dir.path().join("source.txt");
    std::fs::write(&source, "original")?;
    let file = history.capture_files(&[source.to_string_lossy().into_owned()], dir.path())?;
    let mut images = Vec::new();
    for color in [35, 125] {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 1, image::Rgba([color, 10, 20, 255]))
            .write_to(&mut png, image::ImageFormat::Png)?;
        images.push(history.capture_image(png.get_ref(), 2, 1, dir.path())?);
    }
    let text = history.capture("中文")?.unwrap();
    let ids = [images[0], file, text, images[1]];
    let prepare =
        || crate::drag_content::DragContent::load(&history, &ids, false).and_then(prepare_content);
    let object = data_object::data_object(prepare()?);
    let paths = get(&object, CF_HDROP.0).paths()?;
    assert_eq!(paths.len(), 4);
    assert_eq!(std::path::Path::new(&paths[1]), source);
    assert_eq!(std::fs::read_to_string(&paths[2])?, "中文");
    for (index, id) in [0, 3].into_iter().zip(images) {
        let stored = history.item(id)?.image_path.unwrap();
        assert_ne!(paths[index], stored);
        assert_eq!(std::fs::read(&paths[index])?, std::fs::read(stored)?);
    }
    drop(object);
    assert_eq!(std::fs::read_to_string(&source)?, "original");
    assert!(
        paths
            .iter()
            .filter(|p| std::path::Path::new(p) != source)
            .all(|p| !std::path::Path::new(p).exists())
    );
    std::fs::remove_file(source)?;
    assert!(prepare().is_err());
    Ok(())
}

#[test]
fn oversized_image_attachment_is_rejected_before_decode() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("oversized.png");
    std::fs::File::create(&path)?.set_len(clipboard_core::MAX_IMAGE_BYTES as u64 + 1)?;
    let mut item = text_item("image fixture")?;
    item.content_type = "image".into();
    item.image_path = Some(path.to_string_lossy().into_owned());
    assert!(prepare_external_drag(&item).is_err());
    Ok(())
}

use super::super::{
    FailureKind,
    file_actions::{
        explorer_command, item_paths_for_action, plain_text_for_copy, prepare_copy_mode,
        save_item_as,
    },
};
use super::*;
use clipboard_core::preferences::ThemePreference;
use std::path::Path;

#[test]
fn plain_text_copy_preserves_source_and_converts_legacy_html() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let images = directory.path().join("images");
    let rich = history.capture_rich(Some("<b>格式</b>"), None, Some("格式"), &images)?;
    assert_eq!(plain_text_for_copy(&history.item(rich)?)?, "格式");
    let mut legacy = history.item(rich)?;
    legacy.text_content = None;
    legacy.html_content = Some("<p>旧 &amp; 内容</p><p>下一行</p><script>hidden</script>".into());
    assert_eq!(plain_text_for_copy(&legacy)?, "旧 & 内容\n下一行");
    legacy.text_content = Some(" \t".into());
    assert_eq!(plain_text_for_copy(&legacy)?, " \t");
    legacy.text_content = None;
    legacy.html_content = Some("<script>hidden</script>".into());
    assert!(plain_text_for_copy(&legacy).is_err());
    legacy.html_content = Some("\0".repeat(clipboard_core::MAX_TEXT_BYTES / 3 + 1));
    assert!(plain_text_for_copy(&legacy).is_err());
    let no_text = history.capture_rich(None, Some(b"{\\rtf1 missing}"), None, &images)?;
    assert!(plain_text_for_copy(&history.item(no_text)?).is_err());
    let file = history.capture_files(&["C:\\example.txt".into()], &images)?;
    assert!(plain_text_for_copy(&history.item(file)?).is_err());
    legacy.text_content = Some("source text".into());
    for kind in ["text", "url", "html", "rtf"] {
        legacy.content_type = kind.into();
        assert_eq!(plain_text_for_copy(&legacy)?, "source text");
    }
    for kind in ["image", "files", "future-format", "", "Text"] {
        legacy.content_type = kind.into();
        assert!(plain_text_for_copy(&legacy).is_err());
    }
    Ok(())
}

#[test]
fn preferred_plain_text_paste_preserves_non_text_items_and_explicit_formats() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let id = history.capture_rich(
        Some("<b>旧 &amp; 新</b>"),
        None,
        Some("原文"),
        directory.path(),
    )?;
    let mut item = history.item(id)?;
    let preferred = CopyMode::PreferPlainText;
    assert_eq!(prepare_copy_mode(preferred, &mut item)?, preferred);
    assert_eq!(item.text_content.as_deref(), Some("原文"));
    for explicit in [
        CopyMode::Html,
        CopyMode::Rtf,
        CopyMode::PlainText,
        CopyMode::Original,
    ] {
        assert_eq!(prepare_copy_mode(explicit, &mut item)?, explicit);
    }
    for kind in ["files", "image"] {
        item.content_type = kind.into();
        assert_eq!(prepare_copy_mode(preferred, &mut item)?, CopyMode::Original);
    }
    item.content_type = "html".into();
    item.text_content = None;
    assert_eq!(prepare_copy_mode(preferred, &mut item)?, preferred);
    assert_eq!(item.text_content.as_deref(), Some("旧 & 新"));
    item.text_content = None;
    item.html_content = Some("<script>hidden</script>".into());
    assert_eq!(prepare_copy_mode(preferred, &mut item)?, CopyMode::Original);
    let rtf = history.capture_rich(None, Some(b"{\\rtf1 missing}"), None, directory.path())?;
    assert_eq!(
        prepare_copy_mode(preferred, &mut history.item(rtf)?)?,
        CopyMode::Original
    );
    Ok(())
}

#[test]
fn file_path_actions_use_resolved_existing_sources() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let source = directory.path().join("中文 file#%,.txt");
    std::fs::write(&source, "content")?;
    let id = history.capture_files(
        &[source.to_string_lossy().into_owned()],
        &directory.path().join("images"),
    )?;
    assert_eq!(
        item_paths_for_action(&history.item(id)?)?,
        vec![source.to_string_lossy().into_owned()]
    );

    let command = explorer_command(&source)?;
    #[cfg(windows)]
    {
        assert!(Path::new(command.get_program()).ends_with("explorer.exe"));
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            vec![std::ffi::OsStr::new("/select,"), source.as_os_str()]
        );
    }
    #[cfg(target_os = "macos")]
    {
        assert_eq!(Path::new(command.get_program()), Path::new("/usr/bin/open"));
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            vec![std::ffi::OsStr::new("-R"), source.as_os_str()]
        );
    }
    #[cfg(target_os = "linux")]
    {
        assert_eq!(Path::new(command.get_program()), Path::new("dbus-send"));
        let arguments = command.get_args().collect::<Vec<_>>();
        let encoded = arguments[5]
            .to_str()
            .unwrap()
            .strip_prefix("array:string:")
            .unwrap();
        assert_eq!(
            url::Url::parse(encoded)?.to_file_path().unwrap(),
            source.canonicalize()?
        );
        assert_eq!(arguments[6], "string:");
    }

    std::fs::remove_file(&source)?;
    assert!(item_paths_for_action(&history.item(id)?).is_err());
    let text = history.capture("not a file")?.unwrap();
    assert!(item_paths_for_action(&history.item(text)?).is_err());
    Ok(())
}

#[test]
fn image_file_copy_uses_managed_png_and_rejects_missing_source() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let images = directory.path().join("images");
    let staged = directory.path().join("staged");
    let id = history.capture_image(b"\x89PNG\r\n\x1a\nsynthetic", 1, 1, &images)?;
    let item = history.item(id)?;
    let path = item.image_path.as_deref().unwrap();
    assert_eq!(item_paths_for_action(&item)?, vec![path]);
    assert!(!staged.exists());
    std::fs::remove_file(path)?;
    assert!(item_paths_for_action(&item).is_err());
    Ok(())
}

#[test]
fn save_as_copies_the_first_resolved_file_and_rejects_unsafe_targets() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let images = directory.path().join("images");
    let source = directory.path().join("中文 source.txt");
    std::fs::write(&source, "saved content")?;
    let file_id = history.capture_files(&[source.to_string_lossy().into_owned()], &images)?;
    let destination = directory.path().join("另存 file.txt");
    assert_eq!(save_item_as(&history.item(file_id)?, &destination)?, 13);
    assert_eq!(std::fs::read_to_string(&destination)?, "saved content");
    assert!(save_item_as(&history.item(file_id)?, &source).is_err());

    let folder = directory.path().join("folder");
    std::fs::create_dir(&folder)?;
    let folder_id = history.capture_files(&[folder.to_string_lossy().into_owned()], &images)?;
    assert!(
        save_item_as(
            &history.item(folder_id)?,
            &directory.path().join("folder-copy")
        )
        .is_err()
    );

    let image_id = history.capture_image(b"\x89PNG\r\n\x1a\nsynthetic", 1, 1, &images)?;
    let image_destination = directory.path().join("image-copy.png");
    save_item_as(&history.item(image_id)?, &image_destination)?;
    assert_eq!(
        std::fs::read(&image_destination)?,
        b"\x89PNG\r\n\x1a\nsynthetic"
    );
    Ok(())
}

#[test]
fn failed_paste_copy_identifies_only_its_own_request() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    for (mode, request_id) in [
        (CopyMode::Original, 1),
        (CopyMode::Paths, 2),
        (CopyMode::Files, 3),
        (CopyMode::PlainText, 4),
    ] {
        service.send(Command::Copy {
            id: 424242,
            mode,
            purpose: CopyPurpose::Paste { request_id },
        })?;
    }
    service.send(Command::SetTheme(ThemePreference::Dark))?;
    assert!(matches!(
        next_event(&events),
        Event::CommandFailed {
            kind: FailureKind::Paste(1),
            ..
        }
    ));
    assert!(matches!(
        next_event(&events),
        Event::CommandFailed {
            kind: FailureKind::Paste(2),
            ..
        }
    ));
    assert!(matches!(
        next_event(&events),
        Event::CommandFailed {
            kind: FailureKind::Paste(3),
            ..
        }
    ));
    assert!(matches!(
        next_event(&events),
        Event::CommandFailed {
            kind: FailureKind::Paste(4),
            ..
        }
    ));
    assert!(matches!(
        next_event(&events),
        Event::ThemeSaved(Ok(ThemePreference::Dark))
    ));
    Ok(())
}

#[test]
fn failed_merge_identifies_only_the_batch_request() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    service.send(Command::Merge {
        ids: vec![424242, 424243],
        purpose: CopyPurpose::Paste { request_id: 17 },
    })?;
    service.send(Command::SetTheme(ThemePreference::Dark))?;
    assert!(matches!(
        next_event(&events),
        Event::CommandFailed {
            kind: FailureKind::Paste(17),
            ..
        }
    ));
    assert!(matches!(
        next_event(&events),
        Event::ThemeSaved(Ok(ThemePreference::Dark))
    ));
    Ok(())
}

use super::*;
use crate::backup::{replace_backup_with_progress, restore_backup};
use std::io;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

#[test]
fn imports_are_independent_atomic_copies_of_the_same_bytes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let source = root.join("original.bin");
    let bytes = vec![0x5a; 90_000];
    fs::write(&source, &bytes)?;
    let key = std::thread::scope(|threads| -> Result<_> {
        let from_disk = threads.spawn(|| store_bytes(&root, &read_image_file(&source)?));
        let from_memory = store_bytes(&root, &bytes)?;
        assert_eq!(from_disk.join().unwrap()?, from_memory);
        Ok(from_memory)
    })?;
    fs::write(&source, b"changed original")?;
    fs::remove_file(&source)?;
    assert_eq!(key, blake3::hash(&bytes).to_hex().as_str());
    assert_eq!(read_stored_image(&root, &key)?, bytes);
    assert_eq!(fs::read_dir(root.join(DIRECTORY))?.count(), 1);
    fs::write(root.join(DIRECTORY).join(&key), b"corrupted object")?;
    assert!(read_stored_image(&root, &key).is_err());
    assert!(store_bytes(&root, &bytes).is_err());
    Ok(())
}

#[test]
fn rejects_oversize_and_non_object_paths() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let source = root.join("oversize");
    File::create(&source)?.set_len(crate::MAX_IMAGE_BYTES as u64 + 1)?;
    assert!(read_image_file(&source).is_err());
    assert!(read_image_file(&root).is_err());
    let key = store_bytes(&root, b"")?;
    assert_eq!(image_key(&format!("{URI_PREFIX}{key}")), Some(key.as_str()));
    for bad in [
        key.to_uppercase(),
        format!("../{key}"),
        format!("{key}/file"),
        format!("{key}?size=1"),
        format!("{key}#fragment"),
        format!("{key}/"),
    ] {
        assert!(read_stored_image(&root, &bad).is_err());
        assert!(image_key(&format!("{URI_PREFIX}{bad}")).is_none());
    }
    assert!(read_image_file(&root.join(DIRECTORY).join("..").join("oversize")).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_linked_sources_objects_and_store_directories() -> Result<()> {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir()?;
    let base = dir.path().canonicalize()?;
    let root = base.join("profile");
    let outside = base.join("outside");
    fs::create_dir(&root)?;
    fs::create_dir(&outside)?;
    let bytes = b"outside value";
    let key = blake3::hash(bytes).to_hex().to_string();
    let external_file = outside.join(&key);
    fs::write(&external_file, bytes)?;
    let store = root.join(DIRECTORY);
    symlink(&outside, &store)?;
    let history = History::open(root.join("clipboard.db"))?;
    assert!(store_bytes(&root, b"new").is_err());
    assert!(open_asset(&root, &key).is_err());
    assert!(history.sweep_todo_assets_on_startup(&root).is_err());
    assert!(read_image_file(&store.join(&key)).is_err());
    fs::remove_file(&store)?;
    fs::create_dir(&store)?;
    symlink(&external_file, store.join(&key))?;
    assert!(store_bytes(&root, bytes).is_err());
    assert!(read_image_file(&store.join(&key)).is_err());
    assert!(open_asset(&root, &key).is_err());
    assert_eq!(fs::read(&external_file)?, bytes);
    Ok(())
}

#[test]
fn exclusive_restart_collects_canceled_and_deleted_but_not_shared_objects() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path();
    let db = data.join("clipboard.db");
    let first = History::open(db.clone())?;
    let key = store_bytes(data, b"shared")?;
    let canceled = store_bytes(data, b"draft")?;
    let removed = store_bytes(data, b"removed")?;
    let shared = format!("![figure](todo-asset:{key})");
    let id = first.add_todo("one", &shared, None)?;
    first.add_todo("two", &format!("![same](todo-asset:{key})"), None)?;
    let deleted = first.add_todo("three", &format!("![x](todo-asset:{removed})"), None)?;
    first.delete_todo(deleted)?;
    first.delete_todo(id)?;
    first.capture("history only")?;
    first.clear_all_with_media(&data.join("images"))?;
    assert_eq!(read_stored_image(data, &key)?, b"shared");
    assert_eq!(read_stored_image(data, &canceled)?, b"draft");
    drop(first);
    let pending = data
        .join(DIRECTORY)
        .join(".pending-abcdefghijklmnopqrstuvwx");
    let unrelated = data.join(DIRECTORY).join(".pending-notes.txt");
    fs::write(&pending, b"interrupted import")?;
    fs::write(&unrelated, b"not an object")?;

    let reopened = History::open(db)?;
    reopened.sweep_todo_assets_on_startup(data)?;
    assert_eq!(read_stored_image(data, &key)?, b"shared");
    assert!(!data.join(DIRECTORY).join(canceled).exists());
    assert!(!data.join(DIRECTORY).join(removed).exists());
    assert!(!pending.exists());
    assert_eq!(fs::read(unrelated)?, b"not an object");
    assert_eq!(reopened.list_todos()?.len(), 1);
    Ok(())
}

#[test]
fn backup_restores_only_rendered_images_and_preserves_markdown() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("source");
    let history = History::open(source.join("clipboard.db"))?;
    let key = store_bytes(&source, b"direct image")?;
    let referenced = store_bytes(&source, b"reference image")?;
    let html = store_bytes(&source, b"HTML image")?;
    let draft = store_bytes(&source, b"unused")?;
    let text = format!(
        "![direct](todo-asset:{key}) and ![alias][figure] and <img src='todo-asset:{html}'>\n\n\
         [FIGURE]: todo-asset:{referenced}\n\n\
         [link](todo-asset:{draft}) [link only][unused]\n\n[unused]: todo-asset:{draft}\n\n\
         <a href='todo-asset:{draft}'>link</a>\n\n\
         ![old syntax](todo-asset:{draft}/file.png)\n\n`![code](todo-asset:{draft})`\n\n\
         ![shadowed][duplicate]\n\n[duplicate]: https://example.invalid/x\n[duplicate]: todo-asset:{draft}\n\n\
         <script>let s = '<img src=\"todo-asset:{draft}\">';</script>"
    );
    history.add_todo("pictures", &text, None)?;
    let archive = dir.path().join("backup.zip");
    history.export_backup(&archive)?;
    let target = dir.path().join("target");
    fs::create_dir(&target)?;
    restore_backup(&archive, &target)?;
    assert_eq!(read_stored_image(&target, &key)?, b"direct image");
    assert_eq!(read_stored_image(&target, &referenced)?, b"reference image");
    assert_eq!(read_stored_image(&target, &html)?, b"HTML image");
    assert!(!target.join(DIRECTORY).join(&draft).exists());
    let restored = History::open(target.join("clipboard.db"))?;
    assert_eq!(restored.list_todos()?[0].text, text);
    fs::remove_file(source.join(DIRECTORY).join(&key))?;
    let broken = dir.path().join("broken.zip");
    assert!(history.export_backup(&broken).is_err());
    assert!(!broken.exists());
    Ok(())
}

#[test]
fn missing_and_corrupt_objects_do_not_replace_existing_profile() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("source");
    let h = History::open(source.join("clipboard.db"))?;
    let key = store_bytes(&source, b"expected")?;
    h.add_todo("new", &format!("![new](todo-asset:{key})"), None)?;
    let good = dir.path().join("good.zip");
    h.export_backup(&good)?;
    let current = dir.path().join("current");
    let db = current.join("clipboard.db");
    let old = History::open(db.clone())?;
    let old_key = store_bytes(&current, b"old")?;
    old.add_todo("old", &format!("![old](todo-asset:{old_key})"), None)?;
    drop(old);
    for corrupt in [true, false] {
        let damaged = dir.path().join("damaged.zip");
        let mut input = ZipArchive::new(File::open(&good)?)?;
        let mut out = ZipWriter::new(File::create(&damaged)?);
        for index in 0..input.len() {
            let mut entry = input.by_index(index)?;
            if entry.name()?.starts_with("todo-assets/") {
                if corrupt {
                    out.start_file(entry.name()?, SimpleFileOptions::default())?;
                    out.write_all(b"tampered")?;
                }
            } else {
                out.start_file(entry.name()?, SimpleFileOptions::default())?;
                io::copy(&mut entry, &mut out)?;
            }
        }
        out.finish()?;
        assert!(replace_backup_with_progress(&damaged, &current, &mut |_, _| {}).is_err());
        assert_eq!(History::open(db.clone())?.list_todos()?[0].title, "old");
        assert_eq!(read_stored_image(&current, &old_key)?, b"old");
    }
    replace_backup_with_progress(&good, &current, &mut |_, _| {})?;
    assert_eq!(read_stored_image(&current, &key)?, b"expected");
    assert!(!current.join(DIRECTORY).join(old_key).exists());
    assert_eq!(History::open(db)?.list_todos()?[0].title, "new");
    Ok(())
}

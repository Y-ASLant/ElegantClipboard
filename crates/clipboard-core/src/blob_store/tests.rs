use super::*;
use anyhow::Result;

#[test]
fn pending_commit_roundtrip_preserves_bytes() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let store = BlobStore::new(directory.path().join("blobs"));
    let payload: Vec<u8> = (0..100_000u32).map(|value| value as u8).collect();
    let hash = BlobStore::hash(&payload);
    let pending = store.write_pending(&payload)?;
    let path = pending.to_path_buf();
    assert!(!store.path(&hash).exists());
    assert!(pending.is_file());
    store.commit(&hash, pending)?;
    assert!(!path.exists());
    assert_eq!(store.read(&hash)?, payload);
    assert_eq!(
        store.collect_garbage(&HashSet::from([hash.clone()]))?,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn overlapping_writes_of_identical_content_share_only_the_final_file() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let store = BlobStore::new(directory.path().join("blobs"));
    let payload = b"same bytes".to_vec();
    let hash = BlobStore::hash(&payload);
    let first = store.write_pending(&payload)?;
    let second = store.write_pending(&payload)?;
    let abandoned = store.write_pending(&payload)?;
    drop(abandoned);
    assert!(first.is_file() && second.is_file());
    store.commit(&hash, second)?;
    assert!(first.is_file());
    store.commit(&hash, first)?;
    assert_eq!(fs::read_dir(&store.root)?.count(), 1);
    assert_eq!(store.read(&hash)?, payload);
    Ok(())
}

#[test]
fn garbage_collection_keeps_referenced_and_removes_unreferenced() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let store = BlobStore::new(directory.path().join("blobs"));
    let kept = BlobStore::hash(b"kept");
    store.commit(&kept, store.write_pending(b"kept")?)?;
    let dropped = BlobStore::hash(b"dropped");
    store.commit(&dropped, store.write_pending(b"dropped")?)?;
    let removed = store.collect_garbage(&HashSet::from([kept.clone()]))?;
    assert_eq!(removed, vec![dropped.clone()]);
    assert!(store.path(&kept).is_file());
    assert!(!store.path(&dropped).exists());
    // 未知文件名与 pending 残留不被触碰。
    fs::write(directory.path().join("blobs").join("readme.txt"), b"x")?;
    store.sweep_pending()?;
    assert!(directory.path().join("blobs").join("readme.txt").is_file());
    Ok(())
}

#[test]
fn sweep_pending_removes_leftovers_from_previous_runs() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("blobs");
    fs::create_dir_all(&root)?;
    fs::write(root.join(".pending-abc123.tmp"), b"leftover")?;
    fs::write(root.join(".tmpXYZ"), b"stale temp")?;
    let store = BlobStore::new(root.clone());
    store.sweep_pending()?;
    assert!(fs::read_dir(&root)?.next().is_none());
    Ok(())
}

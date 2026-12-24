use super::*;
use crate::History;

#[test]
fn html_preview_prefers_start_fragment() {
    let html = "<html><body><!--StartFragment--><p>片段</p><!--EndFragment--></body></html>";
    assert_eq!(html_preview_fragment(html.into()), "<p>片段</p>");
}

#[test]
fn html_preview_falls_back_to_full_source_without_markers() {
    assert_eq!(html_preview_fragment("<p>整段</p>".into()), "<p>整段</p>");
}

#[test]
fn html_preview_is_case_insensitive_and_rejects_empty_fragment() {
    let lower = "<!--startfragment--><b>x</b><!--endfragment-->";
    assert_eq!(html_preview_fragment(lower.into()), "<b>x</b>");
    let empty = "<!--StartFragment-->   <!--EndFragment--><p>正文</p>";
    assert_eq!(html_preview_fragment(empty.into()), empty);
}

#[test]
fn html_items_preview_as_html_and_rtf_stays_rich_text() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let images = directory.path().join("images");
    let html_id = history.capture_rich(Some("<b>加粗</b>"), None, Some("加粗"), &images)?;
    assert_eq!(
        history.preview_content(html_id)?,
        PreviewContent::Html("<b>加粗</b>".into())
    );
    let rtf_id = history.capture_rich(None, Some(b"{\\rtf1 ascii}"), None, &images)?;
    assert_eq!(
        history.preview_content(rtf_id)?,
        PreviewContent::RichText("[富文本内容]".into())
    );
    Ok(())
}

#[test]
fn html_items_without_stored_html_fall_back_to_rich_text() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    // 模拟旧数据：直接插入 html 类型但缺 html_content。
    let id = history.repo.insert(crate::database::NewClipboardItem {
        content_type: crate::database::ContentType::Html,
        text_content: Some("旧文本".into()),
        content_hash: "html:legacy".into(),
        semantic_hash: "html:legacy".into(),
        preview: Some("旧文本".into()),
        ..Default::default()
    })?;
    assert_eq!(
        history.preview_content(id)?,
        PreviewContent::RichText("旧文本".into())
    );
    Ok(())
}

#[test]
fn detail_uses_the_current_full_row_without_touching_history() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let text = format!("{}\r\n末尾", "long body ".repeat(600));
    let id = history.capture(&text)?.unwrap();
    history.set_captured_formats(id, &["text/plain".into()])?;
    history.set_source_app(id, "Editor", None)?;
    history.set_note(id, "latest")?;
    history.toggle_favorite(id)?;
    history.toggle_pin(id, false)?;
    let before = history.item(id)?;
    let detail = history.detail(id)?.unwrap();
    assert_eq!(detail.content, PreviewContent::Text(text));
    assert_eq!(detail.item.content_hash, before.content_hash);
    assert_eq!(detail.item.formats, ["text/plain"]);
    assert_eq!(detail.item.note.as_deref(), Some("latest"));
    assert_eq!(detail.item.source_app_name.as_deref(), Some("Editor"));
    assert!(detail.item.is_favorite && detail.item.is_pinned);
    let after = history.item(id)?;
    assert_eq!(after.access_count, before.access_count);
    assert_eq!(after.last_accessed_at, before.last_accessed_at);
    assert_eq!(after.text_content, before.text_content);
    history.delete(id)?;
    assert!(history.detail(id)?.is_none());
    Ok(())
}

#[test]
fn detail_recovers_legacy_html_text_but_preserves_supplied_whitespace() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let fragment = format!("<p>{} &amp; end</p>", "正文".repeat(500));
    let html = format!("<!--StartFragment-->{fragment}<!--EndFragment-->");
    let id = history.repo.insert(crate::database::NewClipboardItem {
        content_type: ContentType::Html,
        html_content: Some(html),
        content_hash: "html:legacy".into(),
        semantic_hash: "html:legacy".into(),
        preview: Some("summary".into()),
        ..Default::default()
    })?;
    let detail = history.detail(id)?.unwrap();
    assert_eq!(detail.content, PreviewContent::Html(fragment));
    assert_eq!(
        detail.item.text_content,
        Some(format!("{} & end", "正文".repeat(500)))
    );
    assert!(history.item(id)?.text_content.is_none());

    let images = directory.path().join("images");
    let id = history.capture_rich(Some("<b>ignored</b>"), None, Some(" \t"), &images)?;
    let detail = history.detail(id)?.unwrap();
    assert_eq!(detail.item.text_content.as_deref(), Some(" \t"));
    Ok(())
}

#[test]
fn detail_uses_the_full_rtf_source_instead_of_its_summary() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let plain = format!("{}\r\nend", "plain ".repeat(500));
    let id = history.capture_rich(
        None,
        Some(br"{\rtf1 formatted}"),
        Some(&plain),
        &directory.path().join("images"),
    )?;
    let detail = history.detail(id)?.unwrap();
    assert_eq!(detail.content, PreviewContent::RichText(plain));
    Ok(())
}

#[test]
fn detail_keeps_missing_files_but_reports_unreadable_records() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let existing = directory.path().join("existing.txt");
    std::fs::write(&existing, b"body")?;
    let paths = [
        directory.path().join("missing.txt").display().to_string(),
        existing.display().to_string(),
    ];
    let id = history.capture_files(&paths, &directory.path().join("images"))?;
    let PreviewContent::Files(files) = history.detail(id)?.unwrap().content else {
        anyhow::bail!("expected file metadata");
    };
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].original_path, paths[0]);
    assert!(!files[0].exists);
    assert_eq!(files[1].original_path, paths[1]);
    assert_eq!(files[1].size, Some(4));

    let id = history.repo.insert(crate::database::NewClipboardItem {
        content_type: ContentType::Image,
        image_path: Some(paths[0].clone()),
        content_hash: "image:missing".into(),
        semantic_hash: "image:missing".into(),
        ..Default::default()
    })?;
    assert!(history.detail(id).is_err());
    Ok(())
}

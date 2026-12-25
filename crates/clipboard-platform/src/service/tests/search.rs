use super::*;
use clipboard_core::{
    PreviewContent,
    database::{ClipboardRepository, ContentType, NewClipboardItem, QueryOptions},
    search::search_highlight_ranges,
};

#[test]
fn locating_a_filtered_favorite_fetches_its_actual_group_page() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let db = Database::new(directory.path().join("clipboard.db"))?;
    let history = History::new(&db);
    let group_id = Some(history.create_group("Timeline")?.id);
    let page = clipboard_core::HISTORY_PAGE_ROWS as i64;
    db.write_connection().lock().execute(
        "WITH RECURSIVE rows(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM rows WHERE n < ?1)
         INSERT INTO clipboard_items
             (id, content_type, content_hash, semantic_hash, group_id, sort_order, is_pinned, is_favorite)
         SELECT n, 'text', n, n, ?2, n, n=1, n=4 FROM rows",
        rusqlite::params![page + 3, group_id],
    )?;
    history.capture("outside group")?;
    drop(history);
    drop(db);
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    service.send(Command::Query {
        search: String::new(),
        favorite_only: true,
        category: ContentCategory::All,
        group_id,
        source_app: None,
        limit: page,
        offset: 0,
        generation: 1,
    })?;
    let favorite = next_snapshot(&events, 1);
    assert_eq!(favorite[0].id, 4);
    service.send(Command::LocateInTimeline {
        id: favorite[0].id,
        group_id,
        generation: 2,
    })?;
    let Event::Snapshot {
        items,
        offset,
        total,
        generation: 2,
        ..
    } = next_event(&events)
    else {
        bail!("expected the destination timeline page");
    };
    assert_eq!((offset, total), (page, page + 3));
    assert_eq!(
        items.iter().map(|item| item.id).collect::<Vec<_>>(),
        [4, 3, 2]
    );

    service.send(Command::LocateInTimeline {
        id: 4,
        group_id: None,
        generation: 3,
    })?;
    let rows = next_snapshot(&events, 3);
    assert_eq!(rows[0].preview.as_deref(), Some("outside group"));
    Ok(())
}

#[test]
fn source_lookup_preserves_filtered_favorites_paging_and_mutation_scope() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    for (text, source, favorite) in [
        ("match one", "chrome：https://example.com", true),
        ("match two", "chrome", true),
        ("match three", "chrome", false),
        ("match four", "Editor", true),
        ("unrelated", "chrome", true),
    ] {
        let id = history.capture(text)?.unwrap();
        history.set_source_app(id, source, None)?;
        if favorite {
            history.toggle_favorite(id)?;
        }
    }
    drop(history);

    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    let page = |offset| Command::Query {
        search: "match".into(),
        favorite_only: true,
        category: ContentCategory::Text,
        group_id: None,
        source_app: Some("Chrome".into()),
        limit: clipboard_core::PAGE_SIZE,
        offset,
        generation: 1,
    };
    service.send(page(0))?;
    let Event::Snapshot {
        items,
        total: 2,
        all_page: Some((all, 3)),
        generation: 1,
        ..
    } = next_event(&events)
    else {
        bail!("收藏及返回全部的首页应使用相同来源和搜索词");
    };
    assert_eq!(items.len(), 2);
    let second = items[1].id;
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|item| {
        item.source_app_name
            .as_deref()
            .unwrap()
            .starts_with("chrome")
    }));
    let first = items[0].id;

    service.send(Command::HistorySources {
        search: "match".into(),
        favorite_only: false,
        category: ContentCategory::All,
        group_id: None,
        generation: 42,
    })?;
    let Event::HistorySources {
        generation: 42,
        result: Ok(sources),
    } = next_event(&events)
    else {
        bail!("来源列表必须独立于当前筛选和分页代次");
    };
    assert_eq!(sources.len(), 2);
    assert!(
        sources
            .iter()
            .any(|source| source.name == "chrome" && source.count == 3)
    );
    assert!(
        sources
            .iter()
            .any(|source| source.name == "Editor" && source.count == 1)
    );

    service.send(page(1))?;
    let Event::Snapshot {
        items,
        total: 2,
        offset: 1,
        all_page: None,
        generation: 1,
        ..
    } = next_event(&events)
    else {
        bail!("查询来源不应重置当前收藏分页");
    };
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, second);
    service.send(Command::ToggleFavorite(second))?;
    assert!(matches!(next_event(&events), Event::FavoriteChanged(false)));
    let Event::Snapshot {
        items,
        total: 1,
        offset: 0,
        all_page: Some((_, 3)),
        generation: 1,
        structural: true,
    } = next_event(&events)
    else {
        bail!("修改收藏后应按当前来源刷新两个首页");
    };
    assert_eq!(items[0].id, first);
    Ok(())
}

#[test]
fn search_snapshots_keep_context_without_retaining_bodies_or_changing_full_reads() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("clipboard.db");
    let db = Database::new(path.clone())?;
    let repo = ClipboardRepository::new(&db);
    let term = "AbC目标🙂";
    let search = "aBc目标🙂";
    let deep = format!("{}{term}{}", "前🙂".repeat(150), "后".repeat(120));
    // A short body can still need an excerpt when the saved preview is shorter.
    let short = format!("前缀 {term} 尾部");
    let saved = format!("保留 {term}");
    let expected_deep = format!("…{}{term}{}…", "前🙂".repeat(10), "后".repeat(80));
    let fixtures = [
        (
            deep.clone(),
            Some("前🙂前🙂".to_owned()),
            expected_deep.clone(),
        ),
        (short.clone(), Some("前缀".to_owned()), short.clone()),
        (format!("{term} 完整正文"), Some(saved.clone()), saved),
        (deep.clone(), None, expected_deep),
    ];
    let mut ids = Vec::new();
    for (index, (full, preview, _)) in fixtures.iter().enumerate() {
        ids.push(repo.insert(NewClipboardItem {
            content_type: ContentType::Text,
            text_content: Some(full.clone()),
            preview: preview.clone(),
            content_hash: format!("search-context-{index}"),
            semantic_hash: format!("search-context-{index}"),
            byte_size: full.len() as i64,
            char_count: Some(full.chars().count() as i64),
            ..Default::default()
        })?);
    }
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    service.send(Command::Query {
        search: search.into(),
        favorite_only: false,
        category: ContentCategory::All,
        group_id: None,
        source_app: None,
        limit: PAGE_SIZE,
        offset: 0,
        generation: 1,
    })?;
    let rows = next_snapshot(&events, 1);
    assert_eq!(rows.len(), fixtures.len());
    let full_rows = repo.list(QueryOptions {
        search: Some(search.into()),
        ..Default::default()
    })?;
    for (&id, (full, preview, expected)) in ids.iter().zip(&fixtures) {
        let row = rows.iter().find(|row| row.id == id).unwrap();
        assert!(row.text_content.is_none());
        assert_eq!(row.preview.as_deref(), Some(expected.as_str()));
        assert_eq!(row.byte_size, full.len() as i64);
        let matches = search_highlight_ranges(expected, search);
        assert_eq!(matches.len(), 1);
        assert_eq!(&expected[matches[0].clone()], term);
        let listed = full_rows.iter().find(|row| row.id == id).unwrap();
        assert_eq!(listed.text_content.as_deref(), Some(full.as_str()));
        let stored = repo.get_by_id(id)?.unwrap();
        assert_eq!(stored.text_content.as_deref(), Some(full.as_str()));
        assert_eq!(&stored.preview, preview);
    }
    // The copy path reads by ID too; this checks its full-content source without
    // sending any command that writes to the user's clipboard.
    assert_eq!(History::open(path)?.text(ids[0])?, deep);
    service.send(Command::Preview {
        id: ids[0],
        generation: 2,
    })?;
    assert!(matches!(
        next_event(&events),
        Event::Preview { id, generation: 2, result: Ok(PreviewContent::Text(text)) }
            if id == ids[0] && text == deep
    ));
    service.send(Command::HoverPreview {
        id: ids[1],
        generation: 3,
    })?;
    assert!(matches!(
        next_event(&events),
        Event::HoverPreview { id, generation: 3, result: Ok(PreviewContent::Text(text)) }
            if id == ids[1] && text == short
    ));
    service.send(Command::Query {
        search: String::new(),
        favorite_only: false,
        category: ContentCategory::All,
        group_id: None,
        source_app: None,
        limit: PAGE_SIZE,
        offset: 0,
        generation: 4,
    })?;
    let rows = next_snapshot(&events, 4);
    for (&id, (_, preview, _)) in ids.iter().zip(&fixtures) {
        let row = rows.iter().find(|row| row.id == id).unwrap();
        assert!(row.text_content.is_none());
        assert_eq!(&row.preview, preview);
    }
    Ok(())
}

use super::*;

#[test]
fn list_default_ordering() {
    let (_dir, db) = temp_db();
    let repo = ClipboardRepository::new(&db);
    repo.insert(make_text_item("older")).unwrap();
    repo.insert(make_text_item("newer")).unwrap();

    let items = repo.list(QueryOptions::default()).unwrap();
    assert_eq!(items.len(), 2);
    assert!(items[0].sort_order > items[1].sort_order);
}

#[test]
fn list_reports_invalid_row_instead_of_silently_skipping_it() {
    let (_dir, db) = temp_db();
    let repo = ClipboardRepository::new(&db);
    let valid_id = repo.insert(make_text_item("valid")).unwrap();
    let invalid_id = repo.insert(make_text_item("invalid")).unwrap();

    db.write_connection()
        .lock()
        .execute(
            "UPDATE clipboard_items SET byte_size = X'01' WHERE id = ?1",
            params![invalid_id],
        )
        .unwrap();

    assert!(repo.list(QueryOptions::default()).is_err());
    assert_eq!(repo.count(QueryOptions::default()).unwrap(), 2);
    assert_eq!(
        repo.get_by_id(valid_id)
            .unwrap()
            .unwrap()
            .text_content
            .as_deref(),
        Some("valid")
    );
}

#[test]
fn list_with_search() {
    let (_dir, db) = temp_db();
    let repo = ClipboardRepository::new(&db);
    repo.insert(make_text_item("hello world")).unwrap();
    repo.insert(make_text_item("goodbye world")).unwrap();
    repo.insert(make_text_item("hello rust")).unwrap();

    let items = repo
        .list(QueryOptions {
            search: Some("hello".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(items.len(), 2);
}

#[test]
fn search_reuses_escaped_pattern_with_filters_and_pagination() {
    let directory = tempfile::tempdir().unwrap();
    let db = Database::new(directory.path().join("clipboard.db")).unwrap();
    let repo = ClipboardRepository::new(&db);
    let group_id = GroupRepository::new(&db).create("search").unwrap().id;
    let mut text = make_text_item(r"中文%_\text");
    text.group_id = Some(group_id);
    repo.insert(text).unwrap();
    repo.insert(NewClipboardItem {
        content_type: ContentType::Files,
        file_paths: Some(vec![r"C:\中文%_\file".into()]),
        content_hash: "search-files".into(),
        semantic_hash: "search-files".into(),
        group_id: Some(group_id),
        ..Default::default()
    })
    .unwrap();
    repo.insert(make_text_item(r"中文%_\other group")).unwrap();
    let mut nonmatch = make_text_item("中文ab");
    nonmatch.group_id = Some(group_id);
    repo.insert(nonmatch).unwrap();

    for search in ["%", "_", "\\", "中文%_"] {
        let options = QueryOptions {
            search: Some(search.into()),
            content_type: Some("text,files".into()),
            group_id: Some(group_id),
            limit: Some(1),
            offset: Some(0),
            ..Default::default()
        };
        assert_eq!(repo.count(options.clone()).unwrap(), 2);
        let first = repo.list(options.clone()).unwrap();
        let second = repo
            .list(QueryOptions {
                offset: Some(1),
                ..options
            })
            .unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(second.len(), 1);
        assert_ne!(first[0].id, second[0].id);
    }
}

#[test]
fn list_with_content_type_filter() {
    let (_dir, db) = temp_db();
    let repo = ClipboardRepository::new(&db);
    repo.insert(make_text_item("text item")).unwrap();

    let img_item = NewClipboardItem {
        content_type: ContentType::Image,
        content_hash: "img_hash".to_string(),
        semantic_hash: "img_hash".to_string(),
        image_path: Some("/fake/path.png".to_string()),
        ..Default::default()
    };
    repo.insert(img_item).unwrap();

    let text_only = repo
        .list(QueryOptions {
            content_type: Some("text".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(text_only.len(), 1);
}

#[test]
fn list_with_limit_and_offset() {
    let (_dir, db) = temp_db();
    let repo = ClipboardRepository::new(&db);
    for i in 0..5 {
        repo.insert(make_text_item(&format!("item_{i}"))).unwrap();
    }

    let items = repo
        .list(QueryOptions {
            limit: Some(2),
            offset: Some(1),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(items.len(), 2);
}

#[test]
fn count_items() {
    let (_dir, db) = temp_db();
    let repo = ClipboardRepository::new(&db);
    for i in 0..3 {
        repo.insert(make_text_item(&format!("count_{i}"))).unwrap();
    }
    let count = repo.count(QueryOptions::default()).unwrap();
    assert_eq!(count, 3);
}

#[test]
fn count_with_filter() {
    let (_dir, db) = temp_db();
    let repo = ClipboardRepository::new(&db);
    repo.insert(make_text_item("fav count")).unwrap();
    let id2 = repo.insert(make_text_item("fav count 2")).unwrap();
    repo.toggle_favorite(id2).unwrap();

    let fav_count = repo
        .count(QueryOptions {
            favorite_only: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(fav_count, 1);
}

#[test]
fn daily_counts_groups_all_items_from_inclusive_start_date() {
    let (_dir, db) = temp_db();
    let repo = ClipboardRepository::new(&db);
    let group = GroupRepository::new(&db)
        .create("Daily counts group")
        .unwrap();

    let entries = [
        ("before boundary", "2026-09-19 23:59:59", false),
        ("at boundary", "2026-09-20 00:00:00", false),
        ("same day grouped", "2026-09-20 12:34:56", true),
        ("same day ungrouped", "2026-09-20 23:59:59", false),
        ("later grouped", "2026-09-22 00:00:00", true),
        ("later deleted", "2026-09-22 16:00:00", false),
        ("latest", "2026-09-23 23:59:59", false),
    ];
    let mut deleted_id = None;
    for (label, timestamp, grouped) in entries {
        let mut item = make_text_item(label);
        if grouped {
            item.group_id = Some(group.id);
        }
        let id = repo.insert(item).unwrap();
        db.write_connection()
            .lock()
            .execute(
                "UPDATE clipboard_items SET created_at = ?1 WHERE id = ?2",
                params![timestamp, id],
            )
            .unwrap();
        if label == "later deleted" {
            deleted_id = Some(id);
        }
    }
    repo.delete(deleted_id.unwrap()).unwrap();

    assert_eq!(
        repo.daily_counts("2026-09-20").unwrap(),
        vec![
            ("2026-09-20".to_string(), 3),
            ("2026-09-22".to_string(), 1),
            ("2026-09-23".to_string(), 1),
        ]
    );
    assert_eq!(
        repo.daily_counts("2026-09-22").unwrap(),
        vec![("2026-09-22".to_string(), 1), ("2026-09-23".to_string(), 1),]
    );
    assert!(repo.daily_counts("2026-09-24").unwrap().is_empty());
}

#[test]
fn get_by_position() {
    let directory = tempfile::tempdir().unwrap();
    let db = Database::new(directory.path().join("positions.db")).unwrap();
    let repo = ClipboardRepository::new(&db);
    let pinned = repo.insert(make_text_item("pinned")).unwrap();
    let favorite = repo.insert(make_text_item("favorite")).unwrap();
    let recent = repo.insert(make_text_item("recent")).unwrap();
    repo.toggle_pin(pinned, false).unwrap();
    repo.toggle_favorite(pinned).unwrap();
    repo.toggle_favorite(favorite).unwrap();
    let group = GroupRepository::new(&db).create("positions").unwrap();
    let grouped_old = repo
        .insert(NewClipboardItem {
            group_id: Some(group.id),
            ..make_text_item("grouped old")
        })
        .unwrap();
    let grouped_recent = repo
        .insert(NewClipboardItem {
            group_id: Some(group.id),
            ..make_text_item("grouped recent")
        })
        .unwrap();
    repo.toggle_favorite(grouped_recent).unwrap();
    repo.toggle_favorite(grouped_old).unwrap();
    repo.toggle_pin(grouped_recent, true).unwrap();
    repo.toggle_pin(grouped_old, false).unwrap();

    for (group_id, expected_recent, expected_favorites) in [
        (None, vec![pinned, recent, favorite], vec![favorite, pinned]),
        (
            Some(group.id),
            vec![grouped_old, grouped_recent],
            vec![grouped_recent, grouped_old],
        ),
    ] {
        for (favorite_only, expected) in [(false, expected_recent), (true, expected_favorites)] {
            let list = repo
                .list(QueryOptions {
                    favorite_only,
                    group_id,
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(
                list.iter().map(|item| item.id).collect::<Vec<_>>(),
                expected
            );
            for index in 0..=expected.len() {
                let expected_id = expected.get(index).copied();
                let id = if favorite_only {
                    repo.get_favorite_id_by_position(index, group_id)
                } else {
                    repo.get_id_by_position(index, group_id)
                }
                .unwrap();
                assert_eq!(id, expected_id);
            }
        }
    }

    // Slot resolution must not decode body fields that the copy stage will read later.
    db.write_connection()
        .lock()
        .execute(
            "UPDATE clipboard_items SET html_content = x'ff' WHERE id = ?1",
            params![pinned],
        )
        .unwrap();
    assert_eq!(repo.get_id_by_position(0, None).unwrap(), Some(pinned));
    assert_eq!(
        repo.get_favorite_id_by_position(1, None).unwrap(),
        Some(pinned)
    );
    assert!(repo.get_by_id(pinned).is_err());
}

#[test]
fn default_list_index_satisfies_order_without_a_temporary_sort() {
    let (_dir, db) = temp_db();
    let conn = db.read_connection();
    let conn = conn.lock();
    let mut statement = conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT id FROM clipboard_items \
             INDEXED BY idx_clipboard_default_list \
             WHERE group_id IS NULL \
             ORDER BY is_pinned DESC, sort_order DESC, created_at DESC LIMIT 100",
        )
        .unwrap();
    let mut plan = statement.query([]).unwrap();
    while let Some(row) = plan.next().unwrap() {
        let step: String = row.get(3).unwrap();
        assert!(!step.contains("TEMP B-TREE"), "{step}");
    }
}

#[test]
fn trigram_search_matches_folded_text_note_and_short_terms() {
    let (_dir, db) = temp_db();
    let repo = ClipboardRepository::new(&db);
    let id = repo
        .insert(make_text_item("Alpha 审计标记 audit-common tail"))
        .unwrap();
    repo.insert(make_text_item("unrelated")).unwrap();
    db.write_connection()
        .lock()
        .execute(
            "UPDATE clipboard_items SET note = 'unique-note-token' WHERE id = ?1",
            params![id],
        )
        .unwrap();
    let hits = |search: &str| {
        repo.list(QueryOptions {
            search: Some(search.to_owned()),
            omit_text: true,
            ..Default::default()
        })
        .unwrap()
    };
    assert_eq!(hits("audit-common")[0].id, id);
    assert_eq!(hits("AUDIT-COMMON")[0].id, id);
    assert_eq!(hits("审计标记")[0].id, id);
    assert_eq!(hits("unique-note-token")[0].id, id);
    assert!(hits("not-present-in-this-dataset").is_empty());
    assert_eq!(hits("Al")[0].id, id);
    assert!(hits("audit-common")[0].text_content.is_none());
    repo.delete(id).unwrap();
    assert!(hits("audit-common").is_empty());
}

#[test]
fn pinyin_search_ranks_before_paging_and_respects_each_pin_scope() -> rusqlite::Result<()> {
    let (_dir, db) = temp_db();
    let repo = ClipboardRepository::new(&db);
    let literal = repo.insert(make_text_item("JTB 剪贴板"))?;
    let chinese = repo.insert(make_text_item("新剪贴板"))?;
    let pinned = repo.insert(make_text_item("置顶剪贴板"))?;
    for id in [literal, chinese, pinned] {
        repo.set_favorite(id, true)?;
    }
    repo.toggle_pin(pinned, false)?;
    repo.toggle_pin(chinese, true)?;
    repo.insert(make_text_item("剪贴 / 贴板"))?;
    let options = QueryOptions {
        search: Some("jtb".into()),
        limit: Some(1),
        ..Default::default()
    };
    for (favorite_only, expected) in [
        (false, [pinned, literal, chinese]),
        (true, [chinese, literal, pinned]),
    ] {
        let mut query = QueryOptions {
            favorite_only,
            ..options.clone()
        };
        assert_eq!(repo.count(query.clone())?, 3);
        for (offset, id) in expected.into_iter().enumerate() {
            query.offset = Some(offset as i64);
            let page = repo.list(query.clone())?;
            assert_eq!(page.iter().map(|row| row.id).collect::<Vec<_>>(), [id]);
        }
    }
    Ok(())
}

#[test]
fn pinyin_backfills_older_writes_and_tracks_edits_and_deletes() -> rusqlite::Result<()> {
    let (_dir, db) = temp_db();
    let path = db.path().to_owned();
    let repo = ClipboardRepository::new(&db);
    let id = repo.insert(make_text_item("旧正文"))?;
    let count = |repo: &ClipboardRepository, search: &str| {
        repo.count(QueryOptions {
            search: Some(search.to_owned()),
            ..Default::default()
        })
    };
    assert_eq!(count(&repo, "jzw")?, 1);
    drop(repo);
    drop(db);
    // An older writer has no registered pinyin functions.
    Connection::open(&path)?.execute(
        "UPDATE clipboard_items SET text_content='重庆银行' WHERE id=?1",
        [id],
    )?;
    let db = Database::new(path)?;
    let repo = ClipboardRepository::new(&db);
    assert_eq!(count(&repo, "jzw")?, 0);
    for search in ["chongqing", "cqyh", "yinHang", "cqingyh"] {
        assert_eq!(count(&repo, search)?, 1, "{search}");
    }
    repo.set_note(id, Some("微信"))?;
    assert_eq!(count(&repo, "wx")?, 1);
    repo.set_note(id, None)?;
    assert_eq!(count(&repo, "wx")?, 0);
    db.vacuum()?;
    assert_eq!(count(&repo, "cqyh")?, 1);
    repo.delete(id)?;
    assert_eq!(count(&repo, "cqyh")?, 0);
    Ok(())
}

#[test]
fn pinyin_matches_deep_text_notes_and_unlisted_filenames_with_filters() -> anyhow::Result<()> {
    let (_dir, db) = temp_db();
    let repo = ClipboardRepository::new(&db);
    let group = Some(GroupRepository::new(&db).create("Search")?.id);
    let text = format!("{}\n软件工具", "正文".repeat(160));
    let mut item = make_text_item(&text);
    item.group_id = group;
    item.source_app_name = Some("Editor".into());
    let body = repo.insert(item)?;
    let files = repo.insert(NewClipboardItem {
        content_type: ContentType::Files,
        file_paths: Some(vec![
            "a".into(),
            "b".into(),
            "c".into(),
            "文档/软件工具.txt".into(),
        ]),
        content_hash: "paths".into(),
        semantic_hash: "paths".into(),
        source_app_name: Some("Editor".into()),
        group_id: group,
        ..Default::default()
    })?;
    repo.set_note(files, Some("微信截图"))?;
    repo.insert(make_text_item("软件工具"))?;
    let mut options = QueryOptions {
        search: Some("rjgj".into()),
        source_app: Some("editor".into()),
        group_id: group,
        omit_text: true,
        ..Default::default()
    };
    for search in ["rjgj", "ruanjiangongju", "RJgongju"] {
        options.search = Some(search.into());
        assert_eq!(repo.count(options.clone())?, 2);
        assert_eq!(repo.sources(options.clone())?[0].count, 2);
        let rows = repo.list(options.clone())?;
        assert_eq!(rows[0].id, files);
        assert_eq!(rows[0].preview.as_deref(), Some("文档/软件工具.txt"));
        assert_eq!(rows[1].id, body);
        assert_eq!(rows[1].preview.as_deref(), Some("…软件工具"));
        assert!(rows[1].text_content.is_none());
    }
    options.search = Some("wx".into());
    assert_eq!(repo.list(options.clone())?[0].id, files);
    options.content_type = Some("text".into());
    assert_eq!(repo.count(options)?, 0);
    assert_eq!(repo.get_by_id(body)?.unwrap().text_content, Some(text));
    Ok(())
}

#[test]
fn omitted_search_excerpt_does_not_return_the_body() {
    let (_dir, db) = temp_db();
    let repo = ClipboardRepository::new(&db);
    let mut item = make_text_item("preview only");
    item.text_content = Some(format!("{}HIDDEN-TERM{}", "前".repeat(300), "尾"));
    item.preview = Some("前前前".into());
    item.byte_size = item.text_content.as_ref().unwrap().len() as i64;
    repo.insert(item).unwrap();
    let listed = repo
        .list(QueryOptions {
            search: Some("HIDDEN-TERM".into()),
            omit_text: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].text_content.is_none());
    assert!(
        listed[0]
            .preview
            .as_deref()
            .unwrap()
            .contains("HIDDEN-TERM")
    );
}

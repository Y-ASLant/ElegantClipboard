use super::*;

#[test]
fn favorite_pin_refresh_preserves_the_order_and_badges_of_the_all_return_page() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let older = history.capture("older")?.unwrap();
    let newer = history.capture("newer")?.unwrap();
    history.set_favorite(older, true)?;
    history.set_favorite(newer, true)?;
    drop(history);

    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    service.send(Command::TogglePin {
        id: newer,
        favorite_only: false,
    })?;
    assert!(matches!(
        next_event(&events),
        Event::PinChanged {
            pinned: true,
            favorite_only: false
        }
    ));
    assert!(next_snapshot(&events, 0)[0].pinned_in(false));
    service.send(Command::Query {
        search: String::new(),
        favorite_only: true,
        category: ContentCategory::All,
        group_id: None,
        source_app: None,
        limit: PAGE_SIZE,
        offset: 0,
        generation: 1,
    })?;
    assert!(
        next_snapshot(&events, 1)
            .iter()
            .all(|row| !row.pinned_in(true))
    );
    for pinning in [true, false] {
        service.send(Command::TogglePin {
            id: older,
            favorite_only: true,
        })?;
        assert!(matches!(
            next_event(&events),
            Event::PinChanged {
                pinned,
                favorite_only: true
            } if pinned == pinning
        ));
        let Event::Snapshot {
            items,
            all_page: Some((all, _)),
            generation: 1,
            ..
        } = next_event(&events)
        else {
            bail!("missing All return page after pin change");
        };
        let badges = |rows: &[ClipboardItem], favorites| {
            rows.iter()
                .map(|row| (row.id, row.pinned_in(favorites)))
                .collect::<Vec<_>>()
        };
        assert_eq!(badges(&all, false), [(newer, true), (older, false)]);
        let expected = if pinning {
            [(older, true), (newer, false)]
        } else {
            [(newer, false), (older, false)]
        };
        assert_eq!(badges(&items, true), expected);
    }
    Ok(())
}

#[test]
fn favorite_pin_and_drag_report_the_changed_scope_across_tab_switches() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let older = history.capture("older")?.unwrap();
    let newer = history.capture("newer")?.unwrap();
    history.set_favorite(older, true)?;
    history.set_favorite(newer, true)?;
    history.toggle_pin(newer, false)?;
    drop(history);

    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    // A Favorites action can reach the worker after the view has switched to All.
    service.send(Command::TogglePin {
        id: newer,
        favorite_only: true,
    })?;
    assert!(matches!(
        next_event(&events),
        Event::PinChanged {
            pinned: true,
            favorite_only: true
        }
    ));
    let rows = next_snapshot(&events, 0);
    assert!(rows[0].pinned_in(false) && rows[0].pinned_in(true));

    service.send(Command::Query {
        search: String::new(),
        favorite_only: true,
        category: ContentCategory::All,
        group_id: None,
        source_app: None,
        limit: PAGE_SIZE,
        offset: 0,
        generation: 1,
    })?;
    assert_eq!(next_snapshot(&events, 1)[0].id, newer);
    service.send(Command::Reorder {
        from: newer,
        to: older,
        after: true,
        favorite_only: true,
        group_id: None,
        generation: 1,
    })?;
    assert!(matches!(
        next_event(&events),
        Event::PinChanged {
            pinned: false,
            favorite_only: true
        }
    ));
    let rows = next_snapshot(&events, 1);
    assert_eq!(rows[1].id, newer);
    assert!(rows[1].pinned_in(false) && !rows[1].pinned_in(true));
    assert!(matches!(
        next_event(&events),
        Event::Reordered { result: Ok(()), .. }
    ));
    Ok(())
}

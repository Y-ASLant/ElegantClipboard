use super::super::{CapturedClipboard, FailureKind};
use super::*;
use clipboard_core::{
    MAX_TEXT_BYTES,
    preferences::{MonitorTypesPreference, NotificationPreference, Preferences, ThemePreference},
};

#[test]
fn command_failures_wait_for_room_in_a_full_event_queue() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    for _ in 0..64 {
        assert!(
            service
                .events
                .try_send(Event::Status(String::new()))
                .is_ok()
        );
    }
    service.send(Command::Copy {
        id: 424242,
        mode: CopyMode::Original,
        purpose: CopyPurpose::Paste { request_id: 1 },
    })?;
    service.send(Command::Copy {
        id: 424243,
        mode: CopyMode::Paths,
        purpose: CopyPurpose::Paste { request_id: 2 },
    })?;
    service.send(Command::Capture("x".repeat(MAX_TEXT_BYTES + 1)))?;
    service.send(Command::SetTheme(ThemePreference::Dark))?;

    for _ in 0..64 {
        assert!(matches!(events.try_recv()?, Event::Status(_)));
    }
    let mut failures = Vec::new();
    let mut capture_error = false;
    wait_for(
        &events,
        Duration::from_secs(5),
        "worker did not report all command results",
        |event| {
            match event {
                Event::CommandFailed { kind, .. } => failures.push(kind),
                Event::BackgroundError(_) => capture_error = true,
                Event::ThemeSaved(Ok(ThemePreference::Dark)) => return Some(()),
                _ => {}
            }
            None
        },
    );
    assert_eq!(failures, [FailureKind::Paste(1), FailureKind::Paste(2)]);
    assert!(capture_error, "explicit capture failure was dropped");
    Ok(())
}

fn fill_event_queue(service: &Service) {
    for _ in 0..64 {
        assert!(service.events.try_send(Event::ShowWindow).is_ok());
    }
}

fn enqueue_observed_text(service: &Service, text: String) -> Result<()> {
    service.send(Command::ObservedCapture {
        content: CapturedClipboard::Text(text),
        source: None,
        extra: Vec::new(),
        formats: Vec::new(),
        deferred: false,
        silent: false,
        sequence: 0,
    })
}

#[test]
fn clipboard_captured_notifies_external_copies_and_touches_only_when_saved_settings_allow()
-> Result<()> {
    let directory = tempfile::tempdir()?;
    let enabled = NotificationPreference {
        enabled: true,
        copy: true,
        ..Default::default()
    };
    {
        let database = Database::new(directory.path().join("clipboard.db"))?;
        Preferences::new(&database).set_notifications(enabled)?;
    }
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    service.send(Command::Capture("manual".into()))?;
    wait_for(
        &events,
        Duration::from_secs(5),
        "manual capture did not reach history",
        |event| match event {
            Event::ClipboardCaptured => panic!("startup or manual input reported a copy"),
            Event::Snapshot { total: 1, .. } => Some(()),
            _ => None,
        },
    );

    // A rejected change must not mute the saved preference.
    service.send(Command::SetNotifications(NotificationPreference {
        copy: false,
        duration_secs: 0,
        ..enabled
    }))?;
    assert!(matches!(
        next_event(&events),
        Event::NotificationsSaved(Err(_))
    ));
    let mut previous_id = None;
    for _ in 0..2 {
        enqueue_observed_text(&service, "external".into())?;
        assert!(matches!(next_event(&events), Event::ClipboardCaptured));
        let Event::Snapshot {
            items, total: 2, ..
        } = next_event(&events)
        else {
            bail!("expected refreshed history after an external copy");
        };
        assert_eq!(items[0].preview.as_deref(), Some("external"));
        if let Some(id) = previous_id.replace(items[0].id) {
            assert_eq!(id, items[0].id);
        }
    }
    for (master, copy) in [(false, true), (true, false), (true, true)] {
        service.send(Command::SetNotifications(NotificationPreference {
            enabled: master,
            copy,
            ..enabled
        }))?;
        assert!(matches!(
            next_event(&events),
            Event::NotificationsSaved(Ok(_))
        ));
        enqueue_observed_text(&service, "external".into())?;
        if master && copy {
            assert!(matches!(next_event(&events), Event::ClipboardCaptured));
        }
        assert!(matches!(
            next_event(&events),
            Event::Snapshot { total: 2, .. }
        ));
    }
    Ok(())
}

#[test]
fn clipboard_captured_skips_filtered_empty_failed_and_partial_captures() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    service.send(Command::SetNotifications(NotificationPreference {
        enabled: true,
        copy: true,
        ..Default::default()
    }))?;
    assert!(matches!(
        next_event(&events),
        Event::NotificationsSaved(Ok(_))
    ));
    service.send(Command::SetMonitorTypes(MonitorTypesPreference {
        url: false,
        ..Default::default()
    }))?;
    assert!(matches!(
        next_event(&events),
        Event::MonitorTypesSaved(Ok(_))
    ));
    enqueue_observed_text(&service, "https://example.com".into())?;
    enqueue_observed_text(&service, "  ".into())?;
    enqueue_observed_text(&service, "x".repeat(MAX_TEXT_BYTES + 1))?;
    wait_for(
        &events,
        Duration::from_secs(5),
        "oversized capture did not report a failure",
        |event| match event {
            Event::ClipboardCaptured => panic!("rejected capture reported a copy"),
            Event::BackgroundError(_) => Some(()),
            _ => None,
        },
    );

    for silent in [true, false] {
        service.send(Command::ObservedCapture {
            content: CapturedClipboard::Text("partial".into()),
            source: None,
            extra: if silent {
                Vec::new()
            } else {
                vec![clipboard_core::NativeFormatCapture {
                    name: "application/x-empty".into(),
                    data: Vec::new(),
                }]
            },
            formats: Vec::new(),
            deferred: false,
            silent,
            sequence: 0,
        })?;
        if !silent {
            assert!(matches!(next_event(&events), Event::Status(_)));
        }
        assert!(matches!(
            next_event(&events),
            Event::Snapshot { total: 1, .. }
        ));
    }
    Ok(())
}

#[test]
fn image_capture_keeps_the_primary_and_recovers_after_blob_storage_fails() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    service.send(Command::SetNotifications(NotificationPreference {
        enabled: true,
        copy: true,
        ..Default::default()
    }))?;
    assert!(matches!(
        next_event(&events),
        Event::NotificationsSaved(Ok(_))
    ));

    let png = include_bytes!("../../../tests/fixtures/test.png");
    let payload = vec![7; 100_000];
    let capture = || Command::ObservedCapture {
        content: CapturedClipboard::Image {
            png: png.to_vec(),
            width: 128,
            height: 128,
        },
        source: None,
        extra: ["image/jpeg", "JFIF"]
            .into_iter()
            .map(|name| clipboard_core::NativeFormatCapture {
                name: name.into(),
                data: payload.clone(),
            })
            .collect(),
        formats: vec!["CF_DIB".into(), "image/jpeg".into(), "JFIF".into()],
        deferred: false,
        silent: false,
        sequence: 0,
    };
    let blobs = directory.path().join("blobs");
    std::fs::write(&blobs, b"blocked")?;
    service.send(capture())?;
    assert!(matches!(next_event(&events), Event::Status(_)));
    let Event::Snapshot {
        items, total: 1, ..
    } = next_event(&events)
    else {
        bail!("partial image capture did not refresh history");
    };
    let id = items[0].id;
    assert_eq!(std::fs::read(items[0].image_path.as_ref().unwrap())?, png);
    std::fs::remove_file(blobs)?;
    service.send(capture())?;
    assert!(matches!(next_event(&events), Event::ClipboardCaptured));
    let items = next_snapshot(&events, 0);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, id);
    let history = History::open(directory.path().join("clipboard.db"))?;
    assert_eq!(
        history.native_formats_for_copy(id)?,
        vec![
            ("JFIF".into(), payload.clone()),
            ("image/jpeg".into(), payload)
        ]
    );
    Ok(())
}

#[test]
fn captures_persist_while_ui_events_are_full_and_refresh_after_drain() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    service.send(Command::SetNotifications(NotificationPreference {
        enabled: true,
        copy: true,
        ..Default::default()
    }))?;
    assert!(matches!(
        next_event(&events),
        Event::NotificationsSaved(Ok(_))
    ));
    fill_event_queue(&service);
    for i in 0..128 {
        enqueue_observed_text(&service, format!("buffered-{i}"))?;
    }
    let history = History::open(directory.path().join("clipboard.db"))?;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while history.count("", false)? != 128 {
        assert!(
            std::time::Instant::now() < deadline,
            "UI congestion stopped persistence"
        );
        thread::sleep(Duration::from_millis(10));
    }
    for _ in 0..64 {
        assert!(matches!(events.try_recv()?, Event::ShowWindow));
    }
    wait_for(
        &events,
        Duration::from_secs(5),
        "deferred snapshot was not delivered",
        |event| matches!(event, Event::Snapshot { total: 128, .. }).then_some(()),
    );
    Ok(())
}

#[test]
fn accepted_captures_drain_on_shutdown_even_with_a_blocked_reply() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    fill_event_queue(&service);
    service.send(Command::SetTheme(ThemePreference::Dark))?;
    for i in 0..128 {
        enqueue_observed_text(&service, format!("shutdown-{i}"))?;
    }
    drop(service);
    let history = History::open(directory.path().join("clipboard.db"))?;
    assert_eq!(history.count("", false)?, 128);
    Ok(())
}

#[test]
fn shutdown_drain_preserves_filter_changes_before_accepted_captures() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    fill_event_queue(&service);
    service.send(Command::SetTheme(ThemePreference::Dark))?;
    enqueue_observed_text(&service, "before-filter".into())?;
    service.send(Command::SetMonitorTypes(MonitorTypesPreference {
        text: false,
        ..Default::default()
    }))?;
    enqueue_observed_text(&service, "excluded-after-filter".into())?;
    drop(service);
    let history = History::open(directory.path().join("clipboard.db"))?;
    assert_eq!(history.count("", false)?, 1);
    assert_eq!(history.count("before-filter", false)?, 1);
    Ok(())
}

#[test]
fn buffered_captures_keep_filter_command_order_after_a_blocked_reply() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    fill_event_queue(&service);
    service.send(Command::SetTheme(ThemePreference::Dark))?;
    for i in 0..128 {
        enqueue_observed_text(&service, format!("before-filter-{i}"))?;
    }
    service.send(Command::SetMonitorTypes(MonitorTypesPreference {
        text: false,
        ..Default::default()
    }))?;
    enqueue_observed_text(&service, "after-filter".into())?;
    service.send(Command::Query {
        search: String::new(),
        favorite_only: false,
        category: ContentCategory::All,
        group_id: None,
        source_app: None,
        limit: 1000,
        offset: 0,
        generation: 1,
    })?;
    for _ in 0..64 {
        assert!(matches!(events.try_recv()?, Event::ShowWindow));
    }
    let rows = next_snapshot(&events, 1);
    assert_eq!(rows.len(), 128);
    assert!(
        rows.iter()
            .all(|item| item.preview.as_ref().unwrap().starts_with("before-filter-"))
    );
    Ok(())
}

#[test]
fn observed_capture_failure_is_reported_after_full_ui_queue_drains() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    next_snapshot(&events, 0);
    fill_event_queue(&service);
    enqueue_observed_text(&service, "x".repeat(MAX_TEXT_BYTES + 1))?;
    enqueue_observed_text(&service, "saved-after-failure".into())?;
    let history = History::open(directory.path().join("clipboard.db"))?;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while history.count("", false)? != 1 {
        assert!(
            std::time::Instant::now() < deadline,
            "capture worker stopped after failure"
        );
        thread::sleep(Duration::from_millis(10));
    }
    for _ in 0..64 {
        assert!(matches!(events.try_recv()?, Event::ShowWindow));
    }
    wait_for(
        &events,
        Duration::from_secs(5),
        "capture error was dropped",
        |event| {
            matches!(event, Event::BackgroundError(message) if message.contains("1 MiB"))
                .then_some(())
        },
    );
    Ok(())
}

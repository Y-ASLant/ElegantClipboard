use super::update_events::UpdateCheck;
use super::*;

impl ClipboardView {
    pub(super) fn new(
        service: Service,
        events: async_channel::Receiver<Event>,
        startup: StartupMode,
        tray_enabled: Rc<Cell<bool>>,
        exiting: Rc<Cell<bool>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(target_os = "linux")]
        Self::watch_native_listeners(cx);
        cx.set_global(todo_asset_images::TodoAssetRoot(
            service.data_dir.as_path().into(),
        ));
        let language = service.initial_preferences.language;
        let window_position = service.initial_preferences.window_position;
        let hover_preference = service.initial_preferences.hover_preview;
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                language,
                "搜索剪贴板历史",
                "Search history",
            ))
        });
        let subscription = cx.subscribe_in(&search, window, |this, _, event, window, cx| {
            this.handle_search_input(event, window, cx);
        });
        let main_window = window.window_handle();
        let event_task = cx.spawn_in(window, async move |view, cx| {
            while let Ok(event) = events.recv().await {
                if update_clipboard_window(&view, main_window, cx, |this, window, cx| {
                    this.apply_event(event, window, cx)
                })
                .is_err()
                {
                    break;
                }
            }
        });
        let (tray_sender, tray_receiver) = async_channel::bounded(8);
        let tray = tray::create(
            tray_sender.clone(),
            language,
            service.initial_preferences.paused,
            startup.monitoring,
        );
        tray_enabled.set(tray.is_ok());
        let tray_events = Self::spawn_tray_events(tray_receiver, main_window, window, cx);
        let tray_error = tray.as_ref().err().map(ToString::to_string);
        // The hotkey thread uses try_send; a full channel must not discard the
        // second press while the first press is still waking the window.
        let (hotkey_sender, hotkey_receiver) = async_channel::unbounded();
        let hotkey_choice = service.initial_preferences.hotkey.clone();
        #[cfg(windows)]
        let win_v_replacement = clipboard_platform::win_v::is_replaced()
            .inspect_err(|error| tracing::warn!(%error, "Could not read Win+V replacement"))
            .unwrap_or(false);
        let active_hotkey = &hotkey_choice;
        #[cfg(windows)]
        let active_hotkey = if win_v_replacement {
            clipboard_platform::win_v::shortcut()
        } else {
            active_hotkey
        };
        let hotkey = if *active_hotkey == HotkeyPreference::Disabled {
            Ok(None)
        } else {
            Hotkey::start(active_hotkey, hotkey_sender.clone()).map(Some)
        };
        let hotkey_events = cx.spawn_in(window, async move |view, cx| {
            while let Ok(target) = hotkey_receiver.recv().await {
                if update_clipboard_window(&view, main_window, cx, |this, window, cx| {
                    if this.onboarding_visible() && !this.shortcut_change_pending() {
                        this.onboarding_hotkey_used = true;
                    }
                    if this.window_show_task.is_some()
                        || (native_window::is_window_shown(window)
                            && !native_window::is_window_minimized(window))
                    {
                        this.hide_visible_window(window, cx);
                        return;
                    }
                    this.paste_state
                        .set_target(paste::is_external_target(window, target).then_some(target));
                    this.show_window(window, cx);
                    cx.notify();
                })
                .is_err()
                {
                    break;
                }
            }
        });
        let hotkey_error = hotkey.as_ref().err().map(ToString::to_string);
        let quick_paste_enabled = service.initial_preferences.quick_paste_enabled;
        let paste_shortcuts = service.initial_preferences.paste_shortcuts.clone();
        let initial_dedup_strategy = service.initial_preferences.dedup_strategy;
        let initial_restore_clipboard = service.initial_preferences.restore_clipboard;
        let initial_sequence_hotkey = service.initial_preferences.sequence_hotkey.clone();
        let initial_batch_hotkey = service.initial_preferences.batch_hotkey.clone();
        let paste_delivery_mode = service.initial_preferences.paste_delivery_mode;
        let channels = Self::register_paste_hotkeys(
            startup.monitoring,
            quick_paste_enabled,
            paste_delivery_mode == PasteDeliveryMode::Rapid,
            &paste_shortcuts,
            &initial_sequence_hotkey,
            &hotkey_choice,
        );
        let paste_hotkey_sender = channels.paste_sender;
        let sequence_hotkey_sender = channels.sequence_sender;
        let paste_hotkeys = channels.result;
        let (paste_hotkey_events, _sequence_hotkey_events_task) = (
            cx.spawn_in(window, async move |view, cx| {
                while let Ok(event) = channels.paste_receiver.recv().await {
                    if update_clipboard_window(&view, main_window, cx, |this, window, cx| {
                        this.handle_quick_hotkey(event, window, cx);
                    })
                    .is_err()
                    {
                        break;
                    }
                }
            }),
            cx.spawn_in(window, async move |view, cx| {
                while let Ok(event) = channels.sequence_receiver.recv().await {
                    if update_clipboard_window(&view, main_window, cx, |this, window, cx| {
                        this.handle_sequence_advance(event.target, window, cx);
                    })
                    .is_err()
                    {
                        break;
                    }
                }
            }),
        );
        let paste_hotkey_error = paste_hotkeys.as_ref().err().map(ToString::to_string);
        let paste_hotkey_warnings = paste_hotkeys
            .as_ref()
            .ok()
            .and_then(|result| result.as_ref().map(|(_, warnings)| warnings.clone()))
            .unwrap_or_default();
        let (outside_click_sender, outside_click_receiver) = async_channel::bounded(16);
        let outside_click_monitor = if tray.is_ok() {
            native_window::window_id(window)
                .ok_or_else(|| anyhow::anyhow!("无法取得历史窗口句柄"))
                .and_then(|handle| OutsideClickMonitor::start(outside_click_sender, handle))
                .map(Some)
        } else {
            Ok(None)
        };
        let outside_click_events = Self::outside_click_events(outside_click_receiver, window, cx);
        #[cfg(not(target_os = "macos"))]
        let (key_interceptor, key_intercept_events) = {
            #[cfg(windows)]
            let (sender, receiver) = async_channel::unbounded();
            #[cfg(target_os = "linux")]
            let (sender, receiver) = async_channel::bounded(32);
            let interceptor = if tray.is_ok() {
                native_window::window_id(window).and_then(|handle| {
                    #[cfg(target_os = "linux")]
                    let started = KeyInterceptor::start(
                        sender,
                        handle,
                        service.initial_preferences.panel_keyboard_capture,
                    );
                    #[cfg(windows)]
                    let started = KeyInterceptor::start(sender, handle);
                    started
                        .inspect_err(|error| tracing::warn!(%error, "Key forwarding unavailable"))
                        .ok()
                })
            } else {
                None
            };
            (
                interceptor,
                Self::key_intercept_events(receiver, window, cx),
            )
        };
        let outside_click_error = outside_click_monitor
            .as_ref()
            .err()
            .map(ToString::to_string);
        let autostart = clipboard_platform::autostart::enabled(&service.data_dir);
        let startup_errors: Vec<_> = [
            tray_error.map(|error| {
                format!(
                    "{}: {error}",
                    tr(
                        language,
                        "托盘不可用，关闭窗口将退出",
                        "The tray is unavailable; closing the window will exit"
                    )
                )
            }),
            hotkey_error,
            paste_hotkey_error,
            paste_registration_summary(language, &paste_hotkey_warnings),
            outside_click_error,
            Self::autostart_startup_error(language, &autostart),
            service.initial_data_warning.clone(),
        ]
        .into_iter()
        .flatten()
        .collect();
        let theme = service.initial_preferences.theme;
        let theme_color = service.initial_preferences.theme_color;
        crate::design_system::set_theme_color(theme_color, cx);
        let corner_radius = service.initial_preferences.corner_radius;
        crate::design_system::set_corner_radius(corner_radius, cx);
        let card_corner = service.initial_preferences.card_corner;
        crate::card_radius::set_card_corner(card_corner, cx);
        let fonts = service.initial_preferences.fonts.clone();
        crate::design_system::set_fonts(fonts.clone(), cx);
        let window_effect = service.initial_preferences.window_effect;
        let paused = service.initial_preferences.paused;
        let (initial_window_size, persist_window_size) = (
            service.initial_preferences.window_size,
            service.initial_preferences.persist_window_size,
        );
        let auto_reset_state = service.initial_preferences.auto_reset_state;
        let search_auto_focus = service.initial_preferences.search_auto_focus;
        let search_auto_clear = service.initial_preferences.search_auto_clear;
        let panel_keyboard_capture = service.initial_preferences.panel_keyboard_capture;
        let (paste_close_window, paste_key, paste_move_to_top, paste_delivery_mode) = (
            service.initial_preferences.paste_close_window,
            service.initial_preferences.paste_key,
            service.initial_preferences.paste_move_to_top,
            service.initial_preferences.paste_delivery_mode,
        );
        let display = service.initial_preferences.display;
        let todo_preference = service.initial_preferences.todo;
        let audio = service.initial_preferences.audio;
        let (retention, retention_saved) = (
            service.initial_preferences.retention,
            service.initial_preferences.retention_saved,
        );
        let diagnostics_enabled = service.initial_preferences.diagnostics_enabled;
        if let Some(diagnostics) = &startup.diagnostics {
            diagnostics.set_enabled(diagnostics_enabled);
        }
        let run_as_admin = service.initial_preferences.run_as_admin;
        #[cfg(windows)]
        let is_admin = clipboard_platform::elevation::is_elevated().unwrap_or(false);
        let monitor_types = service.initial_preferences.monitor_types;
        let capture_formats = service.initial_preferences.capture_formats.clone();
        let app_filter = service.initial_preferences.app_filter.clone();
        let onboarding_completed = service.initial_preferences.onboarding_completed;
        let legacy_migration_status = service
            .initial_legacy_migration
            .filter(|status| status.pending);
        let show_legacy_migration = legacy_migration_status.is_some();
        if show_legacy_migration || !startup.hidden || tray.is_err() {
            cx.defer_in(window, |this, window, cx| this.show_window(window, cx));
        }
        cx.defer_in(window, |this, _, cx| {
            let _ = this.send(Command::ListTodoDeskNotes, cx);
        });
        #[cfg(windows)]
        if let Some(hwnd) = native_window::window_id(window)
            && let Err(error) = crate::native::preview::hide_from_taskbar(hwnd)
        {
            tracing::warn!(%error, "Could not hide main window from taskbar");
        }
        #[cfg(windows)]
        if let Some(hwnd) = native_window::window_id(window)
            && let Err(error) = native_window::suppress_click_activation(hwnd)
        {
            tracing::warn!(%error, "Could not keep clicks from activating the main window");
        }
        acrylic::init_window_effect(window_effect, window, cx);
        acrylic::suppress_system_caption(window);
        apply_theme(theme, window, cx);
        let appearance = cx.observe_window_appearance(window, |this, window, cx| {
            if this.theme == ThemePreference::System {
                apply_theme(this.theme, window, cx);
            }
        });
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.handle_window_deactivated(cx);
            } else if this.onboarding_visible() {
                cx.notify();
            }
        });
        let bounds = cx.observe_window_bounds(window, |this, window, cx| {
            this.window_bounds_changed(window, cx);
        });
        let feedback = cx.observe_self(move |this, cx| {
            if this.feedback_pending {
                Self::schedule_feedback(cx);
            }
        });
        Self::schedule_feedback(cx);
        cx.on_release(|this, cx| {
            this.suspend_onboarding(cx);
            if let Some(preview) = this.drag_preview_window.take() {
                cx.defer(move |cx| {
                    let _ = preview.update(cx, |_, window, _| window.remove_window());
                });
            }
            for image in this.thumbnails.drain_images() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        let list_focus = cx.focus_handle();
        // legacy_migration_status 已在上方计算，供字段初始化与焦点使用。
        if show_legacy_migration || (startup.show_onboarding && !onboarding_completed) {
            window.focus(&list_focus, cx);
        } else if !cfg!(windows) && search_auto_focus && (!startup.hidden || tray.is_err()) {
            search.update(cx, |input, cx| input.focus(window, cx));
        } else {
            window.focus(&list_focus, cx);
        }
        let history_load_task = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(super::navigation::HISTORY_REPLY_TIMEOUT)
                .await;
            let _ = view.update(cx, |this, cx| this.fail_unanswered_history(0, cx));
        }));
        let list_owner = cx.entity();
        let list_surface = cx.new(|cx| list_surface::ListSurface::new(&list_owner, cx));
        let list_chrome = cx.new(|cx| list_surface::ListChrome::new(&list_owner, cx));
        let webdav = webdav_events::WebDavState::new(
            service.initial_webdav.clone(),
            service.initial_webdav_last_sync.clone(),
        );
        let translation =
            translation_events::TranslationUi::new(service.initial_translation.clone(), window, cx);
        Self {
            service,
            webdav,
            translation,
            main_window,
            _tray: tray.ok(),
            tray_sender,
            tray_enabled,
            _tray_events: tray_events,
            hotkey: hotkey.ok().flatten(),
            #[cfg(windows)]
            win_v_replacement,
            #[cfg(windows)]
            win_v_change: None,
            hotkey_sender,
            _hotkey_events: hotkey_events,
            paste_hotkeys: paste_hotkeys.ok().flatten().map(|(hotkeys, _)| hotkeys),
            paste_hotkey_sender,
            _paste_hotkey_events: paste_hotkey_events,
            sequence_hotkey_sender,
            _sequence_hotkey_events: _sequence_hotkey_events_task,
            _outside_click_monitor: outside_click_monitor.ok().flatten(),
            _outside_click_events: outside_click_events,
            #[cfg(not(target_os = "macos"))]
            key_interceptor,
            #[cfg(not(target_os = "macos"))]
            _key_intercept_events: key_intercept_events,
            exiting,
            history: HistoryState::default(),
            file_card_info: HashMap::new(),
            file_card_checked: HashMap::new(),
            groups: Vec::new(),
            search,
            todos_open: false,
            selected_todo: None,
            todos: Vec::new(),
            todos_pending: false,
            todo_revision: 0,
            memo_preview: None,
            todo_draft: None,
            todo_details_dirty: false,
            todo_edit_saving: false,
            todo_layout: Rc::new(RefCell::new(todo_layout::TodoListLayout::default())),
            list_surface,
            list_chrome,
            todo_move_offsets: HashMap::new(),
            todo_motion_revision: 0,
            todo_motion_task: None,
            todo_scroll: VirtualListScrollHandle::new(),
            todo_reorder_pending: false,
            todo_drop_target: None,
            todo_desk: todo_desk::TodoDesk::default(),
            group_name_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr(language, "分组名称", "Group name"))
            }),
            group_editor_open: false,
            group_rename_id: None,
            group_editor_confirming_delete: false,
            group_save_pending: false,
            group_edit_error: None,
            group_reorder_pending: false,
            group_delete_pending: false,
            clear_all_error: None,
            clear_all_pending: false,
            batch_mode: false,
            selected_ids: IndexSet::new(),
            selection_anchor: None,
            batch_pending: false,
            confirmation: None,
            confirmation_error: None,
            group_move_id: None,
            group_move_pending: false,
            locate_id: None,
            located: None,
            located_matches: HashSet::new(),
            editor: PreviewState::default(),
            editor_window: None,
            editor_main_level: None,
            editor_input: None,
            editor_discard_open: false,
            note_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr(
                    language,
                    "添加备注（参与搜索）",
                    "Add a note (searchable)",
                ))
            }),
            note_original: None,
            note_save_pending: false,
            editor_source_hash: None,
            editor_save_pending: false,
            editor_error: None,
            rendered_images: HashSet::new(),
            image_visible_range: 0..0,
            image_sync_pending: false,
            image_release_task: None,
            window_show_task: None,
            panel_reveal: visual::PanelReveal::default(),
            #[cfg(windows)]
            initial_window_bounds: None,
            thumbnails: thumbnail_cache::ThumbnailCache::default(),
            pending_pages: std::collections::HashSet::new(),
            paging_generation: u64::MAX,
            thumbnail_scale: window.scale_factor(),
            _thumbnail_maintenance: Self::maintain_thumbnails(cx),
            hover_preview: PreviewState::default(),
            hover_popup: None,
            hover_popup_opening: None,
            hover_source_active: false,
            hover_task: None,
            hover_preference: PendingPref::new(hover_preference),
            save_as_pending: None,
            list_focus,
            keyboard_row_actions: false,
            scroll: VirtualListScrollHandle::new(),
            list_smooth_scroll: smooth_scroll::SmoothScroll::default(),
            scroll_to_top_task: None,
            scroll_to_top_generation: None,
            scroll_top_position: history_scroll_top::ScrollTopPosition::default(),
            history_search: SharedString::default(),
            row_search: SharedString::default(),
            row_sizes: Rc::new(Vec::new()),
            row_offsets: vec![px(0.)],
            monitoring: startup.monitoring,
            onboarding_step: onboarding::OnboardingStep::Shortcut,
            onboarding_revision: 0,
            onboarding_pending: false,
            onboarding_mode: (startup.show_onboarding && !onboarding_completed)
                .then_some(onboarding::OnboardingMode::FirstRun),
            onboarding_hotkey_used: false,
            onboarding_error: None,
            onboarding_shortcut: None,
            onboarding_practice: None,
            onboarding_favorites: None,
            legacy_migration: legacy_migration_status,
            legacy_migration_pending: false,
            legacy_migration_error: None,
            settings_window: None,
            pending_history_menu: None,
            history_menu_window: None,
            settings_window_opening: false,
            theme,
            theme_pending: false,
            theme_color,
            theme_color_pending: false,
            corner_radius: PendingPref::new(corner_radius),
            card_corner: PendingPref::new(card_corner),
            fonts: PendingPref::new(fonts),
            window_effect: PendingPref::new(window_effect),
            language,
            language_pending: false,
            hotkey_choice,
            hotkey_pending: false,
            shortcut_change: None,
            quick_paste_enabled,
            quick_paste_pending_setting: false,
            quick_paste_registration_warning: None,
            paste_shortcuts,
            paste_shortcuts_pending: None,
            paste_shortcut_status: None,
            autostart: PendingPref::new(autostart.unwrap_or(false)),
            data_size: None,
            daily_counts: None,
            data_size_pending: false,
            database_maintenance_pending: false,
            export_pending: false,
            reset_settings_pending: false,
            reset_settings_error: None,
            data_import_phase: None,
            data_import_result: None,
            window_position: PendingPref::new(window_position),
            persist_window_size,
            persist_window_size_pending: false,
            suppress_window_size_persist: false,
            auto_reset_state: PendingPref::new(auto_reset_state),
            search_auto_focus: PendingPref::new(search_auto_focus),
            search_auto_clear: PendingPref::new(search_auto_clear),
            panel_keyboard_capture: PendingPref::new(panel_keyboard_capture),
            paste_close_window: PendingPref::new(paste_close_window),
            paste_key: PendingPref::new(paste_key),
            paste_delivery_mode: PendingPref::new(paste_delivery_mode),
            paste_move_to_top: PendingPref::new(paste_move_to_top),
            dedup_strategy: PendingPref::new(initial_dedup_strategy),
            restore_clipboard: PendingPref::new(initial_restore_clipboard),
            sequence_hotkey: initial_sequence_hotkey,
            batch_hotkey: PendingPref::new(initial_batch_hotkey),
            sequence_hotkey_pending: false,
            display: PendingPref::new(display),
            todo_preference: PendingPref::new(todo_preference),
            retention_saved,
            retention: PendingPref::new(retention),
            audio: PendingPref::new(audio),
            diagnostics_enabled: PendingPref::new(diagnostics_enabled),
            diagnostics: startup.diagnostics.clone(),
            run_as_admin: PendingPref::new(run_as_admin),
            #[cfg(windows)]
            is_admin,
            update_check: UpdateCheck::Idle,
            monitor_types: PendingPref::new(monitor_types),
            capture_formats: PendingPref::new(capture_formats),
            app_filter: PendingPref::new(app_filter),
            running_apps: Vec::new(),
            running_apps_pending: false,
            last_window_size: initial_window_size,
            paste_state: Default::default(),
            paste_delivery_task: None,
            reorder_pending: false,
            drop_target: None,
            drag_motion: DragMotionState::default(),
            reorder_before: HashMap::new(),
            reorder_offsets: HashMap::new(),
            feedback_revision: 0,
            copy_flash: None,
            copy_flash_token: 0,
            copy_flash_task: None,
            card_drag_direction: 0,
            external_drag: None,
            drag_preview_window: None,
            drag_preparation: None,
            drag_snapshots: Default::default(),
            drag_deleted_ids: HashSet::new(),
            drag_viewport: Rc::new(Cell::new(None)),
            favorite_drop: Rc::new(FavoriteDropZone::default()),
            history_drag_uses_gpui: false,
            drag_release_pending: false,
            drag_token: 0,
            paused,
            pause_pending: false,
            message: if startup_errors.is_empty() {
                String::new()
            } else {
                startup_errors.join("；")
            },
            is_error: !startup_errors.is_empty(),
            history_reply_missed: false,
            feedback_pending: !startup_errors.is_empty(),
            _subscriptions: vec![subscription, appearance, activation, bounds, feedback],
            _events: event_task,
            history_load_task,
            feedback_task: None,
            card_drag_scroll_task: None,
            window_size_task: None,
        }
    }
}

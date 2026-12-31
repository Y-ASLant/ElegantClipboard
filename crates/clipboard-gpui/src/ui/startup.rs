use super::*;
use clipboard_core::preferences::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH};
use clipboard_platform::InstanceBusy;

gpui_kit::assets::icon_assets!(
    ActionIcons,
    [
        Trash,
        ArrowUpToLine,
        Pin,
        PinOff,
        CirclePause,
        Funnel,
        X,
        AlarmClock,
        Bold,
        Italic,
        Strikethrough,
        Code,
        Save,
        ListTodo
    ]
);
gpui_kit::assets::icon_assets!(
    EmptyStateIcons,
    [Clipboard, ClipboardList, Type, Image, Link]
);
// Settings tiles draw icons outside the default component bundle.
gpui_kit::assets::icon_assets!(
    SettingsIcons,
    [
        Keyboard,
        List,
        LocateFixed,
        Files,
        Hash,
        Pencil,
        ScrollText,
        MousePointer,
        Monitor,
        Languages,
        Sparkles,
        Volume2,
        VolumeX,
        Database,
        Cloud,
        KeyRound,
        Ruler,
        Clock,
        SlidersHorizontal,
        Wrench,
        Shield,
        Layers,
        Tags,
        Zap,
        Lock,
        LayoutGrid,
        Rows3,
        TextCursorInput,
        Scan,
        Timer,
        AppWindow,
        ListChecks,
        Paintbrush,
        RotateCcw,
        Droplet,
        Gauge,
        ChartColumn,
        Activity,
        FolderCog,
        CloudUpload,
        CloudDownload
    ]
);

struct AppAssets;

const APP_ICON: &[u8] = include_bytes!("../../../../assets/elegant-clipboard.png");
pub(super) const PIN_BOOKMARK_ASSET: &str = "pin-bookmark.svg";

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if path == "app-icon.png" {
            return Ok(Some(std::borrow::Cow::Borrowed(APP_ICON)));
        }
        if path == PIN_BOOKMARK_ASSET {
            return Ok(Some(std::borrow::Cow::Borrowed(include_bytes!(
                "../../../../assets/pin-bookmark.svg"
            ))));
        }
        if let Some(icon) = ActionIcons.load(path)? {
            return Ok(Some(icon));
        }
        if let Some(icon) = EmptyStateIcons.load(path)? {
            return Ok(Some(icon));
        }
        if let Some(icon) = SettingsIcons.load(path)? {
            return Ok(Some(icon));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ActionIcons.list(path)?);
        paths.extend(EmptyStateIcons.list(path)?);
        paths.extend(SettingsIcons.list(path)?);
        if PIN_BOOKMARK_ASSET.starts_with(path) {
            paths.push(PIN_BOOKMARK_ASSET.into());
        }
        Ok(paths)
    }
}

pub(super) fn apply_component_locale(language: LanguagePreference) {
    gpui_kit::component::set_locale(tr(language, "zh-CN", "en"));
}

fn start_service(
    options: &Options,
) -> anyhow::Result<Option<(Service, async_channel::Receiver<Event>)>> {
    // Only a manual launch should wake an existing panel. During a restart the
    // old instance is still draining its worker; retry the lock, not the wakeup.
    let activate = !options.wait_for_instance && !options.start_hidden;
    let mut retries = if options.wait_for_instance { 75 } else { 10 };
    loop {
        if activate && clipboard_platform::show_existing_instance(options.data_dir.clone())? {
            return Ok(None);
        }
        match Service::start(options.data_dir.clone(), options.monitor) {
            Ok(started) => return Ok(Some(started)),
            Err(error) if error.is::<InstanceBusy>() => {
                if options.start_hidden && !options.wait_for_instance {
                    return Ok(None);
                }
                if retries == 0 {
                    return Err(error);
                }
                retries -= 1;
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(error) => return Err(error),
        }
    }
}

pub fn run(
    options: Options,
    diagnostics: Option<std::sync::Arc<crate::diagnostics::Diagnostics>>,
) -> anyhow::Result<()> {
    tracing::info!(
        monitoring = options.monitor,
        hidden = options.start_hidden,
        "UI startup requested"
    );
    let Some((service, events)) = start_service(&options)? else {
        return Ok(());
    };
    #[cfg(windows)]
    {
        use clipboard_platform::elevation;
        let enabled = service.initial_preferences.run_as_admin;
        if !enabled || elevation::is_elevated()? {
            if let Err(error) = elevation::sync_task(&service.data_dir, enabled) {
                tracing::warn!(%error, enabled, "Cannot synchronize administrator launch task");
            }
        } else {
            match elevation::relaunch_elevated(&service.data_dir, options.start_hidden) {
                Ok(()) => {
                    tracing::info!("Relaunched elevated; exiting current process");
                    return Ok(());
                }
                Err(error) => {
                    tracing::warn!(%error, "Elevation request denied; continuing unelevated");
                }
            }
        }
    }
    let startup = StartupMode {
        monitoring: options.monitor,
        hidden: options.start_hidden,
        show_onboarding: !options.smoke_test,
        diagnostics,
    };
    let initial_window_size = service.initial_preferences.window_size.unwrap_or_default();
    let smoke_test = options.smoke_test;
    let startup_error = Rc::new(RefCell::new(None));
    let window_error = startup_error.clone();
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            markdown_editor::init(cx);
            apply_component_locale(service.initial_preferences.language);
            crate::design_system::apply(cx);
            for monitor in cx.displays() {
                tracing::info!(
                    display_id = ?monitor.id(), bounds = ?monitor.bounds(),
                    visible_bounds = ?monitor.visible_bounds(), "Startup display"
                );
            }
            #[cfg(target_os = "linux")]
            cx.spawn(async move |cx| {
                // tray-icon uses GTK, while GPUI owns the platform event loop.
                // Both creation and dispatch stay on this foreground thread.
                loop {
                    let context = gtk::glib::MainContext::default();
                    for _ in 0..64 {
                        if !context.pending() {
                            break;
                        }
                        context.iteration(false);
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                }
            })
            .detach();
            // 晚于 gpui-component 注册，才能在根 div 上覆盖它刷的不透明背景。
            window_effect::register_root_plugin(cx);
            super::editor_window::bind_keys(cx);
            cx.bind_keys([
                KeyBinding::new("down", Next, Some("HistoryList")),
                KeyBinding::new("up", Previous, Some("HistoryList")),
                KeyBinding::new("left", PreviousCategory, Some("HistoryList")),
                KeyBinding::new("right", NextCategory, Some("HistoryList")),
                KeyBinding::new("ctrl-left", PreviousGroup, Some("HistoryList")),
                KeyBinding::new("ctrl-right", NextGroup, Some("HistoryList")),
                KeyBinding::new("home", First, Some("HistoryList")),
                KeyBinding::new("end", Last, Some("HistoryList")),
                KeyBinding::new("pageup", PageUp, Some("HistoryList")),
                KeyBinding::new("pagedown", PageDown, Some("HistoryList")),
                KeyBinding::new("home", First, Some("UpdateWindow")),
                KeyBinding::new("end", Last, Some("UpdateWindow")),
                KeyBinding::new("pageup", PageUp, Some("UpdateWindow")),
                KeyBinding::new("pagedown", PageDown, Some("UpdateWindow")),
                KeyBinding::new("escape", DismissOrHide, Some("UpdateWindow")),
                KeyBinding::new("enter", ActivateSelected, Some("HistoryList")),
                KeyBinding::new("shift-enter", PastePlainTextSelected, Some("HistoryList")),
                KeyBinding::new("ctrl-enter", PasteSelected, Some("HistoryList")),
                KeyBinding::new("delete", DeleteSelected, Some("HistoryList")),
                KeyBinding::new("escape", DismissOrHide, Some("ClipboardApp")),
                KeyBinding::new("ctrl-f", FocusSearch, Some("ClipboardApp")),
                // The source picker embeds a searchable Kit List in the search suffix.
                // `>` also matches its nested Input; leave navigation to that list.
                KeyBinding::new(
                    "down",
                    FocusFirstHistoryItem,
                    Some("HistorySearch > Input && !List"),
                ),
                KeyBinding::new("down", NextTodo, Some("TodoList")),
                KeyBinding::new("up", PreviousTodo, Some("TodoList")),
                KeyBinding::new("enter", EditSelectedTodo, Some("TodoList")),
                KeyBinding::new("delete", RemoveSelectedTodo, Some("TodoList")),
                KeyBinding::new("backspace", RemoveSelectedTodo, Some("TodoList")),
            ]);
            #[cfg(any(windows, target_os = "linux"))]
            cx.bind_keys([KeyBinding::new(
                "ctrl-shift-f",
                ActivateSearchInput,
                Some("ClipboardApp"),
            )]);
            #[cfg(target_os = "macos")]
            cx.bind_keys([
                KeyBinding::new("cmd-left", PreviousGroup, Some("HistoryList")),
                KeyBinding::new("cmd-right", NextGroup, Some("HistoryList")),
                KeyBinding::new("cmd-enter", PasteSelected, Some("HistoryList")),
                KeyBinding::new("cmd-f", FocusSearch, Some("ClipboardApp")),
            ]);
            cx.on_window_closed(|cx, _| {
                tracing::debug!(remaining_windows = cx.windows().len(), "Window closed");
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(
                None,
                size(
                    px(initial_window_size.width as f32),
                    px(initial_window_size.height as f32),
                ),
                cx,
            );
            let tray_enabled = Rc::new(Cell::new(false));
            let exiting = Rc::new(Cell::new(false));
            let smoke_exiting = exiting.clone();
            let hidden = startup.hidden;
            tracing::info!(?bounds, hidden, "Opening main window");
            let opening = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("ElegantClipboard".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    window_min_size: Some(size(
                        px(MIN_WINDOW_WIDTH as f32),
                        px(MIN_WINDOW_HEIGHT as f32),
                    )),
                    focus: !cfg!(windows) && !hidden,
                    show: !cfg!(windows) && !hidden,
                    // This non-activating window also clocks native drag following.
                    // Keep demand-driven animation at the display cadence, not the inactive cap.
                    inactive_frame_interval: None,
                    app_id: Some("com.aslant.ElegantClipboard".into()),
                    // A non-activating panel floats above the target app and takes keyboard
                    // focus without stealing activation from it.
                    #[cfg(target_os = "macos")]
                    kind: WindowKind::PopUp,
                    ..WindowOptions::default()
                },
                cx,
                move |window, cx| {
                    window_lifecycle::log_window_geometry(window, cx, "main_created");
                    let view = cx.new(|cx| {
                        ClipboardView::new(
                            service,
                            events,
                            startup,
                            tray_enabled.clone(),
                            exiting.clone(),
                            window,
                            cx,
                        )
                    });
                    #[cfg(windows)]
                    view.update(cx, |view, _| view.initial_window_bounds = Some(bounds));
                    if smoke_test {
                        let settings_view = view.clone();
                        cx.spawn(async move |cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(250))
                                .await;
                            settings_view.update(cx, |view, cx| {
                                view.open_settings_window(SettingsPage::Storage, cx);
                            });
                        })
                        .detach();
                    }
                    let close_view = view.clone();
                    window.on_window_should_close(cx, move |window, cx| {
                        tracing::debug!(
                            exiting = exiting.get(),
                            tray_enabled = tray_enabled.get(),
                            "Main window close requested"
                        );
                        if exiting.get() {
                            return true;
                        }
                        if !tray_enabled.get() {
                            close_view.update(cx, |this, cx| this.request_app_exit(window, cx));
                            return false;
                        }
                        close_view.update(cx, |this, cx| {
                            if this.batch_pending
                                || this.paste_state.pending()
                                || this.paste_state.merging()
                            {
                                return;
                            }
                            if this.note_original.is_some()
                                && !this.request_editor_close(true, window, cx)
                            {
                                return;
                            }
                            this.hide_window(window, cx);
                        });
                        false
                    });
                    view
                },
            );
            cx.spawn(async move |cx| {
                if let Err(error) = opening.await {
                    tracing::error!(error = %format_args!("{error:#}"), "Main window creation failed");
                    *window_error.borrow_mut() =
                        Some(anyhow::anyhow!("无法创建 ElegantClipboard 窗口：{error:?}"));
                    cx.update(|cx| cx.quit());
                    return;
                }
                #[cfg(not(windows))]
                if !hidden {
                    cx.update(|cx| cx.activate(true));
                }
                if smoke_test {
                    cx.background_executor().timer(Duration::from_secs(3)).await;
                    smoke_exiting.set(true);
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    let error = startup_error.borrow_mut().take();
    error.map_or(Ok(()), Err)
}

use super::*;
use gpui_kit::component::setting::SelectIndex;

pub(super) fn present(
    owner: &Entity<ClipboardView>,
    page: SettingsPage,
    main: &mut Window,
    cx: &mut App,
) -> anyhow::Result<()> {
    if let Some(message) = owner.read(cx).main_hide_blocker(cx) {
        ClipboardView::show_desktop_notice(message, cx);
        return Ok(());
    }

    let existing = owner.read(cx).settings_window;
    let reused = existing.is_some_and(|handle| {
        handle
            .update(cx, |_, window, cx| {
                let root = gpui_kit::base::Root::read(window, cx);
                if let Ok(view) = root.view().clone().downcast::<SettingsWindowView>() {
                    let navigation = view.read(cx).navigation.clone();
                    navigation.update(cx, |navigation, cx| {
                        navigation.set_query("", window, cx);
                        navigation.set_selected_index(
                            SelectIndex {
                                page_ix: page as usize,
                                group_ix: None,
                            },
                            cx,
                        );
                    });
                }
                native_window::set_window_visible(window, true);
            })
            .is_ok()
    });
    if !reused {
        if existing.is_some() {
            owner.update(cx, |this, _| this.settings_window = None);
        }
        let handle = create(owner, page, cx)?;
        handle.update(cx, |_, window, _| {
            native_window::set_window_visible(window, true)
        })?;
        owner.update(cx, |this, cx| {
            this.settings_window = Some(handle);
            this.refresh_data_size(cx);
            this.refresh_daily_counts(cx);
        });
    }

    // The history panel floats above settings. Only dismiss its clean note and
    // hide it once settings actually exists, never to prepare for a fallible open.
    owner.update(cx, |this, cx| this.hide_window(main, cx));
    cx.activate(true);
    Ok(())
}

fn create(
    owner: &Entity<ClipboardView>,
    page: SettingsPage,
    cx: &mut App,
) -> anyhow::Result<AnyWindowHandle> {
    let view = owner.read(cx);
    let theme = view.theme;
    let language = view.language;
    let window_effect = view.window_effect.value;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(660.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some(tr(language, "设置", "Settings").into()),
            ..TitleBar::title_bar_options()
        }),
        window_min_size: Some(size(px(820.), px(480.))),
        focus: false,
        // A hidden Win32 window is first measured at GPUI's work-area
        // placeholder. Place at the requested size before laying out Settings.
        show: cfg!(windows),
        app_id: Some("com.aslant.ElegantClipboard.settings".into()),
        ..TitleBar::window_options()
    };
    let owner = owner.downgrade();
    let (handle, _) = gpui_kit::open_window(options, cx, move |window, cx| {
        apply_theme(theme, window, cx);
        acrylic::init_window_effect(window_effect, window, cx);
        window.set_window_title(tr(language, "设置", "Settings"));
        window.on_window_should_close(cx, |window, _| {
            // Release cleanup clears only the matching owner handle.
            window.remove_window();
            false
        });
        cx.new(|cx| SettingsWindowView::new(owner, page, window, cx))
    })?;
    Ok(handle)
}

use super::*;
use gpui_kit::component::setting::SelectIndex;

pub(super) async fn present(
    owner: &Entity<ClipboardView>,
    page: SettingsPage,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let Some((main, existing)) = cx.update(|cx| {
        let view = owner.read(cx);
        if let Some(message) = view.main_hide_blocker(cx) {
            ClipboardView::show_desktop_notice(message, cx);
            return None;
        }
        Some((view.main_window, view.settings_window))
    }) else {
        return Ok(());
    };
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
    let created = if reused {
        None
    } else {
        if existing.is_some() {
            owner.update(cx, |this, _| this.settings_window = None);
        }
        let (handle, _) = cx.update(|cx| create(owner, page, cx)).await?;
        Some(handle)
    };

    // Do not hide history until both windows are live. The main window can
    // disappear while creation is pending, in which case discard the new one.
    let presented = main
        .update(cx, |_, main, cx| -> anyhow::Result<()> {
            if let Some(handle) = created {
                handle.update(cx, |_, window, _| {
                    native_window::set_window_visible(window, true)
                })?;
                owner.update(cx, |this, cx| {
                    this.settings_window = Some(handle);
                    this.refresh_data_size(cx);
                    this.refresh_daily_counts(cx);
                });
            }
            owner.update(cx, |this, cx| this.hide_window(main, cx));
            cx.activate(true);
            Ok(())
        })
        .and_then(|result| result);
    if presented.is_err()
        && let Some(handle) = created
    {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
    presented
}

fn create(
    owner: &Entity<ClipboardView>,
    page: SettingsPage,
    cx: &mut App,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<SettingsWindowView>)>> {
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
    gpui_kit::open_window(options, cx, move |window, cx| {
        apply_theme(theme, window, cx);
        acrylic::init_window_effect(window_effect, window, cx);
        window.set_window_title(tr(language, "设置", "Settings"));
        window.on_window_should_close(cx, |window, _| {
            // Release cleanup clears only the matching owner handle.
            window.remove_window();
            false
        });
        cx.new(|cx| SettingsWindowView::new(owner, page, window, cx))
    })
}

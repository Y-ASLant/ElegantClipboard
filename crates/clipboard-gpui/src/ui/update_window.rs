mod footer;
mod history;

use super::*;
use history::ReleaseHistory;

impl ClipboardView {
    pub(super) fn show_update_window(
        &mut self,
        window: &Window,
        return_focus: Option<WeakFocusHandle>,
        cx: &mut Context<Self>,
    ) {
        self.update_controller.return_focus = return_focus;
        if self.update_controller.opening {
            return;
        }
        if let Some(handle) = self.update_controller.window.take()
            && handle
                .update(cx, |_, window, _| native_window::activate_for_input(window))
                .is_ok()
        {
            self.update_controller.window = Some(handle);
            self.start_update_check(cx);
            return;
        }
        self.update_controller.opening = true;
        self.start_update_check(cx);
        let display = window.display(cx);
        let display_id = display.as_ref().map(|display| display.id());
        let mut initial_size = size(px(1040.), px(700.));
        if let Some(display) = display {
            let work = display.visible_bounds().size;
            initial_size.width = initial_size.width.min(work.width * 0.94);
            initial_size.height = initial_size.height.min(work.height * 0.92);
        }
        let title = tr(self.language, "更新内容", "What's new");
        let theme = self.theme;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                display_id,
                initial_size,
                cx,
            ))),
            display_id,
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..TitleBar::title_bar_options()
            }),
            window_min_size: Some(size(px(430.), px(340.))),
            app_id: Some("com.aslant.ElegantClipboard.update".into()),
            ..TitleBar::window_options()
        };
        cx.spawn(async move |owner, cx| {
            let Some(entity) = owner.upgrade() else {
                return;
            };
            let result = cx
                .update(|cx| {
                    gpui_kit::open_window(options, cx, move |window, cx| {
                        apply_theme(theme, window, cx);
                        acrylic::init_window_effect(window_effect::active(cx), window, cx);
                        window.set_window_title(title);
                        cx.new(|cx| UpdateWindow::new(&entity, window, cx))
                    })
                })
                .await;
            let _ = owner.update(cx, |view, cx| {
                view.update_controller.opening = false;
                match result {
                    Ok((handle, _)) => view.update_controller.window = Some(handle),
                    Err(error) => {
                        view.update_controller.return_focus = None;
                        tracing::warn!(%error, "Unable to open update window");
                        Notice::Error.show_desktop_notice(
                            tr(
                                view.language,
                                "无法打开更新窗口",
                                "Could not open the update window",
                            ),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

struct UpdateWindow {
    owner: WeakEntity<ClipboardView>,
    focus: FocusHandle,
    release_focus: FocusHandle,
    history: ReleaseHistory,
    _subscriptions: [Subscription; 2],
}

impl UpdateWindow {
    fn new(owner: &Entity<ClipboardView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        window_lifecycle::bind_satellite_release(owner.downgrade(), window, cx);
        let source = owner.read(cx).update_controller.history.clone();
        Self {
            owner: owner.downgrade(),
            focus,
            release_focus: cx.focus_handle().tab_stop(true),
            history: ReleaseHistory::new(source, cx),
            _subscriptions: [
                cx.observe(owner, |this, owner, cx| {
                    let history = owner.read(cx).update_controller.history.clone();
                    this.history.sync(history, cx);
                    cx.notify();
                }),
                cx.observe_release_in(owner, window, |_, _, window, _| window.remove_window()),
            ],
        }
    }
}

impl Render for UpdateWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div();
        };
        let view = owner.read(cx);
        let language = view.language;
        let state = &view.update_controller.state;
        let latest = match state {
            UpdateCheck::Available { release, .. } | UpdateCheck::Ready { release, .. } => {
                Some(&release.version)
            }
            UpdateCheck::Downloading { task, .. } => Some(&task.release.version),
            _ => None,
        };
        window_shell(cx)
            .key_context("UpdateWindow")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &DismissOrHide, window, _| window.remove_window()))
            .on_action(cx.listener(|this, _: &First, _, cx| this.history.home(cx)))
            .on_action(cx.listener(|this, _: &Last, _, cx| this.history.end(cx)))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| this.history.page(-1., cx)))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| this.history.page(1., cx)))
            .child(
                TitleBar::new()
                    .bg(cx.theme().sidebar)
                    .child(
                        div()
                            .font_semibold()
                            .child(tr(language, "更新内容", "What's new")),
                    ),
            )
            .child(self.history.render(
                language,
                latest.map(String::as_str),
                view.service.previous_version.as_deref(),
                cx,
            ))
            .child(self.footer(state, language, window, cx))
    }
}

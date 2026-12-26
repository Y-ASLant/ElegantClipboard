use super::*;
use gpui_kit::component::{
    link::Link,
    progress::Progress,
    spinner::Spinner,
    text::{TextView, TextViewState},
};
use std::{fmt::Write, sync::Arc};

impl ClipboardView {
    pub(super) fn show_update_window(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.update_controller.opening {
            return;
        }
        if let Some(handle) = self.update_controller.window.take()
            && handle
                .update(cx, |_, window, _| native_window::activate_for_input(window))
                .is_ok()
        {
            self.update_controller.window = Some(handle);
            return;
        }
        self.update_controller.opening = true;
        self.start_update_check(cx);
        let display_id = window.display(cx).map(|display| display.id());
        let title = tr(self.language, "软件更新", "Software update");
        let theme = self.theme;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                display_id,
                size(px(580.), px(460.)),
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
    document: Option<(Arc<ReleaseInfo>, Entity<TextViewState>)>,
    _subscriptions: [Subscription; 2],
}

impl UpdateWindow {
    fn new(owner: &Entity<ClipboardView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        window_lifecycle::bind_satellite_release(owner.downgrade(), window, cx);
        Self {
            owner: owner.downgrade(),
            focus,
            document: None,
            _subscriptions: [
                cx.observe(owner, |_, _, cx| cx.notify()),
                cx.observe_release_in(owner, window, |_, _, window, _| window.remove_window()),
            ],
        }
    }

    fn notes(&mut self, release: &Arc<ReleaseInfo>, cx: &mut Context<Self>) -> TextView {
        // Keep selection and scroll position through progress events and cancellation.
        if self
            .document
            .as_ref()
            .is_some_and(|(last, _)| !Arc::ptr_eq(last, release))
        {
            self.document = None;
        }
        let (_, state) = self.document.get_or_insert_with(|| {
            (
                Arc::clone(release),
                cx.new(|cx| TextViewState::markdown(release.notes.trim(), cx)),
            )
        });
        TextView::new(state)
            .size_full()
            .text_sm()
            .line_height(relative(visual::COPY_LINE_HEIGHT))
            .scrollable(true)
            .selectable(true)
            // Only the fixed GitHub link in the footer may open external content.
            .link(|_, _| None)
            .image_source(|_| ImageSource::Custom(Arc::new(|_, _| None)))
    }

    fn action(
        &self,
        label: &'static str,
        apply: fn(&mut ClipboardView, &mut Context<ClipboardView>),
    ) -> Button {
        let owner = self.owner.clone();
        Button::new("update-action")
            .primary()
            .label(label)
            .on_click(move |_, _, cx| {
                let _ = owner.update(cx, apply);
            })
    }
}

fn open_releases(_: &ClickEvent, _: &mut Window, cx: &mut App) {
    if let Err(error) = links::open(ProjectLink::Releases) {
        Notice::Error.show_desktop_notice(error.to_string(), cx);
    }
}

impl Render for UpdateWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div();
        };
        let view = owner.read(cx);
        let language = view.language;
        let label = |zh, en| tr(language, zh, en);
        let state = &view.update_controller.state;
        let release = match state {
            UpdateCheck::Available(release) | UpdateCheck::Ready { release, .. } => Some(release),
            UpdateCheck::Downloading { task, .. } => Some(&task.release),
            _ => None,
        };
        let title = match state {
            UpdateCheck::Idle | UpdateCheck::Failed(_) => label("更新未完成", "Update incomplete"),
            UpdateCheck::Checking { .. } => label("正在检查更新…", "Checking for updates…"),
            UpdateCheck::UpToDate => label("已是最新版本", "You're up to date"),
            UpdateCheck::Available(_) => label("发现新版本", "Update available"),
            UpdateCheck::Downloading { .. } => label("正在下载更新", "Downloading update"),
            UpdateCheck::Ready { .. } => label("更新已就绪", "Ready to install"),
            UpdateCheck::Installing => label("正在启动安装程序…", "Starting installer…"),
        };
        let mut version = format!("ElegantClipboard  v{}", env!("CARGO_PKG_VERSION"));
        if let Some(info) = release {
            let _ = write!(version, "  →  v{}", info.version);
            if let Some(date) = info.published_at.get(..10) {
                let _ = write!(version, "  ·  {date}");
            }
            if info.download_size > 0 {
                let _ = write!(version, "  ·  {}", format_bytes(info.download_size));
            }
        }
        let mut footer = h_flex().gap_2().justify_end().flex_none();
        let external = matches!(state, UpdateCheck::Available(info) if !cfg!(windows) || info.setup_url.is_none());
        if !external {
            footer = footer.child(
                Link::new("update-releases")
                    .text_sm()
                    .child(label("查看发布页", "GitHub Releases"))
                    .on_click(open_releases),
            );
        }
        footer = footer.child(div().flex_1()).child(
            Button::new("update-dismiss")
                .outline()
                .label(if matches!(state, UpdateCheck::Downloading { .. }) {
                    label("后台下载", "Hide")
                } else if release.is_some() {
                    label("稍后", "Later")
                } else {
                    label("关闭", "Close")
                })
                .on_click(|_, window, _| window.remove_window()),
        );
        let mut progress = None;
        footer = match state {
            UpdateCheck::Checking { .. } | UpdateCheck::Installing => footer,
            UpdateCheck::Available(_) if external => footer.child(
                Button::new("update-browser")
                    .primary()
                    .label(label("打开下载页", "Open releases"))
                    .on_click(open_releases),
            ),
            UpdateCheck::Available(_) => footer.child(self.action(
                label("下载更新", "Download"),
                ClipboardView::start_update_download,
            )),
            UpdateCheck::Downloading {
                downloaded, total, ..
            } => {
                progress = Some(download_progress(*downloaded, *total, language));
                footer.child(self.action(
                    label("取消下载", "Cancel download"),
                    ClipboardView::cancel_update_download,
                ))
            }
            UpdateCheck::Ready { .. } => footer.child(self.action(
                label("立即安装", "Install now"),
                ClipboardView::start_update_install,
            )),
            UpdateCheck::UpToDate => footer,
            UpdateCheck::Failed(_) | UpdateCheck::Idle => footer.child(self.action(
                label("重新检查", "Try again"),
                ClipboardView::start_update_check,
            )),
        };
        let mut content = v_flex().flex_1().min_h_0().p_4().gap_3();
        let notes = release
            .filter(|info| !info.notes.trim().is_empty())
            .cloned();
        let message = match state {
            UpdateCheck::Failed(error) => Some(error.clone()),
            UpdateCheck::Available(_) if notes.is_none() => Some(
                label(
                    "可在 GitHub 发布页查看完整更新说明。",
                    "See GitHub Releases for details.",
                )
                .to_owned(),
            ),
            _ => None,
        };
        let busy = matches!(
            state,
            UpdateCheck::Checking { .. } | UpdateCheck::Installing
        );
        content = content
            .when(notes.is_none(), |body| body.justify_center().items_center())
            .child(
                h_flex()
                    .gap_3()
                    .flex_none()
                    .child(img("app-icon.png").size_12().object_fit(ObjectFit::Contain))
                    .child(
                        v_flex()
                            .gap_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .text_lg()
                                    .font_semibold()
                                    .child(title)
                                    .when(busy, |row| row.child(Spinner::new().small())),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(version),
                            ),
                    ),
            )
            .when_some(message, |body, message| {
                body.child(
                    dialog_copy()
                        .max_w_full()
                        .whitespace_normal()
                        .child(message),
                )
            });
        if let Some(info) = notes {
            content = content.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().muted.opacity(0.5))
                    .p_3()
                    .child(self.notes(&info, cx)),
            );
        }
        window_shell(cx)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    window.remove_window();
                }
            }))
            .child(
                TitleBar::new()
                    .bg(cx.theme().sidebar)
                    .child(label("软件更新", "Software update")),
            )
            .child(content)
            .children(progress)
            .child(footer.p_3().border_t_1().border_color(cx.theme().border))
    }
}

fn download_progress(downloaded: u64, total: u64, language: LanguagePreference) -> Div {
    let (percent, text) = if total == 0 {
        (0., format_bytes(downloaded))
    } else {
        let percent = (downloaded as f32 / total as f32 * 100.).min(100.);
        (
            percent,
            format!(
                "{} / {}  ·  {percent:.0}%",
                format_bytes(downloaded),
                format_bytes(total)
            ),
        )
    };
    v_flex()
        .px_4()
        .pb_3()
        .gap_1()
        .flex_none()
        .text_sm()
        .child(text)
        .child(
            Progress::new("update-progress")
                .value(percent)
                .loading(total == 0)
                .w_full()
                .accessibility_label(tr(language, "下载进度", "Download progress")),
        )
}

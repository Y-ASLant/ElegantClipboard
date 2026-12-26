use super::*;
use gpui_kit::component::{link::Link, progress::Progress, spinner::Spinner};

impl UpdateWindow {
    fn action(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        apply: fn(&mut ClipboardView, &mut Context<ClipboardView>),
    ) -> Button {
        let owner = self.owner.clone();
        let focus = self.focus.clone();
        Button::new(id).label(label).on_click(move |_, window, cx| {
            // The command can remove its own button. Keep navigation in the reader.
            window.focus(&focus, cx);
            let _ = owner.update(cx, apply);
        })
    }

    pub(super) fn footer(
        &self,
        state: &UpdateCheck,
        language: LanguagePreference,
        window: &Window,
        cx: &App,
    ) -> Div {
        let label = |zh, en| tr(language, zh, en);
        let mut footer = v_flex()
            .flex_none()
            .gap_2()
            .px_6()
            .py_3()
            .border_t_1()
            .border_color(cx.theme().border);
        let error = match state {
            UpdateCheck::Available { download_error, .. } => download_error.as_ref(),
            UpdateCheck::Failed(error) => Some(error),
            _ => None,
        };
        if let Some(error) = error {
            footer = footer.child(Alert::error("update-error", error.clone()).small());
        }
        let mut row = h_flex()
            .w_full()
            .min_h_8()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .text_sm()
            .text_color(cx.theme().muted_foreground);
        if let UpdateCheck::Available { release, .. } = state
            && (!cfg!(windows) || release.setup_url.is_none())
        {
            let text = format!(
                "{} · v{}",
                label("打开下载页", "Open releases"),
                release.version
            );
            return footer.child(row.child(release_link(
                text.into(),
                &self.release_focus,
                window,
                cx,
            )));
        }
        row = row.child(release_link(
            label("查看发布页", "GitHub Releases").into(),
            &self.release_focus,
            window,
            cx,
        ));
        let actions = h_flex().min_w_0().gap_2().flex_wrap().justify_end();
        let actions = match state {
            UpdateCheck::Checking { .. } | UpdateCheck::Installing => actions
                .child(Spinner::new().small())
                .child(if matches!(state, UpdateCheck::Installing) {
                    label("正在启动安装程序…", "Starting installer…")
                } else {
                    label("正在检查更新…", "Checking for updates…")
                }),
            UpdateCheck::Available {
                release,
                download_error,
            } => {
                let (id, verb) = if download_error.is_some() {
                    ("update-retry-download", label("重试下载", "Retry download"))
                } else {
                    ("update-download", label("下载", "Download"))
                };
                actions
                    .when(release.download_size > 0, |row| {
                        row.child(format_bytes(release.download_size))
                    })
                    .child(
                        self.action(
                            id,
                            format!("{verb} v{}", release.version),
                            ClipboardView::start_update_download,
                        )
                        .primary(),
                    )
            }
            UpdateCheck::Downloading {
                task,
                downloaded,
                total,
            } => {
                footer = footer.child(download_progress(
                    &task.release.version,
                    *downloaded,
                    *total,
                    language,
                ));
                actions
                    .child(
                        self.action(
                            "update-cancel-download",
                            label("取消下载", "Cancel download"),
                            ClipboardView::cancel_update_download,
                        )
                        .ghost(),
                    )
                    .child(
                        Button::new("update-background")
                            .outline()
                            .label(label("后台下载", "Run in background"))
                            .on_click(|_, window, _| window.remove_window()),
                    )
            }
            UpdateCheck::Ready { release, .. } => actions.child(
                self.action(
                    "update-install",
                    format!("{} v{}", label("安装", "Install"), release.version),
                    ClipboardView::start_update_install,
                )
                .primary(),
            ),
            UpdateCheck::UpToDate | UpdateCheck::Failed(_) | UpdateCheck::Idle => actions
                .when(matches!(state, UpdateCheck::UpToDate), |row| {
                    row.child(label("已是最新版本", "You're up to date"))
                })
                .child(
                    self.action(
                        "update-check",
                        label("重新检查", "Check again"),
                        ClipboardView::start_update_check,
                    )
                    .outline(),
                ),
        };
        footer.child(row.child(actions))
    }
}

fn open_releases(cx: &App) {
    if let Err(error) = links::open(ProjectLink::Releases) {
        Notice::Error.show_desktop_notice(error.to_string(), cx);
    }
}

fn release_link(
    label: SharedString,
    focus: &FocusHandle,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    // Kit's Link handles pointer input but does not register a Tab stop.
    div()
        .id("update-releases-focus")
        .track_focus(focus)
        .role(Role::Link)
        .aria_label(label.clone())
        .rounded(cx.theme().radius)
        .when(
            window.last_input_was_keyboard() && focus.is_focused(window),
            |link| link.focus_ring_style(window, cx),
        )
        .on_click(|event, _, cx| {
            if matches!(event, ClickEvent::Keyboard(_)) {
                open_releases(cx);
            }
        })
        .child(
            Link::new("update-releases")
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .text_decoration_color(cx.theme().muted_foreground.opacity(0.5))
                .child(label)
                .on_click(|_, _, cx| open_releases(cx)),
        )
}

fn download_progress(
    version: &str,
    downloaded: u64,
    total: u64,
    language: LanguagePreference,
) -> Div {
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
    let title = SharedString::from(format!(
        "{} v{version}",
        tr(language, "正在下载", "Downloading")
    ));
    v_flex()
        .gap_2()
        .text_sm()
        .child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .justify_between()
                .child(title.clone())
                .child(text),
        )
        .child(
            Progress::new("update-progress")
                .value(percent)
                .loading(total == 0)
                .small()
                .w_full()
                .accessibility_label(title),
        )
}

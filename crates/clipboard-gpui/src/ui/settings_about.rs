use super::settings_common::owner_state;
use super::settings_fields::{SettingLabel, paired_columns, responsive_row};
use super::settings_kit::{settings_grid, tiles_item};
use super::*;
use gpui_kit::component::{
    badge::Badge, link::Link, setting::SettingItem, spinner::Spinner, tooltip::Tooltip,
};

impl SettingsWindowView {
    pub(super) fn settings_about_items(&self, cx: &Context<Self>) -> Vec<SettingItem> {
        let language = self.language;
        let owner = self.owner.clone();
        let view = cx.weak_entity();
        let error = self.link_error.as_deref().map(SharedString::from);
        vec![tiles_item(
            &[
                "ElegantClipboard",
                "版本",
                "Version",
                "关于",
                "About",
                "作者",
                "Author",
                "仓库",
                "GitHub",
                "反馈",
                "Feedback",
                "检查更新",
                "Check for updates",
                "重新打开引导",
                "Reopen guide",
                "数据目录",
                "Data folder",
                "打开目录",
                "Open folder",
                "本机",
                "This device",
                "快捷键",
                "Shortcuts",
            ],
            move |_, window, cx| {
                let owner = owner.clone();
                let view = view.clone();
                let update_notes = owner_state(&owner, cx).and_then(|state| {
                    state
                        .update_release()
                        .map(|release| about_update_notes(language, release, &view, cx))
                });
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(about_hero(language, &owner, &view, cx))
                    .when_some(update_notes, |column, notes| column.child(notes))
                    .child(paired_columns([
                        about_card(
                            tr(language, "项目", "Project"),
                            v_flex()
                                .w_full()
                                .gap_1()
                                .child(about_row(
                                    IconName::User,
                                    tr(language, "作者", "Author"),
                                    external_link(
                                        &view,
                                        "about-author",
                                        "ASLant",
                                        ProjectLink::Author,
                                    ),
                                    cx,
                                ))
                                .child(about_row(
                                    IconName::Github,
                                    "GitHub",
                                    external_link(
                                        &view,
                                        "about-repository",
                                        "ElegantClipboard",
                                        ProjectLink::Repository,
                                    ),
                                    cx,
                                ))
                                .child(about_row(
                                    IconName::TriangleAlert,
                                    tr(language, "反馈", "Feedback"),
                                    external_link(
                                        &view,
                                        "about-issues",
                                        tr(language, "提交问题", "Submit issue"),
                                        ProjectLink::Issues,
                                    ),
                                    cx,
                                )),
                            cx,
                        ),
                        about_card(
                            tr(language, "本机", "This device"),
                            about_device(language, &owner, &view, cx),
                            cx,
                        ),
                    ]))
                    .child(about_card(
                        tr(language, "常用快捷键", "Shortcuts"),
                        about_shortcuts(language, &owner, cx),
                        cx,
                    ))
                    .child(about_card(
                        tr(language, "数据与隐私", "Data and privacy"),
                        about_privacy(language, window, cx),
                        cx,
                    ))
                    .when_some(error.clone(), |column, error| {
                        column.child(Alert::error("about-link-error", error).small())
                    })
            },
        )]
    }

    fn reopen_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let main_window = owner.read(cx).main_window;
        match main_window.update(cx, |_, window, cx| {
            owner.update(cx, |view, cx| view.open_onboarding(window, cx))
        }) {
            Ok(Ok(())) => window.remove_window(),
            Ok(Err(message)) => Notice::Error.show_desktop_notice(message, cx),
            Err(error) => {
                tracing::warn!(%error, "Could not open the onboarding guide");
                Notice::Error.show_desktop_notice(
                    tr(self.language, "无法打开引导", "Could not open the guide"),
                    cx,
                );
            }
        }
    }
}

fn about_hero(
    language: LanguagePreference,
    owner: &WeakEntity<ClipboardView>,
    view: &WeakEntity<SettingsWindowView>,
    cx: &App,
) -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_4()
        .py_3()
        .child(
            img("app-icon.png")
                .size_12()
                .flex_shrink_0()
                .object_fit(ObjectFit::Contain),
        )
        .child(
            h_flex()
                .min_w_0()
                .flex_1()
                .flex_wrap()
                .items_center()
                .gap_x_2()
                .gap_y_1()
                .child(div().text_lg().font_semibold().child("ElegantClipboard"))
                .child(
                    Badge::new()
                        .small()
                        .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                ),
        )
        .child(update_control(owner, view, language, cx))
}

fn about_card(title: impl Into<SharedString>, body: impl IntoElement, cx: &App) -> Div {
    div()
        .w_full()
        .h_full()
        .min_w_0()
        .p_3()
        .rounded(cx.theme().radius)
        .bg(cx.theme().muted.opacity(0.5))
        .child(
            v_flex()
                .w_full()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(cx.theme().muted_foreground)
                        .child(title.into()),
                )
                .child(body),
        )
}

fn about_device(
    language: LanguagePreference,
    owner: &WeakEntity<ClipboardView>,
    view: &WeakEntity<SettingsWindowView>,
    cx: &App,
) -> Div {
    let Some(state) = owner_state(owner, cx) else {
        return div();
    };
    let path: SharedString = clipboard_platform::display_path(&state.service.data_dir).into();
    let folder = owner.clone();
    let guide = view.clone();
    let height = px(visual::CONTROL_HEIGHT_COMPACT);
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(
            h_flex()
                .min_h(height)
                .gap_2()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(IconName::HardDrive).small())
                .child(tr(language, "数据目录", "Data folder")),
        )
        .child(
            div()
                .id("about-data-path")
                .w_full()
                .min_w_0()
                .min_h(height)
                .text_sm()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis_middle()
                .child(path.clone())
                .tooltip(move |window, cx| {
                    Tooltip::new(path.clone())
                        .max_w(px(520.))
                        .whitespace_normal()
                        .build(window, cx)
                }),
        )
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .child(
                    Button::new("about-open-folder")
                        .outline()
                        .small()
                        .h(height)
                        .flex_1()
                        .icon(IconName::FolderOpen)
                        .label(tr(language, "打开目录", "Open folder"))
                        .on_click(move |_, _, cx| {
                            let _ = folder.update(cx, |owner, cx| {
                                owner.send(Command::OpenDataDirectory, cx);
                            });
                        }),
                )
                .child(
                    Button::new("about-reopen-guide")
                        .outline()
                        .small()
                        .h(height)
                        .flex_1()
                        .icon(IconName::BookOpen)
                        .label(tr(language, "重新打开引导", "Reopen guide"))
                        .on_click(move |_, window, cx| {
                            let _ = guide.update(cx, |this, cx| this.reopen_guide(window, cx));
                        }),
                ),
        )
}

/// The shortcuts a new user needs, read from the saved bindings.
fn about_shortcuts(
    language: LanguagePreference,
    owner: &WeakEntity<ClipboardView>,
    cx: &App,
) -> Div {
    let Some(state) = owner_state(owner, cx) else {
        return div();
    };
    let disabled = tr(language, "未设置", "Not set");
    let open = match state.active_hotkey_choice() {
        HotkeyPreference::Shortcut(value) => value.as_str(),
        HotkeyPreference::Disabled => "",
    };
    let quick_paste = if state.shortcuts.quick {
        state
            .shortcuts
            .slots
            .recent
            .iter()
            .find(|binding| !binding.is_empty())
            .map_or("", String::as_str)
    } else {
        ""
    };
    let rows = [
        (tr(language, "唤出历史", "Open history"), open),
        (
            tr(language, "多选", "Multi-select"),
            state.batch_hotkey.value.as_str(),
        ),
        (
            tr(language, "序列粘贴推进", "Sequence paste"),
            state.shortcuts.sequence.as_str(),
        ),
        (tr(language, "快速粘贴", "Quick paste"), quick_paste),
    ];
    paired_columns(rows.into_iter().map(|(label, binding)| {
        h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .text_sm()
            .min_h(px(visual::CONTROL_HEIGHT_COMPACT))
            .child(
                div()
                    .min_w_0()
                    .text_color(cx.theme().muted_foreground)
                    .child(label),
            )
            .child(shortcut_binding_display(binding, disabled))
    }))
    .gap_x_6()
}

fn about_privacy(language: LanguagePreference, window: &mut Window, cx: &mut App) -> Div {
    let entries = [
        (
            IconName::HardDrive,
            tr(
                language,
                "本机存储，按需同步",
                "Local storage, optional sync",
            ),
        ),
        (
            IconName::Globe,
            tr(
                language,
                "仅发送选定的翻译文本",
                "Only submitted text is translated",
            ),
        ),
        (
            IconName::RefreshCw,
            tr(
                language,
                "更新仅查询版本信息",
                "Update checks fetch release info only",
            ),
        ),
    ];
    let rem = window.rem_size();
    let size = rem * 0.875;
    let label_width = entries
        .iter()
        .map(|&(_, text)| visual::toolbar_text_width(text.into(), size, window, cx).ceil())
        .fold(px(0.), Pixels::max);
    // Three equal tracks must fit the widest label plus its icon and gap.
    let column_width = label_width + size + rem * 0.5;
    let full_width = column_width * entries.len() + rem * (entries.len() - 1);
    let (row, compact) = responsive_row(
        "about-privacy",
        settings_grid(entries.len() as u16).gap_x_4(),
        full_width,
        window,
        cx,
    );
    row.when(compact, |row| row.grid_cols(1))
        .children(entries.into_iter().map(|(icon, text)| {
            h_flex()
                .min_w_0()
                .gap_2()
                .child(
                    Icon::new(icon)
                        .small()
                        .flex_none()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .whitespace_normal()
                        .child(text),
                )
        }))
}

fn about_row(
    icon: IconName,
    caption: impl Into<SharedString>,
    right: impl IntoElement,
    cx: &App,
) -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .min_h(px(visual::CONTROL_HEIGHT_COMPACT))
        .gap_2()
        .justify_between()
        .child(
            h_flex()
                .min_w_0()
                .gap_2()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(icon).small().flex_none())
                .child(caption.into()),
        )
        .child(right)
}

fn external_link(
    view: &WeakEntity<SettingsWindowView>,
    id: &'static str,
    label: impl Into<SharedString>,
    link: ProjectLink,
) -> Link {
    let view = view.clone();
    Link::new(id)
        .text_sm()
        .flex_shrink_0()
        .child(label.into())
        .on_click(move |_, _, cx| {
            let error = links::open(link).err().map(|error| error.to_string());
            let _ = view.update(cx, |view, cx| {
                view.link_error = error;
                cx.notify();
            });
        })
}

fn about_update_notes(
    language: LanguagePreference,
    release: &ReleaseInfo,
    view: &WeakEntity<SettingsWindowView>,
    cx: &App,
) -> Div {
    let version = SharedString::from(format!(
        "v{} → v{}",
        env!("CARGO_PKG_VERSION"),
        release.version
    ));
    let notes = release.notes.trim();
    about_card(
        tr(language, "发现新版本", "Update available"),
        v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(version)
                    .when(!release.published_at.is_empty(), |row| {
                        let date = release
                            .published_at
                            .get(..10)
                            .unwrap_or(&release.published_at);
                        row.child(
                            div()
                                .text_color(cx.theme().muted_foreground)
                                .child(SharedString::from(date.to_owned())),
                        )
                    }),
            )
            .when(!notes.is_empty(), |column| {
                column.child(
                    div()
                        .text_sm()
                        .whitespace_normal()
                        .text_color(cx.theme().muted_foreground)
                        .max_h(px(220.))
                        .overflow_y_scrollbar()
                        .child(SharedString::from(notes.to_owned())),
                )
            })
            .child(external_link(
                view,
                "about-update-notes",
                tr(language, "查看完整发布说明", "View full release notes"),
                ProjectLink::Releases,
            )),
        cx,
    )
}

fn update_control(
    owner: &WeakEntity<ClipboardView>,
    view: &WeakEntity<SettingsWindowView>,
    language: LanguagePreference,
    cx: &App,
) -> AnyElement {
    let status = |(zh, en): SettingLabel, pending: bool| {
        h_flex()
            .gap_2()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .when(pending, |row| row.child(Spinner::new().small()))
            .child(tr(language, zh, en))
            .into_any_element()
    };
    let action = |id: &'static str,
                  label: SharedString,
                  apply: fn(&mut ClipboardView, &mut Context<ClipboardView>)| {
        let owner = owner.clone();
        Button::new(id)
            .outline()
            .h(px(visual::CONTROL_HEIGHT_COMPACT))
            .label(label)
            .on_click(move |_, _, cx| {
                let _ = owner.update(cx, apply);
            })
            .into_any_element()
    };
    match owner_state(owner, cx).map(|owner| &owner.update_controller.state) {
        Some(UpdateCheck::Checking { .. }) => status(("检查中", "Checking"), true),
        Some(UpdateCheck::Downloading {
            downloaded, total, ..
        }) => {
            let label = if *total > 0 {
                format!(
                    "{} {:.0}%",
                    tr(language, "下载中", "Downloading"),
                    (*downloaded as f64 / *total as f64 * 100.).min(100.)
                )
            } else {
                tr(language, "下载中", "Downloading").to_owned()
            };
            h_flex()
                .min_w_0()
                .gap_2()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(Spinner::new().small())
                .child(SharedString::from(label))
                .child(action(
                    "about-update-cancel",
                    tr(language, "取消下载", "Cancel download").into(),
                    ClipboardView::cancel_update_download,
                ))
                .into_any_element()
        }
        Some(UpdateCheck::Installing) => status(("安装中", "Installing"), true),
        Some(UpdateCheck::UpToDate) => status(("已是最新", "Up to date"), false),
        Some(UpdateCheck::Available(release)) => {
            if cfg!(windows) && release.setup_url.is_some() {
                let prefix = tr(language, "下载", "Download");
                action(
                    "about-update-download",
                    format!("{prefix} v{}", release.version).into(),
                    ClipboardView::start_update_download,
                )
            } else {
                external_link(
                    view,
                    "about-update-releases",
                    format!(
                        "{} v{}",
                        tr(language, "打开下载页", "Open releases"),
                        release.version
                    ),
                    ProjectLink::Releases,
                )
                .into_any_element()
            }
        }
        Some(UpdateCheck::Ready(_)) => action(
            "about-update-install",
            tr(language, "立即安装", "Install now").into(),
            ClipboardView::start_update_install,
        ),
        _ => {
            let id = "about-update-check";
            let label = tr(language, "检查更新", "Check for updates");
            action(id, label.into(), ClipboardView::start_update_check)
        }
    }
}

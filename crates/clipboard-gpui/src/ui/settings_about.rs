use super::settings_common::owner_state;
use super::settings_fields::SettingLabel;
use super::settings_kit::{settings_grid, tiles_item};
use super::*;
use gpui_kit::component::{
    badge::Badge, description_list::DescriptionList, link::Link, setting::SettingItem,
    spinner::Spinner,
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
                "快捷键",
                "Shortcuts",
            ],
            move |_, _, cx| {
                let owner = owner.clone();
                let view = view.clone();
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(about_hero(language, &owner, &view, cx))
                    .child(
                        settings_grid(2)
                            .child(about_card(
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
                            ))
                            .child(about_card(
                                tr(language, "本机", "This device"),
                                v_flex()
                                    .w_full()
                                    .gap_2()
                                    .child(about_facts(language, &owner, cx))
                                    .child(
                                        h_flex().w_full().min_w_0().items_center().gap_2().child(
                                            Button::new("about-reopen-guide")
                                                .outline()
                                                .small()
                                                .icon(IconName::BookOpen)
                                                .label(tr(language, "重新打开引导", "Reopen guide"))
                                                .on_click({
                                                    let guide = view.clone();
                                                    move |_, window, cx| {
                                                        let _ = guide.update(cx, |this, cx| {
                                                            this.reopen_guide(window, cx)
                                                        });
                                                    }
                                                }),
                                        ),
                                    ),
                                cx,
                            )),
                    )
                    .child(about_card(
                        tr(language, "常用快捷键", "Shortcuts"),
                        settings_grid(2).children(about_shortcuts(language, &owner, cx)),
                        cx,
                    ))
                    .child(about_card(
                        tr(language, "数据与隐私", "Data and privacy"),
                        settings_grid(3).children(about_privacy(language, cx)),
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
            Ok(Err(message)) => ClipboardView::show_desktop_notice(message, cx),
            Err(error) => {
                tracing::warn!(%error, "Could not open the onboarding guide");
                ClipboardView::show_desktop_notice(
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
        .p_4()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            img("app-icon.png")
                .size_16()
                .flex_shrink_0()
                .object_fit(ObjectFit::Contain),
        )
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .gap_1()
                .child(
                    h_flex()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(div().text_lg().font_semibold().child("ElegantClipboard"))
                        .child(
                            Badge::new()
                                .small()
                                .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .whitespace_normal()
                        .child(tr(
                            language,
                            "跨平台剪贴板管理器，随时找回并复用复制的内容。",
                            "A cross-platform clipboard manager for finding and reusing what you have copied.",
                        )),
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
        .border_1()
        .border_color(cx.theme().border)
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

fn about_facts(
    language: LanguagePreference,
    owner: &WeakEntity<ClipboardView>,
    cx: &App,
) -> impl IntoElement {
    let data_dir = owner_state(owner, cx)
        .map(|owner| clipboard_platform::display_path(&owner.service.data_dir))
        .unwrap_or_default();
    DescriptionList::vertical()
        .bordered(false)
        .small()
        .item(
            tr(language, "版本", "Version"),
            concat!("v", env!("CARGO_PKG_VERSION")),
            1,
        )
        .item(
            tr(language, "数据目录", "Data folder"),
            SharedString::from(data_dir),
            1,
        )
}

/// The shortcuts a new user needs, read from the saved bindings.
fn about_shortcuts(
    language: LanguagePreference,
    owner: &WeakEntity<ClipboardView>,
    cx: &App,
) -> Vec<AnyElement> {
    let Some(state) = owner_state(owner, cx) else {
        return Vec::new();
    };
    let disabled = tr(language, "未设置", "Not set");
    let open = match state.active_hotkey_choice() {
        HotkeyPreference::Shortcut(value) => value.clone(),
        HotkeyPreference::Disabled => String::new(),
    };
    let quick_paste = if state.quick_paste_enabled {
        state
            .paste_shortcuts
            .recent
            .iter()
            .find(|binding| !binding.is_empty())
            .cloned()
            .unwrap_or_default()
    } else {
        String::new()
    };
    let rows: [(SharedString, String); 4] = [
        (tr(language, "唤出历史", "Open history").into(), open),
        (
            tr(language, "多选", "Multi-select").into(),
            state.batch_hotkey.value.clone(),
        ),
        (
            tr(language, "序列粘贴推进", "Sequence paste").into(),
            state.sequence_hotkey.clone(),
        ),
        (tr(language, "快速粘贴", "Quick paste").into(), quick_paste),
    ];
    rows.into_iter()
        .map(|(label, binding)| {
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap_2()
                .min_h(px(visual::CONTROL_HEIGHT_COMPACT))
                .child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(label),
                )
                .child(shortcut_binding_display(&binding, disabled))
                .into_any_element()
        })
        .collect()
}

/// Where data lives and what leaves the device, in the app's own words.
fn about_privacy(language: LanguagePreference, cx: &App) -> Vec<AnyElement> {
    let notes = [
        (
            IconName::HardDrive,
            tr(language, "本机存储", "Stored locally"),
            tr(
                language,
                "历史与媒体保存在数据目录；启用 WebDAV 同步后才会上传。",
                "History and media stay in the data folder and upload only while WebDAV sync is on.",
            ),
        ),
        (
            IconName::Globe,
            tr(language, "翻译", "Translation"),
            tr(
                language,
                "只发送您主动提交的文本。",
                "Only text you explicitly submit is sent.",
            ),
        ),
        (
            IconName::RefreshCw,
            tr(language, "更新", "Updates"),
            tr(
                language,
                "检查更新只读取版本发布信息。",
                "Checking for updates only reads release information.",
            ),
        ),
    ];
    notes
        .into_iter()
        .map(|(icon, title, body)| {
            h_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .gap_2()
                .child(Icon::new(icon).small().flex_shrink_0().mt_1())
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .gap_1()
                        .child(div().text_sm().font_medium().child(title))
                        .child(
                            div()
                                .text_xs()
                                .line_height(relative(1.4))
                                .text_color(cx.theme().muted_foreground)
                                .whitespace_normal()
                                .child(body),
                        ),
                )
                .into_any_element()
        })
        .collect()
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

fn update_control(
    owner: &WeakEntity<ClipboardView>,
    view: &WeakEntity<SettingsWindowView>,
    language: LanguagePreference,
    cx: &App,
) -> AnyElement {
    // Only the non-Windows branch links out instead of checking in place.
    let _ = view;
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
    match owner_state(owner, cx).map(|owner| &owner.update_check) {
        #[cfg(windows)]
        Some(UpdateCheck::Checking) => status(("检查中", "Checking"), true),
        Some(UpdateCheck::Downloading) => status(("下载中", "Downloading"), true),
        Some(UpdateCheck::Installing) => status(("安装中", "Installing"), true),
        Some(UpdateCheck::UpToDate) => status(("已是最新", "Up to date"), false),
        Some(UpdateCheck::Available(release)) => {
            let prefix = tr(language, "下载", "Download");
            action(
                "about-update-download",
                format!("{prefix} v{}", release.version).into(),
                ClipboardView::start_update_download,
            )
        }
        Some(UpdateCheck::Ready(_)) => action(
            "about-update-install",
            tr(language, "立即安装", "Install now").into(),
            ClipboardView::start_update_install,
        ),
        _ => {
            let id = "about-update-check";
            let label = tr(language, "检查更新", "Check for updates");
            #[cfg(windows)]
            {
                action(id, label.into(), ClipboardView::start_update_check)
            }
            #[cfg(not(windows))]
            {
                external_link(view, id, label, ProjectLink::Releases).into_any_element()
            }
        }
    }
}

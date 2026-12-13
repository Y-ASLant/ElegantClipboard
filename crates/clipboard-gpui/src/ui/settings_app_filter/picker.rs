use super::*;
use gpui_kit::component::{
    IndexPath,
    list::{List, ListDelegate, ListItem},
    tooltip::Tooltip,
};

type Picker = Entity<ListState<RunningApps>>;
fn row_height(window: &Window) -> Pixels {
    let rem = window.rem_size();
    (window.viewport_size().height * 0.055).clamp(rem * 3.5, rem * 4.5)
}

fn list_height(viewport: Pixels, rem: Pixels, row: Pixels, apps: usize, error: bool) -> Pixels {
    let search = rem * 2. + px(1.);
    // Small alert: two lines, vertical padding and borders, plus the gap above it.
    let alert = if error {
        rem * 3. + px(18. + visual::SPACE_2)
    } else {
        px(0.)
    };
    let available = viewport * 0.62 - search - alert;
    let count = (available / row).floor().clamp(1., apps.max(3) as f32);
    search + row * count
}

pub(super) struct RunningApps {
    owner: WeakEntity<ClipboardView>,
    query: String,
    visible: Vec<usize>,
    cursor: Option<IndexPath>,
    // The list can reorder on refresh and hide selected rows during search.
    selected: HashSet<String>,
    refresh_failed: bool,
    invalid: bool,
}

fn existing(owner: &ClipboardView, process: &str) -> bool {
    owner
        .app_filter
        .value
        .rules
        .iter()
        .any(|rule| rule.eq_ignore_ascii_case(process.trim()))
}

impl RunningApps {
    pub(super) fn new(owner: WeakEntity<ClipboardView>) -> Self {
        Self {
            owner,
            query: String::new(),
            visible: Vec::new(),
            cursor: None,
            selected: HashSet::new(),
            refresh_failed: false,
            invalid: false,
        }
    }

    fn filter(&mut self, apps: &[RunningApp]) {
        self.visible.clear();
        self.visible
            .extend(apps.iter().enumerate().filter_map(|(i, app)| {
                (self.query.is_empty()
                    || app.process.to_lowercase().contains(&self.query)
                    || app.name.to_lowercase().contains(&self.query))
                .then_some(i)
            }));
    }

    pub(super) fn sync(&mut self, cx: &App) {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return;
        };
        self.selected.retain(|name| {
            !existing(owner, name) && owner.running_apps.iter().any(|app| app.process == *name)
        });
        self.filter(&owner.running_apps);
        self.invalid = false;
    }

    fn app<'a>(&self, owner: &'a ClipboardView, ix: IndexPath) -> Option<&'a RunningApp> {
        owner.running_apps.get(*self.visible.get(ix.row)?)
    }
}

impl ListDelegate for RunningApps {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.visible.len()
    }

    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.query = query.to_lowercase();
        if let Some(owner) = owner_state(&self.owner, cx) {
            self.filter(&owner.running_apps);
        }
        cx.notify();
        Task::ready(())
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.cursor = ix;
    }

    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return;
        };
        let Some(app) = self.cursor.and_then(|ix| self.app(owner, ix)) else {
            return;
        };
        if self.refresh_failed
            || owner.running_apps_pending
            || owner.app_filter.pending
            || existing(owner, &app.process)
        {
            return;
        }
        if !self.selected.remove(&app.process) {
            self.selected.insert(app.process.clone());
        }
        self.invalid = false;
        cx.defer_in(window, |list, window, cx| list.focus(window, cx));
        window.refresh();
    }

    fn loading(&self, cx: &App) -> bool {
        owner_state(&self.owner, cx).is_some_and(|owner| owner.running_apps_pending)
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        let language =
            owner_state(&self.owner, cx).map_or_else(LanguagePreference::default, |s| s.language);
        let message = if self.query.is_empty() {
            tr(language, "未找到运行中的应用", "No running apps found")
        } else {
            tr(language, "没有匹配的应用", "No matching apps")
        };
        list_surface::search_empty(message).size_full()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let owner = owner_state(&self.owner, cx)?;
        let app = self.app(owner, ix)?;
        let height = row_height(window);
        let spacious = height >= window.rem_size() * 4.;
        let added = existing(owner, &app.process);
        let selected = self.selected.contains(&app.process);
        let process: SharedString = app.process.clone().into();
        let detail = app.name.trim();
        let name = (!detail.is_empty() && !detail.eq_ignore_ascii_case(&app.process))
            .then(|| SharedString::from(detail.to_owned()));
        Some(
            ListItem::new(ix)
                .w_full()
                .my(px(1.))
                .h(height - px(2.))
                .px_2()
                .rounded(cx.theme().radius)
                .accessibility_label(process.clone())
                .disabled(added || owner.app_filter.pending || self.refresh_failed)
                .confirmed(selected || added)
                .when(selected, |row| {
                    row.bg(cx.theme().accent)
                        .text_color(cx.theme().accent_foreground)
                })
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .gap_3()
                        .child(presentation::app_icon(
                            app.icon.as_deref(),
                            rems(if spacious { 2.25 } else { 1.75 }),
                        ))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .when(spacious, |text| text.text_base())
                                        .font_medium()
                                        .truncate()
                                        .child(process),
                                )
                                .when_some(name, |body, name| {
                                    body.child(
                                        div()
                                            .id(("app-title", ix.row))
                                            .text_xs()
                                            .when(spacious, |text| text.text_sm())
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(name.clone())
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(name.clone())
                                                    .max_w(px(480.))
                                                    .whitespace_normal()
                                                    .build(window, cx)
                                            }),
                                    )
                                }),
                        )
                        .when(selected, |row| {
                            row.child(
                                Icon::new(IconName::Check)
                                    .small()
                                    .flex_none()
                                    .text_color(cx.theme().accent_foreground),
                            )
                        })
                        .when(added, |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(tr(owner.language, "已添加", "Added")),
                            )
                        }),
                ),
        )
    }
}

fn refresh(picker: &Picker, window: &mut Window, cx: &mut App) {
    let owner = picker.read(cx).delegate().owner.clone();
    let _ = owner.update(cx, |owner, cx| {
        if !owner.app_filter.pending {
            owner.load_running_apps(cx);
            picker.update(cx, |list, cx| {
                list.delegate_mut().refresh_failed = !owner.running_apps_pending;
                cx.notify();
            });
        }
    });
    window.refresh();
}

pub(super) fn open(picker: &Picker, window: &mut Window, cx: &mut App) {
    picker.update(cx, |list, cx| {
        list.delegate_mut().selected.clear();
        list.delegate_mut().invalid = false;
        list.set_query("", window, cx);
        list.set_selected_index(None, window, cx);
    });
    refresh(picker, window, cx);
    let focus = picker.focus_handle(cx);
    let picker = picker.clone();
    window.open_dialog(cx, move |dialog, window, cx| {
        let rows = picker.read(cx).delegate();
        let Some(owner) = owner_state(&rows.owner, cx) else {
            return dialog;
        };
        let language = owner.language;
        let count = rows.selected.len();
        let pending = owner.app_filter.pending || owner.running_apps_pending;
        let reload = picker.clone();
        let add = picker.clone();
        let error = if rows.refresh_failed {
            Some(tr(
                language,
                "读取失败，请刷新重试",
                "Could not load apps. Refresh to retry.",
            ))
        } else if rows.invalid {
            Some(tr(
                language,
                "规则无效或数量超限，请减少选择",
                "Invalid rules or rule limit exceeded. Select fewer apps.",
            ))
        } else {
            None
        };
        // Reserve whole rows and keep the search field stationary while filtering.
        let viewport = window.viewport_size();
        let width = (viewport.width * 0.5).clamp(px(520.), px(960.));
        let height = list_height(
            viewport.height,
            window.rem_size(),
            row_height(window),
            owner.running_apps.len(),
            error.is_some(),
        );
        let refresh_label = tr(language, "刷新", "Refresh");
        let add_label = tr(language, "添加", "Add");
        dialog_shell(dialog, cx)
            .w(width)
            .centered()
            .overlay_closable(true)
            .title(
                h_flex()
                    .w_full()
                    .justify_between()
                    .child(
                        div()
                            .font_semibold()
                            .child(tr(language, "运行中应用", "Running apps")),
                    )
                    .child(
                        Button::new("app-filter-refresh-apps")
                            .ghost()
                            .small()
                            .icon(IconName::RotateCw)
                            .tooltip(refresh_label)
                            .accessibility_label(refresh_label)
                            .loading(owner.running_apps_pending)
                            .disabled(pending)
                            .on_click(move |_, window, cx| refresh(&reload, window, cx)),
                    ),
            )
            .child(div().w_full().h(height).flex_none().child(
                List::new(&picker).search_placeholder(tr(
                    language,
                    "搜索应用或进程名",
                    "Search apps or processes",
                )),
            ))
            .when_some(error, |dialog, message| {
                dialog.child(
                    Alert::error("app-picker-error", message)
                        .small()
                        .mt(px(visual::SPACE_2))
                        .flex_none(),
                )
            })
            .footer(
                dialog_footer(cx)
                    .child(
                        Button::new("app-picker-cancel")
                            .ghost()
                            .label(tr(language, "取消", "Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        settings_fields::settings_primary_button(
                            "app-picker-add",
                            pending || count == 0 || error.is_some(),
                            cx,
                        )
                        .label(if count == 0 {
                            SharedString::from(add_label)
                        } else {
                            format!("{add_label} ({count})").into()
                        })
                        .on_click(move |_, window, cx| add_selected(&add, window, cx)),
                    ),
            )
    });
    window.on_next_frame(move |window, cx| focus.focus(window, cx));
}

fn add_selected(picker: &Picker, window: &mut Window, cx: &mut App) {
    let owner = picker.read(cx).delegate().owner.clone();
    let _ = owner.update(cx, |owner, cx| {
        let rows = picker.read(cx).delegate();
        if owner.app_filter.pending
            || owner.running_apps_pending
            || rows.selected.is_empty()
            || rows.refresh_failed
        {
            return;
        }
        let Some(next) = with_apps(&owner.app_filter.value, &owner.running_apps, &rows.selected)
        else {
            picker.update(cx, |list, _| list.delegate_mut().invalid = true);
            window.refresh();
            return;
        };
        owner.save_app_filter(next, cx);
        if owner.app_filter.pending {
            window.close_dialog(cx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{list_height, px};

    #[test]
    fn picker_error_keeps_whole_rows_with_wrapped_alert_at_minimum_height() {
        let viewport = px(480.);
        let rem = px(16.);
        let row = px(56.);
        let height = list_height(viewport, rem, row, 20, true);
        let search = px(33.);
        assert_eq!(height, search + row * 3.);
        assert!(height + px(74.) <= viewport * 0.62);
        assert_eq!(
            list_height(viewport, rem, row, 20, false),
            search + row * 4.
        );
    }
}

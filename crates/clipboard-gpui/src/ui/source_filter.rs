use super::*;
use crate::state::SourceAppFilter;
use clipboard_core::HistorySource;
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::{
    IndexPath,
    list::{List, ListDelegate, ListItem, ListState},
    popover::Popover,
};

const ROW_HEIGHT: f32 = visual::CONTROL_HEIGHT + visual::DROPDOWN_ROW_GAP;

#[derive(Default)]
pub(super) struct SourcePicker {
    generation: u64,
    list: Option<Entity<ListState<SourceList>>>,
}

impl SourcePicker {
    pub(super) fn is_open(&self) -> bool {
        self.list.is_some()
    }

    pub(super) fn close(&mut self) -> bool {
        self.list.take().is_some()
    }

    pub(super) fn apply(
        &self,
        generation: u64,
        result: Result<Vec<HistorySource>, String>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(list) = self.list.as_ref().filter(|_| self.generation == generation) else {
            return false;
        };
        list.update(cx, |list, cx| {
            let rows = list.delegate_mut();
            rows.loading = false;
            rows.failed = result.is_err();
            // A capture can reorder the counts while the user is choosing an app.
            // Keep Enter on the same app, or clear the cursor if it disappeared.
            let previous = std::mem::replace(&mut rows.apps, result.unwrap_or_default());
            let selected = rows
                .cursor
                .and_then(|cursor| rows.visible.get(cursor.row))
                .map(|&i| previous[i].name.as_str());
            rows.filter();
            let row = match selected {
                Some(name) => rows
                    .visible
                    .iter()
                    .position(|&i| rows.apps[i].name.eq_ignore_ascii_case(name)),
                None => (!rows.visible.is_empty()).then_some(0),
            };
            list.set_selected_index(row.map(IndexPath::new), window, cx);
            cx.notify();
        });
        true
    }
}

struct SourceList {
    owner: WeakEntity<ClipboardView>,
    language: LanguagePreference,
    current: Option<String>,
    apps: Vec<HistorySource>,
    visible: Vec<usize>,
    query: String,
    cursor: Option<IndexPath>,
    loading: bool,
    failed: bool,
}

impl SourceList {
    fn filter(&mut self) {
        self.visible.clear();
        let query = self.query.trim();
        self.visible
            .extend(self.apps.iter().enumerate().filter_map(|(index, app)| {
                (query.is_empty()
                    || app.name.to_lowercase().contains(query)
                    || query
                        .strip_suffix(".exe")
                        .is_some_and(|stem| app.name.eq_ignore_ascii_case(stem)))
                .then_some(index)
            }));
    }

    fn app(&self, index: IndexPath) -> Option<&HistorySource> {
        self.apps.get(*self.visible.get(index.row)?)
    }
}

impl ListDelegate for SourceList {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.visible.len()
    }

    fn loading(&self, _: &App) -> bool {
        self.loading
    }

    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.query = query.to_lowercase();
        self.filter();
        cx.notify();
        Task::ready(())
    }

    fn set_selected_index(
        &mut self,
        index: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.cursor = index;
    }

    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let Some(app) = self.cursor.and_then(|i| self.app(i)) else {
            return;
        };
        let _ = self.owner.update(cx, |view, cx| {
            view.select_source_app(
                Some(SourceAppFilter {
                    name: app.name.clone(),
                    icon: app.icon.clone(),
                }),
                window,
                cx,
            );
        });
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        let message = if self.failed {
            tr(
                self.language,
                "无法读取来源，请重新打开筛选",
                "Could not load sources. Reopen to retry.",
            )
        } else if self.apps.is_empty() {
            tr(
                self.language,
                "当前记录没有来源信息",
                "No sources in this view",
            )
        } else {
            tr(self.language, "没有匹配的应用", "No matching apps")
        };
        list_surface::search_empty(message).size_full()
    }

    fn render_item(
        &mut self,
        index: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let app = self.app(index)?;
        let selected = self
            .current
            .as_ref()
            .is_some_and(|current| current.eq_ignore_ascii_case(&app.name));
        Some(
            ListItem::new(index)
                .h(px(visual::CONTROL_HEIGHT))
                .my(px(visual::DROPDOWN_ROW_GAP / 2.))
                .w_full()
                .py_0()
                .px_2()
                .rounded(cx.theme().radius)
                .accessibility_label(format!("{} ({})", app.name, app.count))
                .confirmed(selected)
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .gap_2()
                        .child(presentation::app_icon(app.icon.as_deref(), rems(1.25)))
                        .child(div().flex_1().min_w_0().truncate().child(app.name.clone()))
                        .child(
                            div()
                                .flex_none()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(app.count.to_string()),
                        )
                        .when(selected, |row| {
                            row.child(
                                Icon::new(KitIcon::Check)
                                    .small()
                                    .text_color(cx.theme().primary),
                            )
                        }),
                ),
        )
    }
}

impl ClipboardView {
    pub(super) fn select_source_app(
        &mut self,
        source: Option<SourceAppFilter>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.source_picker.close();
        if self.todos_open
            || self.batch_pending
            || self.group_delete_pending
            || self.group_reorder_pending
            || self.card_drag_active(cx)
        {
            cx.notify();
            return;
        }
        self.close_history_menu(cx);
        self.close_hover_preview("source_changed", cx);
        if let Some(reload) = self.history.set_source_app(source) {
            self.cancel_sequence(cx);
            self.close_history_confirmation(window, cx);
            self.group_move_id = None;
            self.reset_selection();
            self.located = None;
            self.locate_id = None;
            self.located_matches.clear();
            self.scroll_to_top_generation = Some(self.history.generation);
            self.arm_history_query(reload, false, cx);
        }
        window.focus(&self.list_focus, cx);
        cx.notify();
    }

    pub(super) fn request_history_sources(&mut self, cx: &mut Context<Self>) {
        if !self.source_picker.is_open() {
            return;
        }
        self.source_picker.generation += 1;
        if !self.send(
            Command::HistorySources {
                // Choosing an app exits timeline location and resumes the typed search.
                search: self.search.read(cx).value().to_string(),
                favorite_only: self.history.favorite_only(),
                category: self.history.category(),
                group_id: self.history.group_id(),
                generation: self.source_picker.generation,
            },
            cx,
        ) {
            self.source_picker.close();
        }
    }

    fn toggle_source_picker(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !open {
            self.source_picker.close();
        } else if !self.todos_open && !self.batch_pending && !self.card_drag_active(cx) {
            self.close_history_menu(cx);
            self.close_hover_preview("source_picker", cx);
            let rows = SourceList {
                owner: cx.weak_entity(),
                language: self.language,
                current: self.history.source_app().map(str::to_owned),
                apps: Vec::new(),
                visible: Vec::new(),
                query: String::new(),
                cursor: None,
                loading: true,
                failed: false,
            };
            let list = cx.new(|cx| ListState::new(rows, window, cx).searchable(true));
            list.update(cx, |list, cx| list.focus(window, cx));
            self.source_picker.list = Some(list);
            self.request_history_sources(cx);
            window.defer(cx, |window, _| native_window::activate_for_input(window));
        }
        cx.notify();
    }

    pub(super) fn render_source_filter(
        &self,
        max_width: Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> (Pixels, Div) {
        let language = self.language;
        let label = tr(language, "按来源应用筛选", "Filter by source app");
        let clear = tr(language, "清除来源筛选", "Clear source filter");
        let height = px(visual::CONTROL_HEIGHT - visual::SPACE_1 * 2.);
        let clear_width = height - px(4.);
        let name = self.history.source_app();
        let ring = px(visual::BORDER_WIDTH);
        let trigger_height = if name.is_some() {
            height - ring * 2.
        } else {
            height
        };
        let trigger = Button::new("history-source-button")
            .ghost()
            .xsmall()
            .h(trigger_height)
            .min_w_0()
            .tooltip_placement(gpui_kit::component::Placement::Bottom);
        let (width, trigger) = if let Some(name) = name {
            let name = SharedString::from(name.to_owned());
            let icon_size = rems(1.);
            let chrome = icon_size.to_pixels(window.rem_size()) + clear_width + px(10.);
            // Keep the app icon and its separate clear target even without a label.
            let label_budget = (max_width - chrome - px(visual::SPACE_1)).min(px(88.));
            let show_label = label_budget >= rems(2.).to_pixels(window.rem_size());
            let width = if show_label {
                let text_width = visual::toolbar_text_width(
                    name.clone(),
                    visual::FILTER_LABEL_SIZE.to_pixels(window.rem_size()),
                    window,
                    cx,
                );
                chrome + px(visual::SPACE_1) + text_width.ceil().min(label_budget)
            } else {
                chrome
            };
            let trigger = trigger
                .w_full()
                .px(px(3.))
                .accessibility_label(format!("{label}: {name}"))
                .when(!self.source_picker.is_open(), |button| {
                    button.tooltip(name.clone())
                })
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .gap(px(visual::SPACE_1))
                        .child(presentation::app_icon(
                            self.history.source_app_icon(),
                            icon_size,
                        ))
                        .when(show_label, |row| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(cx.theme().primary)
                                    .text_size(visual::FILTER_LABEL_SIZE)
                                    .child(name),
                            )
                        }),
                );
            (width, trigger)
        } else {
            (
                height,
                trigger
                    .w(height)
                    .p_0()
                    .icon(Icon::new(KitIcon::Funnel).size(px(visual::ICON_SIZE)))
                    .accessibility_label(label)
                    .when(!self.source_picker.is_open(), |button| {
                        button.tooltip(label)
                    }),
            )
        };
        // Align the outer Kit ring with the search field, not the moving suffix button.
        let viewport = window.viewport_size();
        let inset = px(PAGE_PADDING) + ring;
        let search_width = viewport.width - inset * 2.;
        let gap = (px(visual::CONTROL_HEIGHT) - trigger_height) * 0.5 + ring + px(visual::SPACE_1);
        let owner = cx.weak_entity();
        let menu = Popover::new("history-source-popover")
            .anchor(Anchor::TopRight)
            .boundary(Bounds::new(
                point(inset, px(0.)),
                size(search_width, viewport.height),
            ))
            .offset(gap)
            .open(self.source_picker.is_open())
            .trigger_style(StyleRefinement::default().w_full())
            .w(search_width)
            .p_1()
            .trigger(trigger)
            .on_open_change(move |open, window, cx| {
                let _ = owner.update(cx, |view, cx| view.toggle_source_picker(*open, window, cx));
            })
            .when_some(self.source_picker.list.clone(), |menu, list| {
                menu.content(move |_, window, cx| {
                    let row_count = list.read(cx).delegate().apps.len().clamp(3, 8) as f32;
                    let height = window.rem_size() * 2. + px(1. + row_count * ROW_HEIGHT);
                    div()
                        .w_full()
                        .h(height.min(viewport.height - px(84.)))
                        .child(List::new(&list).search_placeholder(tr(
                            language,
                            "搜索来源应用",
                            "Search source apps",
                        )))
                })
            });
        let filter = h_flex()
            .flex_none()
            .w(width)
            .h(height)
            .child(div().flex_1().min_w_0().child(menu))
            .when(name.is_some(), |row| {
                row.rounded(cx.theme().radius)
                    .bg(cx.theme().primary.opacity(0.08))
                    .border_1()
                    .border_color(cx.theme().primary.opacity(0.35))
                    .child(
                        Button::new("history-source-clear")
                            .xsmall()
                            .ghost()
                            .w(clear_width)
                            .h(trigger_height)
                            .p_0()
                            .icon(Icon::new(KitIcon::X).text_color(cx.theme().primary))
                            .tooltip(clear)
                            .tooltip_placement(gpui_kit::component::Placement::Bottom)
                            .accessibility_label(clear)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.select_source_app(None, window, cx)
                            })),
                    )
            });
        (width, filter)
    }
}

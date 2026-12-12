mod details;

use self::details::{TodoCardDetails, render_todo_header};
use super::todo_drag::TodoDrag;
use super::todo_layout::MemoCardLayout;
use super::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::text::{TextView, TextViewState};

#[derive(Clone)]
pub(super) struct TodoDragSnapshot {
    title: SharedString,
    markdown: SharedString,
    pub(super) layout: MemoCardLayout,
    todo_status: TodoStatus,
    details: TodoCardDetails,
}

impl TodoDragSnapshot {
    pub(super) fn drag_surface(&self, id: i64, cx: &App) -> Div {
        self.surface(
            id,
            (!self.markdown.is_empty()).then(|| {
                TextView::markdown(("memo-drag-document", id as usize), self.markdown.clone())
            }),
            None,
            false,
            None,
            cx,
        )
    }

    fn surface(
        &self,
        id: i64,
        text: Option<TextView>,
        expanded_body: Option<Div>,
        selected: bool,
        controls: Option<(Checkbox, Option<Button>)>,
        cx: &App,
    ) -> Div {
        let layout = self.layout;
        let expanded = expanded_body.is_some();
        let font_size = f32::from(layout.font_size);
        let family = crate::fonts::resolve_card_family(&crate::design_system::active_fonts(cx));
        let has_title = !self.title.is_empty();
        let spacing = px(visual::card_spacing(layout.density));
        let body = text.map(|text| {
            let text = text
                .image_source(todo_asset_images::resolver(cx))
                .font_family(family.clone())
                .text_size(px(font_size))
                .line_height(relative(visual::COPY_LINE_HEIGHT))
                .selectable(expanded)
                .scrollable(expanded);
            let text = if expanded {
                text
            } else {
                let cap = layout.body_height(layout.max_row_height(), has_title);
                let lines =
                    (f32::from(cap) / (font_size * visual::COPY_LINE_HEIGHT)).ceil() as usize;
                // Card clicks expand the TODO rather than following embedded links.
                text.max_lines(lines).max_h(cap).link(|_, _| None)
            };
            expanded_body
                .unwrap_or_else(div)
                .when(expanded, |body| {
                    body.capture_any_mouse_up(|event, window, cx| {
                        if event.button == MouseButton::Left && !window.is_window_active() {
                            // Finish selection before activation can change window bounds.
                            window.defer(cx, |window, _| native_window::activate_for_input(window));
                        }
                    })
                })
                .flex_none()
                .min_w_0()
                .overflow_hidden()
                .child(text)
        });
        // A drag preview keeps the same text width and mark without actions.
        let dragging = controls.is_none();
        let (completion, preview) = controls.unwrap_or_else(|| {
            (
                completion_checkbox(id, self.todo_status).disabled(true),
                None,
            )
        });
        let content = div()
            .flex()
            .flex_col()
            .gap(spacing)
            .when(has_title, |content| {
                content.child(
                    div()
                        .h(layout.title_height())
                        .flex_none()
                        .min_w_0()
                        .truncate()
                        .font_family(family)
                        .text_size(px(font_size))
                        .line_height(relative(visual::COPY_LINE_HEIGHT))
                        .font_semibold()
                        .child(self.title.clone()),
                )
            })
            .children(body)
            .children(self.details.metadata(preview, cx));
        let content = div()
            .flex()
            .items_start()
            .gap(px(visual::SPACE_2))
            .child(
                div()
                    .min_h(layout.title_height())
                    .flex()
                    .items_center()
                    .child(completion),
            )
            .child(content.flex_1().min_w_0());
        div()
            .relative()
            .w_full()
            .p(px(visual::card_padding(layout.density)))
            .gap(spacing)
            .flex()
            .flex_col()
            .rounded(crate::card_radius::card_radius(cx))
            .overflow_hidden()
            .border(px(visual::BORDER_WIDTH))
            .border_color(if selected {
                cx.theme().list_active_border
            } else if self.details.pinned {
                cx.theme().primary.opacity(0.45)
            } else {
                crate::design_system::container_border(cx)
            })
            .bg(if dragging {
                cx.theme().popover
            } else if selected {
                cx.theme().list_active
            } else {
                cx.theme().colors.list
            })
            .child(content)
    }
}

#[derive(Default)]
struct MemoSource {
    revision: u64,
    title: SharedString,
    text: SharedString,
    markdown: SharedString,
    document: Option<Entity<TextViewState>>,
}

impl MemoSource {
    fn set_body(&mut self, text: &str, cx: &mut App) {
        self.text = text.into();
        self.markdown = todo_checklist::parser_source(text)
            .map_or_else(|| self.text.clone(), SharedString::from);
        if text.is_empty() {
            self.document = None;
        } else if let Some(document) = &self.document {
            document.update(cx, |document, cx| document.set_text(&self.markdown, cx));
        } else {
            self.document = Some(cx.new(|cx| TextViewState::markdown(&self.markdown, cx)));
        }
    }
}

pub(super) fn todo_empty(message: &str, cx: &App) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .px(px(visual::SPACE_6))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(visual::SPACE_3))
        .child(
            div()
                .size(px(48.))
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().muted)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::CircleCheck)
                        .size(px(visual::SPACE_6))
                        .text_color(cx.theme().muted_foreground),
                ),
        )
        .child(
            div()
                .max_w(px(320.))
                .text_size(px(visual::TEXT_BODY))
                .text_center()
                .line_height(relative(1.5))
                .text_color(cx.theme().muted_foreground)
                .child(message.to_owned()),
        )
}

impl ClipboardView {
    pub(super) fn close_memo_preview(&mut self, cx: &mut Context<Self>) -> bool {
        if self.memo_preview.take().is_none() {
            return false;
        }
        cx.notify();
        true
    }

    fn toggle_memo_preview(
        &mut self,
        id: i64,
        document: &Entity<TextViewState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.memo_preview == Some(id) {
            self.close_memo_preview(cx);
            window.focus(&self.list_focus, cx);
            return;
        }
        if !self.todos_open || self.card_drag_active(cx) || !document.read(cx).is_clamped() {
            return;
        }
        self.sync_todo_layout(window, cx);
        let Some(index) = self.todo_layout.borrow().selected_index(Some(id)) else {
            return;
        };
        self.memo_preview = Some(id);
        self.selected_todo = Some(id);
        self.todo_move_offsets.clear();
        self.todo_scroll
            .scroll_to_item(index, ScrollStrategy::Nearest);
        window.focus(&self.list_focus, cx);
        cx.notify();
    }

    fn todo_preview_control(
        &self,
        id: i64,
        document: &Entity<TextViewState>,
        expanded: bool,
        cx: &Context<Self>,
    ) -> Option<Button> {
        if !expanded {
            return None;
        }
        let document = document.clone();
        let (icon, label) = (
            IconName::ChevronUp,
            tr(self.language, "收起待办", "Collapse TODO"),
        );
        Some(
            Button::new(("todo-preview-toggle", id as usize))
                .ghost()
                .xsmall()
                .flex_none()
                .size(px(visual::METADATA_ROW_HEIGHT))
                .icon(Icon::new(icon).size(px(visual::ICON_SMALL)))
                .accessibility_label(label)
                .aria_expanded(expanded)
                .tooltip(label)
                .block_mouse_except_scroll()
                .on_click(cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    view.toggle_memo_preview(id, &document, window, cx);
                })),
        )
    }

    pub(super) fn render_todo_item(
        &self,
        index: usize,
        card_layout: MemoCardLayout,
        now: chrono::NaiveDateTime,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout = self.todo_layout.borrow();
        let Some(&source) = layout.sources.get(index) else {
            return div()
                .h(px(visual::CONTROL_HEIGHT_LARGE + visual::SPACE_6))
                .into_any_element();
        };
        let todo = &self.todos[source];
        let id = todo.id;
        let header = layout.section_header(index);
        let header_height = layout.header_height(index);
        let row_height = layout.sizes[index].height - header_height;
        let (from, to) = self.drag_motion.offsets(index, &layout.drag_offsets);
        drop(layout);

        let revision = self.todo_revision;
        let source = window.use_keyed_state(("memo-source", id as usize), cx, |_, cx| {
            let mut source = MemoSource {
                revision,
                title: todo.title.as_str().into(),
                ..Default::default()
            };
            source.set_body(&todo.text, cx);
            source
        });
        if source.read(cx).revision != revision {
            source.update(cx, |source, cx| {
                source.revision = revision;
                if source.title.as_ref() != todo.title.as_str() {
                    source.title = todo.title.as_str().into();
                }
                if source.text.as_ref() != todo.text.as_str() {
                    source.set_body(&todo.text, cx);
                }
            });
        }
        let source = source.read(cx);
        let document = source.document.as_ref();
        let snapshot = TodoDragSnapshot {
            title: source.title.clone(),
            markdown: source.markdown.clone(),
            layout: card_layout,
            todo_status: todo.status,
            details: TodoCardDetails::new(self, todo, now),
        };
        let expanded = document.is_some() && self.memo_preview == Some(id);
        let preview = document.and_then(|doc| self.todo_preview_control(id, doc, expanded, cx));
        let click_document = document.filter(|_| !expanded).cloned();
        let completion = self.render_todo_completion(id, todo.status, cx);
        let surface = snapshot.surface(
            id,
            document.map(|doc| {
                TextView::new(doc).on_link_click(|url, _, _, cx| {
                    if url.starts_with("https://") || url.starts_with("http://") {
                        cx.open_url(url);
                    }
                })
            }),
            expanded.then(|| {
                let layout = self.todo_layout.clone();
                div()
                    .h(card_layout.body_height(row_height, !snapshot.title.is_empty()))
                    .on_prepaint(move |bounds, _, _| {
                        layout.borrow_mut().expanded_body_bounds = Some(bounds);
                    })
            }),
            self.selected_todo == Some(id),
            Some((completion, preview)),
            cx,
        );
        let row = if expanded {
            Self::todo_row_frame(todo, card_layout, row_height, cx)
                .child(surface)
                .into_any_element()
        } else {
            self.render_todo_row(todo, snapshot, row_height, surface, click_document, cx)
        };
        let row = if from != 0. || to != 0. {
            visual::drag_yield(
                div().child(row),
                from,
                to,
                self.drag_motion.started,
                self.drag_motion.progress.clone(),
                cx,
            )
        } else if let Some(offset) = self.todo_move_offsets.get(&id).copied() {
            visual::reflow(
                div().child(row),
                offset,
                format!("todo-move-{}-{id}", self.todo_motion_revision),
                cx,
            )
        } else {
            row
        };
        if let Some((section, count)) = header {
            // It shares a virtual-list slot with the first card but not its transform.
            div()
                .flex()
                .flex_col()
                .w_full()
                .h(row_height + header_height)
                .child(render_todo_header(
                    section,
                    count,
                    header_height,
                    self.language,
                    cx,
                ))
                .child(row)
                .into_any_element()
        } else {
            row
        }
    }

    fn render_todo_row(
        &self,
        todo: &Todo,
        snapshot: TodoDragSnapshot,
        row_height: Pixels,
        surface: Div,
        document: Option<Entity<TextViewState>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = todo.id;
        let layout = snapshot.layout;
        let pending = self.todo_mutation_pending();
        let entity = cx.entity();
        let measured_size = Rc::new(Cell::new(size(px(0.), px(0.))));
        let drag = TodoDrag {
            id,
            snapshot,
            size: measured_size.clone(),
            native_preview: false,
        };
        let drag_enabled = !pending && self.todos_open;
        let measured_layout = self.todo_layout.clone();
        let list = self.list_surface.downgrade();
        Self::todo_row_frame(todo, layout, row_height, cx)
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .child(surface)
                    .on_prepaint(move |bounds, window, _| {
                        let height = (bounds.size.height
                            + px(2. * visual::card_spacing(layout.density)))
                        .min(layout.max_row_height());
                        measured_size.set(size(bounds.size.width + px(2. * PAGE_PADDING), height));
                        if measured_layout.borrow_mut().record_row_height(id, height) {
                            window.on_next_frame(move |_, cx| {
                                let _ = list.update(cx, |_, cx| cx.notify());
                            });
                        }
                    }),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered && !this.card_drag_active(cx) {
                    this.select_todo(id, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.prepare_memo_drag(id, cx);
                }),
            )
            .when_some(document, |row, document| {
                row.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.toggle_memo_preview(id, &document, window, cx);
                }))
            })
            .when(drag_enabled, |row| {
                row.cursor_grab()
                    .on_drag(drag, move |drag, offset, window, cx| {
                        let mut preview = drag.clone();
                        entity.update(cx, |this, cx| {
                            this.close_memo_preview(cx);
                            this.todo_drop_target = None;
                            this.todo_move_offsets.clear();
                            this.drag_motion.hovered = None;
                            this.start_card_drag_scroll(cx);
                            preview.native_preview = this.begin_card_drag(
                                external_drag::CardDrag::Todo(Rc::new(drag.clone())),
                                offset,
                                window,
                                cx,
                            );
                            cx.notify();
                        });
                        cx.new(|_| preview)
                    })
            })
            .when(self.todo_drag_source_id() == Some(id), |row| {
                row.opacity(0.)
            })
            .into_any_element()
    }

    fn render_todo_completion(&self, id: i64, status: TodoStatus, cx: &Context<Self>) -> Checkbox {
        completion_checkbox(id, status)
            .accessibility_label(tr(self.language, "完成待办", "Complete TODO"))
            .disabled(self.todo_mutation_pending() || self.todo_editor_unavailable())
            .on_change(cx.listener(move |view, checked, _, cx| {
                cx.stop_propagation();
                let next = if *checked {
                    TodoStatus::Done
                } else {
                    TodoStatus::Pending
                };
                view.set_todo_status(id, next, cx);
            }))
    }

    fn todo_row_frame(
        todo: &Todo,
        layout: MemoCardLayout,
        height: Pixels,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = todo.id;
        let owner = cx.weak_entity();
        div()
            .id(("todo-row", id as usize))
            .relative()
            .w_full()
            .h(height)
            .flex()
            .flex_col()
            // Keep a new estimate from letting a tall card paint over its neighbor.
            .overflow_hidden()
            .px(px(PAGE_PADDING))
            .py(px(visual::card_spacing(layout.density)))
            .on_mouse_down(
                MouseButton::Right,
                move |event: &MouseDownEvent, window, cx| {
                    if let Some(owner) = owner.upgrade() {
                        cx.stop_propagation();
                        Self::open_todo_menu(owner, id, event.position, window, cx);
                    }
                },
            )
    }
}

fn completion_checkbox(id: i64, status: TodoStatus) -> Checkbox {
    Checkbox::new(("todo-completion", id as usize))
        .checked(status.is_finished())
        // Do not start a card preview or drag from the checkbox; keep wheel scrolling.
        .block_mouse_except_scroll()
        .flex_none()
}

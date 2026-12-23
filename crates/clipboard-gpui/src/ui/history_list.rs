use super::*;

impl ClipboardView {
    pub(super) fn render_history_list(
        &mut self,
        empty: (gpui_kit::assets::IconName, &'static str),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("history-content")
            .relative()
            .child(self.list_viewport(cx))
            .key_context("HistoryList")
            .track_focus(&self.list_focus)
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<HistoryDrag>, _, cx| {
                    if this.external_drag.is_some() || event.drag(cx).batch_count > 0 {
                        return;
                    }
                    let y = event.event.position.y;
                    let over_favorites =
                        this.history_favorite_drop_at(event.drag(cx), event.event.position);
                    this.set_favorite_drop_hovered(over_favorites, cx);
                    let inside = event.bounds.contains(&event.event.position);
                    let direction = if !inside {
                        0
                    } else if y < event.bounds.top() + px(visual::DRAG_EDGE_ZONE) {
                        -1
                    } else if y > event.bounds.bottom() - px(visual::DRAG_EDGE_ZONE) {
                        1
                    } else {
                        0
                    };
                    let target = if inside && this.valid_drag(event.drag(cx)) {
                        this.history_drag_target(
                            event.drag(cx),
                            event.bounds.top(),
                            Point::new(
                                event.event.position.x - event.bounds.left(),
                                event.event.position.y,
                            ),
                        )
                    } else {
                        this.drag_motion.hovered = None;
                        None
                    };
                    if target.is_none() {
                        this.clear_masonry_drag_preview();
                    }
                    if this.card_drag_direction != direction || this.drop_target != target {
                        this.card_drag_direction = direction;
                        this.drop_target = target;
                        cx.notify();
                    }
                }),
            )
            .on_drop(cx.listener(|this, drag: &HistoryDrag, _, cx| {
                if this.external_drag.is_none() {
                    this.drop_history_card(drag, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Next, _, cx| {
                this.select(1, ScrollStrategy::Nearest, cx);
            }))
            .on_action(cx.listener(|this, _: &Previous, window, cx| {
                this.select_previous_or_focus_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousCategory, window, cx| {
                this.select_adjacent_category(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextCategory, window, cx| {
                this.select_adjacent_category(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousGroup, window, cx| {
                this.select_adjacent_group(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextGroup, window, cx| {
                this.select_adjacent_group(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &First, _, cx| {
                this.select_index(0, ScrollStrategy::Top, cx);
            }))
            .on_action(cx.listener(|this, _: &Last, _, cx| {
                this.select_index(usize::MAX, ScrollStrategy::Bottom, cx);
            }))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| {
                this.select(-this.page_step(), ScrollStrategy::Top, cx);
            }))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| {
                this.select(this.page_step(), ScrollStrategy::Top, cx);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.batch_mode
                    && event.keystroke.key == "space"
                    && event.keystroke.modifiers == gpui_kit::Modifiers::default()
                {
                    cx.stop_propagation();
                    if !event.is_held {
                        this.toggle_focused_batch_mark(window, cx);
                    }
                    return;
                }
                // 多选快捷键为可改偏好，不做静态绑定；与偏好串匹配才进多选。
                if event.is_held || this.batch_hotkey.value.trim().is_empty() {
                    return;
                }
                let shift_down = event.keystroke.modifiers.shift || input::shift_pressed();
                if shortcut_from_keystroke(&event.keystroke, shift_down, false).is_ok_and(
                    |shortcut| shortcut.eq_ignore_ascii_case(this.batch_hotkey.value.trim()),
                ) {
                    cx.stop_propagation();
                    this.toggle_batch_mode(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ActivateSelected, window, cx| {
                if !this.batch_mode
                    && let Some(id) = this.history.selected
                {
                    this.activate_row(id, false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PastePlainTextSelected, window, cx| {
                if !this.batch_mode
                    && let Some(id) = this.history.selected
                {
                    this.copy_or_paste_plain_text(id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PasteSelected, window, cx| {
                if !this.batch_mode
                    && let Some(id) = this.history.selected
                {
                    this.paste_selected(id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &DeleteSelected, window, cx| {
                if !this.batch_mode
                    && let Some(id) = this.history.selected
                {
                    this.request_delete_item(id, window, cx);
                }
            }))
            .when(self.history.items.is_empty(), |container| {
                let (empty_icon, empty_message) = empty;
                container.child(
                    list_surface::list_empty(empty_icon, empty_message)
                        .size_full()
                        .when(self.history_reply_missed, |empty| {
                            empty.child(
                                Button::new("history-retry")
                                    .small()
                                    .outline()
                                    .label(tr(self.language, "重试", "Retry"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reload_current_history(cx);
                                        cx.notify();
                                    })),
                            )
                        }),
                )
            })
            .when(!self.history.items.is_empty(), |container| {
                let list = if self.display.value.layout_mode
                    == clipboard_core::preferences::HistoryLayoutMode::Masonry
                {
                    self.render_masonry_view(window, cx)
                } else {
                    v_virtual_list(
                        cx.entity().clone(),
                        "history-virtual-list",
                        self.row_sizes.clone(),
                        |this, visible, window, cx| {
                            this.update_history_visible_range(visible.clone(), window, cx);
                            visible
                                .map(|index| this.render_row(index, window, cx))
                                .collect()
                        },
                    )
                    .track_scroll(&self.scroll)
                    .size_full()
                    .into_any_element()
                };
                container.child(
                    div()
                        .relative()
                        .size_full()
                        .child(list)
                        .child(self.list_scrollbar(cx))
                        .on_scroll(cx.listener(|this, _, _, cx| {
                            this.scroll_to_top_task = None;
                            this.close_hover_preview("history_scrolled", cx);
                        }))
                        .when(
                            show_history_scroll_to_top(
                                self.scroll.offset().y,
                                self.scroll.max_offset().y,
                                self.scroll.bounds().size.height,
                            ) || self.scroll_top_position.is_pressed(),
                            |container| {
                                container.child(self.render_floating_action(
                                    super::history_scroll_top::FloatingAction::ScrollTop,
                                    cx,
                                ))
                            },
                        ),
                )
            })
    }

    pub(super) fn ensure_masonry_layout(&mut self, available_width: Pixels) {
        if available_width <= px(0.) {
            return;
        }
        let width = available_width;
        let mode = self.display.value.layout_mode;
        let density = self.display.value.card_density;
        let columns = self.display.value.masonry_columns;
        let source = std::rc::Rc::clone(&self.row_sizes);
        if !self
            .history_masonry
            .needs_rebuild(&source, width, density, mode, columns)
        {
            return;
        }
        let card_width = history_masonry::Layout::card_width_for(width, density, mode, columns);
        let masonry_sizes = self.history_layout.masonry_sizes(
            &self.history.items,
            &self.row_sizes,
            card_width,
            self.history.favorite_only(),
            &self.translation,
        );
        self.history_masonry
            .rebuild_cached(&masonry_sizes, source, width, density, mode, columns);
    }

    fn render_masonry_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let width = self
            .scroll
            .bounds()
            .size
            .width
            .max(window.viewport_size().width)
            .max(px(1.));
        self.ensure_masonry_layout(width);
        let scroll_y = -self.scroll.offset().y;
        let viewport_height = self.scroll.bounds().size.height;
        if let Some(range) = self
            .history_masonry
            .visible_range(scroll_y, viewport_height)
        {
            self.update_history_visible_range(range, window, cx);
        }
        let placements = self
            .history_masonry
            .placements_in_view(scroll_y, viewport_height);
        let total_height = self.history_masonry.total_height();
        let cards = placements.into_iter().map(|placement| {
            let id = self
                .history
                .items
                .get(placement.index)
                .and_then(Option::as_ref)
                .map(|item| item.id);
            let card = self.render_row_with_height(placement.index, placement.height, window, cx);
            let card = if let Some((id, offset)) = id.and_then(|id| {
                self.masonry_drag_offsets
                    .get(&id)
                    .copied()
                    .map(|offset| (id, offset))
            }) {
                visual::reflow_to_2d(
                    card,
                    Point::new(0., 0.),
                    offset,
                    format!("masonry-drag-{}-{id}", self.masonry_drag_preview_revision),
                    cx,
                )
            } else if let Some((id, offset)) = id.and_then(|id| {
                self.masonry_reorder_offsets
                    .get(&id)
                    .copied()
                    .map(|offset| (id, offset))
            }) {
                visual::reflow_2d(
                    card,
                    offset,
                    format!("masonry-reorder-{}-{id}", self.feedback_revision),
                    cx,
                )
            } else {
                card
            };
            div()
                .absolute()
                .left(self.history_masonry.column_left(placement))
                .top(placement.top)
                .w(placement.width)
                .h(placement.height)
                .child(card)
        });
        div()
            .id("history-masonry-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(div().relative().w_full().h(total_height).children(cards))
            .into_any_element()
    }
}

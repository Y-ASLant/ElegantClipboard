use super::*;

impl ClipboardView {
    pub(super) fn handle_history_space(
        &mut self,
        is_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_held || self.search.read(cx).is_composing() || self.editor.id.is_some() {
            return;
        }
        if self.batch_mode {
            self.toggle_focused_batch_mark(window, cx);
        } else if self.active_overlay().is_none()
            && !self.card_drag_active(cx)
            && (self.detail.is_open() || self.can_open_detail())
        {
            self.toggle_detail(window, cx);
        }
    }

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
                    let bounds = this.scroll.bounds();
                    let inside = bounds.contains(&event.event.position);
                    let direction = if !inside {
                        0
                    } else if y < bounds.top() + px(visual::DRAG_EDGE_ZONE) {
                        -1
                    } else if y > bounds.bottom() - px(visual::DRAG_EDGE_ZONE) {
                        1
                    } else {
                        0
                    };
                    let target = if inside && this.valid_drag(event.drag(cx)) {
                        this.history_drag_target(
                            event.drag(cx),
                            bounds.top(),
                            Point::new(event.event.position.x - bounds.left(), y),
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
                // Only bare Space belongs to the list. Modified chords still
                // use the user's batch shortcut, including Ctrl+Space.
                if event.keystroke.key == "space"
                    && event.keystroke.modifiers == gpui_kit::Modifiers::default()
                {
                    if this.list_focus.is_focused(window)
                        && !window.default_prevented()
                        && !event.prefer_character_input
                        && !event.keystroke.is_ime_in_progress()
                    {
                        cx.stop_propagation();
                        this.handle_history_space(event.is_held, window, cx);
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

    fn render_masonry_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scroll_y = -self.scroll.offset().y;
        let viewport_height = self.scroll.bounds().size.height;
        let placements = self
            .history_masonry
            .placements_in_view(scroll_y, viewport_height);
        if let Some((first, last)) = placements.first().zip(placements.last()) {
            self.update_history_visible_range(first.index..last.index + 1, window, cx);
        }
        let total_height = self.history_masonry.scroll_height(viewport_height);
        let cards = placements.into_iter().map(|placement| {
            let id = self
                .history
                .items
                .get(placement.index)
                .and_then(Option::as_ref)
                .map(|item| item.id);
            let card = self.render_row_with_height(placement.index, placement.height, window, cx);
            let card = if let Some((from, to, started, progress)) =
                id.and_then(|id| self.masonry_drag_motion.offset(id))
            {
                visual::drag_yield_2d(card, from, to, started, progress, cx)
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

use super::*;

impl ClipboardView {
    pub(super) fn render_history_list(
        &self,
        empty: (gpui_kit::assets::IconName, &'static str),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let viewport = self.drag_viewport.clone();
        div()
            .id("history-content")
            .relative()
            .child(
                canvas(
                    move |bounds, _, _| viewport.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .key_context("HistoryList")
            .track_focus(&self.list_focus)
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<HistoryDrag>, _, cx| {
                    if this.external_drag.is_some() {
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
                        this.history_drag_target(event.drag(cx), event.bounds.top(), y)
                    } else {
                        this.drag_motion.hovered = None;
                        None
                    };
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
                    div()
                        .size_full()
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
                                    Icon::new(empty_icon)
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
                                .child(empty_message),
                        )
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
                let owner = cx.entity().downgrade();
                container.child(
                    div()
                        .relative()
                        .size_full()
                        .child(
                            canvas(
                                move |bounds, window, _| {
                                    let owner = owner.clone();
                                    window.on_mouse_event(
                                        move |event: &ScrollEvent, phase, window, cx| {
                                            if phase != DispatchPhase::Capture
                                                || event.modifiers.control
                                            {
                                                return;
                                            }
                                            if !bounds.contains(&window.mouse_position()) {
                                                return;
                                            }
                                            let _ = owner.update(cx, |this, cx| {
                                                this.handle_history_scroll_wheel(event, window, cx);
                                            });
                                        },
                                    );
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                        .child(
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
                            .size_full(),
                        )
                        .child(
                            div()
                                .id("history-scrollbar-rail")
                                .absolute()
                                .right_0()
                                .top_0()
                                .bottom_0()
                                .w(px(visual::SCROLLBAR_RAIL_WIDTH))
                                .when(self.scroll.max_offset().y > px(0.), |rail| {
                                    rail.block_mouse_except_scroll()
                                })
                                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                    if *hovered && this.scroll.max_offset().y > px(0.) {
                                        this.close_hover_preview("scrollbar_hovered", cx);
                                    }
                                }))
                                .vertical_scrollbar(&self.scroll),
                        )
                        .on_scroll(cx.listener(|this, _, _, cx| {
                            this.scroll_to_top_task = None;
                            this.close_hover_preview("history_scrolled", cx);
                            cx.notify();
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
}

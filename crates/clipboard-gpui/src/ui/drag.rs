use super::*;

impl ClipboardView {
    pub(super) fn apply_reordered(
        &mut self,
        from: i64,
        generation: u64,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.reorder_pending = false;
        self.drop_target = None;
        self.card_drag_direction = 0;
        match result {
            Ok(()) if generation == self.history.generation => {
                self.feedback_revision += 1;
                self.reorder_offsets.clear();
                if self.display.value.layout_mode
                    == clipboard_core::preferences::HistoryLayoutMode::Masonry
                {
                    let offsets = self
                        .history
                        .items
                        .loaded()
                        .filter_map(|(index, item)| {
                            let before = self.masonry_reorder_before.get(&item.id)?;
                            let after = self.history_masonry.origin(index)? + self.scroll.offset();
                            let painted = self.masonry_drag_motion.painted_offset(item.id);
                            let offset = Point::new(
                                f32::from(before.x - after.x) + painted.x,
                                f32::from(before.y - after.y) + painted.y,
                            );
                            (offset != Point::default()).then_some((item.id, offset))
                        })
                        .collect();
                    self.masonry_drag_motion.land(offsets);
                } else {
                    for (index, item) in self.history.items.loaded() {
                        if let Some(old_top) = self.reorder_before.get(&item.id) {
                            let offset = old_top - f32::from(self.row_offsets[index]);
                            if offset != 0. {
                                self.reorder_offsets.insert(item.id, offset);
                            }
                        }
                    }
                }
                if self.history.item_index(from).is_some() {
                    self.history.selected = Some(from);
                }
                if !self.reorder_offsets.is_empty() {
                    self.feedback_task = Some(cx.spawn(async move |view, cx| {
                        cx.background_executor()
                            .timer(visual::DRAG_MOTION_DURATION)
                            .await;
                        let _ = view.update(cx, |this, cx| {
                            this.reorder_offsets.clear();
                            cx.notify();
                        });
                    }));
                }
                self.is_error = false;
            }
            Ok(()) => {
                self.clear_masonry_drag_preview();
                self.set_feedback_message(
                    tr(
                        self.language,
                        "顺序已保存，但当前列表已切换",
                        "The order was saved, but the list has changed.",
                    )
                    .into(),
                );
                self.is_error = false;
            }
            Err(error) => {
                self.clear_masonry_drag_preview();
                self.set_feedback_message(error);
                self.is_error = true;
            }
        }
        self.reorder_before.clear();
        self.masonry_reorder_before.clear();
        true
    }
    pub(super) fn valid_drag(&self, drag: &HistoryDrag) -> bool {
        !self.todos_open
            && !self.reorder_pending
            && !self.history.loading
            && !self.batch_pending
            && self.batch_mode == (drag.batch_count > 0)
            && (!self.batch_mode
                || (drag.batch_count == self.selected_ids.len()
                    && self.selected_ids.contains(&drag.id)))
            && drag.generation == self.history.generation
            && drag.favorite_only == self.history.favorite_only()
            && drag.group_id == self.history.group_id()
            && self
                .history
                .items
                .get(drag.card.card_index)
                .and_then(Option::as_ref)
                .is_some_and(|item| {
                    item.id == drag.id && item.pinned_in(drag.favorite_only) == drag.pinned
                })
    }

    pub(super) fn favorite_history_drag_active(&self, cx: &App) -> bool {
        !self.batch_mode
            && (self.active_history_drag().is_some()
                || (self.history_drag_uses_gpui && cx.has_active_drag()))
    }

    pub(super) fn history_favorite_drop_at(
        &self,
        drag: &HistoryDrag,
        pointer: Point<Pixels>,
    ) -> bool {
        self.favorite_target_at(pointer) && self.valid_drag(drag)
    }

    fn favorite_target_at(&self, pointer: Point<Pixels>) -> bool {
        self.favorite_drop.contains(pointer)
            && !self.batch_mode
            && self.group_move_id.is_none()
            && self.locate_progress().is_none_or(|(_, total)| total <= 1)
    }

    pub(super) fn release_history_press(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = &mut self.external_drag {
            session.release_in_panel(position);
            return;
        }
        // Windows can coalesce all moves between pressing a row and releasing
        // over the toolbar. A real drag already consumed this press in on_drag.
        if let Some((id, generation)) = self.history_press.take()
            && self.favorite_target_at(position)
            && !self.todos_open
            && !self.history.loading
            && !self.batch_pending
            && !self.reorder_pending
            && self.history.generation == generation
            && self.history.item_index(id).is_some()
        {
            self.commit_favorite_drop(id, cx);
        }
    }

    pub(super) fn set_favorite_drop_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.favorite_drop.hovered.replace(hovered) != hovered {
            self.list_chrome.update(cx, |_, cx| cx.notify());
            if self.external_drag.is_some()
                && let Some(popup) = self.drag_preview_window
            {
                let _ = popup.update(cx, |_, _, cx| cx.notify());
            }
        }
    }

    pub(super) fn drop_history_favorite_at(
        &mut self,
        drag: &HistoryDrag,
        pointer: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.history_favorite_drop_at(drag, pointer) {
            return false;
        }
        self.commit_favorite_drop(drag.id, cx);
        true
    }

    fn commit_favorite_drop(&mut self, id: i64, cx: &mut Context<Self>) {
        self.favorite_drop.hovered.set(false);
        if self.send(
            Command::SetFavorite {
                id,
                favorite: !self.history.favorite_only(),
            },
            cx,
        ) {
            self.start_favorite_flash(id, cx);
        }
        cx.notify();
    }

    pub(super) fn clear_masonry_drag_preview(&mut self) {
        self.masonry_drag_motion.clear();
    }

    fn masonry_drag_target(&mut self, source: usize, pointer: Point<Pixels>) -> Option<DropTarget> {
        let layout = &self.history_masonry;
        let items = &self.history.items;
        let hit = layout.target_at(pointer).and_then(|(index, after)| {
            Some((
                index,
                DropTarget {
                    id: items.id_at(index)?,
                    after,
                },
            ))
        });
        let favorites = self.history.favorite_only();
        let source_item = items.get(source)?.as_ref()?;
        let source_pinned = source_item.pinned_in(favorites);
        let target_pinned = hit
            .and_then(|(index, _)| items.get(index)?.as_ref())
            .map_or(source_pinned, |item| item.pinned_in(favorites));
        let movement = hit.and_then(|(index, target)| {
            DragPlacement::new(source, index, target.after).or_else(|| {
                // Dropping immediately across a pin boundary changes height
                // even if the source stays at the same absolute index.
                (source_pinned != target_pinned).then_some(DragPlacement {
                    source,
                    insertion: source,
                })
            })
        });
        self.masonry_drag_motion
            .preview(movement, target_pinned, |placement| {
                let source_height = if source_pinned == target_pinned {
                    self.row_sizes[source].height
                } else {
                    self.history_layout
                        .height_after_pin(source_item, target_pinned)
                };
                let loaded_end = items.loaded().next_back().map_or(0, |(index, _)| index + 1);
                layout
                    .preview_offsets(placement, source_height, loaded_end)
                    .filter_map(|(index, offset)| {
                        items.get(index)?.as_ref().map(|item| (item.id, offset))
                    })
                    .collect()
            });
        hit.map(|(_, target)| target)
    }

    pub(super) fn history_drag_target(
        &mut self,
        drag: &HistoryDrag,
        viewport_top: Pixels,
        pointer: Point<Pixels>,
    ) -> Option<DropTarget> {
        if drag.batch_count > 0 || !self.valid_drag(drag) {
            return None;
        }
        let source = drag.card.card_index;
        let content_y = pointer.y - viewport_top - self.scroll.offset().y;
        if self.display.value.layout_mode == clipboard_core::preferences::HistoryLayoutMode::Masonry
        {
            return self.masonry_drag_target(source, point(pointer.x, content_y));
        }
        let items = &self.history.items;
        self.drag_motion.hover_target(
            source,
            |index| {
                items
                    .get(index)
                    .and_then(Option::as_ref)
                    .map(|item| (item.id, item.pinned_in(drag.favorite_only)))
            },
            &self.row_offsets,
            content_y,
            self.drop_target,
        )
    }

    fn commit_history_reorder(
        &mut self,
        drag: &HistoryDrag,
        target: DropTarget,
        cx: &mut Context<Self>,
    ) {
        if !self.send(
            Command::Reorder {
                from: drag.id,
                to: target.id,
                after: target.after,
                favorite_only: drag.favorite_only,
                group_id: drag.group_id,
                generation: drag.generation,
            },
            cx,
        ) {
            self.clear_masonry_drag_preview();
            return;
        }
        if self.display.value.layout_mode == clipboard_core::preferences::HistoryLayoutMode::List {
            self.drag_motion.update(
                Some((drag.id, target)),
                |id| self.history.item_index(id),
                &self.row_offsets,
            );
            let placement = self.drag_motion.to;
            self.reorder_before.clear();
            self.reorder_before
                .extend(self.history.items.loaded().map(|(index, item)| {
                    let shift = placement.map_or(0., |p| p.shift(index, &self.row_offsets));
                    (item.id, f32::from(self.row_offsets[index]) + shift)
                }));
        } else if crate::design_system::motion_enabled(cx) {
            let scroll = self.scroll.offset();
            self.masonry_reorder_before
                .extend(self.history.items.loaded().filter_map(|(index, item)| {
                    self.history_masonry
                        .origin(index)
                        .map(|origin| (item.id, origin + scroll))
                }));
        }
        self.reorder_pending = true;
        self.drop_target = Some(target);
    }

    pub(super) fn drop_history_card(&mut self, drag: &HistoryDrag, cx: &mut Context<Self>) {
        if self.native_drag_active() || drag.batch_count > 0 {
            return;
        }
        self.favorite_drop.hovered.set(false);
        self.card_drag_direction = 0;
        let target = self.drop_target.take();
        if !self.valid_drag(drag) {
            self.set_feedback_message(
                tr(
                    self.language,
                    "列表已变化，请重新拖动",
                    "The list changed; drag again.",
                )
                .into(),
            );
            self.is_error = true;
        } else if let Some(target) = target
            && target.id != drag.id
        {
            self.commit_history_reorder(drag, target, cx);
        }
        if !self.reorder_pending {
            self.clear_masonry_drag_preview();
        }
        cx.notify();
    }

    pub(super) fn start_card_drag_scroll(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.card_drag_direction = 0;
        let main = window.window_handle();
        self.card_drag_scroll_task = Some(cx.spawn(async move |view, cx| {
            let mut ticks = 0usize;
            let mut scroll_target = None;
            loop {
                cx.background_executor()
                    .timer(visual::DRAG_SCROLL_INTERVAL)
                    .await;
                let Ok(active) = update_clipboard_window(&view, main, cx, |this, window, cx| {
                    if !this.card_drag_active(cx) {
                        if std::mem::take(&mut this.history_drag_uses_gpui) {
                            this.favorite_drop.hovered.set(false);
                            cx.notify();
                        }
                        this.card_drag_direction = 0;
                        if !this.reorder_pending {
                            this.drop_target = None;
                            this.clear_masonry_drag_preview();
                        }
                        this.list_surface.update(cx, |_, cx| cx.notify());
                        return false;
                    }
                    if this.batch_mode || this.native_drag_active() || this.card_drag_direction == 0
                    {
                        ticks = 0;
                        scroll_target = None;
                        return true;
                    }
                    ticks += 1;
                    if !ticks.is_multiple_of(visual::HISTORY_DRAG_SCROLL_TICKS) {
                        return true;
                    }
                    if this.todos_open {
                        this.scroll_todo_drag(cx);
                        return true;
                    }
                    if this.display.value.layout_mode
                        == clipboard_core::preferences::HistoryLayoutMode::Masonry
                    {
                        let viewport = this.scroll.bounds();
                        let offset = this.scroll.offset();
                        let step = px(visual::DRAG_EDGE_ZONE) * f32::from(this.card_drag_direction);
                        let limit =
                            (this.history_content_height() - viewport.size.height).max(px(0.));
                        let y = (offset.y - step).clamp(-limit, px(0.));
                        if y != offset.y {
                            let next = point(offset.x, y);
                            this.scroll.set_offset(next);
                            // The native loop samples the real pointer itself; GPUI's
                            // fallback needs a fresh target even if the mouse didn't move.
                            if this.external_drag.is_none()
                                && let Some(source) = this
                                    .drag_source_id()
                                    .and_then(|id| this.history.item_index(id))
                            {
                                let pointer = window.mouse_position() - viewport.origin - next;
                                this.drop_target = this.masonry_drag_target(source, pointer);
                            }
                            this.list_surface.update(cx, |_, cx| cx.notify());
                        }
                        return true;
                    }
                    let current = scroll_target.unwrap_or_else(|| {
                        history_top_row(&this.row_offsets, this.scroll.offset().y).0
                    });
                    let next = next_drag_scroll_index(
                        current,
                        this.history.items.len(),
                        this.card_drag_direction,
                    );
                    if next != current {
                        scroll_target = Some(next);
                        this.scroll_to_row(next);
                    }
                    let target = drag_edge_target_index(
                        next,
                        this.history.items.len(),
                        this.page_step().max(1) as usize,
                        this.card_drag_direction,
                    )
                    .and_then(|index| this.history.items.get(index))
                    .and_then(Option::as_ref)
                    .and_then(|target| {
                        let source = if let Some(drag) = this.active_history_drag() {
                            if !this.valid_drag(drag) {
                                return None;
                            }
                            this.history.items.get(drag.card.card_index)?.as_ref()?
                        } else {
                            this.drag_source_id().and_then(|id| {
                                this.history
                                    .items
                                    .loaded()
                                    .find_map(|(_, item)| (item.id == id).then_some(item))
                            })?
                        };
                        let favorites = this.history.favorite_only();
                        (source.id != target.id
                            && source.pinned_in(favorites) == target.pinned_in(favorites))
                        .then_some(DropTarget {
                            id: target.id,
                            after: this.card_drag_direction > 0,
                        })
                    })
                    .or(this.drop_target);
                    if next != current || this.drop_target != target {
                        this.drop_target = target;
                        this.list_surface.update(cx, |_, cx| cx.notify());
                    }
                    true
                }) else {
                    break;
                };
                if !active {
                    break;
                }
            }
        }));
    }
}

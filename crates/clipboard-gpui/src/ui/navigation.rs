pub(super) const HISTORY_REPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

use super::*;
use clipboard_core::HISTORY_PAGE_ROWS;
use std::ops::Range;

pub(super) fn history_top_row(offsets: &[Pixels], scroll_y: Pixels) -> (usize, Pixels) {
    let top = -scroll_y;
    let index = offsets
        .partition_point(|offset| *offset <= top)
        .saturating_sub(1);
    (
        index.min(offsets.len().saturating_sub(2)),
        top - offsets[index],
    )
}

/// One mouse-wheel notch moves farther than a few dozen pixels, so a small
/// fixed threshold covers the last row's source badge on the first tick.
/// Show the control only after the first screen has left and another screen
/// remains below.
pub(super) fn show_history_scroll_to_top(
    offset_y: Pixels,
    max_offset_y: Pixels,
    viewport_height: Pixels,
) -> bool {
    let scrolled = -offset_y;
    viewport_height > px(0.) && max_offset_y > viewport_height && scrolled > viewport_height
}

/// Page loads and reflow can move the viewport between frames. Apply only the
/// remaining fraction of the cubic easing curve to the corrected offset.
fn advance_to_top(scroll: &ScrollHandle, previous: Duration, remaining: Duration) -> bool {
    let current = scroll.offset();
    let y = current.y * remaining.div_duration_f32(previous).powi(3);
    scroll.set_offset(point(current.x, y));
    y < px(0.)
}

/// Scroll distance that centres row `index` in the viewport without leaving the list.
pub(super) fn centered_row_scroll(
    offsets: &[Pixels],
    index: usize,
    viewport_height: Pixels,
) -> Option<Pixels> {
    let top = *offsets.get(index)?;
    let bottom = *offsets.get(index + 1)?;
    let slack = (viewport_height - (bottom - top)).max(px(0.));
    let furthest = (*offsets.last()? - viewport_height).max(px(0.));
    Some((top - slack * 0.5).max(px(0.)).min(furthest))
}
/// Rows of lookahead beyond the visible edge before a page fetch triggers.
const HISTORY_PREFETCH_ROWS: usize = 32;

impl ClipboardView {
    /// Fetch every grid page intersecting the visible window that still has
    /// unloaded slots. `pending_pages` deduplicates in-flight requests; it is
    /// scoped to the view generation because slots reset when the view swaps.
    pub(super) fn request_history_pages(&mut self, cx: &mut Context<Self>) {
        if !self.history.can_page() {
            return;
        }
        // Read the settled scroll geometry, not the renderer's measurement row.
        let visible = self.visible_history_rows();
        if visible.is_empty() {
            return;
        }
        let total = self.history.items.len();
        let generation = self.history.generation;
        if self.paging_generation != generation {
            self.paging_generation = generation;
            self.pending_pages.clear();
        }
        let first = visible.start.saturating_sub(HISTORY_PREFETCH_ROWS);
        let last = visible.end.saturating_add(HISTORY_PREFETCH_ROWS).min(total);
        if first >= last {
            return;
        }
        self.history.items.watch(first..last);
        for page in (first / HISTORY_PAGE_ROWS)..=(last - 1) / HISTORY_PAGE_ROWS {
            if self.pending_pages.contains(&page) {
                continue;
            }
            let start = page * HISTORY_PAGE_ROWS;
            let end = ((page + 1) * HISTORY_PAGE_ROWS).min(total);
            if !self.history.items.wants_page(start) {
                break;
            }
            if self.drag_snapshots.has_page(start, generation)
                || self.history.items.loaded_range(start..end).count() == end - start
            {
                continue;
            }
            if self.send(
                Command::Query {
                    search: self.row_search.to_string(),
                    source_app: self.history.source_app().map(str::to_owned),
                    limit: (end - start) as i64,
                    offset: start as i64,
                    favorite_only: self.history.favorite_only(),
                    category: self.history.category(),
                    group_id: self.history.group_id(),
                    generation,
                },
                cx,
            ) {
                self.pending_pages.insert(page);
            }
        }
    }

    /// A reply covering `[offset, offset + len)` retired those page requests.
    pub(super) fn retire_history_pages(&mut self, offset: usize, len: usize) {
        let last_page = offset.saturating_add(len.saturating_sub(1)) / HISTORY_PAGE_ROWS;
        for page in offset / HISTORY_PAGE_ROWS..=last_page {
            self.pending_pages.remove(&page);
        }
    }

    pub(super) fn query(&mut self, cx: &mut Context<Self>) -> bool {
        let generation = self.history.generation;
        let group_id = self.history.group_id();
        let command = if let Some(id) = self.locate_id.filter(|id| Some(*id) == self.located) {
            Command::LocateInTimeline {
                id,
                group_id,
                generation,
            }
        } else {
            Command::Query {
                search: self.history_search.to_string(),
                source_app: self.history.source_app().map(str::to_owned),
                limit: HISTORY_PAGE_ROWS as i64,
                offset: 0,
                favorite_only: self.history.favorite_only(),
                category: self.history.category(),
                group_id,
                generation,
            }
        };
        if !self.send(command, cx) {
            self.history.fail_query(generation);
            self.history_reply_missed = true;
            return false;
        }
        self.history_reply_missed = false;
        true
    }

    pub(super) fn history_needs_reload(&self) -> bool {
        self.history.loading || self.history_reply_missed
    }

    /// Send the query for `reload`, then end loading if that generation never replies.
    /// Search passes `debounce` so a burst of keystrokes shares one request.
    pub(super) fn arm_history_query(
        &mut self,
        reload: HistoryReload,
        debounce: bool,
        cx: &mut Context<Self>,
    ) {
        self.source_picker.close();
        let generation = reload.generation();
        self.history_search = self.effective_history_search(cx);
        if !self.history.loading {
            self.history_snapshot_applied(cx);
        }
        if !debounce {
            if self.query(cx) {
                self.arm_history_reply_timeout(generation, cx);
            } else {
                self.pending_pages.clear();
            }
            return;
        }
        self.history_load_task = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let sent = view
                .update(cx, |this, cx| {
                    if this.history.generation != generation || !this.history.loading {
                        return false;
                    }
                    this.query(cx)
                })
                .unwrap_or(false);
            if !sent {
                return;
            }
            cx.background_executor().timer(HISTORY_REPLY_TIMEOUT).await;
            let _ = view.update(cx, |this, cx| this.fail_unanswered_history(generation, cx));
        }));
    }

    pub(super) fn reload_current_history(&mut self, cx: &mut Context<Self>) {
        let generation = self.history.generation;
        self.history_search = self.effective_history_search(cx);
        if self.query(cx) {
            self.arm_history_reply_timeout(generation, cx);
        }
    }

    fn arm_history_reply_timeout(&mut self, generation: u64, cx: &mut Context<Self>) {
        self.history_load_task = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(HISTORY_REPLY_TIMEOUT).await;
            let _ = view.update(cx, |this, cx| this.fail_unanswered_history(generation, cx));
        }));
    }

    pub(super) fn fail_unanswered_history(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.history.generation != generation || !self.history.loading {
            return;
        }
        self.history.fail_query(generation);
        self.history_reply_missed = true;
        self.pending_pages.clear();
        self.set_feedback_message(
            tr(
                self.language,
                "历史列表没有返回",
                "The history list did not load",
            )
            .into(),
        );
        self.is_error = true;
        cx.notify();
    }

    /// Drop a drag session before the history generation changes, so a parked
    /// snapshot cannot land on the next scope.
    pub(super) fn release_history_drag(&mut self, cx: &mut Context<Self>) {
        if self.external_drag.is_some() {
            self.finish_external_drag(cx);
        }
    }

    pub(super) fn select_category(
        &mut self,
        category: Option<ContentCategory>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.group_delete_pending || self.group_reorder_pending {
            return;
        }
        let selected = match category {
            None => self.history.favorite_only(),
            Some(category) => !self.history.favorite_only() && self.history.category() == category,
        };
        if selected && !self.todos_open {
            if self.history_needs_reload() {
                self.scroll_to_top();
                self.reload_current_history(cx);
                window.focus(&self.list_focus, cx);
                cx.notify();
            }
            return;
        }
        if !selected || self.todos_open {
            self.release_history_drag(cx);
            self.drag_motion = DragMotionState::default();
        }
        self.cancel_sequence(cx);
        self.close_hover_preview("category_changed", cx);
        self.close_history_confirmation(window, cx);
        self.group_move_id = None;
        if self.located.take().is_some() && !self.search.read(cx).value().is_empty() {
            self.history.invalidate_all_view();
        }
        self.close_memo_preview(cx);
        self.list_smooth_scroll.reset();
        self.todos_open = false;
        self.selected_todo = None;
        self.sync_search_prompt(window, cx);
        if selected {
            self.scroll_to_top();
            if self.history_needs_reload() {
                self.reload_current_history(cx);
            }
            window.focus(&self.list_focus, cx);
            cx.notify();
            return;
        }
        let reload = if let Some(category) = category {
            self.history.set_category(category)
        } else {
            self.history.set_favorite_filter(true)
        };
        if let Some(reload) = reload {
            self.scroll_to_top_generation = Some(self.history.generation);
            self.arm_history_query(reload, false, cx);
        } else if self.history_needs_reload() {
            self.reload_current_history(cx);
        }
        window.focus(&self.list_focus, cx);
        cx.notify();
    }

    /// Leave the search, source and category filters for the full list of the current
    /// group, then land on `id` once that list arrives so its neighbours show.
    pub(super) fn locate_in_timeline(
        &mut self,
        id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.release_history_drag(cx);
        self.cancel_sequence(cx);
        self.close_hover_preview("locate_in_timeline", cx);
        self.close_history_confirmation(window, cx);
        self.group_move_id = None;
        if !self.search.read(cx).value().is_empty() {
            self.history.invalidate_all_view();
        }
        self.located = Some(id);
        self.located_matches = self.history.items.known_ids().collect();
        let reload = self.history.begin_timeline();
        self.scroll_to_top();
        self.locate_id = Some(id);
        self.arm_history_query(reload, false, cx);
        window.focus(&self.list_focus, cx);
        cx.notify();
    }

    /// Select the row a pending `locate_in_timeline` asked for and centre it.
    pub(super) fn finish_locate(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.locate_id.take().filter(|id| Some(*id) == self.located) else {
            return;
        };
        if let Some(index) = self.history.item_index(id) {
            self.history.select_index(index);
            self.center_row(index);
        } else {
            // The item was removed or moved before the worker processed the request.
            self.located = None;
            self.located_matches.clear();
            if !self.search.read(cx).value().is_empty() {
                let reload = self.history.begin_search();
                self.arm_history_query(reload, false, cx);
            }
            Notice::Error.show_desktop_notice(
                tr(
                    self.language,
                    "记录已不在当前分组",
                    "Item no longer in this group",
                ),
                cx,
            );
        }
    }

    fn center_row(&mut self, index: usize) {
        self.stop_history_scroll();
        if self.scroll_history_index(index, ScrollStrategy::Center) {
            return;
        }
        if let Some(top) =
            centered_row_scroll(&self.row_offsets, index, self.scroll.bounds().size.height)
        {
            self.scroll.set_offset(point(px(0.), -top));
        }
    }

    /// Rows of the full list that were in the filtered result, in list order.
    fn located_rows(&self) -> Vec<(usize, i64)> {
        self.history
            .items
            .known_rows()
            .filter(|(_, id)| self.located_matches.contains(id))
            .collect()
    }

    /// One-based position of the located row among those matches, and their count.
    pub(super) fn locate_progress(&self) -> Option<(usize, usize)> {
        let current = self.located?;
        let rows = self.located_rows();
        let position = rows.iter().position(|(_, id)| *id == current)?;
        Some((position + 1, rows.len()))
    }

    /// Move the located mark to the previous or next match in the timeline.
    pub(super) fn locate_step(&mut self, direction: isize, cx: &mut Context<Self>) {
        let Some(current) = self.located else {
            return;
        };
        let rows = self.located_rows();
        let Some(&(index, id)) = rows
            .iter()
            .position(|(_, id)| *id == current)
            .and_then(|position| position.checked_add_signed(direction))
            .and_then(|position| rows.get(position))
        else {
            return;
        };
        self.close_hover_preview("locate_step", cx);
        self.located = Some(id);
        self.history.selected = Some(id);
        self.center_row(index);
        cx.notify();
    }

    pub(super) fn select_adjacent_category(
        &mut self,
        direction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs = self.toolbar_tabs();
        if let Some(&tab) = self
            .toolbar_tab_index(&tabs)
            .checked_add_signed(direction)
            .and_then(|index| tabs.get(index))
        {
            self.select_toolbar_tab(tab, window, cx);
        }
    }

    fn stop_history_scroll(&mut self) {
        self.scroll_to_top_task = None;
        // Background history updates must not cancel a wheel gesture in Todos.
        if !self.todos_open {
            self.list_smooth_scroll.reset();
        }
    }

    pub(super) fn scroll_to_top(&mut self) {
        self.stop_history_scroll();
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    pub(super) fn animate_scroll_to_top(&mut self, cx: &mut Context<Self>) {
        self.close_hover_preview("scroll_to_top", cx);
        if cx.reduce_motion() || self.scroll.offset().y >= px(0.) {
            self.scroll_to_top();
            cx.notify();
            return;
        }
        self.stop_history_scroll();
        self.scroll_to_top_task = Some(cx.spawn(async move |view, cx| {
            let started = std::time::Instant::now();
            let mut previous = crate::design_system::MOTION_MOVE;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let remaining = crate::design_system::MOTION_MOVE.saturating_sub(started.elapsed());
                let keep = view
                    .update(cx, |this, cx| {
                        let moving = advance_to_top(&this.scroll, previous, remaining);
                        this.list_surface.update(cx, |_, cx| cx.notify());
                        moving
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
                previous = remaining;
            }
        }));
    }

    pub(super) fn scroll_to_row(&mut self, index: usize) {
        self.stop_history_scroll();
        if !self.scroll_history_index(index, ScrollStrategy::Top)
            && let Some(offset) = self.row_offsets.get(index)
        {
            self.scroll.set_offset(point(px(0.), -*offset));
        }
    }

    fn scroll_history_index(&mut self, index: usize, strategy: ScrollStrategy) -> bool {
        if self.display.value.layout_mode != clipboard_core::preferences::HistoryLayoutMode::Masonry
        {
            return false;
        }
        let Some(placement) = self.history_masonry.placement(index) else {
            return false;
        };
        let viewport = self.scroll.bounds().size.height;
        let current = -self.scroll.offset().y;
        let height = self.history_masonry.scroll_height(viewport);
        let max = (height - viewport).max(px(0.));
        let target = match strategy {
            ScrollStrategy::Top => placement.top,
            // The final record can be in a shorter column than its neighbors.
            ScrollStrategy::Bottom if index + 1 == self.history.items.len() => max,
            ScrollStrategy::Bottom => placement.top + placement.height - viewport,
            ScrollStrategy::Nearest => {
                let bottom = placement.top + placement.height - viewport;
                let clearance = if current.max(bottom) > viewport {
                    height - self.history_masonry.total_height()
                } else {
                    px(0.)
                };
                current.max(bottom + clearance).min(placement.top)
            }
            ScrollStrategy::Center => {
                placement.top - (viewport - placement.height).max(px(0.)) / 2.
            }
        };
        self.scroll
            .set_offset(point(px(0.), -target.clamp(px(0.), max)));
        true
    }

    fn effective_history_search(&self, cx: &App) -> SharedString {
        if self.located.is_some() {
            SharedString::default()
        } else {
            self.search.read(cx).value()
        }
    }

    pub(super) fn select(
        &mut self,
        direction: isize,
        strategy: ScrollStrategy,
        cx: &mut Context<Self>,
    ) {
        self.stop_history_scroll();
        self.keyboard_row_actions = true;
        if let Some(index) = self.history.select_relative(direction)
            && !self.scroll_history_index(index, strategy)
        {
            self.scroll.scroll_to_item(index, strategy);
        }
        cx.notify();
    }

    pub(super) fn select_previous_or_focus_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.history.selected.is_some() && self.history.items.id_at(0) == self.history.selected {
            self.focus_search(window, cx);
        } else {
            self.select(-1, ScrollStrategy::Nearest, cx);
        }
    }

    pub(super) fn focus_first_history_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.todos_open {
            let Some(&id) = self.todo_layout.borrow().ids.first() else {
                return;
            };
            self.list_smooth_scroll.reset();
            self.selected_todo = Some(id);
            self.todo_scroll.scroll_to_item(0, ScrollStrategy::Top);
            window.focus(&self.list_focus, cx);
            cx.notify();
            return;
        }
        if self.history.loading || self.history.items.is_empty() {
            return;
        }
        self.select_index(0, ScrollStrategy::Top, cx);
        window.focus(&self.list_focus, cx);
    }

    pub(super) fn select_index(
        &mut self,
        index: usize,
        strategy: ScrollStrategy,
        cx: &mut Context<Self>,
    ) {
        self.keyboard_row_actions = true;
        if let Some(index) = self.history.select_index(index) {
            if strategy == ScrollStrategy::Top {
                self.scroll_to_row(index);
            } else {
                self.stop_history_scroll();
                if !self.scroll_history_index(index, strategy) {
                    self.scroll.scroll_to_item(index, strategy);
                }
            }
        }
        cx.notify();
    }

    fn visible_history_rows(&self) -> Range<usize> {
        let height = self.scroll.bounds().size.height;
        if height <= px(0.) {
            return 0..0;
        }
        if self.display.value.layout_mode == clipboard_core::preferences::HistoryLayoutMode::Masonry
        {
            return self
                .history_masonry
                .visible_range_exact(-self.scroll.offset().y, height)
                .unwrap_or(0..0);
        }
        let scroll_y = self.scroll.offset().y;
        let (top, _) = history_top_row(&self.row_offsets, scroll_y);
        let bottom = -scroll_y + height;
        let end = self.row_offsets.partition_point(|offset| *offset < bottom);
        top..end.min(self.history.items.len())
    }

    pub(super) fn page_step(&self) -> isize {
        self.visible_history_rows().len().saturating_sub(2).max(1) as isize
    }
}
#[cfg(test)]
mod history_virtual_list_tests {
    use super::{
        DragPlacement, advance_to_top, centered_row_scroll, history_top_row, px,
        show_history_scroll_to_top,
    };
    use gpui_kit::{ScrollHandle, point};
    use std::time::Duration;

    #[test]
    fn return_to_top_survives_page_reflow_and_finishes_on_the_original_deadline() {
        let scroll = ScrollHandle::new();
        let ms = Duration::from_millis;
        scroll.set_offset(point(px(0.), px(-1600.)));
        assert!(advance_to_top(&scroll, ms(300), ms(225)));
        assert!((px(-1600.)..px(-128.)).contains(&scroll.offset().y));

        // Replacing tall rows with placeholders moves the same visible row closer to the top.
        scroll.set_offset(point(px(0.), px(-128.)));
        assert!(advance_to_top(&scroll, ms(225), ms(150)));
        assert!(scroll.offset().y > px(-128.) && scroll.offset().y < px(0.));
        // The preceding page arrives with taller cards just before the final frame.
        scroll.set_offset(point(px(0.), px(-320.)));
        assert!(!advance_to_top(&scroll, ms(150), Duration::ZERO));
        assert_eq!(scroll.offset().y, px(0.));
    }

    #[test]
    fn located_row_is_centred_but_never_scrolls_past_either_end() {
        let rows = [px(0.), px(100.), px(200.), px(300.), px(400.), px(500.)];
        let viewport = px(200.);
        assert_eq!(centered_row_scroll(&rows, 0, viewport), Some(px(0.)));
        assert_eq!(centered_row_scroll(&rows, 2, viewport), Some(px(150.)));
        assert_eq!(centered_row_scroll(&rows, 4, viewport), Some(px(300.)));
        assert_eq!(centered_row_scroll(&rows, 5, viewport), None);
        // A row taller than the viewport starts at its own top.
        let tall = [px(0.), px(100.), px(500.)];
        assert_eq!(centered_row_scroll(&tall, 1, viewport), Some(px(100.)));
    }

    #[test]
    fn scroll_to_top_stays_hidden_for_a_wheel_notch_and_a_short_list() {
        let viewport = px(420.);
        assert!(!show_history_scroll_to_top(px(0.), px(80.), viewport));
        assert!(!show_history_scroll_to_top(px(-32.), px(2000.), viewport));
        assert!(!show_history_scroll_to_top(px(-420.), px(2000.), viewport));
        assert!(show_history_scroll_to_top(px(-421.), px(2000.), viewport));
        assert!(!show_history_scroll_to_top(px(-800.), px(400.), viewport));
        assert!(!show_history_scroll_to_top(px(-800.), px(2000.), px(0.)));
    }

    #[test]
    fn mixed_height_rows_preserve_partial_position_across_resizing_and_pagination() {
        let old = [px(0.), px(88.), px(236.), px(324.)];
        let (row, partial) = history_top_row(&old, px(-125.));
        assert_eq!((row, partial), (1, px(37.)));

        let resized = [px(0.), px(112.), px(260.), px(348.), px(460.)];
        let restored = -(resized[row] + partial);
        assert_eq!(history_top_row(&resized, restored), (1, px(37.)));
        assert_eq!(history_top_row(&resized, px(-348.)), (3, px(0.)));
    }

    #[test]
    fn dragging_text_past_an_image_yields_exactly_the_source_height() {
        let offsets = [px(0.), px(96.), px(220.), px(308.), px(456.)];
        let down = DragPlacement::new(0, 2, true).unwrap();
        assert_eq!(
            std::array::from_fn(|index| down.shift(index, &offsets)),
            [212., -96., -96., 0.]
        );
        let up = DragPlacement::new(3, 1, false).unwrap();
        assert_eq!(
            std::array::from_fn(|index| up.shift(index, &offsets)),
            [0., 148., 148., -212.]
        );
        assert!(DragPlacement::new(0, 1, false).is_none());
        assert!(DragPlacement::new(2, 1, true).is_none());
    }
}

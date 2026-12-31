use super::*;
use std::ops::Range;

pub(super) const SECTION_HEIGHT: f32 = 30.;
const FOOTER_HEIGHT: f32 = visual::CONTROL_HEIGHT_LARGE + visual::SPACE_6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TodoSection {
    Incomplete,
    Completed,
}

impl TodoSection {
    pub(super) fn label(self, language: LanguagePreference) -> &'static str {
        match self {
            Self::Incomplete => tr(language, "未完成", "Incomplete"),
            Self::Completed => tr(language, "已完成", "Completed"),
        }
    }
}

#[derive(Default)]
pub(super) struct TodoListLayout {
    pub ids: Vec<i64>,
    pub sources: Vec<usize>,
    pub indexes: HashMap<i64, usize>,
    pub sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    pub offsets: Vec<Pixels>,
    pub drag_offsets: Vec<Pixels>,
    pub expanded_body_bounds: Option<Bounds<Pixels>>,
    // Pinned then unpinned within each status section.
    order_ends: [usize; 4],
    order_sources: [Vec<usize>; 4],
    row_heights: HashMap<i64, Pixels>,
    heights_dirty: bool,
    expansion: Option<(i64, Pixels)>,
    filter_dirty: bool,
    query: String,
    show_completed: bool,
    key: Option<LayoutKey>,
}

struct LayoutKey {
    rem: Pixels,
    font_family: String,
    card: MemoCardLayout,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct MemoCardLayout {
    pub(super) density: CardDensity,
    pub(super) font_size: u8,
    max_card_height: f32,
}

impl MemoCardLayout {
    pub(super) fn max_row_height(self) -> Pixels {
        px(self.max_card_height + 2. * visual::card_spacing(self.density))
    }

    pub(super) fn estimated_row_height(self) -> Pixels {
        px(visual::row_height_for_body(
            self.density,
            f32::from(self.font_size) * visual::COPY_LINE_HEIGHT,
        ))
    }

    pub(super) fn title_height(self) -> Pixels {
        px(f32::from(self.font_size) * visual::COPY_LINE_HEIGHT)
    }

    pub(super) fn body_height(self, row_height: Pixels, has_title: bool) -> Pixels {
        let title_and_gap = if has_title {
            self.title_height() + px(visual::card_spacing(self.density))
        } else {
            px(0.)
        };
        (row_height - px(visual::row_height_for_body(self.density, 0.)) - title_and_gap).max(px(0.))
    }
}

impl TodoListLayout {
    pub(super) fn content_height(&self) -> Pixels {
        self.offsets.last().copied().unwrap_or_default() + px(FOOTER_HEIGHT)
    }

    pub fn invalidate_filter(&mut self) {
        self.filter_dirty = true;
    }

    pub fn has_current_filter(&self) -> bool {
        !self.filter_dirty
    }

    pub(super) fn record_row_height(&mut self, id: i64, height: Pixels) -> bool {
        if height <= px(0.) || self.row_heights.get(&id) == Some(&height) {
            return false;
        }
        self.row_heights.insert(id, height);
        // Rebuild once after all visible rows have reported their bounds.
        !std::mem::replace(&mut self.heights_dirty, true)
    }

    pub(super) fn retain_row_heights(&mut self, before: &[Todo], after: &[Todo]) {
        if !self.row_heights.is_empty() {
            let next: HashMap<_, _> = after
                .iter()
                .map(|todo| (todo.id, (todo.title.is_empty(), todo.text.as_str())))
                .collect();
            for todo in before {
                if next.get(&todo.id).copied() != Some((todo.title.is_empty(), todo.text.as_str()))
                {
                    self.row_heights.remove(&todo.id);
                }
            }
        }
        self.invalidate_filter();
    }

    fn row_height(&self, id: i64, card: MemoCardLayout) -> Pixels {
        if let Some((expanded, height)) = self.expansion
            && expanded == id
        {
            height
        } else {
            self.row_heights
                .get(&id)
                .copied()
                .unwrap_or_else(|| card.estimated_row_height())
        }
    }

    fn sync_filter(&mut self, todos: &[Todo], query: &str, show_completed: bool) {
        self.query.clear();
        self.query.push_str(query);
        self.show_completed = show_completed;
        let normalized = query.to_lowercase();
        for bucket in &mut self.order_sources {
            bucket.clear();
        }
        for (source, todo) in todos.iter().enumerate() {
            let completed = todo.status.is_finished();
            if !show_completed && completed {
                continue;
            }
            if !normalized.is_empty()
                && !todo.title.to_lowercase().contains(&normalized)
                && !todo.text.to_lowercase().contains(&normalized)
            {
                continue;
            }
            let ordinal = usize::from(completed) * 2 + usize::from(!todo.pinned);
            self.order_sources[ordinal].push(source);
        }

        self.ids.clear();
        self.sources.clear();
        self.indexes.clear();
        for (ordinal, bucket) in self.order_sources.iter().enumerate() {
            for &source in bucket {
                let id = todos[source].id;
                self.indexes.insert(id, self.ids.len());
                self.ids.push(id);
                self.sources.push(source);
            }
            self.order_ends[ordinal] = self.ids.len();
        }
        self.filter_dirty = false;
    }

    pub(super) fn reorder_range(&self, index: usize) -> Option<Range<usize>> {
        let ordinal = self.order_ends.iter().position(|&end| index < end)?;
        let start = ordinal
            .checked_sub(1)
            .map_or(0, |prior| self.order_ends[prior]);
        Some(start..self.order_ends[ordinal])
    }

    pub(super) fn section_heads(&self) -> [Option<i64>; 2] {
        let (incomplete, completed) = self.ids.split_at(self.order_ends[1]);
        [incomplete.first().copied(), completed.first().copied()]
    }

    pub(super) fn section_header(&self, index: usize) -> Option<(TodoSection, usize)> {
        let incomplete = self.order_ends[1];
        if index == 0 && incomplete != 0 {
            Some((TodoSection::Incomplete, incomplete))
        } else if index == incomplete && incomplete < self.ids.len() {
            Some((TodoSection::Completed, self.ids.len() - incomplete))
        } else {
            None
        }
    }

    pub(super) fn header_height(&self, index: usize) -> Pixels {
        if self.section_header(index).is_some() {
            px(SECTION_HEIGHT)
        } else {
            px(0.)
        }
    }

    pub(super) fn card_top(&self, index: usize) -> Pixels {
        self.offsets[index] + self.header_height(index)
    }

    pub(super) fn selected_index(&self, id: Option<i64>) -> Option<usize> {
        if self.filter_dirty {
            return None;
        }
        id.and_then(|id| self.indexes.get(&id).copied())
    }
}

impl ClipboardView {
    pub(super) fn memo_card_layout(&self) -> MemoCardLayout {
        let history_density = self.display.value.card_density;
        let font_size = self.fonts.value.card_font_size;
        let line_height = f32::from(font_size) * visual::COPY_LINE_HEIGHT;
        let history_card = visual::row_height_for_body(history_density, line_height)
            - 2. * visual::card_spacing(history_density);
        MemoCardLayout {
            density: self.todo_preference.value.density(history_density),
            font_size,
            max_card_height: history_card * 4.,
        }
    }

    /// Sole owner of filtered indexes and the geometry used by render and dragging.
    pub(super) fn sync_todo_layout(&mut self, window: &Window, cx: &App) {
        let mut layout = self.todo_layout.borrow_mut();
        let query = self.search.read(cx).value();
        let query = query.trim();
        let preference = self.todo_preference.value;
        let rem = window.rem_size();
        let card = self.memo_card_layout();
        let fonts = &self.fonts.value;
        let family = if fonts.card_font.is_empty() {
            &fonts.ui_font
        } else {
            &fonts.card_font
        };
        let style_changed = layout
            .key
            .as_ref()
            .is_none_or(|key| key.rem != rem || key.card != card || &key.font_family != family);
        let projection_changed =
            layout.query != query || layout.show_completed != preference.show_completed;
        let expansion = self.memo_preview.map(|id| {
            let cap = card.max_row_height();
            let height = (window.viewport_size().height * 0.65)
                .min(cap * 2.)
                .max(cap);
            (id, height)
        });
        let expansion_changed = layout.expansion != expansion;
        let filter_changed = layout.filter_dirty || projection_changed;
        if !filter_changed && !expansion_changed && !style_changed && !layout.heights_dirty {
            return;
        }
        let keep_anchor = !filter_changed || (!projection_changed && self.memo_preview.is_some());
        let scroll_anchor = (keep_anchor && !layout.offsets.is_empty()).then(|| {
            let (index, partial) = todo_scroll_anchor(&layout.offsets, self.todo_scroll.offset().y);
            (layout.ids.get(index).copied(), index, partial)
        });
        if style_changed {
            layout.row_heights.clear();
            layout.key = Some(LayoutKey {
                rem,
                font_family: family.clone(),
                card,
            });
        }
        if filter_changed {
            layout.sync_filter(&self.todos, query, preference.show_completed);
            if self
                .memo_preview
                .is_some_and(|id| !layout.indexes.contains_key(&id))
            {
                self.memo_preview = None;
            }
            if layout.selected_index(self.selected_todo).is_none() {
                self.selected_todo = None;
            }
        }
        layout.expansion = expansion.filter(|(id, _)| self.memo_preview == Some(*id));
        let mut sizes = Vec::with_capacity(layout.ids.len() + 1);
        let mut offsets = std::mem::take(&mut layout.offsets);
        offsets.clear();
        let mut drag_offsets = std::mem::take(&mut layout.drag_offsets);
        drag_offsets.clear();
        let mut top = px(0.);
        let mut drag_top = px(0.);
        offsets.push(top);
        drag_offsets.push(drag_top);
        for (index, &id) in layout.ids.iter().enumerate() {
            let card_height = layout.row_height(id, card);
            let height = card_height + layout.header_height(index);
            // The vertical list uses only height. On resize, keep the last
            // heights until the visible cards report their reflowed sizes.
            sizes.push(size(px(0.), height));
            top += height;
            drag_top += card_height;
            offsets.push(top);
            drag_offsets.push(drag_top);
        }
        // A non-card footer preserves clearance without extending a draggable row.
        sizes.push(size(px(0.), px(FOOTER_HEIGHT)));
        layout.sizes = Rc::new(sizes);
        layout.heights_dirty = false;
        layout.offsets = offsets;
        layout.drag_offsets = drag_offsets;
        if let Some((id, index, partial)) = scroll_anchor {
            let index = id
                .and_then(|id| layout.indexes.get(&id).copied())
                .unwrap_or_else(|| index.min(layout.ids.len()));
            let top = layout.offsets[index];
            let partial = partial.min(layout.sizes[index].height);
            self.todo_scroll.set_offset(point(px(0.), -(top + partial)));
        }
        drop(layout);
        if filter_changed || style_changed {
            self.drag_motion = DragMotionState::default();
            self.todo_drop_target = None;
        }
        if projection_changed || style_changed || expansion_changed {
            self.list_smooth_scroll.reset();
            self.todo_move_offsets.clear();
        }
    }
}

fn todo_scroll_anchor(offsets: &[Pixels], scroll_y: Pixels) -> (usize, Pixels) {
    let top = -scroll_y;
    let index = offsets
        .partition_point(|offset| *offset <= top)
        .saturating_sub(1);
    (index, top - offsets[index])
}

#[cfg(test)]
mod tests {
    use super::super::todo_motion::{TodoMove, TodoPositions};
    use super::super::{DragMotionState, DragPlacement};
    use super::{Todo, TodoListLayout, TodoSection, TodoStatus, px, todo_scroll_anchor};

    #[test]
    fn scroll_anchor_preserves_partial_rows_and_footer_clearance() {
        let offsets = [px(0.), px(64.), px(172.)];
        assert_eq!(todo_scroll_anchor(&offsets, px(-93.)), (1, px(29.)));
        assert_eq!(todo_scroll_anchor(&offsets, px(-190.)), (2, px(18.)));
    }

    #[test]
    fn completion_reflow_anchors_the_whole_row_when_a_header_appears_or_disappears() {
        let mut layout = TodoListLayout {
            ids: vec![1, 2, 3],
            order_ends: [0, 3, 3, 3],
            offsets: vec![px(0.), px(90.), px(140.), px(200.)],
            ..Default::default()
        };
        let before = TodoPositions::capture(&layout, px(-10.), None);
        // Completing the last row adds a header, but the row itself hasn't moved.
        layout.order_ends = [0, 2, 2, 3];
        layout.offsets[3] = px(200.) + layout.header_height(2);
        assert!(before.offsets(&layout, px(-10.)).is_empty());

        let before = TodoPositions::capture(&layout, px(-10.), None);
        // Reopening the task ahead of the second row moves both by one card height.
        layout.order_ends = [0, 3, 3, 3];
        layout.ids.swap(1, 2);
        layout.offsets = vec![px(0.), px(90.), px(150.), px(200.)];
        let offsets = before.offsets(&layout, px(-10.));
        assert_eq!(offsets[&3], TodoMove::Row(50.));
        assert_eq!(offsets[&2], TodoMove::Row(-60.));
    }

    #[test]
    fn reopening_a_task_above_a_tall_card_keeps_the_cards_at_their_painted_positions() {
        let mut layout = TodoListLayout {
            ids: vec![1, 2, 3],
            order_ends: [0, 1, 1, 3],
            offsets: vec![px(0.), px(310.), px(440.), px(540.)],
            ..Default::default()
        };
        let image_top = layout.card_top(0);
        let reopened_top = layout.card_top(1);
        let before = TodoPositions::capture(&layout, px(0.), None);

        // Reopening #2 transfers both existing section headers to different cards.
        layout.ids.swap(0, 1);
        layout.order_ends = [0, 2, 2, 3];
        layout.offsets = vec![px(0.), px(130.), px(410.), px(540.)];
        let offsets = before.offsets(&layout, px(0.));
        assert_eq!(
            offsets[&1],
            TodoMove::Row(f32::from(image_top - layout.card_top(1)))
        );
        assert_eq!(
            offsets[&2],
            TodoMove::Row(f32::from(reopened_top - layout.card_top(0)))
        );
        assert!(!offsets.contains_key(&3));
    }

    #[test]
    fn dropping_the_first_card_finishes_the_yield_without_moving_the_header() {
        let mut layout = TodoListLayout {
            ids: vec![1, 2],
            order_ends: [0, 2, 2, 2],
            offsets: vec![px(0.), px(90.), px(140.)],
            drag_offsets: vec![px(0.), px(60.), px(110.)],
            ..Default::default()
        };
        let drag = DragMotionState {
            to: Some(DragPlacement {
                source: 0,
                insertion: 1,
            }),
            started: Some(std::time::Instant::now()),
            ..Default::default()
        };
        drag.progress.set(0.5);
        let before = TodoPositions::capture(&layout, px(0.), Some(&drag));
        layout.ids.swap(0, 1);
        layout.offsets[1] = px(80.);
        layout.drag_offsets[1] = px(50.);
        let offsets = before.offsets(&layout, px(0.));
        assert!(!offsets.contains_key(&1));
        assert_eq!(offsets[&2], TodoMove::Card(30.));
    }

    #[test]
    fn todo_selection_only_survives_when_the_same_record_is_visible() {
        let todo = |id, text: &str, status| Todo {
            id,
            title: String::new(),
            text: text.into(),
            status,
            pinned: false,
            reminder_at: None,
            created_at: String::new(),
            updated_at: String::new(),
        };
        let mut layout = TodoListLayout::default();
        let mut rows = [
            todo(1, "Alpha", TodoStatus::Pending),
            todo(2, "alpha also", TodoStatus::Done),
        ];
        rows[0].title = "Alpha plan".into();
        layout.sync_filter(&rows, "ALPHA", true);
        assert_eq!(layout.selected_index(Some(1)), Some(0));
        assert_eq!(layout.selected_index(Some(2)), Some(1));

        // The title keeps the row visible even after its body stops matching.
        rows[0].text = "no longer matches".into();
        layout.invalidate_filter();
        layout.sync_filter(&rows, "ALPHA", true);
        assert_eq!(layout.selected_index(Some(1)), Some(0));

        rows[0].title.clear();
        layout.invalidate_filter();
        assert_eq!(layout.selected_index(Some(1)), None);
        layout.sync_filter(&rows, "ALPHA", true);
        assert_eq!(layout.selected_index(Some(1)), None);
        assert_eq!(layout.selected_index(None), None);
        assert_eq!(layout.selected_index(Some(2)), Some(0));

        layout.sync_filter(&rows, "ALPHA", false);
        assert_eq!(layout.selected_index(Some(2)), None);
        layout.sync_filter(&rows[..1], "", true);
        assert_eq!(layout.selected_index(Some(2)), None);
    }

    #[test]
    fn todo_sections_follow_completion_and_keep_pinned_sort_ranges() {
        let task = |id, status, pinned, reminder_at| Todo {
            id,
            title: String::new(),
            text: "match".into(),
            status,
            pinned,
            created_at: String::new(),
            updated_at: String::new(),
            reminder_at,
        };
        let rows = [
            task(1, TodoStatus::Pending, false, Some(2_000_000_000)),
            task(2, TodoStatus::Done, false, None),
            task(3, TodoStatus::Pending, true, None),
            task(4, TodoStatus::Done, true, None),
            task(5, TodoStatus::Pending, false, Some(1_800_000_000)),
        ];
        let mut layout = TodoListLayout::default();
        layout.sync_filter(&rows, "match", true);
        assert_eq!(layout.ids, [3, 1, 5, 4, 2]);
        assert_eq!(layout.section_header(0), Some((TodoSection::Incomplete, 3)));
        assert_eq!(layout.section_header(1), None);
        assert_eq!(layout.section_header(3), Some((TodoSection::Completed, 2)));
        assert_eq!(layout.section_header(4), None);
        assert_eq!(layout.reorder_range(0), Some(0..1));
        assert_eq!(layout.reorder_range(2), Some(1..3));
        assert_eq!(layout.reorder_range(3), Some(3..4));
        assert_eq!(layout.reorder_range(4), Some(4..5));

        layout.sync_filter(&rows, "match", false);
        assert_eq!(layout.ids, [3, 1, 5]);
        assert_eq!(layout.section_header(3), None);

        layout.sync_filter(&rows[1..2], "", true);
        assert_eq!(layout.section_header(0), Some((TodoSection::Completed, 1)));
        assert_eq!(layout.reorder_range(0), Some(0..1));
    }
}

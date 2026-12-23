use std::{collections::HashMap, ops::Range, rc::Rc, time::Instant};

use gpui_kit::{Pixels, Point, Size, px};

use super::visual;
use clipboard_core::preferences::{CardDensity, HistoryLayoutMode};

#[derive(Default)]
pub(super) struct DragMotion {
    from: HashMap<i64, Point<f32>>,
    to: HashMap<i64, Point<f32>>,
    started: Option<Instant>,
    progress: Rc<visual::DragProgress>,
}

type DragOffset = (
    Point<f32>,
    Point<f32>,
    Option<Instant>,
    Rc<visual::DragProgress>,
);

impl DragMotion {
    pub(super) fn clear(&mut self) {
        self.update(HashMap::new());
    }

    pub(super) fn update(&mut self, next: HashMap<i64, Point<f32>>) {
        if self.to == next {
            return;
        }
        let progress = self.started.map_or(1., |_| self.progress.get());
        let mut current = HashMap::new();
        for id in self.from.keys().chain(self.to.keys()) {
            let from = self.from.get(id).copied().unwrap_or(Point::new(0., 0.));
            let to = self.to.get(id).copied().unwrap_or(Point::new(0., 0.));
            let offset = Point::new(
                from.x + (to.x - from.x) * progress,
                from.y + (to.y - from.y) * progress,
            );
            if offset.x != 0. || offset.y != 0. {
                current.insert(*id, offset);
            }
        }
        self.from = current;
        self.to = next;
        self.started = Some(Instant::now());
        self.progress.reset();
    }

    pub(super) fn offset(&self, id: i64) -> Option<DragOffset> {
        let from = self.from.get(&id).copied().unwrap_or(Point::new(0., 0.));
        let to = self.to.get(&id).copied().unwrap_or(Point::new(0., 0.));
        (from.x != 0. || from.y != 0. || to.x != 0. || to.y != 0.).then_some((
            from,
            to,
            self.started,
            self.progress.clone(),
        ))
    }
}

// Card rows already provide the page-side padding; keep the masonry slot flush
// so the visible card edge stays 10 px from the viewport.
const HORIZONTAL_INSET: f32 = 0.;
const OVERSCAN: f32 = 480.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placement {
    pub(super) index: usize,
    pub(super) column: usize,
    pub(super) top: Pixels,
    pub(super) width: Pixels,
    pub(super) height: Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LayoutKey {
    available_width: Pixels,
    density: CardDensity,
    mode: HistoryLayoutMode,
    columns: u8,
}

#[derive(Default)]
pub(super) struct Layout {
    placements: Vec<Placement>,
    column_placements: Vec<Vec<usize>>,
    total_height: Pixels,
    column_width: Pixels,
    card_width: Pixels,
    columns: usize,
    column_gap: Pixels,
    vertical_gap: Pixels,
    source: Option<Rc<Vec<Size<Pixels>>>>,
    key: Option<LayoutKey>,
}

impl Layout {
    pub(super) fn card_width_for(
        available_width: Pixels,
        density: CardDensity,
        mode: HistoryLayoutMode,
        columns: u8,
    ) -> Pixels {
        let columns = column_count(mode, columns);
        let gap = px(masonry_gap(density)) * columns.saturating_sub(1) as f32;
        let usable = (available_width - px(2. * HORIZONTAL_INSET) - px(2. * visual::PAGE_PADDING))
            .max(px(1.));
        ((usable - gap) / columns as f32).max(px(1.))
    }

    pub(super) fn needs_rebuild(
        &self,
        source: &Rc<Vec<Size<Pixels>>>,
        available_width: Pixels,
        density: CardDensity,
        mode: HistoryLayoutMode,
        columns: u8,
    ) -> bool {
        let key = LayoutKey {
            available_width,
            density,
            mode,
            columns,
        };
        self.source
            .as_ref()
            .is_none_or(|cached| !Rc::ptr_eq(cached, source))
            || self.key != Some(key)
    }

    pub(super) fn rebuild_cached(
        &mut self,
        sizes: &[Size<Pixels>],
        source: Rc<Vec<Size<Pixels>>>,
        available_width: Pixels,
        density: CardDensity,
        mode: HistoryLayoutMode,
        columns: u8,
    ) {
        self.rebuild_inner(sizes, available_width, density, mode, columns);
        self.source = Some(source);
        self.key = Some(LayoutKey {
            available_width,
            density,
            mode,
            columns,
        });
    }

    #[cfg(test)]
    pub(super) fn rebuild(
        &mut self,
        sizes: &[Size<Pixels>],
        available_width: Pixels,
        density: CardDensity,
        mode: HistoryLayoutMode,
        columns: u8,
    ) {
        self.rebuild_inner(sizes, available_width, density, mode, columns);
        self.source = None;
        self.key = None;
    }

    fn rebuild_inner(
        &mut self,
        sizes: &[Size<Pixels>],
        available_width: Pixels,
        density: CardDensity,
        mode: HistoryLayoutMode,
        columns: u8,
    ) {
        self.column_gap = px(masonry_gap(density));
        self.vertical_gap = px(0.);
        self.columns = column_count(mode, columns);
        self.placements.clear();
        self.column_placements = (0..self.columns).map(|_| Vec::new()).collect();
        if sizes.is_empty() {
            self.total_height = px(0.);
            self.column_width = px(0.);
            self.card_width = px(0.);
            return;
        }

        self.card_width = Self::card_width_for(available_width, density, mode, columns);
        self.column_width = self.card_width + px(2. * visual::PAGE_PADDING);
        let mut heights = vec![px(0.); self.columns];
        self.placements.reserve(sizes.len());

        for (index, size) in sizes.iter().enumerate() {
            let height = size.height.max(px(1.));
            let column = heights
                .iter()
                .enumerate()
                .min_by(|(_, left), (_, right)| {
                    left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(index, _)| index)
                .unwrap_or(0);
            let top = heights[column];
            let placement_index = self.placements.len();
            self.placements.push(Placement {
                index,
                column,
                top,
                width: self.column_width,
                height,
            });
            self.column_placements[column].push(placement_index);
            heights[column] = top + height + self.vertical_gap;
        }

        self.total_height = (heights.into_iter().max().unwrap_or(px(0.)) - self.vertical_gap)
            .max(px(0.))
            + px(HORIZONTAL_INSET);
    }

    pub(super) fn total_height(&self) -> Pixels {
        self.total_height
    }

    pub(super) fn column_left(&self, placement: Placement) -> Pixels {
        px(HORIZONTAL_INSET) + (placement.column as f32) * (self.card_width + self.column_gap)
    }

    pub(super) fn origin(&self, index: usize) -> Option<Point<Pixels>> {
        let placement = self.placement(index)?;
        Some(Point::new(self.column_left(placement), placement.top))
    }

    pub(super) fn preview_offsets(
        &self,
        source: usize,
        target: usize,
        after: bool,
    ) -> Vec<Point<f32>> {
        let mut offsets = vec![Point::new(0., 0.); self.placements.len()];
        if source >= self.placements.len() || target >= self.placements.len() || source == target {
            return offsets;
        }

        let mut order: Vec<_> = (0..self.placements.len()).collect();
        let moved = order.remove(source);
        let Some(target_position) = order.iter().position(|&index| index == target) else {
            return offsets;
        };
        let insertion = (target_position + usize::from(after)).min(order.len());
        order.insert(insertion, moved);

        let mut heights = vec![px(0.); self.columns];
        let mut preview_origins = vec![Point::new(px(0.), px(0.)); self.placements.len()];
        for index in order {
            let column = heights
                .iter()
                .enumerate()
                .min_by(|(_, left), (_, right)| {
                    left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(index, _)| index)
                .unwrap_or(0);
            let top = heights[column];
            preview_origins[index] = Point::new(self.column_left_for(column), top);
            heights[column] = top + self.placements[index].height.max(px(1.)) + self.vertical_gap;
        }

        for (placement, current) in self.placements.iter().enumerate() {
            let preview = preview_origins[placement];
            offsets[current.index] = Point::new(
                f32::from(preview.x - self.column_left(*current)),
                f32::from(preview.y - current.top),
            );
        }
        offsets
    }

    fn column_left_for(&self, column: usize) -> Pixels {
        px(HORIZONTAL_INSET) + column as f32 * (self.card_width + self.column_gap)
    }

    pub(super) fn placement(&self, index: usize) -> Option<Placement> {
        self.placements.get(index).copied()
    }

    pub(super) fn target_at(&self, point: Point<Pixels>) -> Option<(usize, bool)> {
        let mut best: Option<(f32, Placement)> = None;
        for column in &self.column_placements {
            let insertion = column.partition_point(|&placement_index| {
                self.placements[placement_index].top <= point.y
            });
            if insertion > 0 {
                self.consider_target(&mut best, self.placements[column[insertion - 1]], point);
            }
            if let Some(&placement_index) = column.get(insertion) {
                self.consider_target(&mut best, self.placements[placement_index], point);
            }
        }
        best.map(|(_, placement)| {
            (
                placement.index,
                point.y >= placement.top + placement.height / 2.,
            )
        })
    }

    fn consider_target(
        &self,
        best: &mut Option<(f32, Placement)>,
        placement: Placement,
        point: Point<Pixels>,
    ) {
        let distance = hit_distance(placement, point, self.card_width, self.column_gap);
        if best.as_ref().is_none_or(|(current, _)| distance < *current) {
            *best = Some((distance, placement));
        }
    }

    pub(super) fn placements_in_view(
        &self,
        scroll_y: Pixels,
        viewport_height: Pixels,
    ) -> Vec<Placement> {
        let (start, end) = self.view_bounds(scroll_y, viewport_height, OVERSCAN);
        let mut placements = Vec::new();
        for column in &self.column_placements {
            let range = self.column_range(column, start, end);
            placements.extend(range.map(|position| self.placements[column[position]]));
        }
        placements.sort_unstable_by_key(|placement| placement.index);
        placements
    }

    pub(super) fn visible_range(
        &self,
        scroll_y: Pixels,
        viewport_height: Pixels,
    ) -> Option<Range<usize>> {
        self.range_with_padding(scroll_y, viewport_height, OVERSCAN)
    }

    pub(super) fn visible_range_exact(
        &self,
        scroll_y: Pixels,
        viewport_height: Pixels,
    ) -> Option<Range<usize>> {
        self.range_with_padding(scroll_y, viewport_height, 0.)
    }

    fn range_with_padding(
        &self,
        scroll_y: Pixels,
        viewport_height: Pixels,
        padding: f32,
    ) -> Option<Range<usize>> {
        let (start, end) = self.view_bounds(scroll_y, viewport_height, padding);
        let mut range: Option<Range<usize>> = None;
        for column in &self.column_placements {
            for placement_index in self.column_range(column, start, end) {
                let placement = self.placements[column[placement_index]];
                range = Some(match range {
                    Some(range) => {
                        range.start.min(placement.index)..range.end.max(placement.index + 1)
                    }
                    None => placement.index..placement.index + 1,
                });
            }
        }
        range
    }

    fn view_bounds(
        &self,
        scroll_y: Pixels,
        viewport_height: Pixels,
        padding: f32,
    ) -> (Pixels, Pixels) {
        (
            scroll_y - px(padding),
            scroll_y + viewport_height + px(padding),
        )
    }

    fn column_range(&self, column: &[usize], start: Pixels, end: Pixels) -> Range<usize> {
        let first = column.partition_point(|&placement_index| {
            let placement = self.placements[placement_index];
            placement.top + placement.height < start
        });
        let last =
            column.partition_point(|&placement_index| self.placements[placement_index].top <= end);
        first..last
    }
}

fn hit_distance(
    placement: Placement,
    point: Point<Pixels>,
    card_width: Pixels,
    gap: Pixels,
) -> f32 {
    let card_left = px(HORIZONTAL_INSET + visual::PAGE_PADDING)
        + (placement.column as f32) * (card_width + gap);
    let card_right = card_left + card_width;
    let horizontal = if point.x < card_left {
        f32::from(card_left - point.x)
    } else if point.x > card_right {
        f32::from(point.x - card_right)
    } else {
        0.
    };
    let vertical = if point.y < placement.top {
        f32::from(placement.top - point.y)
    } else if point.y > placement.top + placement.height {
        f32::from(point.y - placement.top - placement.height)
    } else {
        0.
    };
    horizontal + vertical
}

fn column_count(mode: HistoryLayoutMode, columns: u8) -> usize {
    if mode == HistoryLayoutMode::Masonry {
        usize::from(columns.clamp(2, 3))
    } else {
        1
    }
}

fn masonry_gap(density: CardDensity) -> f32 {
    match density {
        CardDensity::Compact => 6.,
        CardDensity::Standard => 8.,
        CardDensity::Spacious => 12.,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    fn sizes(heights: &[f32]) -> Vec<Size<Pixels>> {
        heights
            .iter()
            .map(|height| size(px(100.), px(*height)))
            .collect()
    }

    #[test]
    fn masonry_assigns_each_card_to_the_shortest_column() {
        let mut layout = Layout::default();
        layout.rebuild(
            &sizes(&[100., 200., 80., 120.]),
            px(600.),
            CardDensity::Standard,
            HistoryLayoutMode::Masonry,
            2,
        );
        let placements = layout
            .placements
            .iter()
            .map(|p| (p.index, p.column))
            .collect::<Vec<_>>();
        assert_eq!(placements, [(0, 0), (1, 1), (2, 0), (3, 0)]);
    }

    #[test]
    fn masonry_total_height_uses_the_tallest_column() {
        let mut layout = Layout::default();
        layout.rebuild(
            &sizes(&[100., 200.]),
            px(600.),
            CardDensity::Standard,
            HistoryLayoutMode::Masonry,
            2,
        );
        assert_eq!(layout.total_height(), px(200.));
    }

    #[test]
    fn list_mode_keeps_one_column() {
        let mut layout = Layout::default();
        layout.rebuild(
            &sizes(&[100., 200.]),
            px(600.),
            CardDensity::Standard,
            HistoryLayoutMode::List,
            3,
        );
        assert!(
            layout
                .placements
                .iter()
                .all(|placement| placement.column == 0)
        );
        assert_eq!(layout.placements[1].top, px(100.));
    }

    #[test]
    fn hit_testing_returns_the_card_and_insert_side() {
        let mut layout = Layout::default();
        layout.rebuild(
            &sizes(&[100., 200.]),
            px(600.),
            CardDensity::Standard,
            HistoryLayoutMode::Masonry,
            2,
        );
        let placement = layout.placement(0).unwrap();
        assert_eq!(
            layout.target_at(Point::new(
                layout.column_left(placement) + px(10.),
                placement.top + px(90.),
            )),
            Some((0, true))
        );
        assert!(
            layout
                .target_at(Point::new(
                    layout.column_left(placement) + layout.card_width + px(4.),
                    placement.top + px(90.),
                ))
                .is_some()
        );
    }
    #[test]
    fn preview_offsets_move_cards_between_masonry_columns() {
        let mut layout = Layout::default();
        layout.rebuild(
            &sizes(&[100., 200., 80.]),
            px(600.),
            CardDensity::Standard,
            HistoryLayoutMode::Masonry,
            2,
        );
        let offsets = layout.preview_offsets(0, 1, true);
        assert!(offsets[0].x > 0.);
        assert!(offsets[1].x < 0.);
        assert!(offsets[2].x > 0.);
    }

    #[test]
    fn drag_motion_retargets_from_the_visible_offset() {
        let mut motion = DragMotion::default();
        let mut first = HashMap::new();
        first.insert(1, Point::new(10., 0.));
        motion.update(first);
        motion.progress.set(0.5);

        let mut second = HashMap::new();
        second.insert(1, Point::new(20., 0.));
        motion.update(second);

        let Some((from, to, _, _)) = motion.offset(1) else {
            panic!("retargeted card lost its drag offset");
        };
        assert_eq!((from.x, to.x), (5., 20.));
    }
}

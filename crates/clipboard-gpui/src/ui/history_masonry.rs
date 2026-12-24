use std::{collections::HashMap, ops::Range, rc::Rc, time::Instant};

use gpui_kit::{Pixels, Point, Size, px};

use super::{DragPlacement, visual};
use clipboard_core::preferences::CardDensity;

#[derive(Default)]
pub(super) struct DragMotion {
    from: HashMap<i64, Point<f32>>,
    to: HashMap<i64, Point<f32>>,
    preview: Option<(DragPlacement, bool)>,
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
        self.invalidate_preview();
        self.retarget(HashMap::new());
    }

    pub(super) fn invalidate_preview(&mut self) {
        self.preview = None;
    }

    pub(super) fn preview(
        &mut self,
        placement: Option<DragPlacement>,
        target_pinned: bool,
        offsets: impl FnOnce(DragPlacement) -> HashMap<i64, Point<f32>>,
    ) {
        let Some(placement) = placement else {
            self.clear();
            return;
        };
        // Either side of a pin boundary can map to the same insertion index.
        if self.preview != Some((placement, target_pinned)) {
            self.preview = Some((placement, target_pinned));
            self.retarget(offsets(placement));
        }
    }

    fn retarget(&mut self, next: HashMap<i64, Point<f32>>) {
        if self.to == next {
            return;
        }
        let progress = self.progress.get();
        if progress >= 1. {
            self.from = std::mem::take(&mut self.to);
        } else {
            self.from.retain(|_, from| {
                from.x *= 1. - progress;
                from.y *= 1. - progress;
                *from != Point::default()
            });
            if progress > 0. {
                for (id, to) in &self.to {
                    let from = self.from.entry(*id).or_default();
                    from.x += to.x * progress;
                    from.y += to.y * progress;
                }
            }
        }
        self.to = next;
        self.restart();
    }

    pub(super) fn land(&mut self, offsets: HashMap<i64, Point<f32>>) {
        self.invalidate_preview();
        self.from = offsets;
        self.to.clear();
        self.restart();
    }

    fn restart(&mut self) {
        self.started = Some(Instant::now());
        self.progress.reset();
    }

    pub(super) fn painted_offset(&self, id: i64) -> Point<f32> {
        let progress = self.progress.get();
        let from = self.from.get(&id).copied().unwrap_or_default();
        let to = self.to.get(&id).copied().unwrap_or_default();
        Point::new(
            from.x + (to.x - from.x) * progress,
            from.y + (to.y - from.y) * progress,
        )
    }

    pub(super) fn offset(&self, id: i64) -> Option<DragOffset> {
        let to = self.to.get(&id).copied().unwrap_or_default();
        let settled = self.progress.get() >= 1.;
        let from = if settled {
            to
        } else {
            self.from.get(&id).copied().unwrap_or_default()
        };
        (from != Point::default() || to != Point::default())
            .then(|| (from, to, self.started, self.progress.clone()))
    }
}

const OVERSCAN: f32 = 480.;
const MAX_COLUMNS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placement {
    pub(super) index: usize,
    pub(super) column: usize,
    pub(super) top: Pixels,
    pub(super) width: Pixels,
    pub(super) height: Pixels,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Columns {
    count: usize,
    pub(super) card_width: Pixels,
    gap: Pixels,
    bottom_inset: Pixels,
}

impl Columns {
    pub(super) fn new(available_width: Pixels, density: CardDensity, count: u8) -> Self {
        let count = usize::from(count.clamp(2, MAX_COLUMNS as u8));
        let gap = px(masonry_gap(density));
        // Row slots include a page inset on each side; only the outer insets
        // consume window width. Adjacent slots overlap in that invisible space.
        let usable = available_width - px(2. * visual::PAGE_PADDING) - gap * (count - 1) as f32;
        let card_width = (usable / count as f32).max(px(1.));
        Self {
            count,
            card_width,
            gap,
            bottom_inset: px(visual::last_row_extra(density)),
        }
    }

    fn left(self, column: usize) -> Pixels {
        column as f32 * (self.card_width + self.gap)
    }
}

#[derive(Default)]
pub(super) struct Layout {
    placements: Vec<Placement>,
    column_placements: Vec<Vec<usize>>,
    total_height: Pixels,
    columns: Columns,
}

impl Layout {
    pub(super) fn rebuild(&mut self, sizes: &[Size<Pixels>], columns: Columns) {
        self.columns = columns;
        self.column_placements.resize_with(columns.count, Vec::new);
        for column in &mut self.column_placements {
            column.clear();
        }
        self.placements.clear();
        self.placements.reserve(sizes.len());
        let mut ends = [px(0.); MAX_COLUMNS];
        let width = columns.card_width + px(2. * visual::PAGE_PADDING);

        for (index, size) in sizes.iter().enumerate() {
            let height = size.height.max(px(1.));
            let (column, top) = place(&mut ends[..columns.count], height);
            self.placements.push(Placement {
                index,
                column,
                top,
                width,
                height,
            });
            self.column_placements[column].push(index);
        }
        // Trailing space belongs below the tallest column, never to a movable card.
        self.total_height = if sizes.is_empty() {
            px(0.)
        } else {
            ends.into_iter().max().unwrap_or_default() + columns.bottom_inset
        };
    }

    pub(super) fn total_height(&self) -> Pixels {
        self.total_height
    }

    pub(super) fn scroll_height(&self, viewport: Pixels) -> Pixels {
        // At End the default floating button must not cover the last card's
        // actions. Don't create extra scrolling for short lists without the button.
        if viewport > px(0.) && self.total_height > viewport * 2. {
            self.total_height + px(super::history_scroll_top::BOTTOM_CLEARANCE)
        } else {
            self.total_height
        }
    }

    pub(super) fn column_left(&self, placement: Placement) -> Pixels {
        self.columns.left(placement.column)
    }

    pub(super) fn origin(&self, index: usize) -> Option<Point<Pixels>> {
        let placement = self.placement(index)?;
        Some(Point::new(self.column_left(placement), placement.top))
    }

    pub(super) fn preview_offsets(
        &self,
        movement: DragPlacement,
        source_height: Pixels,
        loaded_end: usize,
    ) -> impl Iterator<Item = (usize, Point<f32>)> + '_ {
        let DragPlacement { source, insertion } = movement;
        let start = source.min(insertion);
        // Everything before the insertion's affected range is already packed.
        let mut ends = [px(0.); MAX_COLUMNS];
        for (end, column) in ends.iter_mut().zip(&self.column_placements) {
            let prefix = column.partition_point(|&index| index < start);
            if let Some(&index) = column[..prefix].last() {
                let card = self.placements[index];
                *end = card.top + card.height;
            }
        }
        // Once the column ends agree beyond the move, the remaining packing
        // is identical. Never visit trailing placeholders with nothing to paint.
        let mut original = ends;
        let mut positions = start..loaded_end;
        std::iter::from_fn(move || {
            for position in positions.by_ref() {
                let previous = self.placements[position];
                original[previous.column] = previous.top + previous.height;
                let index = if position == insertion {
                    source
                } else if (source..insertion).contains(&position) {
                    position + 1
                } else if (insertion..=source).contains(&position) {
                    position - 1
                } else {
                    position
                };
                let old = self.placements[index];
                let height = if index == source {
                    source_height
                } else {
                    old.height
                };
                let (column, top) = place(&mut ends[..self.columns.count], height);
                let offset = Point::new(
                    f32::from(self.columns.left(column) - self.column_left(old)),
                    f32::from(top - old.top),
                );
                if offset != Point::default() {
                    return Some((index, offset));
                }
                if position >= source.max(insertion) && ends == original {
                    return None;
                }
            }
            None
        })
    }

    pub(super) fn placement(&self, index: usize) -> Option<Placement> {
        self.placements.get(index).copied()
    }

    pub(super) fn clamped_placement(&self, index: usize) -> Option<Placement> {
        self.placement(index)
            .or_else(|| self.placements.last().copied())
    }

    pub(super) fn first_on_screen(&self, scroll_y: Pixels) -> Option<Placement> {
        self.column_placements
            .iter()
            .filter_map(|column| {
                let first = column.partition_point(|&index| {
                    let card = self.placements[index];
                    card.top + card.height <= scroll_y
                });
                column.get(first).map(|&index| self.placements[index])
            })
            .min_by_key(|card| card.index)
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
        let left = self.column_left(placement) + px(visual::PAGE_PADDING);
        let distance = hit_distance(placement, point, left, self.columns.card_width);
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

    pub(super) fn visible_range_exact(
        &self,
        scroll_y: Pixels,
        viewport_height: Pixels,
    ) -> Option<Range<usize>> {
        let end_y = scroll_y + viewport_height;
        self.column_placements
            .iter()
            .filter_map(|column| {
                let cards = &column[self.column_range(column, scroll_y, end_y)];
                Some(*cards.first()?..*cards.last()? + 1)
            })
            .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))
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

fn place(ends: &mut [Pixels], height: Pixels) -> (usize, Pixels) {
    let column = (1..ends.len()).fold(0, |left, right| {
        if ends[right] < ends[left] {
            right
        } else {
            left
        }
    });
    let top = ends[column];
    ends[column] += height;
    (column, top)
}

fn hit_distance(
    placement: Placement,
    point: Point<Pixels>,
    card_left: Pixels,
    card_width: Pixels,
) -> f32 {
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

    fn layout(heights: &[f32], count: u8) -> Layout {
        let mut layout = Layout::default();
        layout.rebuild(
            &sizes(heights),
            Columns::new(px(600.), CardDensity::Standard, count),
        );
        layout
    }

    #[test]
    fn masonry_assigns_each_card_to_the_shortest_column() {
        let layout = layout(&[100., 200., 80., 120.], 2);
        let columns = layout
            .placements
            .iter()
            .map(|p| p.column)
            .collect::<Vec<_>>();
        assert_eq!(columns, [0, 1, 0, 0]);
    }

    #[test]
    fn masonry_total_height_uses_the_tallest_column() {
        let extra = px(visual::last_row_extra(CardDensity::Standard));
        assert_eq!(layout(&[200., 100.], 2).total_height(), px(200.) + extra);
        assert_eq!(layout(&[], 2).total_height(), px(0.));
    }

    #[test]
    fn end_scroll_clears_the_floating_control_only_on_long_timelines() {
        let layout = layout(&[100.; 12], 3);
        let viewport = px(150.);
        let last = layout.placement(11).unwrap();
        let end = layout.scroll_height(viewport) - viewport;
        let button_top = viewport - px(super::super::history_scroll_top::BOTTOM_CLEARANCE);
        assert!(last.top + last.height - end <= button_top);
        assert_eq!(layout.scroll_height(px(420.)), layout.total_height());
    }

    #[test]
    fn hit_testing_returns_the_card_and_insert_side() {
        let layout = layout(&[100., 200.], 2);
        let placement = layout.placement(0).unwrap();
        assert_eq!(
            layout.target_at(Point::new(
                layout.column_left(placement) + px(10.),
                placement.top + px(90.),
            )),
            Some((0, true))
        );
    }

    #[test]
    fn preview_matches_the_rebuilt_layout_in_both_directions() {
        let original = layout(&[200., 120., 75., 80., 135., 60.], 3);
        for (source, target, after, reordered) in [
            (2, 4, true, [0, 1, 3, 4, 2, 5]),
            (4, 2, false, [0, 1, 4, 2, 3, 5]),
        ] {
            let movement = DragPlacement::new(source, target, after).unwrap();
            let heights = reordered.map(|index| f32::from(original.placements[index].height));
            let rebuilt = layout(&heights, 3);
            let shifts: HashMap<_, _> = original
                .preview_offsets(
                    movement,
                    original.placements[source].height,
                    reordered.len(),
                )
                .collect();
            let preview = reordered.map(|index| {
                let before = original.origin(index).unwrap();
                let shift = shifts.get(&index).copied().unwrap_or_default();
                before + Point::new(px(shift.x), px(shift.y))
            });
            assert_eq!(
                preview,
                std::array::from_fn(|index| rebuilt.origin(index).unwrap())
            );
        }
    }

    #[test]
    fn crossing_pin_boundary_reflows_following_cards_even_without_an_index_change() {
        let original = layout(&[80., 80., 80., 80., 80., 80.], 2);
        let rebuilt = layout(&[120., 80., 80., 80., 80., 80.], 2);
        let movement = DragPlacement {
            source: 0,
            insertion: 0,
        };
        let shifts: HashMap<_, _> = original.preview_offsets(movement, px(120.), 4).collect();
        for index in 0..4 {
            let delta = shifts.get(&index).copied().unwrap_or_default();
            assert_eq!(
                original.origin(index).unwrap() + Point::new(px(delta.x), px(delta.y)),
                rebuilt.origin(index).unwrap()
            );
        }
        assert!(shifts.keys().all(|index| *index < 4));
    }

    #[test]
    fn resizing_retargets_the_same_hovered_card_from_its_painted_offset() {
        let mut motion = DragMotion::default();
        let movement = DragPlacement::new(0, 1, true);
        motion.preview(movement, false, |_| {
            HashMap::from([(1, Point::new(50., 0.))])
        });
        motion.progress.set(0.5);
        motion.invalidate_preview();
        motion.preview(movement, false, |_| {
            HashMap::from([(1, Point::new(80., 0.))])
        });

        let (from, to, _, _) = motion.offset(1).unwrap();
        assert_eq!((from.x, to.x), (25., 80.));
    }

    #[test]
    fn drag_motion_retargets_from_the_visible_offset() {
        let mut motion = DragMotion::default();
        motion.preview(DragPlacement::new(0, 1, true), false, |_| {
            HashMap::from([(1, Point::new(10., 0.))])
        });
        motion.progress.set(0.5);
        motion.preview(DragPlacement::new(0, 2, true), false, |_| {
            HashMap::from([(1, Point::new(20., 0.))])
        });

        let (from, to, _, _) = motion.offset(1).unwrap();
        assert_eq!((from.x, to.x), (5., 20.));
    }

    #[test]
    fn landing_replaces_the_drag_preview_and_expires() {
        let mut motion = DragMotion::default();
        motion.preview(DragPlacement::new(0, 1, true), false, |_| {
            HashMap::from([(1, Point::new(10., 0.))])
        });
        motion.land(HashMap::from([(1, Point::new(-65., 20.))]));
        assert_eq!(motion.painted_offset(1), Point::new(-65., 20.));
        motion.progress.set(1.);
        assert!(motion.offset(1).is_none());
    }
}

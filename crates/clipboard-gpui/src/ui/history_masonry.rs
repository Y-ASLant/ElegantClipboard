use gpui_kit::{Pixels, Point, Size, px};

use super::visual;
use clipboard_core::preferences::{CardDensity, HistoryLayoutMode};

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

#[derive(Default)]
pub(super) struct Layout {
    placements: Vec<Placement>,
    total_height: Pixels,
    column_width: Pixels,
    card_width: Pixels,
    columns: usize,
    column_gap: Pixels,
    vertical_gap: Pixels,
}

impl Layout {
    pub(super) fn rebuild(
        &mut self,
        sizes: &[Size<Pixels>],
        available_width: Pixels,
        density: CardDensity,
        mode: HistoryLayoutMode,
        columns: u8,
    ) {
        self.column_gap = px(masonry_gap(density));
        self.vertical_gap = px(0.);
        self.columns = if mode == HistoryLayoutMode::Masonry {
            usize::from(columns.clamp(2, 3))
        } else {
            1
        };
        self.placements.clear();
        if sizes.is_empty() {
            self.total_height = px(0.);
            self.column_width = px(0.);
            self.card_width = px(0.);
            return;
        }

        let usable = (available_width - px(2. * HORIZONTAL_INSET) - px(2. * visual::PAGE_PADDING))
            .max(px(1.));
        let column_gap = self.column_gap * self.columns.saturating_sub(1) as f32;
        self.card_width = ((usable - column_gap) / self.columns as f32).max(px(1.));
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
            self.placements.push(Placement {
                index,
                column,
                top,
                width: self.column_width,
                height,
            });
            heights[column] = top + height + self.vertical_gap;
        }

        self.total_height = (heights.into_iter().max().unwrap_or(px(0.)) - self.vertical_gap)
            .max(px(0.))
            + px(HORIZONTAL_INSET);
    }

    pub(super) fn total_height(&self) -> Pixels {
        self.total_height
    }

    pub(super) fn card_width(&self) -> Pixels {
        self.card_width
    }

    pub(super) fn column_left(&self, placement: Placement) -> Pixels {
        px(HORIZONTAL_INSET) + (placement.column as f32) * (self.card_width + self.column_gap)
    }

    pub(super) fn placement(&self, index: usize) -> Option<Placement> {
        self.placements.get(index).copied()
    }

    pub(super) fn target_at(&self, point: Point<Pixels>) -> Option<(usize, bool)> {
        let gap = self.column_gap;
        let card_width = self.card_width;
        self.placements
            .iter()
            .min_by(|left, right| {
                hit_distance(**left, point, card_width, gap)
                    .partial_cmp(&hit_distance(**right, point, card_width, gap))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|placement| {
                (
                    placement.index,
                    point.y >= placement.top + placement.height / 2.,
                )
            })
    }
    pub(super) fn placements_in_view(
        &self,
        scroll_y: Pixels,
        viewport_height: Pixels,
    ) -> impl Iterator<Item = Placement> + '_ {
        let start = f32::from(scroll_y) - OVERSCAN;
        let end = f32::from(scroll_y + viewport_height) + OVERSCAN;
        self.placements.iter().copied().filter(move |placement| {
            let top = f32::from(placement.top);
            top + f32::from(placement.height) >= start && top <= end
        })
    }

    pub(super) fn visible_range(
        &self,
        scroll_y: Pixels,
        viewport_height: Pixels,
    ) -> Option<std::ops::Range<usize>> {
        self.range_with_padding(scroll_y, viewport_height, OVERSCAN)
    }

    pub(super) fn visible_range_exact(
        &self,
        scroll_y: Pixels,
        viewport_height: Pixels,
    ) -> Option<std::ops::Range<usize>> {
        self.range_with_padding(scroll_y, viewport_height, 0.)
    }

    fn range_with_padding(
        &self,
        scroll_y: Pixels,
        viewport_height: Pixels,
        padding: f32,
    ) -> Option<std::ops::Range<usize>> {
        let start = f32::from(scroll_y) - padding;
        let end = f32::from(scroll_y + viewport_height) + padding;
        let mut range: Option<std::ops::Range<usize>> = None;
        for placement in self.placements.iter().copied().filter(|placement| {
            let top = f32::from(placement.top);
            top + f32::from(placement.height) >= start && top <= end
        }) {
            range = Some(match range {
                Some(range) => range.start.min(placement.index)..range.end.max(placement.index + 1),
                None => placement.index..placement.index + 1,
            });
        }
        range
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
                    layout.column_left(placement) + layout.card_width() + px(4.),
                    placement.top + px(90.),
                ))
                .is_some()
        );
    }
}

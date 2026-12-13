use super::*;
use gpui_kit::component::menu::PopupMenu;

use std::{cell::RefCell, ops::Range};

// PopupMenu rows are rems(1.625), with p_1 padding and gap_y_0p5.
const MENU_ITEM_REM: f32 = 1.625;
const MENU_PAD_REM: f32 = 0.25;
const MENU_GAP_REM: f32 = 0.125;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowKind {
    Item,
    Submenu(usize),
    Separator,
}

#[derive(Default)]
pub(super) struct MenuRows {
    pub(super) kinds: Vec<RowKind>,
    pub(super) submenus: Vec<Entity<PopupMenu>>,
}

thread_local! {
    static MENU_ROWS: RefCell<Option<MenuRows>> = const { RefCell::new(None) };
}

pub(super) fn collect_menu_rows<T>(build: impl FnOnce() -> T) -> (T, MenuRows) {
    let previous = MENU_ROWS.with(|current| current.replace(Some(MenuRows::default())));
    let menu = build();
    (
        menu,
        MENU_ROWS.with(|current| current.replace(previous).unwrap()),
    )
}

pub(super) fn note_menu_row(kind: RowKind) {
    MENU_ROWS.with(|current| {
        if let Some(rows) = current.borrow_mut().as_mut() {
            rows.kinds.push(kind);
        }
    });
}

pub(super) fn note_submenu_row(visible: Entity<PopupMenu>) {
    MENU_ROWS.with(|current| {
        if let Some(rows) = current.borrow_mut().as_mut() {
            rows.kinds.push(RowKind::Submenu(rows.submenus.len()));
            rows.submenus.push(visible);
        }
    });
}

fn row_layouts(
    menu: Bounds<Pixels>,
    rows: &[RowKind],
    rem: Pixels,
) -> impl Iterator<Item = (RowKind, Range<Pixels>)> + '_ {
    let item = rem * MENU_ITEM_REM;
    let gap = rem * MENU_GAP_REM;
    let mut y = menu.top() + rem * MENU_PAD_REM;
    rows.iter().copied().filter_map(move |row| {
        if row == RowKind::Separator {
            y += gap * 3. + px(2.);
            return None;
        }
        let top = y;
        y += item + gap;
        Some((row, top..top + item))
    })
}

pub(super) fn hit_row(
    menu: Bounds<Pixels>,
    pointer: Point<Pixels>,
    rows: &[RowKind],
    rem: Pixels,
) -> Option<RowKind> {
    if pointer.x < menu.left() || pointer.x > menu.right() {
        return None;
    }
    row_layouts(menu, rows, rem)
        .find(|(_, span)| span.contains(&pointer.y))
        .map(|(row, _)| row)
}

/// Align the first child row, not its menu's padded outer edge, with the trigger.
pub(super) fn submenu_top(
    menu: Bounds<Pixels>,
    rows: &[RowKind],
    index: usize,
    rem: Pixels,
) -> Option<Pixels> {
    row_layouts(menu, rows, rem)
        .find(|(row, _)| *row == RowKind::Submenu(index))
        .map(|(_, span)| span.start - rem * MENU_PAD_REM)
}

pub(super) fn next_submenu(active: Option<usize>, hit: Option<RowKind>) -> Option<usize> {
    match hit {
        Some(RowKind::Submenu(index)) => Some(index),
        Some(RowKind::Item) => None,
        // Crossing a gap or leaving the parent for the child is not a row change.
        _ => active,
    }
}

#[cfg(test)]
mod tests {
    use super::{RowKind, hit_row, next_submenu, submenu_top};
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn moving_straight_from_the_trigger_lands_on_the_first_child_row() {
        let rows = [RowKind::Item, RowKind::Separator, RowKind::Submenu(0)];
        let parent = Bounds::new(point(px(0.), px(8.)), size(px(240.), px(110.)));
        for rem in [px(12.), px(14.), px(18.)] {
            let top = submenu_top(parent, &rows, 0, rem).unwrap();
            let child = Bounds::new(point(parent.right(), top), size(px(216.), px(80.)));
            let mut crossed = false;
            for y in 8..118 {
                let y = px(y as f32);
                if hit_row(parent, point(px(230.), y), &rows, rem) == Some(RowKind::Submenu(0)) {
                    crossed = true;
                    assert_eq!(
                        hit_row(
                            child,
                            point(px(250.), y),
                            &[RowKind::Item, RowKind::Submenu(1)],
                            rem
                        ),
                        Some(RowKind::Item)
                    );
                }
            }
            assert!(crossed);
        }
    }

    #[test]
    fn submenu_survives_gaps_and_crossing_into_child_until_another_row_is_hit() {
        let menu = Bounds::new(point(px(0.), px(0.)), size(px(240.), px(120.)));
        let rows = [
            RowKind::Submenu(0),
            RowKind::Separator,
            RowKind::Item,
            RowKind::Submenu(1),
        ];
        let hit = |x, y| hit_row(menu, point(px(x), px(y)), &rows, px(16.));
        assert_eq!(next_submenu(None, hit(245., 20.)), None);
        let active = next_submenu(None, hit(220., 20.));
        assert_eq!(active, Some(0));
        assert_eq!(next_submenu(active, hit(220., 34.)), Some(0));
        assert_eq!(next_submenu(active, hit(245., 34.)), Some(0));
        assert_eq!(next_submenu(active, hit(220., 50.)), None);
        assert_eq!(next_submenu(active, hit(220., 82.)), Some(1));
    }
}

use super::*;
use gpui_kit::component::menu::PopupMenu;

use std::cell::RefCell;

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
    static MENU_ROWS: Cell<Option<Rc<RefCell<MenuRows>>>> = const { Cell::new(None) };
}

pub(super) fn collect_menu_rows(rows: Rc<RefCell<MenuRows>>) {
    MENU_ROWS.with(|current| current.set(Some(rows)));
}

pub(super) fn finish_menu_rows() {
    MENU_ROWS.with(|current| current.set(None));
}

pub(super) fn note_menu_row(kind: RowKind) {
    MENU_ROWS.with(|current| {
        if let Some(rows) = current.take() {
            rows.borrow_mut().kinds.push(kind);
            current.set(Some(rows));
        }
    });
}

pub(super) fn note_submenu_row(visible: Entity<PopupMenu>) {
    MENU_ROWS.with(|current| {
        if let Some(rows) = current.take() {
            let mut rows_mut = rows.borrow_mut();
            let index = rows_mut.submenus.len();
            rows_mut.submenus.push(visible);
            rows_mut.kinds.push(RowKind::Submenu(index));
            drop(rows_mut);
            current.set(Some(rows));
        }
    });
}

fn row_layouts(
    menu: Bounds<Pixels>,
    rows: &[RowKind],
    rem: Pixels,
) -> Vec<(usize, RowKind, Pixels, Pixels)> {
    let item = rem * MENU_ITEM_REM;
    let gap = rem * MENU_GAP_REM;
    let pad = rem * MENU_PAD_REM;
    let mut y = menu.top() + pad;
    let mut layouts = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().copied().enumerate() {
        let advance = match row {
            RowKind::Separator => gap * 2. + px(2.) + gap,
            RowKind::Item | RowKind::Submenu(_) => {
                layouts.push((index, row, y, y + item));
                item + gap
            }
        };
        y += advance;
    }
    layouts
}

pub(super) fn hit_row(
    menu: Bounds<Pixels>,
    pointer: Point<Pixels>,
    rows: &[RowKind],
    rem: Pixels,
    edge: Pixels,
) -> Option<RowKind> {
    if pointer.x < menu.left() - edge || pointer.x > menu.right() + edge {
        return None;
    }
    row_layouts(menu, rows, rem)
        .into_iter()
        .find(|(_, _, top, bottom)| pointer.y >= *top && pointer.y < *bottom)
        .map(|(_, row, _, _)| row)
}

pub(super) fn row_top(
    menu: Bounds<Pixels>,
    rows: &[RowKind],
    index: usize,
    rem: Pixels,
) -> Option<Pixels> {
    row_layouts(menu, rows, rem)
        .into_iter()
        .find(|(row_index, _, _, _)| *row_index == index)
        .map(|(_, _, top, _)| top)
}

#[cfg(test)]
mod tests {
    use super::{RowKind, hit_row};
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn hit_row_distinguishes_items_and_submenus() {
        let menu = Bounds::new(point(px(0.), px(0.)), size(px(240.), px(300.)));
        let rows = [RowKind::Item, RowKind::Item, RowKind::Submenu(0)];
        let rem = px(16.);
        assert_eq!(
            hit_row(menu, point(px(20.), px(70.)), &rows, rem, px(8.)),
            Some(RowKind::Submenu(0))
        );
        assert_eq!(
            hit_row(menu, point(px(20.), px(40.)), &rows, rem, px(8.)),
            Some(RowKind::Item)
        );
        assert_eq!(
            hit_row(menu, point(px(300.), px(70.)), &rows, rem, px(8.)),
            None
        );
    }
}

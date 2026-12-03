use super::menu_rows::{MenuRows, RowKind, collect_menu_rows, finish_menu_rows, hit_row, row_top};
use super::*;
use gpui_kit::Size as Extent;
use gpui_kit::component::menu::PopupMenu;

use std::cell::RefCell;

const MENU_SLOT: f32 = 328.;
const MENU_HEIGHT: f32 = 480.;
const MENU_SHADOW: f32 = 2.;
// PopupMenu uses rems(0.25) padding around its rows.
const MENU_PAD_REM: f32 = 0.25;

type MenuBuild = Box<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;
type PlacedKey = (i32, i32, i32, i32);

pub(super) struct HistoryMenuWindow {
    menu: Option<Entity<PopupMenu>>,
    build: Option<MenuBuild>,
    armed: bool,
    shown: Rc<Cell<bool>>,
    rows: Rc<RefCell<MenuRows>>,
    menu_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    submenu_window: Option<AnyWindowHandle>,
    active_submenu: Option<usize>,
    submenu_generation: u64,
    is_submenu: bool,
    dismiss_bound: bool,
    submenu_dismiss_bound: bool,
    anchor: Point<Pixels>,
    flip_x: Option<Pixels>,
    screen: Bounds<Pixels>,
    fitted: Rc<Cell<Option<PlacedKey>>>,
    _activation: Subscription,
}

impl HistoryMenuWindow {
    pub(super) fn open(
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
        owner: Entity<ClipboardView>,
        build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) {
        owner.update(cx, |view, cx| {
            view.close_hover_preview("history_menu_opening", cx);
            if let Some(existing) = view.history_menu_window.take() {
                let _ = existing.update(cx, |_, window, _| window.remove_window());
            }
        });
        let cursor = window.bounds().origin + position;
        let screen = window
            .display(cx)
            .map_or(window.bounds(), |display| display.visible_bounds());
        let initial = initial_menu_bounds(cursor, screen);
        let display_id = window.display(cx).map(|display| display.id());
        let weak = owner.downgrade();
        let release_owner = weak.clone();
        let opened = cx.open_window(
            menu_window_options(initial, display_id, "com.aslant.ElegantClipboard.menu"),
            {
                move |window, cx| {
                    cx.new(|cx| {
                        Self::new(
                            None,
                            Some(Box::new(build)),
                            cursor,
                            screen,
                            false,
                            None,
                            Some(release_owner),
                            window,
                            cx,
                        )
                    })
                }
            },
        );
        if let Ok(opened) = opened {
            let scale = window.scale_factor();
            let native = opened
                .update(cx, |_, menu_window, _| {
                    native_window::window_id(menu_window)
                })
                .ok()
                .flatten();
            if let Some(native) = native {
                place_menu_window(native, initial, scale, false);
            }
            if let Some(owner) = weak.upgrade() {
                owner.update(cx, |view, _| view.history_menu_window = Some(opened.into()));
            }
        }
    }

    fn open_submenu(
        anchor: Point<Pixels>,
        flip_x: Pixels,
        screen: Bounds<Pixels>,
        display_id: Option<DisplayId>,
        scale: f32,
        menu: Entity<PopupMenu>,
        cx: &mut App,
    ) -> anyhow::Result<WindowHandle<Self>> {
        let initial = initial_menu_bounds(anchor, screen);
        let opened = cx.open_window(
            menu_window_options(initial, display_id, "com.aslant.ElegantClipboard.submenu"),
            move |window, cx| {
                cx.new(|cx| {
                    Self::new(
                        Some(menu),
                        None,
                        anchor,
                        screen,
                        true,
                        Some(flip_x),
                        None,
                        window,
                        cx,
                    )
                })
            },
        )?;
        let native = opened
            .update(cx, |_, menu_window, _| {
                native_window::window_id(menu_window)
            })
            .ok()
            .flatten();
        if let Some(native) = native {
            place_menu_window(native, initial, scale, true);
        }
        Ok(opened)
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        menu: Option<Entity<PopupMenu>>,
        build: Option<MenuBuild>,
        anchor: Point<Pixels>,
        screen: Bounds<Pixels>,
        is_submenu: bool,
        flip_x: Option<Pixels>,
        release_owner: Option<WeakEntity<ClipboardView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let armed = window.is_window_active();
        let _activation =
            cx.observe_window_activation(window, |this: &mut HistoryMenuWindow, window, _| {
                if window.is_window_active() {
                    this.armed = true;
                } else if this.armed {
                    window.remove_window();
                }
            });
        if let Some(owner) = release_owner {
            window_lifecycle::bind_satellite_release(owner, window, cx);
        }
        cx.on_release(|this, cx| {
            if let Some(submenu) = this.submenu_window.take() {
                let _ = submenu.update(cx, |_, window, _| window.remove_window());
            }
        })
        .detach();
        HistoryMenuWindow {
            menu,
            build,
            armed,
            shown: Rc::new(Cell::new(false)),
            rows: Rc::new(RefCell::new(MenuRows::default())),
            menu_bounds: Rc::new(Cell::new(None)),
            submenu_window: None,
            active_submenu: None,
            submenu_generation: 0,
            is_submenu,
            dismiss_bound: false,
            submenu_dismiss_bound: false,
            anchor,
            flip_x,
            screen,
            fitted: Rc::new(Cell::new(None)),
            _activation,
        }
    }
}
fn menu_window_options(
    bounds: Bounds<Pixels>,
    display_id: Option<DisplayId>,
    app_id: &'static str,
) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        titlebar: None,
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        focus: false,
        show: false,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_min_size: Some(size(px(1.), px(1.))),
        app_id: Some(app_id.into()),
        ..Default::default()
    }
}
fn initial_menu_bounds(anchor: Point<Pixels>, screen: Bounds<Pixels>) -> Bounds<Pixels> {
    let width = px(MENU_SLOT).min(screen.size.width);
    let height = px(MENU_HEIGHT).min(screen.size.height);
    let origin_x = anchor
        .x
        .clamp(screen.left(), (screen.right() - width).max(screen.left()));
    let mut origin_y = anchor.y;
    if origin_y + height > screen.bottom() {
        origin_y = (screen.bottom() - height).max(screen.top());
    }
    Bounds::new(point(origin_x, origin_y), size(width, height))
}

#[cfg(target_os = "macos")]
fn place_menu_window(native: isize, bounds: Bounds<Pixels>, _scale: f32, submenu: bool) {
    native_window::prepare_menu_window(native, submenu);
    // AppKit uses logical points; resize before moving because it can move the top edge.
    let result = clipboard_platform::external_drag::resize_drag_preview(
        native,
        f32::from(bounds.size.width).round() as i32,
        f32::from(bounds.size.height).round() as i32,
    )
    .and_then(|()| {
        clipboard_platform::external_drag::move_drag_preview(
            native,
            f32::from(bounds.left()).round() as i32,
            f32::from(bounds.top()).round() as i32,
        )
    });
    if let Err(error) = result {
        tracing::warn!(%error, "failed to position macOS menu window");
    }
}

#[cfg(not(target_os = "macos"))]
fn place_menu_window(native: isize, bounds: Bounds<Pixels>, scale: f32, _submenu: bool) {
    #[cfg(windows)]
    let _ = crate::native::preview::suppress_activation(native);
    #[cfg(windows)]
    let _ = crate::native::preview::set_bounds(native, bounds, scale);
    #[cfg(not(windows))]
    {
        let _ = clipboard_platform::external_drag::move_drag_preview(
            native,
            (f32::from(bounds.left()) * scale).round() as i32,
            (f32::from(bounds.top()) * scale).round() as i32,
        );
        let _ = clipboard_platform::external_drag::resize_drag_preview(
            native,
            (f32::from(bounds.size.width) * scale).round() as i32,
            (f32::from(bounds.size.height) * scale).round() as i32,
        );
    }
}

// global_mut avoids Theme::update redrawing every window; restore after this update.
fn use_card_radius(cx: &mut Context<HistoryMenuWindow>) {
    let radius = crate::card_radius::card_radius(cx);
    let previous = gpui_kit::component::Theme::global(cx).radius;
    if previous == radius {
        return;
    }
    gpui_kit::component::Theme::global_mut(cx).radius = radius;
    cx.defer(move |cx| {
        gpui_kit::component::Theme::global_mut(cx).radius = previous;
    });
}
fn fitted_menu_bounds(
    anchor: Point<Pixels>,
    flip_x: Option<Pixels>,
    screen: Bounds<Pixels>,
    menu: Extent<Pixels>,
) -> Bounds<Pixels> {
    let pad = px(MENU_SHADOW);
    let width = (menu.width + pad * 2.).min(screen.size.width).max(px(1.));
    let height = (menu.height + pad * 2.).min(screen.size.height).max(px(1.));
    let mut origin_x = anchor.x - pad;
    let mut origin_y = anchor.y - pad;
    if origin_y + height > screen.bottom() {
        origin_y = anchor.y - height + pad;
    }
    if origin_x + width > screen.right() {
        origin_x = flip_x.map_or(screen.right() - width, |flip_x| flip_x - width);
    }
    origin_x = origin_x.max(screen.left());
    origin_y = origin_y.max(screen.top());
    Bounds::new(point(origin_x, origin_y), size(width, height))
}

fn placed_key(bounds: Bounds<Pixels>) -> PlacedKey {
    (
        f32::from(bounds.origin.x).round() as i32,
        f32::from(bounds.origin.y).round() as i32,
        f32::from(bounds.size.width).round() as i32,
        f32::from(bounds.size.height).round() as i32,
    )
}

impl HistoryMenuWindow {
    fn close_from_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if self.is_submenu
            && let Some(menu) = &self.menu
        {
            menu.update(cx, |_, cx| cx.emit(DismissEvent));
        }
        window.remove_window();
    }

    fn close_submenu_window(&mut self, cx: &mut Context<Self>) {
        if let Some(submenu) = self.submenu_window.take() {
            cx.defer(move |cx| {
                let _ = submenu.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    fn sync_submenu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_submenu || !self.shown.get() {
            return;
        }
        let Some(menu_bounds) = self.menu_bounds.get() else {
            return;
        };
        let rem = window.rem_size();
        let pointer = window.mouse_position();
        let (hit, focused, row_count) = {
            let rows = self.rows.borrow();
            let hit = hit_row(menu_bounds, pointer, &rows.kinds, rem, px(MENU_SHADOW));
            let focused = rows
                .submenus
                .iter()
                .position(|row| row.focus_handle(cx).contains_focused(window, cx));
            (hit, focused, rows.kinds.len())
        };
        if row_count == 0 {
            return;
        }
        let target = match hit {
            Some(RowKind::Submenu(index)) => Some(index),
            Some(RowKind::Item) => None,
            _ => focused,
        };
        if target == self.active_submenu {
            return;
        }
        self.submenu_generation += 1;
        let generation = self.submenu_generation;
        self.close_submenu_window(cx);
        self.active_submenu = target;
        let Some(index) = target else {
            return;
        };
        let (submenu, submenu_row, anchor, display_id, scale) =
            {
                let rows = self.rows.borrow();
                let Some(submenu) = rows.submenus.get(index).cloned() else {
                    return;
                };
                let Some(submenu_row) = rows.kinds.iter().position(
                    |row| matches!(row, RowKind::Submenu(row_index) if *row_index == index),
                ) else {
                    return;
                };
                let Some(row_top) = row_top(menu_bounds, &rows.kinds, submenu_row, rem) else {
                    return;
                };
                let pad = rems(MENU_PAD_REM).to_pixels(rem);
                let overlap = rems(0.5).to_pixels(rem);
                let top_offset = rems(1.).to_pixels(rem);
                let local = point(
                    menu_bounds.left() + pad + menu_bounds.size.width - overlap,
                    row_top - top_offset,
                );
                (
                    submenu,
                    submenu_row,
                    window.bounds().origin + local,
                    window.display(cx).map(|display| display.id()),
                    window.scale_factor(),
                )
            };
        let _ = submenu_row;
        let pad = rems(MENU_PAD_REM).to_pixels(rem);
        let flip_x = window.bounds().origin.x + menu_bounds.left() + pad + rems(0.5).to_pixels(rem);
        let screen = self.screen;
        cx.spawn(async move |parent, cx| {
            let Some(parent) = parent.upgrade() else {
                return;
            };
            let current = parent.update(cx, |this, _| {
                this.active_submenu == Some(index) && this.submenu_generation == generation
            });
            if !current {
                return;
            }
            let opened = cx.update(|cx| {
                HistoryMenuWindow::open_submenu(
                    anchor, flip_x, screen, display_id, scale, submenu, cx,
                )
            });
            let Ok(opened) = opened else {
                return;
            };
            let keep = parent.update(cx, |this, _| {
                if this.active_submenu == Some(index) && this.submenu_generation == generation {
                    this.submenu_window = Some(opened.into());
                    true
                } else {
                    false
                }
            });
            if !keep {
                let _ = opened.update(cx, |_, window, _| window.remove_window());
            }
        })
        .detach();
    }
}

impl Render for HistoryMenuWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // On macOS, keep the clear native background prepared before showing.
        // GPUI's Transparent setter restores a nonzero alpha for window shadows.
        #[cfg(not(target_os = "macos"))]
        window.set_background_appearance(WindowBackgroundAppearance::Transparent);
        use_card_radius(cx);
        // This standalone menu has no Kit Root to apply the interface font scale.
        window.set_rem_size(cx.theme().font_size);
        if self.menu.is_none()
            && let Some(build) = self.build.take()
        {
            let rows = self.rows.clone();
            collect_menu_rows(rows);
            let menu = PopupMenu::build(window, cx, build);
            finish_menu_rows();
            self.menu = Some(menu);
        }
        if !self.dismiss_bound
            && let Some(menu) = &self.menu
        {
            let rows = self.rows.clone();
            let menu_bounds = self.menu_bounds.clone();
            window
                .subscribe(menu, cx, move |_, _: &DismissEvent, window, _| {
                    // ElementItem activation emits dismiss even for a submenu row; keep
                    // that mouse click open because hover already owns the flyout.
                    let submenu_row_click = !window.last_input_was_keyboard()
                        && menu_bounds.get().is_some_and(|bounds| {
                            matches!(
                                hit_row(
                                    bounds,
                                    window.mouse_position(),
                                    &rows.borrow().kinds,
                                    window.rem_size(),
                                    px(MENU_SHADOW),
                                ),
                                Some(RowKind::Submenu(_))
                            )
                        });
                    if !submenu_row_click {
                        window.remove_window()
                    }
                })
                .detach();
            self.dismiss_bound = true;
        }
        if !self.submenu_dismiss_bound && !self.is_submenu {
            let submenus = self.rows.borrow().submenus.to_vec();
            if !submenus.is_empty() {
                for submenu in submenus {
                    window
                        .subscribe(&submenu, cx, |_, _: &DismissEvent, window, _| {
                            window.remove_window()
                        })
                        .detach();
                }
                self.submenu_dismiss_bound = true;
            }
        }
        self.sync_submenu(window, cx);
        let menu = self.menu.clone();
        let anchor = self.anchor;
        let screen = self.screen;
        let fitted = self.fitted.clone();
        let menu_bounds = self.menu_bounds.clone();
        let shown = self.shown.clone();
        let submenu = self.is_submenu;
        let flip_x = self.flip_x;
        div()
            .size_full()
            .occlude()
            .flex()
            .flex_col()
            .items_start()
            .font_family(cx.theme().font_family.clone())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_from_input(window, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| this.close_from_input(window, cx)),
            )
            .when_some(menu, |layer, menu| {
                layer.child(
                    div().m(px(MENU_SHADOW)).max_w(px(320.)).child(menu).child(
                        canvas(
                            move |bounds, window, cx| {
                                if bounds.size.width < px(1.) || bounds.size.height < px(1.) {
                                    return;
                                }
                                menu_bounds.set(Some(bounds));
                                let placed =
                                    fitted_menu_bounds(anchor, flip_x, screen, bounds.size);
                                let Some(native) = native_window::window_id(window) else {
                                    return;
                                };
                                let key = placed_key(placed);
                                if fitted.get() == Some(key) {
                                    return;
                                }
                                fitted.set(Some(key));
                                let scale = window.scale_factor();
                                let reveal = !shown.get();
                                shown.set(true);
                                cx.defer(move |_| {
                                    place_menu_window(native, placed, scale, submenu);
                                    if reveal {
                                        let _ =
                                            clipboard_platform::external_drag::show_drag_preview(
                                                native,
                                            );
                                    }
                                });
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{MENU_SHADOW, fitted_menu_bounds};
    use gpui_kit::{Bounds, Pixels, point, px, size};

    fn screen() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(800.)))
    }

    #[test]
    fn closed_menu_window_matches_the_menu_not_a_fixed_slot() {
        let menu = size(px(240.), px(300.));
        let anchor = point(px(400.), px(200.));
        let bounds = fitted_menu_bounds(anchor, None, screen(), menu);
        assert_eq!(bounds.size, size(px(244.), px(304.)));
        assert_eq!(bounds.origin, point(px(398.), px(198.)));
    }

    #[test]
    fn submenu_near_the_right_edge_flips_left_of_the_parent() {
        let menu = size(px(240.), px(120.));
        let anchor = point(px(1120.), px(200.));
        let bounds = fitted_menu_bounds(anchor, Some(px(500.)), screen(), menu);
        assert_eq!(bounds.right(), px(500.));
    }

    #[test]
    fn menu_near_the_bottom_flips_above_the_cursor() {
        let menu = size(px(240.), px(120.));
        let anchor = point(px(100.), px(760.));
        let bounds = fitted_menu_bounds(anchor, None, screen(), menu);
        assert_eq!(bounds.bottom(), anchor.y + px(MENU_SHADOW));
    }
}

use super::menu_host::{MENU_SHADOW, MenuPlacement};
use super::menu_rows::{
    MenuRows, RowKind, collect_menu_rows, hit_row, next_submenu, submenu_row_top,
};
use super::*;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{AvailableSpace, Size};

pub(super) struct PendingMenu {
    menu: Entity<PopupMenu>,
    // Keep the identity until opening completes so dismissal also cancels an in-flight menu.
    layout: Option<(MenuRows, MenuPlacement)>,
}

pub(super) struct HistoryMenuWindow {
    menu: Entity<PopupMenu>,
    content_bounds: Bounds<Pixels>,
    rows: MenuRows,
    is_submenu: bool,
    armed: bool,
    active_submenu: Option<usize>,
    submenu_generation: u64,
    submenu: Option<WindowHandle<Self>>,
}

impl HistoryMenuWindow {
    pub(super) fn open(
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
        owner: Entity<ClipboardView>,
        build: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
    ) {
        let placement = match MenuPlacement::new(window, cx, position, None) {
            Ok(placement) => placement,
            Err(error) => {
                tracing::warn!(%error, "failed to position history menu");
                return;
            }
        };
        let (menu, rows) = collect_menu_rows(|| PopupMenu::build(window, cx, build));
        owner.update(cx, |view, cx| {
            view.close_hover_preview("history_menu_opening", cx);
            view.close_history_menu(cx);
            view.pending_history_menu = Some(PendingMenu {
                menu,
                layout: Some((rows, placement)),
            });
            cx.notify();
        });
    }

    fn show(
        menu: Entity<PopupMenu>,
        (rows, placement): (MenuRows, MenuPlacement),
        measured: Size<Pixels>,
        owner: Option<WeakEntity<ClipboardView>>,
        cx: &mut App,
        accept: impl FnOnce(Option<WindowHandle<Self>>, &mut App) -> bool + 'static,
    ) {
        let (options, bounds) = placement.options(measured);
        let pad = px(MENU_SHADOW);
        let content_bounds = Bounds::new(point(pad, pad), measured);
        let opening = cx.open_window(options, move |window, cx| {
            cx.new(|cx| Self::new(menu, content_bounds, rows, owner, window, cx))
        });
        cx.spawn(async move |cx| {
            let result = opening.await;
            let current = cx.update(|cx| accept(result.as_ref().ok().copied(), cx));
            let opened = match result {
                Ok(opened) => opened,
                Err(error) => {
                    tracing::warn!(%error, "failed to open history menu");
                    return;
                }
            };
            if current {
                let Ok(Some(native)) =
                    opened.update(cx, |_, window, _| native_window::window_id(window))
                else {
                    return;
                };
                match placement.reveal(native, bounds) {
                    Ok(()) => return,
                    Err(error) => tracing::warn!(%error, "failed to show history menu"),
                }
            }
            let _ = opened.update(cx, |this, window, cx| this.close(window, cx));
        })
        .detach();
    }

    fn new(
        menu: Entity<PopupMenu>,
        content_bounds: Bounds<Pixels>,
        rows: MenuRows,
        owner: Option<WeakEntity<ClipboardView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_submenu = owner.is_none();
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.armed = true;
            } else if this.armed {
                this.close(window, cx);
            }
        })
        .detach();
        cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
            // The visual trigger is a Kit ElementItem; its click must not dismiss the flyout.
            if window.last_input_was_keyboard()
                || !matches!(this.hit(window), Some(RowKind::Submenu(_)))
            {
                this.close(window, cx);
            }
        })
        .detach();
        for submenu in &rows.submenus {
            cx.subscribe_in(submenu, window, |this, _, _: &DismissEvent, window, cx| {
                this.close(window, cx);
            })
            .detach();
        }
        if let Some(owner) = owner {
            window_lifecycle::bind_satellite_release(owner, window, cx);
            cx.on_release(|this, cx| this.close_submenu(cx)).detach();
        }
        Self {
            menu,
            content_bounds,
            rows,
            is_submenu,
            armed: window.is_window_active(),
            active_submenu: None,
            submenu_generation: 0,
            submenu: None,
        }
    }

    pub(super) fn close(&mut self, window: &mut Window, cx: &mut App) {
        self.close_submenu(cx);
        window.remove_window();
    }

    fn close_submenu(&mut self, cx: &mut App) {
        self.submenu_generation += 1;
        if let Some(submenu) = self.submenu.take() {
            let _ = submenu.update(cx, |_, window, _| window.remove_window());
        }
    }

    fn close_from_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if self.is_submenu {
            self.menu.update(cx, |_, cx| cx.emit(DismissEvent));
        }
        self.close(window, cx);
    }

    fn hit(&self, window: &Window) -> Option<RowKind> {
        hit_row(
            self.content_bounds,
            window.mouse_position(),
            &self.rows.kinds,
            window.rem_size(),
        )
    }

    fn submenu_probe(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if self.rows.submenus.is_empty() {
            return None;
        }
        let target = next_submenu(self.active_submenu, self.hit(window));
        if target == self.active_submenu {
            return None;
        }
        self.active_submenu = target;
        self.submenu_generation += 1;
        let generation = self.submenu_generation;
        if let Some(submenu) = self.submenu.take() {
            cx.defer(move |cx| {
                let _ = submenu.update(cx, |_, window, _| window.remove_window());
            });
        }
        let index = target?;
        let bounds = self.content_bounds;
        let rem = window.rem_size();
        let overlap = rem * 0.25;
        let flipped_overlap = if cfg!(windows) { overlap } else { rem * 0.75 };
        let top = submenu_row_top(bounds, &self.rows.kinds, index, rem)? - rem;
        let placement = match MenuPlacement::new(
            window,
            cx,
            point(bounds.right() - overlap, top),
            Some(bounds.left() + flipped_overlap),
        ) {
            Ok(placement) => placement,
            Err(error) => {
                tracing::warn!(%error, "failed to position history submenu");
                return None;
            }
        };
        let menu = self.rows.submenus[index].clone();
        let parent = cx.weak_entity();
        Some(measure_menu(menu.clone(), move |measured, cx| {
            if parent.read_with(cx, |this, _| this.submenu_generation).ok() != Some(generation) {
                return;
            }
            Self::show(
                menu,
                (MenuRows::default(), placement),
                measured,
                None,
                cx,
                move |opened, cx| {
                    parent
                        .update(cx, |this, _| {
                            if this.submenu_generation != generation {
                                return false;
                            }
                            this.submenu = opened;
                            true
                        })
                        .unwrap_or(false)
                },
            );
        }))
    }
}

impl ClipboardView {
    pub(super) fn history_menu_probe(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let pending = self.pending_history_menu.as_ref()?;
        pending.layout.as_ref()?;
        let menu = pending.menu.clone();
        let owner = cx.weak_entity();
        Some(measure_menu(menu.clone(), move |measured, cx| {
            let Ok(Some(layout)) = owner.update(cx, |view, _| {
                view.pending_history_menu
                    .as_mut()
                    .filter(|pending| pending.menu == menu)?
                    .layout
                    .take()
            }) else {
                return;
            };
            let id = menu.entity_id();
            HistoryMenuWindow::show(
                menu,
                layout,
                measured,
                Some(owner.clone()),
                cx,
                move |opened, cx| {
                    owner
                        .update(cx, |view, _| {
                            if view
                                .pending_history_menu
                                .take_if(|pending| pending.menu.entity_id() == id)
                                .is_none()
                            {
                                return false;
                            }
                            view.history_menu_window = opened;
                            true
                        })
                        .unwrap_or(false)
                },
            );
        }))
    }
}

fn menu_panel(menu: Entity<PopupMenu>, cx: &App) -> Div {
    div()
        .max_w(px(320.))
        .font_family(cx.theme().font_family.clone())
        .child(menu)
}

// Measure in the existing window without painting or hit-testing there. Each native
// surface opens at its final size, including Wayland popups that cannot move themselves.
fn measure_menu(
    menu: Entity<PopupMenu>,
    measured: impl FnOnce(Size<Pixels>, &mut App) + 'static,
) -> impl IntoElement {
    canvas(
        move |_, window, cx| {
            let measured_size = menu_panel(menu, cx).into_any_element().layout_as_root(
                size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                window,
                cx,
            );
            cx.defer(move |cx| measured(measured_size, cx));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size(px(0.))
}

fn right_click_dismiss(cx: &Context<HistoryMenuWindow>) -> impl IntoElement + use<> {
    let host = cx.entity().downgrade();
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let host = host.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Right {
                    let _ = host.update(cx, |this, cx| this.close_from_input(window, cx));
                }
            });
        },
    )
    .absolute()
    .size(px(0.))
}

impl Render for HistoryMenuWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let radius = crate::card_radius::card_radius(cx);
        let previous = gpui_kit::component::Theme::global(cx).radius;
        if previous != radius {
            gpui_kit::component::Theme::global_mut(cx).radius = radius;
            cx.defer(move |cx| gpui_kit::component::Theme::global_mut(cx).radius = previous);
        }
        window.set_rem_size(cx.theme().font_size);
        let probe = self.submenu_probe(window, cx);
        div()
            .size_full()
            .occlude()
            .flex()
            .flex_col()
            .items_start()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_from_input(window, cx)),
            )
            .child(right_click_dismiss(cx))
            .child(menu_panel(self.menu.clone(), cx).m(px(MENU_SHADOW)))
            .children(probe)
    }
}

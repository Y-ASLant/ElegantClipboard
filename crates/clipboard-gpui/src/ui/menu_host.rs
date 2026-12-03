use super::*;
use gpui_kit::Size;

// DWM draws the Windows shadow outside the native rect, without client padding.
#[cfg(windows)]
pub(super) const MENU_SHADOW: f32 = 0.;
#[cfg(target_os = "macos")]
pub(super) const MENU_SHADOW: f32 = 2.;
#[cfg(target_os = "linux")]
pub(super) const MENU_SHADOW: f32 = 8.;

pub(super) struct MenuPlacement {
    anchor: Point<Pixels>,
    flip_x: Option<Pixels>,
    screen: Bounds<Pixels>,
    display_id: Option<DisplayId>,
    #[cfg(not(target_os = "macos"))]
    scale: f32,
    #[cfg(not(target_os = "macos"))]
    native_parent: Option<isize>,
    #[cfg(target_os = "linux")]
    popup: Option<gpui_kit::popup::PopupOptions>,
}

impl MenuPlacement {
    pub(super) fn new(
        window: &Window,
        _cx: &App,
        anchor: Point<Pixels>,
        flip_x: Option<Pixels>,
    ) -> anyhow::Result<Self> {
        // A Win32 popup's cached GPUI origin can lag native positioning.
        #[cfg(windows)]
        let (bounds, screen, display_id, scale) = {
            let geometry = crate::native::preview::geometry(window)?;
            (
                geometry.owner,
                geometry.work_area,
                Some(geometry.display_id),
                geometry.scale_factor,
            )
        };
        #[cfg(not(windows))]
        let (bounds, screen, display_id) = {
            let bounds = window.bounds();
            let display = window.display(_cx);
            (
                bounds,
                display
                    .as_ref()
                    .map_or(bounds, |display| display.visible_bounds()),
                display.map(|display| display.id()),
            )
        };
        #[cfg(target_os = "linux")]
        let scale = window.scale_factor();
        #[cfg(target_os = "linux")]
        let popup = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            matches!(
                HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()),
                Ok(RawWindowHandle::Wayland(_))
            )
            .then(|| wayland_popup(window.window_handle(), anchor, flip_x))
        };
        Ok(Self {
            anchor: bounds.origin + anchor,
            flip_x: flip_x.map(|x| bounds.origin.x + x),
            screen,
            display_id,
            #[cfg(not(target_os = "macos"))]
            scale,
            #[cfg(not(target_os = "macos"))]
            native_parent: native_window::window_id(window),
            #[cfg(target_os = "linux")]
            popup,
        })
    }

    pub(super) fn options(&self, menu: Size<Pixels>) -> (WindowOptions, Bounds<Pixels>) {
        let submenu = self.flip_x.is_some();
        let bounds = fitted_menu_bounds(self.anchor, self.flip_x, self.screen, menu);
        let kind = WindowKind::PopUp;
        #[cfg(target_os = "linux")]
        let kind = self.popup.clone().map_or(kind, WindowKind::AnchoredPopup);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id: self.display_id,
            titlebar: None,
            show: matches!(kind, WindowKind::AnchoredPopup(_)),
            kind,
            window_background: WindowBackgroundAppearance::Transparent,
            focus: false,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_min_size: Some(size(px(1.), px(1.))),
            app_id: Some(if submenu {
                "com.aslant.ElegantClipboard.submenu".into()
            } else {
                "com.aslant.ElegantClipboard.menu".into()
            }),
            ..Default::default()
        };
        (options, bounds)
    }

    pub(super) fn reveal(&self, native: isize, bounds: Bounds<Pixels>) -> anyhow::Result<()> {
        #[cfg(not(target_os = "linux"))]
        use clipboard_platform::external_drag;
        #[cfg(target_os = "macos")]
        {
            native_window::prepare_menu_window(native, self.flip_x.is_some());
            // AppKit uses logical points; resizing can move the top edge.
            external_drag::resize_drag_preview(
                native,
                f32::from(bounds.size.width).ceil() as i32,
                f32::from(bounds.size.height).ceil() as i32,
            )?;
            external_drag::move_drag_preview(
                native,
                f32::from(bounds.left()).round() as i32,
                f32::from(bounds.top()).round() as i32,
            )?;
        }
        #[cfg(windows)]
        {
            crate::native::preview::prepare_menu(native, self.native_parent)?;
            crate::native::preview::set_bounds(native, bounds, self.scale)?;
        }
        #[cfg(target_os = "linux")]
        {
            native_window::show_menu(
                native,
                bounds,
                self.scale,
                self.native_parent.filter(|_| self.flip_x.is_some()),
            )
        }
        #[cfg(not(target_os = "linux"))]
        external_drag::show_drag_preview(native)
    }
}

#[cfg(target_os = "linux")]
fn wayland_popup(
    parent: AnyWindowHandle,
    anchor: Point<Pixels>,
    flip_x: Option<Pixels>,
) -> gpui_kit::popup::PopupOptions {
    use gpui_kit::popup::{
        PopupAnchor, PopupConstraintAdjustment as Adjust, PopupGravity, PopupOptions,
    };

    let pad = px(MENU_SHADOW);
    let top = anchor.y - pad;
    let (anchor_rect, anchor, constraint_adjustment) = if let Some(left) = flip_x {
        // Flipping around the parent menu's two edges keeps the submenu beside it.
        let right = (anchor.x - pad).max(left + px(1.));
        (
            Bounds::from_corners(point(left, top), point(right, top + px(1.))),
            PopupAnchor::TopRight,
            Adjust::FLIP_X | Adjust::SLIDE_X | Adjust::SLIDE_Y,
        )
    } else {
        (
            Bounds::from_corners(anchor - point(pad, pad), anchor + point(pad, pad)),
            PopupAnchor::TopLeft,
            Adjust::SLIDE_X | Adjust::FLIP_Y | Adjust::SLIDE_Y,
        )
    };
    PopupOptions {
        parent,
        anchor_rect,
        anchor,
        gravity: PopupGravity::BottomRight,
        constraint_adjustment,
        offset: Point::default(),
        grab: false,
    }
}

fn fitted_menu_bounds(
    anchor: Point<Pixels>,
    flip_x: Option<Pixels>,
    screen: Bounds<Pixels>,
    menu: Size<Pixels>,
) -> Bounds<Pixels> {
    let pad = px(MENU_SHADOW);
    // Round up so a compositor taking integer logical sizes does not clip a fractional row.
    let fit = |extent: Pixels, available: Pixels| {
        px(f32::from(extent + pad * 2.).ceil()).clamp(px(1.), available.max(px(1.)))
    };
    let width = fit(menu.width, screen.size.width);
    let height = fit(menu.height, screen.size.height);
    let mut origin_x = anchor.x - pad;
    let mut origin_y = anchor.y - pad;
    if origin_y + height > screen.bottom() {
        origin_y = if flip_x.is_some() {
            screen.bottom() - height
        } else {
            anchor.y - height + pad
        };
    }
    if origin_x + width > screen.right() {
        origin_x = flip_x.map_or(screen.right() - width, |flip_x| flip_x - width);
    }
    Bounds::new(
        point(origin_x.max(screen.left()), origin_y.max(screen.top())),
        size(width, height),
    )
}

#[cfg(test)]
mod tests {
    use super::{MENU_SHADOW, fitted_menu_bounds};
    use gpui_kit::{Bounds, Pixels, point, px, size};

    fn screen() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)))
    }

    #[test]
    fn menu_window_fits_measured_content() {
        let bounds = fitted_menu_bounds(
            point(px(400.), px(200.)),
            None,
            screen(),
            size(px(240.3), px(300.2)),
        );
        let pad = if cfg!(windows) {
            px(0.)
        } else {
            px(MENU_SHADOW)
        };
        assert_eq!(bounds.size, size(px(241.) + pad * 2., px(301.) + pad * 2.));
        assert_eq!(bounds.origin, point(px(400.) - pad, px(200.) - pad));
    }

    #[test]
    fn submenu_at_bottom_right_stays_beside_its_trigger() {
        let bounds = fitted_menu_bounds(
            point(px(1120.), px(760.)),
            Some(px(900.)),
            screen(),
            size(px(240.), px(120.)),
        );
        assert_eq!(bounds.right(), px(900.));
        assert_eq!(bounds.bottom(), screen().bottom());
        assert!(bounds.top() < px(760.));
    }

    #[test]
    fn menu_near_the_bottom_flips_above_the_cursor() {
        let anchor = point(px(100.), px(760.));
        let bounds = fitted_menu_bounds(anchor, None, screen(), size(px(240.), px(120.)));
        assert_eq!(bounds.bottom(), anchor.y + px(MENU_SHADOW));
    }
}

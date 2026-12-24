use anyhow::Result;
use clipboard_core::preferences::WindowPositionPreference;
use gpui_kit::{Bounds, DisplayId, Pixels, Window};

pub fn position_window(window: &Window, mode: WindowPositionPreference) -> Result<bool> {
    if mode == WindowPositionPreference::FixedPosition
        || window.is_maximized()
        || window.is_fullscreen()
    {
        return Ok(false);
    }
    position_native(window, mode)
}

#[cfg(target_os = "linux")]
fn position_native(window: &Window, mode: WindowPositionPreference) -> Result<bool> {
    use anyhow::Context;
    use x11rb::{
        connection::Connection,
        protocol::xproto::{ConfigureWindowAux, ConnectionExt},
    };
    let id = super::window::window_id(window)
        .context("Wayland 由合成器管理窗口位置；请使用保持位置 / Wayland controls window placement; use Keep position")? as u32;
    let (connection, screen) = x11rb::connect(None)?;
    let root = connection.setup().roots[screen].root;
    let geometry = connection.get_geometry(id)?.reply()?;
    let PointerArea { cursor, work } = pointer_area(&connection, root)?;
    let original = (i32::from(geometry.width), i32::from(geometry.height));
    let (width, height) = crate::popup_geometry::fit_window_size(work, original.0, original.1);
    let resized = (width, height) != original;
    // FollowCursor / ScreenCenter 与 Windows 共用 placement；FixedPosition 已提前返回。
    let (x, y) = crate::popup_geometry::placement(mode, cursor, work, width, height);
    let mut aux = ConfigureWindowAux::new().x(x).y(y);
    if resized {
        aux = aux.width(width as u32).height(height as u32);
    }
    connection.configure_window(id, &aux)?.check()?;
    connection.flush()?;
    Ok(resized)
}

#[cfg(target_os = "linux")]
struct PointerArea {
    cursor: (i32, i32),
    work: (i32, i32, i32, i32),
}

/// An X screen can span multiple monitors. GPUI reports its size in logical
/// pixels; RandR and the current desktop's work area use root-window pixels.
#[cfg(target_os = "linux")]
pub(crate) fn popup_monitor(
    display: &dyn gpui_kit::PlatformDisplay,
) -> Result<(gpui_kit::Bounds<gpui_kit::Pixels>, f32)> {
    use anyhow::Context;
    use gpui_kit::{point, px, size};
    use x11rb::connection::Connection;

    let (connection, _) = x11rb::connect(None)?;
    let screen = connection
        .setup()
        .roots
        .get(u64::from(display.id()) as usize)
        .context("无法取得 X11 屏幕")?;
    let (left, top, right, bottom) = pointer_area(&connection, screen.root)?.work;
    let scale = f32::from(screen.width_in_pixels) / f32::from(display.bounds().size.width);
    let logical = |value: i32| px(value as f32 / scale);
    let bounds = Bounds::new(
        point(logical(left), logical(top)),
        size(logical(right - left), logical(bottom - top)),
    );
    Ok((bounds, scale))
}

#[cfg(target_os = "linux")]
fn pointer_area(connection: &impl x11rb::connection::Connection, root: u32) -> Result<PointerArea> {
    use x11rb::protocol::xproto::ConnectionExt;

    let pointer = connection.query_pointer(root)?.reply()?;
    let (x, y) = (i32::from(pointer.root_x), i32::from(pointer.root_y));
    Ok(PointerArea {
        cursor: (x, y),
        work: monitor_work_area(connection, root, (x, y, x + 1, y + 1))?,
    })
}

#[cfg(target_os = "linux")]
fn monitor_work_area(
    connection: &impl x11rb::connection::Connection,
    root: u32,
    (x, y, right, bottom): (i32, i32, i32, i32),
) -> Result<(i32, i32, i32, i32)> {
    use anyhow::Context;
    use x11rb::protocol::{
        randr::ConnectionExt as _,
        xproto::{AtomEnum, ConnectionExt},
    };

    let monitors = connection.randr_get_monitors(root, true)?.reply()?;
    let monitor = monitors
        .monitors
        .iter()
        .rev()
        .filter_map(|monitor| {
            let left = i32::from(monitor.x);
            let top = i32::from(monitor.y);
            let w = right.min(left + i32::from(monitor.width)) - x.max(left);
            let h = bottom.min(top + i32::from(monitor.height)) - y.max(top);
            (w > 0 && h > 0).then_some((i64::from(w) * i64::from(h), monitor))
        })
        .max_by_key(|(area, _)| *area)
        .map(|(_, monitor)| monitor)
        .context("无法确定所在显示器")?;
    let mut left = i32::from(monitor.x);
    let mut top = i32::from(monitor.y);
    let mut right = left + i32::from(monitor.width);
    let mut bottom = top + i32::from(monitor.height);
    let work_atom = connection
        .intern_atom(false, b"_NET_WORKAREA")?
        .reply()?
        .atom;
    let desktop_atom = connection
        .intern_atom(false, b"_NET_CURRENT_DESKTOP")?
        .reply()?
        .atom;
    let desktop = connection
        .get_property(false, root, desktop_atom, AtomEnum::CARDINAL, 0, 1)?
        .reply()?
        .value32()
        .and_then(|mut values| values.next())
        .unwrap_or(0);
    let work = connection
        .get_property(false, root, work_atom, AtomEnum::CARDINAL, desktop * 4, 4)?
        .reply()?;
    if let Some(mut values) = work.value32()
        && let (Some(x), Some(y), Some(width), Some(height)) =
            (values.next(), values.next(), values.next(), values.next())
    {
        left = left.max(x as i32);
        top = top.max(y as i32);
        right = right.min((x as i32).saturating_add(width as i32));
        bottom = bottom.min((y as i32).saturating_add(height as i32));
    }
    Ok((left, top, right, bottom))
}

pub(crate) struct DetailGeometry {
    pub owner: Bounds<Pixels>,
    pub work_area: Bounds<Pixels>,
    pub display_id: DisplayId,
    #[cfg(target_os = "linux")]
    connection: x11rb::rust_connection::RustConnection,
    #[cfg(target_os = "linux")]
    scale: f32,
    #[cfg(target_os = "macos")]
    frame: objc2_foundation::NSRect,
}

#[cfg(target_os = "linux")]
pub(crate) fn detail_geometry(window: &Window, display_id: DisplayId) -> Result<DetailGeometry> {
    use anyhow::Context;
    use gpui_kit::{point, px, size};
    use x11rb::protocol::xproto::{ConnectionExt, MapState};

    let id = super::window::window_id(window).context("Not an X11 window")? as u32;
    let (connection, _) = x11rb::connect(None)?;
    // A reparenting WM can report frame-relative origins during a resize.
    let attrs = connection.get_window_attributes(id)?;
    let rect = connection.get_geometry(id)?.reply()?;
    anyhow::ensure!(
        attrs.reply()?.map_state == MapState::VIEWABLE,
        "Hidden panel"
    );
    let origin = connection
        .translate_coordinates(id, rect.root, 0, 0)?
        .reply()?;
    let x = i32::from(origin.dst_x);
    let y = i32::from(origin.dst_y);
    let w = i32::from(rect.width);
    let h = i32::from(rect.height);
    let (left, top, right, bottom) =
        monitor_work_area(&connection, rect.root, (x, y, x + w, y + h))?;
    anyhow::ensure!(right > left && bottom > top, "Empty X11 work area");
    let scale = window.scale_factor();
    let logical = |v: i32| px(v as f32 / scale);
    Ok(DetailGeometry {
        owner: Bounds::new(point(logical(x), logical(y)), size(logical(w), logical(h))),
        work_area: Bounds::new(
            point(logical(left), logical(top)),
            size(logical(right - left), logical(bottom - top)),
        ),
        display_id,
        connection,
        scale,
    })
}

#[cfg(target_os = "linux")]
impl DetailGeometry {
    pub(crate) fn set_detail_bounds(&self, handle: isize, bounds: Bounds<Pixels>) -> Result<()> {
        use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt, MapState};

        let id = handle as u32;
        let attrs = self.connection.get_window_attributes(id)?;
        let rect = self.connection.get_geometry(id)?.reply()?;
        if attrs.reply()?.map_state != MapState::VIEWABLE {
            return Ok(());
        }
        let origin = self
            .connection
            .translate_coordinates(id, rect.root, 0, 0)?
            .reply()?;
        let physical = |v: Pixels| (f32::from(v) * self.scale).round() as i32;
        let (x, y) = (physical(bounds.left()), physical(bounds.top()));
        let (w, h) = (physical(bounds.size.width), physical(bounds.size.height));
        let moved = (x, y) != (i32::from(origin.dst_x), i32::from(origin.dst_y));
        let resized = (w, h) != (i32::from(rect.width), i32::from(rect.height));
        if moved || resized {
            let mut config = ConfigureWindowAux::new().x(x).y(y);
            if resized {
                config = config.width(w as u32).height(h as u32);
            }
            self.connection.configure_window(id, &config)?.check()?;
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn detail_geometry(
    window: &Window,
    display: &dyn gpui_kit::PlatformDisplay,
) -> Result<DetailGeometry> {
    use anyhow::Context;
    use objc2::{msg_send, runtime::AnyObject};

    let native = super::window::window_id(window).context("无法取得 AppKit 窗口")?;
    let screen: *mut AnyObject = unsafe { msg_send![native as *mut AnyObject, screen] };
    anyhow::ensure!(!screen.is_null(), "Missing AppKit screen");
    Ok(DetailGeometry {
        owner: window.bounds(),
        work_area: display.visible_bounds(),
        display_id: display.id(),
        frame: unsafe { msg_send![screen, frame] },
    })
}

#[cfg(target_os = "macos")]
impl DetailGeometry {
    pub(crate) fn prepare_detail(
        &self,
        handle: isize,
        bounds: Bounds<Pixels>,
    ) -> Option<impl FnOnce() -> Result<()> + use<>> {
        use objc2::{msg_send, rc::Retained, runtime::AnyObject};
        use objc2_foundation::{NSPoint, NSRect, NSSize};

        // GPUI uses display-local top-left points even on Retina. AppKit needs
        // global bottom-left points, using the owner's screen, not the reader's.
        let window = unsafe { Retained::retain(handle as *mut AnyObject) }?;
        let points = |value: Pixels| f64::from(f32::from(value));
        let frame = NSRect::new(
            NSPoint::new(
                self.frame.origin.x + points(bounds.left()),
                self.frame.origin.y + self.frame.size.height - points(bounds.bottom()),
            ),
            NSSize::new(points(bounds.size.width), points(bounds.size.height)),
        );
        Some(move || {
            let current: NSRect = unsafe { msg_send![&window, frame] };
            if current != frame {
                let _: () = unsafe { msg_send![&window, setFrame: frame, display: true] };
            }
            Ok(())
        })
    }
}

#[cfg(target_os = "macos")]
fn position_native(window: &Window, mode: WindowPositionPreference) -> Result<bool> {
    use anyhow::Context;
    use objc2::{class, msg_send, runtime::AnyObject};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    let native =
        super::window::window_id(window).context("无法取得 AppKit 窗口")? as *mut AnyObject;
    unsafe {
        let cursor: NSPoint = msg_send![class!(NSEvent), mouseLocation];
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        let count: usize = msg_send![screens, count];
        let mut selected = None;
        for index in 0..count {
            let screen: *mut AnyObject = msg_send![screens, objectAtIndex: index];
            let frame: NSRect = msg_send![screen, frame];
            if cursor.x >= frame.origin.x
                && cursor.y >= frame.origin.y
                && cursor.x < frame.origin.x + frame.size.width
                && cursor.y < frame.origin.y + frame.size.height
            {
                selected = Some(screen);
                break;
            }
        }
        let screen = selected.context("无法确定光标所在显示器")?;
        let work: NSRect = msg_send![screen, visibleFrame];
        let frame: NSRect = msg_send![native, frame];
        let max_w = work.size.width.max(1.);
        let max_h = work.size.height.max(1.);
        let fitted_w = frame.size.width.max(1.).min(max_w);
        let fitted_h = frame.size.height.max(1.).min(max_h);
        let resized = (fitted_w - frame.size.width).abs() > f64::EPSILON
            || (fitted_h - frame.size.height).abs() > f64::EPSILON;
        let right = work.origin.x + work.size.width;
        let top = work.origin.y + work.size.height;
        let (x, y) = if mode == WindowPositionPreference::ScreenCenter {
            (
                work.origin.x + (work.size.width - fitted_w) / 2.,
                work.origin.y + (work.size.height - fitted_h) / 2.,
            )
        } else {
            let x = if cursor.x + 12. + fitted_w > right {
                cursor.x - fitted_w - 12.
            } else {
                cursor.x + 12.
            };
            (x, cursor.y - 12. - fitted_h)
        };
        let origin = NSPoint::new(
            x.clamp(work.origin.x, (right - fitted_w).max(work.origin.x)),
            y.clamp(work.origin.y, (top - fitted_h).max(work.origin.y)),
        );
        let rect = NSRect::new(origin, NSSize::new(fitted_w, fitted_h));
        let _: () = msg_send![native, setFrame: rect, display: false];
        Ok(resized)
    }
}

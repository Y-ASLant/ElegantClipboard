use anyhow::Result;
use clipboard_core::preferences::WindowPositionPreference;
use gpui_kit::Window;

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
    use gpui_kit::{Bounds, point, px, size};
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
    use anyhow::Context;
    use x11rb::protocol::{
        randr::ConnectionExt as _,
        xproto::{AtomEnum, ConnectionExt},
    };

    let pointer = connection.query_pointer(root)?.reply()?;
    let monitors = connection.randr_get_monitors(root, true)?.reply()?;
    let cursor = (i32::from(pointer.root_x), i32::from(pointer.root_y));
    let monitor = monitors
        .monitors
        .iter()
        .find(|monitor| {
            cursor.0 >= i32::from(monitor.x)
                && cursor.1 >= i32::from(monitor.y)
                && cursor.0 < i32::from(monitor.x) + i32::from(monitor.width)
                && cursor.1 < i32::from(monitor.y) + i32::from(monitor.height)
        })
        .context("无法确定光标所在显示器")?;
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
    Ok(PointerArea {
        cursor,
        work: (left, top, right, bottom),
    })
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

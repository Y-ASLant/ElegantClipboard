use super::*;
use gpui_kit::Size;
use std::ops::Range;

const MIN_WIDTH: Pixels = px(340.);
const MIN_HEIGHT: Pixels = px(300.);
const GAP: Pixels = px(8.);

#[cfg(windows)]
fn geometry(main: &Window, _: &App) -> Option<crate::native::preview::PreviewGeometry> {
    crate::native::preview::geometry(main).ok()
}

#[cfg(not(windows))]
fn geometry(main: &Window, cx: &App) -> Option<position::DetailGeometry> {
    let display = main.display(cx)?;
    #[cfg(target_os = "linux")]
    let screen = position::detail_geometry(main, display.id());
    #[cfg(target_os = "macos")]
    let screen = position::detail_geometry(main, display.as_ref());
    screen.ok()
}

pub(super) fn initial(main: &Window, cx: &App) -> (Option<DisplayId>, Bounds<Pixels>) {
    if let Some(screen) = geometry(main, cx) {
        let preferred = size(px(680.), screen.owner.size.height);
        return (
            Some(screen.display_id),
            fit(screen.owner, screen.work_area, preferred),
        );
    }

    // Wayland chooses the origin. Still request a readable normal window, not
    // an overlay or a rectangle based on an unknown global owner position.
    let preferred = size(px(680.), main.bounds().size.height.max(MIN_HEIGHT));
    let Some(display) = main.display(cx).or_else(|| cx.primary_display()) else {
        return (None, Bounds::new(Point::default(), preferred));
    };
    let work = display.visible_bounds();
    (Some(display.id()), fit(work, work, preferred))
}

/// Only the main window's reveal and bounds events drive placement. Re-read
/// both live windows after dispatch: a move, close or DPI change can overtake
/// this request, and the native move itself can synchronously re-enter GPUI.
pub(super) fn follow(main: &Window, detail: &mut Window, cx: &mut App) {
    let main = main.window_handle();
    let detail = detail.window_handle();
    cx.spawn(async move |cx| {
        let request = main.update(cx, |_, main, cx| {
            detail
                .update(cx, |_, detail, cx| prepare(main, detail, cx))
                .ok()
                .flatten()
        });
        if let Ok(Some(apply)) = request
            && let Err(error) = apply()
        {
            tracing::warn!(%error, "Could not position the detail window");
        }
    })
    .detach();
}

fn prepare(
    main: &Window,
    detail: &Window,
    cx: &App,
) -> Option<impl FnOnce() -> anyhow::Result<()> + use<>> {
    if detail.is_maximized() || detail.is_fullscreen() {
        return None;
    }
    let handle = native_window::window_id(detail)?;
    #[cfg(not(target_os = "linux"))]
    if !native_window::is_window_shown(main)
        || native_window::is_window_minimized(main)
        || native_window::is_window_minimized(detail)
    {
        return None;
    }
    let screen = geometry(main, cx)?;
    let bounds = fit(screen.owner, screen.work_area, detail.bounds().size);
    // Compare native rectangles: the same logical position on another display
    // need not identify the same physical location.
    #[cfg(target_os = "macos")]
    {
        screen.prepare_detail(handle, bounds)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Some(move || screen.set_detail_bounds(handle, bounds))
    }
}

fn fit(owner: Bounds<Pixels>, work: Bounds<Pixels>, preferred: Size<Pixels>) -> Bounds<Pixels> {
    let width = preferred.width.max(MIN_WIDTH).min(work.size.width);
    let height = preferred.height.max(MIN_HEIGHT).min(work.size.height);
    if let Some((x, width)) = adjacent(
        work.left()..work.right(),
        owner.left()..owner.right(),
        width,
        MIN_WIDTH,
    ) {
        let bottom = (work.bottom() - height).max(work.top());
        let y = owner.top().clamp(work.top(), bottom);
        return Bounds::new(point(x, y), size(width, height));
    }

    // A portrait display may fit a separate reader above or below the panel.
    let x = work.left() + (work.size.width - width) / 2.;
    if let Some((y, height)) = adjacent(
        work.top()..work.bottom(),
        owner.top()..owner.bottom(),
        height,
        MIN_HEIGHT,
    ) {
        return Bounds::new(point(x, y), size(width, height));
    }
    let y = work.top() + (work.size.height - height) / 2.;
    Bounds::new(point(x, y), size(width, height))
}

/// Prefer right/below if the requested size fits, otherwise use the larger
/// side. Sacrifice the gap before sacrificing the minimum reading size.
fn adjacent(
    work: Range<Pixels>,
    owner: Range<Pixels>,
    preferred: Pixels,
    minimum: Pixels,
) -> Option<(Pixels, Pixels)> {
    let start = owner.start.clamp(work.start, work.end);
    let end = owner.end.clamp(work.start, work.end);
    let before = start - work.start;
    let after = work.end - end;
    let forward = after >= preferred || after >= before;
    let room = if forward { after } else { before };
    if room < minimum {
        return None;
    }
    let gap = if room >= preferred {
        GAP.min(room - preferred)
    } else {
        GAP.min(room - minimum)
    };
    let extent = preferred.min(room - gap);
    let origin = if forward {
        end + gap
    } else {
        start - gap - extent
    };
    Some((origin, extent))
}

#[cfg(test)]
mod tests {
    use super::{Bounds, MIN_WIDTH, Pixels, fit, point, px, size};

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn docks_on_either_edge_and_preserves_a_user_size_when_both_fit() {
        let work = rect(40., 32., 1900., 980.);
        let preferred = size(px(510.), px(430.));
        for x in [40., 850., 1440.] {
            let owner = rect(x, 110., 500., 680.);
            let reader = fit(owner, work, preferred);
            assert_eq!(reader.size, preferred);
            assert_eq!(reader.top(), owner.top());
            if x == 1440. {
                assert!(reader.right() <= owner.left());
            } else {
                assert!(reader.left() >= owner.right());
            }
            assert!(reader.left() >= work.left() && reader.right() <= work.right());
        }
    }

    #[test]
    fn narrow_window_uses_the_wider_side_even_when_only_the_minimum_fits() {
        let work = rect(0., 24., 1180., 720.);
        let preferred = size(px(680.), px(560.));
        let owner = rect(400., 400., 420., 500.);
        let reader = fit(owner, work, preferred);
        assert!(reader.right() <= owner.left());
        assert!(reader.size.width >= MIN_WIDTH && reader.left() >= work.left());
        assert_eq!(reader.bottom(), work.bottom());
        let owner = rect(0., 24., 840., 720.);
        let reader = fit(owner, work, preferred);
        assert_eq!(reader.left(), owner.right());
        assert_eq!(reader.right(), work.right());
    }

    #[test]
    fn avoids_overlap_vertically_before_centering_on_a_crowded_display() {
        let preferred = size(px(680.), px(540.));
        let work = rect(-900., 40., 800., 1200.);
        let owner = rect(-850., 40., 700., 700.);
        let reader = fit(owner, work, preferred);
        assert!(reader.top() >= owner.bottom() && reader.bottom() <= work.bottom());
        let reader = fit(work, work, preferred);
        assert_eq!(reader.center(), work.center());
        assert_eq!(reader.size, preferred);
        let tiny = rect(-300., -240., 292., 220.);
        assert_eq!(fit(tiny, tiny, preferred), tiny);
    }

    #[test]
    fn negative_monitor_origin_and_work_insets_use_the_owner_dpi() {
        // A secondary monitor above and left at 150%, with a top taskbar.
        let scale = 1.5;
        let work = rect(-2400. / scale, -1320. / scale, 2400. / scale, 1260. / scale);
        let owner = rect(-750. / scale, -1380. / scale, 750. / scale, 990. / scale);
        let reader = fit(owner, work, size(px(640.), px(660.)));
        assert_eq!(reader.top() * scale, px(-1320.));
        assert_eq!(reader.size.width * scale, px(960.));
        assert!(reader.right() * scale <= px(-750.));
        assert!(reader.left() * scale >= px(-2400.));
    }
}

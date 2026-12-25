//! A single nonactivating desktop window, independent of the clipboard panel.
mod motion;
mod priority;

use crate::{native::window as native_window, popup_geometry::EDGE_INSET, ui::Button, visual};
use anyhow::{Context as _, Result, ensure};
use clipboard_core::preferences::{
    NotificationCorner, NotificationPosition, NotificationPreference, NotificationStyle,
};
use clipboard_platform::external_drag;
use gpui_kit::{
    assets::IconName,
    base::Toast,
    component::{ActiveTheme, Icon, Sizable, button::ButtonVariants, progress::ProgressCircle},
    prelude::FluentBuilder,
    *,
};
use priority::Priority;
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

// Requests originate on the GPUI thread, sometimes inside another window's
// update. Reserve the generation synchronously, before scheduling any work.
thread_local! {
    static GENERATION: Cell<u64> = const { Cell::new(0) };
    static PRIORITY: Cell<Priority> = const { Cell::new(Priority::Idle) };
    static VISIBLE: Cell<Option<WindowHandle<Popup>>> = const { Cell::new(None) };
}

fn next_generation() -> u64 {
    let generation = GENERATION.get().wrapping_add(1);
    GENERATION.set(generation);
    generation
}

pub(super) fn dismiss(cx: &App) {
    next_generation();
    PRIORITY.set(Priority::Idle);
    if let Some(handle) = VISIBLE.take() {
        cx.spawn(async move |cx| close(handle, cx)).detach();
    }
}

fn close(handle: WindowHandle<Popup>, cx: &mut AsyncApp) {
    let _ = handle.update(cx, |_, window, _| window.remove_window());
}

pub(super) fn show(
    notice: super::Notice,
    title: &'static str,
    message: String,
    preference: NotificationPreference,
    cx: &App,
) {
    if !PRIORITY.get().allows(notice, Instant::now()) {
        return;
    }
    let generation = next_generation();
    PRIORITY.set(Priority::opening(notice, generation));
    let display = cx.active_display().or_else(|| cx.primary_display());
    cx.spawn(async move |cx| {
        if generation != GENERATION.get() {
            return;
        }
        let message = SharedString::from(message);
        let layout = cx.update(|cx| Layout::new(display.as_deref(), preference, &message, cx));
        let result = match layout {
            Ok(layout) => {
                let duration = Duration::from_secs(u64::from(preference.duration_secs));
                present(layout, &message, duration, generation, cx).await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = result
            && generation == GENERATION.get()
        {
            if let Some(handle) = VISIBLE.take() {
                close(handle, cx);
            }
            PRIORITY.set(PRIORITY.get().closed(generation));
            tracing::warn!(%error, "Desktop popup failed; using system notification");
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = clipboard_platform::notification::show(title, &message) {
                        tracing::warn!(%error, "Could not show system notification");
                    }
                })
                .detach();
        }
    })
    .detach();
}

async fn present(
    layout: Layout,
    message: &SharedString,
    duration: Duration,
    generation: u64,
    cx: &mut AsyncApp,
) -> Result<()> {
    // Repeated copy/paste feedback reuses the native surface and replaces its
    // timer. A different display, style or position needs a fresh placement.
    if let Some(handle) = VISIBLE.get() {
        let replaced = handle.update(cx, |popup, window, cx| {
            let Some(playback) = popup.playback.as_mut().filter(|_| popup.layout == layout) else {
                window.remove_window();
                return false;
            };
            popup.message = message.clone();
            playback.renew(generation, duration, window, cx);
            cx.notify();
            true
        });
        if matches!(replaced, Ok(true)) {
            return Ok(());
        }
    }

    let popup = Popup {
        layout,
        message: message.clone(),
        playback: None,
    };
    let handle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(layout.bounds)),
                display_id: Some(layout.display_id),
                titlebar: None,
                kind: WindowKind::PopUp,
                window_background: WindowBackgroundAppearance::Transparent,
                focus: false,
                show: false,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                window_min_size: Some(size(px(1.), px(1.))),
                app_id: Some("com.aslant.ElegantClipboard.notification".into()),
                ..Default::default()
            },
            move |window, cx| {
                let id = window.window_handle();
                cx.new(|cx| {
                    cx.on_release(move |_, _| {
                        if VISIBLE
                            .get()
                            .is_some_and(|handle| AnyWindowHandle::from(handle) == id)
                        {
                            VISIBLE.set(None);
                        }
                    })
                    .detach();
                    popup
                })
            },
        )
        .await?;
    if generation != GENERATION.get() {
        close(handle, cx);
        return Ok(());
    }

    // Native mutations can dispatch synchronous callbacks. Never run them
    // under a GPUI borrow, or show the window before its input policy is set.
    let shown = (|| -> Result<()> {
        let native = handle
            .update(cx, |_, window, _| native_window::window_id(window))?
            .context("Desktop popup native handle unavailable")?;
        let surface = layout.reveal(native, cx.update(|cx| cx.reduce_motion()))?;
        handle.update(cx, |popup, window, cx| {
            popup.playback = Some(motion::Playback::start(
                std::rc::Rc::new(surface),
                generation,
                duration,
                0.,
                window,
                cx,
            ));
            window.refresh();
        })
    })();
    if shown.is_err() || generation != GENERATION.get() {
        close(handle, cx);
    } else {
        VISIBLE.set(Some(handle));
    }
    shown
}

struct Popup {
    layout: Layout,
    message: SharedString,
    playback: Option<motion::Playback>,
}

const SHADOW: f32 = visual::SPACE_6;
const RING: f32 = 26.;
const CLOSE_WIDTH: f32 = 28.;
const DETAILED_MIN_WIDTH: f32 = 360.;
const DETAILED_MAX_WIDTH: f32 = 520.;
const RING_STROKE: f32 = 2.;

#[derive(Clone, Copy, PartialEq)]
struct Layout {
    display_id: DisplayId,
    bounds: Bounds<Pixels>,
    scale: f32,
    position: NotificationPosition,
    corner_radius: NotificationCorner,
    mouse_passthrough: bool,
    detailed: bool,
    line_height: Pixels,
    lines: usize,
    padding_y: Pixels,
}

impl Layout {
    fn new(
        display: Option<&dyn PlatformDisplay>,
        preference: NotificationPreference,
        message: &SharedString,
        cx: &App,
    ) -> Result<Self> {
        let display = display.context("No desktop display available")?;
        #[cfg(target_os = "linux")]
        let (work, scale) = crate::native::position::popup_monitor(display)?;
        #[cfg(not(target_os = "linux"))]
        let work = display.visible_bounds();
        #[cfg(windows)]
        let scale = crate::native::preview::display_scale(display.id())?;
        #[cfg(target_os = "macos")]
        let scale = 1.;

        let detailed = preference.style == NotificationStyle::Detailed;
        let font_size = cx.theme().font_size;
        let line_height = (font_size * 1.5).ceil();
        let lines = 2;
        let ring = RING;
        let close_width = if detailed && !preference.mouse_passthrough {
            CLOSE_WIDTH + visual::SPACE_2
        } else {
            0.
        };

        // Detailed notifications use a wide, top-centered summary strip.
        let position = if detailed {
            NotificationPosition::TopCenter
        } else {
            preference.position
        };
        let chrome = px(2. * (visual::SPACE_3 + visual::BORDER_WIDTH)
            + ring
            + visual::SPACE_2
            + close_width);
        let max_width = px(if detailed { DETAILED_MAX_WIDTH } else { 288. })
            .min(work.size.width - px((EDGE_INSET + SHADOW) * 2.));
        ensure!(max_width > chrome, "No room for notification text");
        let style = gpui_kit::TextStyle {
            font_family: cx.theme().font_family.clone(),
            ..Default::default()
        };
        let text = WindowTextSystem::new(cx.text_system().clone()).shape_text(
            message.clone(),
            font_size,
            &[style.to_run(message.len())],
            Some(max_width - chrome),
            Some(lines),
        )?;
        let mut width = if detailed {
            px(DETAILED_MIN_WIDTH).min(max_width)
        } else {
            chrome
        };
        let mut rows = 0;
        for line in &text {
            width = width.max(chrome + line.width().ceil());
            rows += 1 + line.wrap_boundaries().len();
        }
        let padding_y = px(if detailed {
            visual::SPACE_3
        } else {
            visual::SPACE_2
        });
        let header = px(0.);
        let preferred = size(
            width.min(max_width) + px(SHADOW * 2.),
            (line_height * rows.clamp(1, lines) as f32 + header).max(px(RING))
                + (padding_y + px(visual::BORDER_WIDTH + SHADOW)) * 2.,
        );
        let bounds = popup_bounds(work, preferred, position)?;
        Ok(Self {
            display_id: display.id(),
            bounds,
            scale,
            position,
            corner_radius: preference.corner_radius,
            mouse_passthrough: preference.mouse_passthrough,
            detailed,
            line_height,
            lines,
            padding_y,
        })
    }

    fn reveal(self, native: isize, reduced: bool) -> Result<motion::Surface> {
        #[cfg(target_os = "macos")]
        let origin = {
            // AppKit GPUI bounds are display-local. Keep the global top-left
            // it selected when removing the title bar and resizing in points.
            let origin = external_drag::window_screen_origin(native)?;
            native_window::prepare_menu_window(native, false);
            origin
        };
        external_drag::configure_drag_preview(native, self.mouse_passthrough)?;
        #[cfg(windows)]
        let native_frame = {
            // The overlay input setup disables nonclient rendering. Apply the
            // notification's DWM policy last, before revealing the window.
            let framed =
                crate::native::preview::configure_notification(native, self.corner_radius)?;
            let bounds = if framed {
                self.bounds.inset(px(SHADOW))
            } else {
                self.bounds
            };
            crate::native::preview::set_bounds(native, bounds, self.scale)?;
            framed
        };
        #[cfg(not(windows))]
        let native_frame = false;
        #[cfg(target_os = "macos")]
        {
            external_drag::resize_drag_preview(
                native,
                f32::from(self.bounds.size.width).ceil() as i32,
                f32::from(self.bounds.size.height).ceil() as i32,
            )?;
            external_drag::move_drag_preview(native, origin.0, origin.1)?;
        }
        #[cfg(target_os = "linux")]
        native_window::show_menu(native, self.bounds, self.scale, None)?;
        let surface =
            motion::Surface::new(native, self.position, self.scale, native_frame, reduced)?;
        #[cfg(not(target_os = "linux"))]
        external_drag::show_drag_preview(native)?;
        Ok(surface)
    }
}

fn bottom(position: NotificationPosition) -> bool {
    use NotificationPosition::*;
    matches!(position, BottomLeft | BottomCenter | BottomRight)
}

fn popup_bounds(
    work: Bounds<Pixels>,
    preferred: Size<Pixels>,
    position: NotificationPosition,
) -> Result<Bounds<Pixels>> {
    use NotificationPosition::*;
    let area = work.inset(px(EDGE_INSET));
    ensure!(
        area.size.width >= px(128.) && area.size.height >= preferred.height,
        "Desktop work area too small for notification"
    );
    let width = preferred.width.min(area.size.width);
    let x = match position {
        TopLeft | BottomLeft => area.left(),
        TopCenter | BottomCenter => area.center().x - width / 2.,
        TopRight | BottomRight => area.right() - width,
    };
    let y = if bottom(position) {
        area.bottom() - preferred.height
    } else {
        area.top()
    };
    Ok(Bounds::new(point(x, y), size(width, preferred.height)))
}

impl Render for Popup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        window.set_rem_size(theme.font_size);
        let layout = self.layout;
        let host = div().size_full().bg(transparent_black());
        let Some(playback) = self.playback.as_ref() else {
            return host;
        };
        let framed = playback.surface.native_frame;
        let frame = playback.sample(window);
        let radius = match layout.corner_radius {
            NotificationCorner::System if framed => px(0.),
            NotificationCorner::System => crate::design_system::system_corner_radii(cx).1,
            NotificationCorner::Card => crate::card_radius::card_radius(cx),
            NotificationCorner::Off => px(0.),
        };
        // Kit's circular progress uses a proportional stroke. The bell's
        // opaque face leaves a slim ring without shrinking its outer diameter.
        let countdown = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(RING))
            .child(
                ProgressCircle::new(("notice-lifetime", playback.generation))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .color(theme.progress_bar)
                    .value(frame.remaining * 100.),
            )
            .child(
                div()
                    .size(px(RING - 2. * RING_STROKE))
                    .rounded_full()
                    .bg(theme.popover)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::Bell)
                            .size(px(visual::ICON_SMALL))
                            .text_color(theme.accent_foreground),
                    ),
            );
        let text = div()
            .flex_1()
            .min_w_0()
            .whitespace_normal()
            .line_clamp(layout.lines)
            .text_ellipsis()
            .child(self.message.clone());
        let toast = Toast::new("desktop-notice")
            .transition_status(frame.status)
            .flex()
            .items_center()
            .size_full()
            .gap(px(visual::SPACE_2))
            .px(px(visual::SPACE_3))
            .py(layout.padding_y)
            .rounded(radius)
            .border(px(visual::BORDER_WIDTH))
            .border_color(if framed { theme.popover } else { theme.border })
            .bg(theme.popover)
            .when(!framed, |toast| {
                toast.shadow(visual::notification_shadow(theme.is_dark()))
            })
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .line_height(layout.line_height)
            .text_color(theme.popover_foreground)
            .child(countdown)
            .child(text);
        let toast = if layout.detailed && !layout.mouse_passthrough {
            toast.child(
                Button::new("desktop-notice-close")
                    .ghost()
                    .small()
                    .w(px(CLOSE_WIDTH))
                    .h(px(CLOSE_WIDTH))
                    .px(px(0.))
                    .flex_none()
                    .label("×")
                    .on_click(cx.listener(|popup, _, window, _| {
                        if let Some(playback) = &popup.playback {
                            PRIORITY.set(PRIORITY.get().closed(playback.generation));
                        }
                        window.remove_window();
                    })),
            )
        } else {
            toast
        };
        host.when(!framed, |host| host.p(px(SHADOW))).child(toast)
    }
}

#[cfg(test)]
mod tests {
    use super::{Bounds, EDGE_INSET, NotificationPosition::*, point, popup_bounds, px, size};

    #[test]
    fn corners_and_centers_use_the_offset_work_area_not_the_desktop_origin() {
        let work = Bounds::new(point(px(-1920.), px(73.)), size(px(1880.), px(1020.)));
        let preferred = size(px(310.), px(82.));
        for (top, bottom) in [
            (TopLeft, BottomLeft),
            (TopCenter, BottomCenter),
            (TopRight, BottomRight),
        ] {
            let upper = popup_bounds(work, preferred, top).unwrap();
            let lower = popup_bounds(work, preferred, bottom).unwrap();
            assert_eq!(upper.size, preferred);
            assert_eq!(lower.size, preferred);
            assert_eq!(upper.left(), lower.left());
            assert_eq!(upper.top() - work.top(), px(EDGE_INSET));
            assert_eq!(work.bottom() - lower.bottom(), px(EDGE_INSET));
            match top {
                TopLeft => assert_eq!(upper.left() - work.left(), px(EDGE_INSET)),
                TopCenter => assert_eq!(upper.center().x, work.center().x),
                TopRight => assert_eq!(work.right() - upper.right(), px(EDGE_INSET)),
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn narrow_monitors_shrink_width_but_do_not_clip_off_the_message() {
        let work = Bounds::new(point(px(2048.), px(-800.)), size(px(240.), px(640.)));
        let preferred = size(px(360.), px(160.));
        let bounds = popup_bounds(work, preferred, BottomRight).unwrap();
        assert_eq!(bounds.left(), work.left() + px(EDGE_INSET));
        assert_eq!(bounds.right(), work.right() - px(EDGE_INSET));
        assert_eq!(bounds.size.height, preferred.height);
        let too_short = Bounds::new(work.origin, size(work.size.width, preferred.height));
        assert!(popup_bounds(too_short, preferred, TopCenter).is_err());
    }
}

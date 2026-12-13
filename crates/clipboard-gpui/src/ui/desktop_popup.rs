//! A single input-transparent desktop window, independent of the clipboard panel.
use crate::{native::window as native_window, popup_geometry::EDGE_INSET, visual};
use anyhow::{Context as _, Result, ensure};
use clipboard_core::preferences::{
    NotificationPosition, NotificationPreference, NotificationStyle,
};
use clipboard_platform::external_drag;
use gpui_kit::{
    assets::IconName,
    base::{Toast, ToastTransitionStatus},
    component::{ActiveTheme, Icon},
    prelude::FluentBuilder,
    *,
};
use std::{cell::Cell, time::Duration};

// Requests originate on the GPUI thread, sometimes inside another window's
// update. Reserve the generation synchronously, before scheduling any work.
thread_local! {
    static GENERATION: Cell<u64> = const { Cell::new(0) };
    static VISIBLE: Cell<Option<WindowHandle<Popup>>> = const { Cell::new(None) };
}

fn next_generation() -> u64 {
    let generation = GENERATION.get().wrapping_add(1);
    GENERATION.set(generation);
    generation
}

pub(super) fn dismiss(cx: &App) {
    next_generation();
    if let Some(handle) = VISIBLE.take() {
        cx.spawn(async move |cx| close(handle, cx)).detach();
    }
}

fn close(handle: WindowHandle<Popup>, cx: &mut AsyncApp) {
    let _ = handle.update(cx, |_, window, _| window.remove_window());
}

pub(super) fn show(
    title: &'static str,
    message: String,
    preference: NotificationPreference,
    cx: &App,
) {
    let generation = next_generation();
    let display = cx.active_display().or_else(|| cx.primary_display());
    let font_size = cx.theme().font_size;
    cx.spawn(async move |cx| {
        if generation != GENERATION.get() {
            return;
        }
        let message = SharedString::from(message);
        let result = match Layout::new(display.as_deref(), preference, font_size) {
            Ok(layout) => {
                let duration = Duration::from_secs(u64::from(preference.duration_secs));
                present(layout, title, &message, duration, generation, cx).await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = result
            && generation == GENERATION.get()
        {
            if let Some(handle) = VISIBLE.take() {
                close(handle, cx);
            }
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
    title: &'static str,
    message: &SharedString,
    duration: Duration,
    generation: u64,
    cx: &mut AsyncApp,
) -> Result<()> {
    // Repeated copy/paste feedback reuses the native surface and replaces its
    // timer. A different display, style or position needs a fresh placement.
    if let Some(handle) = VISIBLE.get() {
        let replaced = handle.update(cx, |popup, window, cx| {
            if popup.layout != layout {
                window.remove_window();
                return false;
            }
            popup.title = title;
            popup.message = message.clone();
            popup.restart_timer(duration, window, cx);
            cx.notify();
            true
        });
        if matches!(replaced, Ok(true)) {
            return Ok(());
        }
    }

    let popup = Popup {
        layout,
        title,
        message: message.clone(),
        expiry: None,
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
    // under a GPUI borrow, or show the window before input is disabled.
    let shown = (|| -> Result<()> {
        let native = handle
            .update(cx, |_, window, _| native_window::window_id(window))?
            .context("Desktop popup native handle unavailable")?;
        layout.reveal(native)?;
        handle.update(cx, |popup, window, cx| {
            popup.restart_timer(duration, window, cx);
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
    title: &'static str,
    message: SharedString,
    expiry: Option<Task<()>>,
}

impl Popup {
    fn restart_timer(&mut self, duration: Duration, window: &Window, cx: &mut Context<Self>) {
        // Dropping the previous task cancels its timer. The task belongs to
        // this window, so an external close also cancels it.
        self.expiry = Some(cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(duration).await;
            let _ = cx.update(|window, _| window.remove_window());
        }));
    }
}

const SHADOW: f32 = visual::SPACE_3;

#[derive(Clone, Copy, PartialEq)]
struct Layout {
    display_id: DisplayId,
    bounds: Bounds<Pixels>,
    #[cfg(not(target_os = "macos"))]
    scale: f32,
    position: NotificationPosition,
    detailed: bool,
    line_height: Pixels,
    lines: usize,
    padding_y: Pixels,
}

impl Layout {
    fn new(
        display: Option<&dyn PlatformDisplay>,
        preference: NotificationPreference,
        font_size: Pixels,
    ) -> Result<Self> {
        let display = display.context("No desktop display available")?;
        #[cfg(target_os = "linux")]
        let (work, scale) = crate::native::position::popup_monitor(display)?;
        #[cfg(not(target_os = "linux"))]
        let work = display.visible_bounds();
        #[cfg(windows)]
        let scale = crate::native::preview::display_scale(display.id())?;

        // Reserve space for the maximum wrapped text; the toast itself hugs
        // the requested edge and only grows as far as the current text needs.
        let detailed = preference.style == NotificationStyle::Detailed;
        let line_height = (font_size * 1.5).ceil();
        let lines = if detailed { 4 } else { 2 };
        let padding_y = px(if detailed {
            visual::SPACE_3
        } else {
            visual::SPACE_2
        });
        let header = if detailed {
            line_height + px(visual::SPACE_1)
        } else {
            px(0.)
        };
        let preferred = size(
            px(if detailed { 356. } else { 288. }) + px(SHADOW * 2.),
            line_height * lines as f32
                + header
                + (padding_y + px(visual::BORDER_WIDTH + SHADOW)) * 2.,
        );
        let bounds = popup_bounds(work, preferred, preference.position)?;
        Ok(Self {
            display_id: display.id(),
            bounds,
            #[cfg(not(target_os = "macos"))]
            scale,
            position: preference.position,
            detailed,
            line_height,
            lines,
            padding_y,
        })
    }

    fn reveal(self, native: isize) -> Result<()> {
        #[cfg(windows)]
        crate::native::preview::configure_overlay(native)?;
        #[cfg(target_os = "macos")]
        let origin = {
            // AppKit GPUI bounds are display-local. Keep the global top-left
            // it selected when removing the title bar and resizing in points.
            let origin = external_drag::window_screen_origin(native)?;
            native_window::prepare_menu_window(native, false);
            origin
        };
        external_drag::configure_drag_preview(native)?;
        #[cfg(windows)]
        crate::native::preview::set_bounds(native, self.bounds, self.scale)?;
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
        {
            native_window::show_menu(native, self.bounds, self.scale, None)
        }
        #[cfg(not(target_os = "linux"))]
        {
            external_drag::show_drag_preview(native)
        }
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
        use NotificationPosition::*;
        let theme = cx.theme();
        window.set_rem_size(theme.font_size);
        let layout = self.layout;
        let host = div()
            .size_full()
            .flex()
            .flex_col()
            .p(px(SHADOW))
            .when(bottom(layout.position), |this| this.justify_end());
        let host = match layout.position {
            TopLeft | BottomLeft => host.items_start(),
            TopCenter | BottomCenter => host.items_center(),
            TopRight | BottomRight => host.items_end(),
        };
        let text = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(visual::SPACE_1))
            .when(layout.detailed, |this| {
                this.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(self.title),
                )
            })
            .child(
                div()
                    .whitespace_normal()
                    .line_clamp(layout.lines)
                    .text_ellipsis()
                    .child(self.message.clone()),
            );
        host.child(
            Toast::new("desktop-notice")
                .transition_status(ToastTransitionStatus::Present)
                .flex()
                .items_start()
                .max_w_full()
                .when(layout.detailed, |this| this.w_full())
                .gap(px(visual::SPACE_2))
                .px(px(visual::SPACE_3))
                .py(layout.padding_y)
                .rounded(theme.radius_lg)
                .border(px(visual::BORDER_WIDTH))
                .border_color(theme.border)
                .bg(theme.popover)
                .shadow(visual::popover_shadow())
                .font_family(theme.font_family.clone())
                .text_size(theme.font_size)
                .line_height(layout.line_height)
                .text_color(theme.popover_foreground)
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .h(layout.line_height)
                        .child(
                            Icon::new(IconName::Bell)
                                .size(px(visual::ICON_SIZE))
                                .text_color(theme.accent_foreground),
                        ),
                )
                .child(text),
        )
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

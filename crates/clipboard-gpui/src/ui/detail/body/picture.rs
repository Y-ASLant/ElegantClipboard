use super::*;
use gpui_kit::{Size, component::scroll::ScrollbarAxis};
use std::sync::Arc;

pub(super) struct Picture {
    image: Arc<RenderImage>,
    scroll: ScrollHandle,
    // None fits the viewport on every layout. Other scales are physical pixel ratios.
    zoom: Option<f32>,
}

pub(super) fn load(path: PathBuf, cx: &mut Context<BodyView>) -> Content {
    // Use Kit's image decoder without leaving each visited original in the global asset cache.
    let decode = ImageAssetLoader::load(path.into(), cx);
    let load = cx.background_executor().spawn(decode);
    let task = cx.spawn(async move |body, cx| {
        let result = load.await;
        let _ = body.update(cx, |body, cx| {
            body.content = match result {
                Ok(image) if image.size(0).width.0 > 0 && image.size(0).height.0 > 0 => {
                    cx.on_release(|body, cx| {
                        if let Content::Image(picture) = &body.content {
                            cx.drop_image(picture.image.clone(), None);
                        }
                    })
                    .detach();
                    Content::Image(Picture {
                        image,
                        scroll: ScrollHandle::new(),
                        zoom: None,
                    })
                }
                _ => Content::ImageUnavailable,
            };
            cx.notify();
        });
    });
    Content::Preparing { _task: task }
}

fn original_size(pixels: Size<DevicePixels>, dpi: f32) -> Size<Pixels> {
    pixels.map(|value| px(value.0 as f32 / dpi))
}

fn fit_scale(original: Size<Pixels>, viewport: Size<Pixels>) -> f32 {
    (viewport.width / original.width)
        .min(viewport.height / original.height)
        .min(1.)
}

// Keep the point under the pointer stationary, including when a centered image
// starts to overflow on only one axis. GPUI offsets are negative when scrolled.
fn anchored_offset(
    viewport: Pixels,
    before: Pixels,
    after: Pixels,
    pointer: Pixels,
    offset: Pixels,
) -> Pixels {
    if after <= viewport {
        return px(0.);
    }
    let origin = (viewport - before).max(px(0.)) * 0.5 + offset;
    let fraction = ((pointer - origin) / before).clamp(0., 1.);
    (pointer - after * fraction).clamp(viewport - after, px(0.))
}

enum Zoom {
    Fit,
    Original,
    DoubleClick,
    Wheel(f32),
}

impl BodyView {
    fn zoom_image(
        &mut self,
        action: Zoom,
        pointer: Option<Point<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Content::Image(picture) = &mut self.content else {
            return;
        };
        let bounds = picture.scroll.bounds();
        let original = original_size(picture.image.size(0), window.scale_factor());
        let fit = fit_scale(original, bounds.size);
        if fit <= 0. {
            return;
        }
        let before = picture.zoom.unwrap_or(fit);
        let zoom = match action {
            Zoom::Fit => None,
            Zoom::Original => Some(1.),
            Zoom::DoubleClick if before > fit => None,
            Zoom::DoubleClick => Some((fit * 2.).max(1.)),
            Zoom::Wheel(steps) => Some((before * 1.2_f32.powf(steps)).clamp(fit.min(0.05), 16.)),
        };
        if zoom == picture.zoom {
            return;
        }
        let after = zoom.unwrap_or(fit);
        let pointer = pointer.unwrap_or_else(|| bounds.center()) - bounds.origin;
        let offset = picture.scroll.offset();
        picture.scroll.set_offset(point(
            anchored_offset(
                bounds.size.width,
                original.width * before,
                original.width * after,
                pointer.x,
                offset.x,
            ),
            anchored_offset(
                bounds.size.height,
                original.height * before,
                original.height * after,
                pointer.y,
                offset.y,
            ),
        ));
        picture.zoom = zoom;
        cx.notify();
    }
}

impl Picture {
    pub(super) fn render(
        &self,
        language: LanguagePreference,
        window: &Window,
        cx: &Context<BodyView>,
    ) -> AnyElement {
        let original = original_size(self.image.size(0), window.scale_factor());
        let controls = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(visual::SPACE_1))
            .child(
                Button::new("detail-image-fit")
                    .small()
                    .ghost()
                    .label(tr(language, "适应窗口", "Fit"))
                    .selected(self.zoom.is_none())
                    .on_click(cx.listener(|body, _, window, cx| {
                        body.zoom_image(Zoom::Fit, None, window, cx);
                    })),
            )
            .child(
                Button::new("detail-image-original")
                    .small()
                    .ghost()
                    .label(tr(language, "原始比例", "Actual size"))
                    .selected(self.zoom == Some(1.))
                    .on_click(cx.listener(|body, _, window, cx| {
                        body.zoom_image(Zoom::Original, None, window, cx);
                    })),
            )
            .when_some(self.zoom, |row, ratio| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(visual::TEXT_SMALL))
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{:.1}%", ratio * 100.)),
                )
            });
        // Center inside a scrollable child, not the viewport: centering an
        // oversized child directly would put its top and left out of reach.
        let image = img(self.image.clone())
            .flex_none()
            .object_fit(ObjectFit::Contain);
        let surface = div()
            .id("detail-image-surface")
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|body, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    body.zoom_image(Zoom::DoubleClick, Some(event.position()), window, cx);
                }
            }))
            .on_scroll(cx.listener(|body, event: &ScrollEvent, window, cx| {
                if event.source == ScrollSource::Touch || event.modifiers.shift {
                    return;
                }
                let delta = event.delta.pixel_delta(px(16.));
                if delta.y.abs() > delta.x.abs() {
                    cx.stop_propagation();
                    let steps = (delta.y / px(48.)).clamp(-2., 2.);
                    body.zoom_image(Zoom::Wheel(steps), Some(event.position), window, cx);
                }
            }));
        let surface = match self.zoom {
            Some(ratio) => {
                let width = original.width * ratio;
                let height = original.height * ratio;
                surface
                    .w(width)
                    .h(height)
                    .min_w_full()
                    .min_h_full()
                    .child(image.w(width).h(height))
            }
            None => surface.size_full().child(
                image
                    .size_full()
                    .max_w(original.width)
                    .max_h(original.height),
            ),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(visual::SPACE_1))
            .child(controls)
            .child(
                div()
                    .id("detail-image-viewport")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .overflow_scroll()
                    .track_scroll(&self.scroll)
                    .scrollbar(&self.scroll, ScrollbarAxis::Both)
                    .child(surface),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{anchored_offset, fit_scale, original_size};
    use gpui_kit::{DevicePixels, px, size};

    #[test]
    fn actual_size_uses_physical_pixels_and_fit_limits_the_tighter_axis() {
        let pixels = size(DevicePixels(1500), DevicePixels(750));
        let actual = original_size(pixels, 1.5);
        assert_eq!(actual, size(px(1000.), px(500.)));
        assert_eq!(fit_scale(actual, size(px(250.), px(300.))), 0.25);
        assert_eq!(fit_scale(actual, size(px(900.), px(250.))), 0.5);
        assert_eq!(fit_scale(actual, size(px(1800.), px(800.))), 1.);
        assert_eq!(fit_scale(actual, size(px(600.), px(0.))), 0.);
    }

    #[test]
    fn zoom_preserves_pointer_when_crossing_centered_and_scrolled_layouts() {
        let offset = |before, after, x, scroll| {
            anchored_offset(px(400.), px(before), px(after), px(x), px(scroll))
        };
        assert_eq!(offset(200., 800., 250., 0.), px(-350.));
        assert_eq!(offset(800., 1600., 250., -350.), px(-950.));
        assert_eq!(offset(800., 200., 250., -350.), px(0.));
        assert_eq!(offset(200., 800., 20., 0.), px(0.));
        assert_eq!(offset(200., 800., 390., 0.), px(-400.));
    }
}

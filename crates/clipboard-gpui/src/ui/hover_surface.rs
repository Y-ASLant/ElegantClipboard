use super::*;
use crate::popup_geometry::PopupSide;
use gpui_kit::Size;

pub(super) fn render_preview(
    view: &mut HoverPreviewWindowView,
    window: &mut Window,
    cx: &mut Context<HoverPreviewWindowView>,
) -> AnyElement {
    let viewport = window.viewport_size();
    let mut geometry = view.zoom_geometry;
    geometry.display.size.width = geometry.display.size.width.min(viewport.width);
    geometry.display.size.height = geometry.display.size.height.min(viewport.height);
    let local =
        |bounds: Bounds<Pixels>| Bounds::new(bounds.origin - geometry.display.origin, bounds.size);
    let owner = local(geometry.owner);
    let source = local(view.source_bounds);
    let side = geometry.side();
    let anchor_y = geometry.anchor_y - geometry.display.origin.y;
    let file_image = match &view.content {
        Ok(PreviewContent::Files(entries)) => single_file_image_path(entries),
        _ => None,
    };
    let image_path = match &view.content {
        Ok(PreviewContent::Image(path)) => Some(path.clone()),
        _ => file_image,
    };
    let image_preview = image_path.is_some() || view.memory_image.is_some();
    let border = if image_preview {
        px(0.)
    } else {
        px(visual::BORDER_WIDTH)
    };
    let available = geometry.available_size();
    let mut maximum = size(
        (available.width - border * 2.).max(px(1.)),
        (available.height - border * 2.).max(px(1.)),
    );
    if matches!(view.content, Ok(PreviewContent::Html(_))) {
        let natural_width = match view.natural_content_width {
            Some(width) => width,
            None => {
                let width = hover_content::natural_width(view, window, cx);
                view.natural_content_width = Some(width);
                width
            }
        };
        maximum.width = maximum.width.min(natural_width);
    }
    let (target, note_layout) = if image_preview {
        if let Some(note) = &view.information.note {
            let minimum = hover_content::minimum_note_size(Some(note), cx);
            let (image, _) = geometry.image_size(view.zoom, minimum.height);
            let width = image.width.max(minimum.width).min(maximum.width);
            let height = image.height.max(px(1.));
            let remaining = (maximum.height - height)
                .max(minimum.height)
                .min(maximum.height - px(1.));
            let layout = hover_content::note_layout(
                note,
                size(width, maximum.height),
                remaining,
                window,
                cx,
            );
            let height = (height + layout.map_or(px(0.), |note| note.height)).min(maximum.height);
            (geometry.fitted_bounds(size(width, height)), layout)
        } else {
            (geometry.scaled(view.zoom).0, None)
        }
    } else {
        let Some((content, note)) = hover_content::fitted_size(view, maximum, window, cx) else {
            return div()
                .size_full()
                .font_family(
                    crate::design_system::active_fonts(cx)
                        .preview
                        .family
                        .clone(),
                )
                .child(
                    div()
                        .id("hover-preview-measure")
                        .absolute()
                        .opacity(0.)
                        .max_w(maximum.width)
                        .child(hover_content::html_content(view, maximum.width, cx)),
                )
                .into_any_element();
        };
        let dimensions = size(content.width + border * 2., content.height + border * 2.);
        (geometry.fitted_bounds(dimensions), note)
    };
    let target = local(target);
    let content_size = size(
        (target.size.width - border * 2.).max(px(1.)),
        (target.size.height - border * 2.).max(px(1.)),
    );
    let note_height = note_layout.map_or(px(0.), |note| note.height);
    let body_size = size(
        content_size.width,
        (content_size.height - note_height).max(px(1.)),
    );
    let theme = cx.theme();
    let radius = crate::card_radius::card_radius(cx);
    let content = div()
        .flex_none()
        .flex()
        .flex_col()
        .w(content_size.width)
        .h(content_size.height)
        .when_some(
            view.information.note.as_ref().zip(note_layout),
            |this, (note, layout)| {
                this.child(hover_content::render_note(
                    note,
                    layout,
                    (radius - border).max(px(0.)),
                    cx,
                ))
            },
        )
        .child(hover_content::render_content(
            view, image_path, body_size, maximum, cx,
        ));
    let surface = div()
        .size_full()
        .overflow_hidden()
        .rounded(radius)
        .when(!image_preview, |this| {
            this.border(px(visual::BORDER_WIDTH))
                .border_color(theme.border)
        })
        .bg(theme.popover)
        .shadow(visual::popover_shadow())
        .child(content);
    let entity = cx.entity().downgrade();
    let generation = view.generation;
    let measured = canvas(
        move |bounds, window, cx| {
            let Some(entity) = entity.upgrade() else {
                return;
            };
            let view = entity.read(cx);
            if view.generation != generation || view.surface_bounds == Some(bounds) {
                return;
            }
            window.on_next_frame(move |_, cx| {
                entity.update(cx, |view, cx| {
                    if view.generation == generation && view.surface_bounds != Some(bounds) {
                        view.surface_bounds = Some(bounds);
                        cx.notify();
                    }
                });
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full();
    let surface = div()
        .absolute()
        .left(target.left())
        .top(target.top())
        .w(target.size.width)
        .h(target.size.height)
        .child(surface)
        .child(measured);
    let surface = if cx.reduce_motion() {
        surface.into_any_element()
    } else {
        let animated = surface.with_animation(
            ("hover-preview-size", generation),
            Animation::new(crate::design_system::MOTION_STANDARD).with_easing(ease_out_quint()),
            move |this, progress| {
                let bounds = reveal_bounds(target, source.size, side, anchor_y, viewport, progress);
                this.left(bounds.left())
                    .top(bounds.top())
                    .w(bounds.size.width)
                    .h(bounds.size.height)
            },
        );
        animated.into_any_element()
    };
    let percentage = image_preview.then(|| {
        view.information
            .image_dimensions
            .filter(|(width, height)| *width > 0 && *height > 0)
            .map(|(width, height)| {
                (f32::from(body_size.width) / width as f32)
                    .min(f32::from(body_size.height) / height as f32)
                    * geometry.scale_factor
            })
            .unwrap_or(view.zoom * view.image_scale.unwrap_or(1.))
            .mul_add(100., 0.)
            .round() as i32
    });
    let preview = div()
        .relative()
        .size_full()
        .font_family(
            crate::design_system::active_fonts(cx)
                .preview
                .family
                .clone(),
        )
        .text_color(cx.theme().popover_foreground)
        .bg(transparent_black())
        .child(surface)
        .when_some(view.surface_bounds, |this, surface| {
            this.child(hover_curve::render_curve(source, surface, cx))
                .child(hover_information::render_information(
                    &view.information,
                    hover_information::InformationPlacement {
                        surface,
                        owner,
                        viewport,
                        percentage,
                        language: view.language,
                    },
                    window,
                    cx,
                ))
        });
    if cx.reduce_motion() {
        preview.into_any_element()
    } else {
        // One opacity timeline for the content, connector and metadata. Geometry
        // updates during zoom keep the generation and do not replay the entrance.
        preview
            .with_animation(
                ("hover-preview-opacity", generation),
                Animation::new(crate::design_system::MOTION_STANDARD).with_easing(ease_out_quint()),
                |this, progress| this.opacity(progress),
            )
            .into_any_element()
    }
}

fn reveal_bounds(
    target: Bounds<Pixels>,
    source: Size<Pixels>,
    side: PopupSide,
    anchor_y: Pixels,
    viewport: Size<Pixels>,
    progress: f32,
) -> Bounds<Pixels> {
    let start = match side {
        PopupSide::Left | PopupSide::Right => {
            size(px(0.), source.height.max(px(1.)).min(target.size.height))
        }
        PopupSide::Top | PopupSide::Bottom => {
            size(source.width.max(px(1.)).min(target.size.width), px(0.))
        }
        PopupSide::Overlay => size(px(0.), px(0.)),
    };
    let dimensions = size(
        start.width + (target.size.width - start.width) * progress,
        start.height + (target.size.height - start.height) * progress,
    );
    let inset = px(crate::popup_geometry::EDGE_INSET);
    let origin = match side {
        PopupSide::Left | PopupSide::Right => point(
            if matches!(side, PopupSide::Left) {
                target.right() - dimensions.width
            } else {
                target.left()
            },
            (anchor_y - dimensions.height / 2.).clamp(
                inset,
                (viewport.height - inset - dimensions.height).max(inset),
            ),
        ),
        PopupSide::Top | PopupSide::Bottom | PopupSide::Overlay => point(
            target.left() + (target.size.width - dimensions.width) / 2.,
            if matches!(side, PopupSide::Top) {
                target.bottom() - dimensions.height
            } else {
                target.top()
            },
        ),
    };
    Bounds::new(origin, dimensions)
}

#[cfg(test)]
mod tests {
    use super::{Bounds, PopupSide, point, px, reveal_bounds, size};
    use crate::popup_geometry::PopupZoomGeometry;

    #[test]
    fn short_content_keeps_facing_edge_without_fixed_height_padding() {
        let initial = Bounds::new(point(px(300.), px(200.)), size(px(460.), px(300.)));
        let geometry = PopupZoomGeometry {
            initial,
            owner: Bounds::new(point(px(800.), px(100.)), size(px(480.), px(800.))),
            display: Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.))),
            anchor_y: px(350.),
            scale_factor: 1.,
        };
        let fitted = geometry.fitted_bounds(size(px(80.), px(48.)));
        assert_eq!(fitted.right(), initial.right());
        assert_eq!(fitted.size, size(px(80.), px(48.)));
        assert_eq!(fitted.top(), px(326.));
    }

    #[test]
    fn side_reveal_clamps_source_height_and_finishes_at_fitted_surface() {
        let viewport = size(px(1920.), px(1080.));
        let target = Bounds::new(point(px(80.), px(12.)), size(px(320.), px(200.)));
        let source = size(px(460.), px(500.));
        let start = reveal_bounds(target, source, PopupSide::Left, px(40.), viewport, 0.);
        assert_eq!(start.size, size(px(0.), px(200.)));
        assert_eq!(start.right(), target.right());
        assert_eq!(start.top(), px(12.));
        assert_eq!(
            reveal_bounds(target, source, PopupSide::Left, px(40.), viewport, 1.),
            target,
        );
    }

    #[test]
    fn vertical_surface_capacity_preserves_facing_boundary() {
        let viewport = size(px(1000.), px(800.));
        let initial = Bounds::new(point(px(300.), px(20.)), size(px(400.), px(300.)));
        let geometry = PopupZoomGeometry {
            initial,
            owner: Bounds::new(point(px(200.), px(340.)), size(px(600.), px(400.))),
            display: Bounds::new(point(px(0.), px(0.)), viewport),
            anchor_y: px(400.),
            scale_factor: 1.,
        };
        let maximum = geometry.available_size();
        assert_eq!(maximum.height, px(308.));
        let fitted = geometry.fitted_bounds(maximum);
        assert_eq!(fitted.top(), px(12.));
        assert_eq!(fitted.bottom(), initial.bottom());
        let start = reveal_bounds(
            fitted,
            size(px(120.), px(80.)),
            PopupSide::Top,
            px(400.),
            viewport,
            0.,
        );
        assert_eq!(start.size, size(px(120.), px(0.)));
        assert_eq!(start.bottom(), fitted.bottom());
    }
}

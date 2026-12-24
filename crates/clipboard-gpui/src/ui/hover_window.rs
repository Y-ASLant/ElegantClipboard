use super::*;
use gpui_kit::Size;
use htmd::{
    HtmlToMarkdown,
    options::{NestingDepthLimit, Options},
};

pub(super) struct HoverPreviewSetup {
    pub geometry: crate::popup_geometry::PopupZoomGeometry,
    pub source_bounds: Bounds<Pixels>,
    pub information: hover_information::HoverInformation,
    pub image_dimensions: Option<(i64, i64)>,
}

pub(super) struct HoverPreviewWindowView {
    pub id: i64,
    pub generation: u64,
    pub language: LanguagePreference,
    pub content: Result<PreviewContent, String>,
    pub memory_image: Option<std::sync::Arc<RenderImage>>,
    pub text: SharedString,
    pub zoom: f32,
    pub zoom_geometry: crate::popup_geometry::PopupZoomGeometry,
    pub zoom_step: u8,
    pub image_scale: Option<f32>,
    pub source_bounds: Bounds<Pixels>,
    pub information: hover_information::HoverInformation,
    pub scroll: ScrollHandle,
    pub surface_bounds: Option<Bounds<Pixels>>,
    pub content_size: Option<Size<Pixels>>,
    pub natural_content_width: Option<Pixels>,
}

pub(super) enum HtmlPreview {
    Markdown(String),
    Literal(String),
}

pub(super) fn html_preview(html: &str) -> std::io::Result<HtmlPreview> {
    // TextView needs distinct Markdown source spans. Bound the conversion of
    // clipboard HTML without cutting off text inside deeply nested elements.
    let converter = HtmlToMarkdown::builder()
        .options(Options {
            nesting_depth_limit: NestingDepthLimit::Error(64),
            ..Default::default()
        })
        .build();
    match converter.convert(html) {
        Ok(markdown) => Ok(HtmlPreview::Markdown(markdown)),
        Err(error) => match clipboard_core::html_text::html_to_text(html) {
            Ok(text) if !text.trim().is_empty() => Ok(HtmlPreview::Literal(text)),
            _ => Err(error),
        },
    }
}

fn preview_text(
    content: &mut Result<PreviewContent, String>,
    language: LanguagePreference,
) -> SharedString {
    match content {
        Ok(PreviewContent::Text(text) | PreviewContent::RichText(text)) => text.clone().into(),
        Ok(PreviewContent::Html(html)) => match html_preview(html) {
            Ok(HtmlPreview::Markdown(markdown)) => markdown.into(),
            Ok(HtmlPreview::Literal(text)) => {
                *content = Ok(PreviewContent::RichText(text.clone()));
                text.into()
            }
            Err(error) => {
                let message = format!(
                    "{}: {error}",
                    tr(
                        language,
                        "富文本预览转换失败",
                        "Rich text preview conversion failed"
                    )
                );
                *content = Err(message.clone());
                message.into()
            }
        },
        Ok(PreviewContent::Files(entries)) => entries
            .iter()
            .map(|entry| entry.original_path.as_str())
            .collect::<Vec<_>>()
            .join("\n")
            .into(),
        Err(error) => error.clone().into(),
        Ok(PreviewContent::Image(_)) => SharedString::default(),
    }
}

impl HoverPreviewWindowView {
    /// Source-card Ctrl+wheel adjusts the visible image or scrolls text. The
    /// transparent native window remains work-area sized throughout the gesture.
    pub(super) fn zoom_by_wheel(
        &mut self,
        delta: Pixels,
        _: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let direction = f32::from(delta).signum();
        if !direction.is_finite() || delta == px(0.) {
            return false;
        }
        if self.image_scale.is_some() {
            let base = f32::from(
                self.zoom_geometry
                    .initial
                    .size
                    .width
                    .max(self.zoom_geometry.initial.size.height),
            );
            // The 480px base changes by 48px per wheel step; user sensitivity
            // remains meaningful (10 => the same 48px step).
            let requested = self.zoom + direction * 4.8 * f32::from(self.zoom_step) / base;
            let minimum = hover_content::minimum_note_size(self.information.note.as_ref(), cx);
            let (_, next) = self.zoom_geometry.image_size(requested, minimum.height);
            self.zoom = next;
            tracing::debug!(
                id = self.id,
                generation = self.generation,
                zoom = next,
                "Preview surface zoom changed"
            );
        } else {
            let offset = self.scroll.offset();
            self.scroll.set_offset(point(
                offset.x,
                (offset.y + px(direction * 120.)).min(px(0.)),
            ));
        }
        cx.notify();
        true
    }

    pub(super) fn new(
        request: (i64, u64),
        language: LanguagePreference,
        content: Result<PreviewContent, String>,
        zoom_step: u8,
        setup: HoverPreviewSetup,
    ) -> Self {
        let mut content = content;
        let text = preview_text(&mut content, language);
        Self {
            id: request.0,
            generation: request.1,
            language,
            content,
            memory_image: None,
            text,
            zoom: 1.,
            zoom_geometry: setup.geometry,
            zoom_step,
            image_scale: setup
                .image_dimensions
                .filter(|(width, height)| *width > 0 && *height > 0)
                .map(|(width, _)| {
                    f32::from(setup.geometry.initial.size.width) * setup.geometry.scale_factor
                        / width as f32
                }),
            source_bounds: setup.source_bounds,
            information: setup.information,
            content_size: None,
            natural_content_width: None,
            scroll: ScrollHandle::new(),
            surface_bounds: None,
        }
    }
}

impl Render for HoverPreviewWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        hover_surface::render_preview(self, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{LanguagePreference, PreviewContent, preview_text};

    #[test]
    fn deeply_nested_preview_keeps_the_inner_text_literal() {
        let html = format!(
            "<p>before</p>{}**literal** &amp; 中文{}<p>after</p>",
            "<div>".repeat(100),
            "</div>".repeat(100)
        );
        let mut content = Ok(PreviewContent::Html(html));
        let text = preview_text(&mut content, LanguagePreference::default());

        assert!(matches!(content, Ok(PreviewContent::RichText(_))));
        assert_eq!(text.as_ref(), "before\n**literal** & 中文\nafter");
    }
}

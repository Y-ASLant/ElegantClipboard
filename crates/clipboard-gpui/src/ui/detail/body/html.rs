use super::*;
use crate::ui::hover_window::{HtmlPreview, html_preview};
use gpui_kit::component::text::{TextView, TextViewState};

pub(super) struct Document {
    formatted: Option<Entity<TextViewState>>,
    plain: Entity<EditorState>,
    source_only: bool,
    show_plain: bool,
}

pub(super) fn prepare(
    source: String,
    plain: Option<String>,
    window: &Window,
    cx: &mut Context<BodyView>,
) -> Content {
    let conversion = cx.background_executor().spawn(async move {
        let plain = plain.filter(|text| !text.is_empty());
        let (markdown, plain) = match html_preview(&source) {
            Ok(HtmlPreview::Markdown(markdown)) => (
                (!markdown.trim().is_empty()).then_some(markdown),
                plain.or_else(|| clipboard_core::html_text::html_to_text(&source).ok()),
            ),
            // Never send literal fallback text back through the Markdown parser.
            Ok(HtmlPreview::Literal(text)) => (None, plain.or(Some(text))),
            Err(_) => (None, plain),
        };
        let plain = plain.filter(|text| !text.is_empty());
        (markdown, plain.is_none(), plain.unwrap_or(source))
    });
    let task = cx.spawn_in(window, async move |body, cx| {
        let (markdown, source_only, text) = conversion.await;
        let _ = cx.update(|window, cx| {
            body.update(cx, |body, cx| {
                body.content = Content::Html(Document {
                    formatted: markdown.map(|text| cx.new(|cx| TextViewState::markdown(&text, cx))),
                    plain: readonly_text(text, window, cx),
                    source_only,
                    show_plain: false,
                });
                cx.notify();
            })
        });
    });
    Content::Preparing { _task: task }
}

impl Document {
    pub(super) fn render(
        &self,
        language: LanguagePreference,
        cx: &Context<BodyView>,
    ) -> AnyElement {
        let font = &crate::design_system::active_fonts(cx).preview;
        let alternate = if self.source_only {
            tr(language, "HTML 源码", "HTML source")
        } else {
            tr(language, "纯文本", "Plain text")
        };
        let toggle = if self.formatted.is_some() {
            Button::new("detail-html-toggle")
                .small()
                .ghost()
                .label(if self.show_plain {
                    tr(language, "查看排版", "Formatted")
                } else {
                    alternate
                })
                .on_click(cx.listener(|body, _, _, cx| {
                    if let Content::Html(document) = &mut body.content {
                        document.show_plain = !document.show_plain;
                        cx.notify();
                    }
                }))
                .into_any_element()
        } else {
            div()
                .text_color(cx.theme().muted_foreground)
                .text_size(px(visual::TEXT_SMALL))
                .child(tr(language, "排版不可用 · ", "Formatting unavailable · "))
                .child(alternate)
                .into_any_element()
        };
        let content = match &self.formatted {
            Some(view) if !self.show_plain => TextView::new(view)
                .size_full()
                .font_family(font.family.clone())
                .text_size(font.size)
                .line_height(font.size * visual::COPY_LINE_HEIGHT)
                .selectable(true)
                .scrollable(true)
                // Clipboard markup is untrusted: neither navigation nor resource
                // requests should occur while reading or selecting its contents.
                .link(|_, _| None)
                .image_source(|_| gpui_kit::assets::IconName::Image.path().into())
                .into_any_element(),
            _ => text_surface(&self.plain, language, cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(visual::SPACE_1))
            .child(div().flex_none().flex().child(toggle))
            .child(div().flex_1().min_h_0().w_full().child(content))
            .into_any_element()
    }
}

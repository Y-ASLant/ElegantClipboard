use super::*;
use gpui_kit::Size;
use gpui_kit::component::text::TextView;

const MAX_NOTE_LINES: usize = 6;

#[derive(Clone, Copy)]
pub(super) struct NoteLayout {
    width: Pixels,
    pub height: Pixels,
    line_height: Pixels,
    lines: usize,
}

fn note_height(line_height: Pixels, lines: usize) -> Pixels {
    (line_height * lines as f32).ceil() + px(visual::SPACE_2 * 2. + visual::BORDER_WIDTH)
}

pub(super) fn minimum_note_size(note: Option<&SharedString>, cx: &App) -> Size<Pixels> {
    if note.is_none() {
        return Size::default();
    }
    let font_size = crate::design_system::active_fonts(cx).preview.size;
    // Even a very narrow portrait or a zoomed-out image gets a readable caption.
    size(
        font_size * 10. + px(visual::SPACE_3 * 2.),
        note_height(font_size * visual::COPY_LINE_HEIGHT, 1),
    )
}

impl NoteLayout {
    fn fit(
        width: Pixels,
        count: usize,
        line_height: Pixels,
        available: Pixels,
        remaining: Pixels,
    ) -> Option<Self> {
        // A passive overlay cannot scroll a second pane. Fit whole lines only;
        // keep one before sharing spare room with the image, up to six.
        let limit = (available * 0.3)
            .max(note_height(line_height, 1))
            .min(remaining);
        let lines = (1..=count.clamp(1, MAX_NOTE_LINES))
            .rev()
            .find(|&lines| note_height(line_height, lines) <= limit)?;
        Some(Self {
            width,
            height: note_height(line_height, lines),
            line_height,
            lines,
        })
    }
}

pub(super) fn note_layout(
    note: &SharedString,
    maximum: Size<Pixels>,
    remaining: Pixels,
    window: &Window,
    cx: &App,
) -> Option<NoteLayout> {
    let (width, count) = measure_text(note, maximum.width, Some(MAX_NOTE_LINES), window, cx);
    let line_height =
        crate::design_system::active_fonts(cx).preview.size * visual::COPY_LINE_HEIGHT;
    NoteLayout::fit(width, count, line_height, maximum.height, remaining)
}

pub(super) fn fitted_size(
    view: &HoverPreviewWindowView,
    maximum: Size<Pixels>,
    window: &Window,
    cx: &App,
) -> Option<(Size<Pixels>, Option<NoteLayout>)> {
    let body = match &view.content {
        Ok(PreviewContent::Html(_)) => view.content_size?,
        Ok(PreviewContent::Files(entries)) => size(
            px(460.).min(maximum.width),
            px(entries.len() as f32 * 58. + 12.),
        ),
        _ => {
            let (width, count) = measure_text(&view.text, maximum.width, None, window, cx);
            let text_height = (count as f32 * visual::HOVER_LINE_HEIGHT).ceil();
            size(width, px(text_height + visual::SPACE_2 * 2.))
        }
    };
    let note = view
        .information
        .note
        .as_ref()
        .and_then(|note| note_layout(note, maximum, maximum.height - px(1.), window, cx));
    let width = body.width.max(note.map_or(px(0.), |note| note.width));
    let height = body.height + note.map_or(px(0.), |note| note.height);
    Some((
        size(width.min(maximum.width), height.min(maximum.height)),
        note,
    ))
}

fn measure_text(
    text: &SharedString,
    maximum_width: Pixels,
    line_limit: Option<usize>,
    window: &Window,
    cx: &App,
) -> (Pixels, usize) {
    let font = &crate::design_system::active_fonts(cx).preview;
    let mut style = window.text_style();
    style.font_family = font.family.clone();
    let runs = [style.to_run(text.len())];
    let (width, count) = window
        .text_system()
        .shape_text(
            text.clone(),
            font.size,
            &runs,
            Some((maximum_width - px(visual::SPACE_3 * 2.)).max(px(1.))),
            line_limit,
        )
        .map(|lines| {
            let width = lines
                .iter()
                .map(|line| line.width())
                .fold(px(0.), Pixels::max);
            let count = lines
                .iter()
                .map(|line| line.wrap_boundaries().len() + 1)
                .sum::<usize>();
            (width, count)
        })
        .unwrap_or((px(0.), 1));
    (
        // Text layout rounds its measured width up; keep the fitted surface at
        // least that wide so its final glyph cannot wrap after pixel snapping.
        (width.ceil() + px(visual::SPACE_3 * 2.))
            .max(px(48.))
            .min(maximum_width),
        count.max(1),
    )
}

pub(super) fn natural_width(view: &HoverPreviewWindowView, window: &Window, cx: &App) -> Pixels {
    // Use the same glyph measurement as plain-text previews to choose a stable
    // preferred width. Markdown source syntax may add some spare width; the
    // rendered document is measured separately for its final wrapped height.
    measure_text(&view.text, window.viewport_size().width, None, window, cx).0
}

pub(super) fn html_content(
    view: &HoverPreviewWindowView,
    maximum_width: Pixels,
    cx: &Context<HoverPreviewWindowView>,
) -> AnyElement {
    let entity = cx.entity().downgrade();
    let generation = view.generation;
    let font = &crate::design_system::active_fonts(cx).preview;
    div()
        .relative()
        .flex_none()
        .px(px(visual::SPACE_3))
        .py(px(visual::SPACE_2))
        .font_family(font.family.clone())
        .text_size(font.size)
        .line_height(px(visual::HOVER_LINE_HEIGHT))
        .child(
            TextView::markdown("hover-preview-rich-text", view.text.clone())
                .selectable(false)
                .scrollable(false),
        )
        // Keep a definite width for TextView; an unconstrained visible body can
        // collapse to min-content. The caller derives this from available space.
        .w(maximum_width)
        .child(
            canvas(
                move |bounds, window, cx| {
                    let Some(entity) = entity.upgrade() else {
                        return;
                    };
                    let view = entity.read(cx);
                    if view.generation != generation || view.content_size == Some(bounds.size) {
                        return;
                    }
                    window.on_next_frame(move |_, cx| {
                        entity.update(cx, |view, cx| {
                            if view.generation == generation
                                && view.content_size != Some(bounds.size)
                            {
                                view.content_size = Some(bounds.size);
                                cx.notify();
                            }
                        });
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .into_any_element()
}

pub(super) fn render_note(
    note: &SharedString,
    layout: NoteLayout,
    radius: Pixels,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let font = &crate::design_system::active_fonts(cx).preview;
    // GPUI's single-line truncation only considers width, not hard line breaks.
    let text = if layout.lines == 1
        && let Some((first, rest)) = note.split_once('\n')
        && !rest.trim().is_empty()
    {
        SharedString::from(format!("{}…", first.trim_end()))
    } else {
        note.clone()
    };
    div()
        .flex_none()
        .w_full()
        .h(layout.height)
        .rounded_t(radius)
        .border_b(px(visual::BORDER_WIDTH))
        .border_color(theme.border)
        .bg(theme.group_box)
        .px(px(visual::SPACE_3))
        .py(px(visual::SPACE_2))
        .font_family(font.family.clone())
        .text_size(font.size)
        .line_height(layout.line_height)
        .whitespace_normal()
        .line_clamp(layout.lines)
        .text_ellipsis()
        .child(text)
}

pub(super) fn render_content(
    view: &HoverPreviewWindowView,
    image: Option<PathBuf>,
    dimensions: Size<Pixels>,
    preferred: Size<Pixels>,
    cx: &Context<HoverPreviewWindowView>,
) -> AnyElement {
    let image = view
        .memory_image
        .clone()
        .map(ImageSource::from)
        .or_else(|| image.map(ImageSource::from));
    if let Some(image) = image {
        let loading_color = cx.theme().muted_foreground;
        return img(image)
            .flex_none()
            .w(dimensions.width)
            .h(dimensions.height)
            .rounded_b(crate::card_radius::card_radius(cx))
            .when(view.information.note.is_none(), |this| {
                this.rounded_t(crate::card_radius::card_radius(cx))
            })
            .object_fit(ObjectFit::Contain)
            .with_loading(move || {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        gpui_kit::component::spinner::Spinner::new()
                            .with_size(gpui_kit::component::Size::Medium)
                            .color(loading_color),
                    )
                    .into_any_element()
            })
            .into_any_element();
    }
    let font = &crate::design_system::active_fonts(cx).preview;
    let plain_text = !matches!(view.content, Ok(PreviewContent::Html(_)));
    let body = div()
        .id("hover-preview-content")
        .flex_none()
        .w(dimensions.width)
        .h(dimensions.height)
        .overflow_y_scroll()
        .track_scroll(&view.scroll)
        .when(plain_text, |this| this.px(px(visual::SPACE_3)));
    let body = body
        .font_family(font.family.clone())
        .text_size(font.size)
        .line_height(px(visual::HOVER_LINE_HEIGHT))
        .whitespace_normal();
    match &view.content {
        Ok(PreviewContent::Html(_)) => body
            .child(html_content(view, preferred.width, cx))
            .into_any_element(),
        Ok(PreviewContent::Files(entries)) => body
            .py(px(visual::SPACE_2))
            .flex()
            .flex_col()
            .gap(px(visual::SPACE_1))
            .children(
                entries
                    .iter()
                    .map(|entry| file_row(entry, view.language, cx)),
            )
            .into_any_element(),
        _ => body
            .child(
                div()
                    .py(px(visual::SPACE_2))
                    .when(view.content.is_err(), |this| {
                        this.text_color(cx.theme().danger)
                    })
                    .child(view.text.clone()),
            )
            .into_any_element(),
    }
}

fn file_row(entry: &FilePreviewEntry, language: LanguagePreference, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let unavailable = !entry.exists || entry.metadata_error.is_some();
    let color = if unavailable {
        theme.danger
    } else {
        theme.foreground
    };
    let path = Path::new(&entry.original_path);
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    let status = if !entry.exists {
        tr(language, "文件不存在", "Missing file")
    } else if entry.metadata_error.is_some() {
        tr(language, "无法读取", "Unavailable")
    } else if entry.is_dir {
        tr(language, "文件夹", "Folder")
    } else {
        tr(language, "文件", "File")
    };
    div()
        .flex_none()
        .w_full()
        .min_h(px(54.))
        .flex()
        .items_center()
        .gap(px(visual::SPACE_2))
        .px(px(visual::SPACE_2))
        .py(px(visual::SPACE_1))
        .rounded(theme.radius)
        .border(px(visual::BORDER_WIDTH))
        .border_color(if unavailable {
            theme.danger.opacity(0.55)
        } else {
            theme.border
        })
        .bg(if unavailable {
            theme.danger.opacity(0.12)
        } else {
            theme.group_box
        })
        .child(
            Icon::new(if entry.is_dir {
                IconName::Folder
            } else {
                IconName::File
            })
            .size(px(visual::SPACE_6))
            .text_color(color),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(visual::TEXT_BODY))
                        .text_color(color)
                        .child(name.into_owned()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(visual::TEXT_SMALL))
                        .text_color(theme.muted_foreground)
                        .child(entry.original_path.clone()),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .items_end()
                .text_size(px(visual::TEXT_SMALL))
                .text_color(if unavailable {
                    theme.danger
                } else {
                    theme.muted_foreground
                })
                .when_some(entry.size, |this, bytes| this.child(format_bytes(bytes)))
                .child(status),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{NoteLayout, px, visual};

    #[test]
    fn note_reserves_whole_lines_padding_and_divider_at_preview_font_size() {
        for font_size in [11., 14., 18.] {
            let line = px(font_size * visual::COPY_LINE_HEIGHT);
            let chrome = px(visual::SPACE_2 * 2. + visual::BORDER_WIDTH);
            let minimum = line.ceil() + chrome;
            // Even when the percentage budget is tiny, a banner and one line fit.
            let layout = NoteLayout::fit(px(480.), 20, line, minimum + px(24.), minimum).unwrap();
            assert_eq!(layout.height, minimum);
            assert_eq!(layout.lines, 1);

            let two = (line * 2.).ceil() + chrome;
            let partial = NoteLayout::fit(px(480.), 20, line, px(800.), two - px(1.)).unwrap();
            assert_eq!(partial.lines, 1);
            let exact = NoteLayout::fit(px(480.), 20, line, px(800.), two).unwrap();
            assert_eq!(exact.height, two);
            assert_eq!(exact.lines, 2);
            let capped = NoteLayout::fit(px(480.), 20, line, px(1000.), px(600.)).unwrap();
            assert_eq!(capped.lines, 6);
        }
    }
}

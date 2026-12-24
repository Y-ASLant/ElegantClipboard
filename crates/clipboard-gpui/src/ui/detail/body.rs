use super::*;
use gpui_kit::component::{input::Editor, label::Label, spinner::Spinner};

mod html;
mod picture;

pub(super) struct Body(Entity<BodyView>);

struct BodyView {
    language: LanguagePreference,
    content: Content,
}

enum Content {
    Text(Entity<EditorState>),
    Html(html::Document),
    Files(Vec<FileRow>),
    Image(picture::Picture),
    Preparing { _task: Task<()> },
    ImageUnavailable,
}

impl Body {
    pub(super) fn new(
        content: PreviewContent,
        plain: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        Self(cx.new(|cx| BodyView {
            language: LanguagePreference::default(),
            content: match content {
                PreviewContent::Text(text) | PreviewContent::RichText(text) => {
                    Content::Text(readonly_text(text, window, cx))
                }
                PreviewContent::Html(source) => html::prepare(source, plain, window, cx),
                PreviewContent::Files(entries) => {
                    Content::Files(entries.into_iter().map(FileRow::from).collect())
                }
                PreviewContent::Image(path) => picture::load(path, cx),
            },
        }))
    }

    pub(super) fn render(
        &self,
        language: LanguagePreference,
        _window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if self.0.read(cx).language != language {
            self.0.update(cx, |body, cx| {
                body.language = language;
                cx.notify();
            });
        }
        self.0.clone().into_any_element()
    }
}

impl Render for BodyView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.language;
        let body = match &self.content {
            Content::Text(input) => text_surface(input, language, cx),
            Content::Html(document) => document.render(language, cx),
            Content::Files(rows) => div()
                .size_full()
                .flex()
                .flex_col()
                .gap(px(visual::SPACE_2))
                .children(
                    rows.iter()
                        .enumerate()
                        .map(|(index, row)| row.render(index, language, cx)),
                )
                .overflow_y_scrollbar()
                .id(("detail-files", cx.entity_id()))
                .into_any_element(),
            Content::Image(picture) => picture.render(language, window, cx),
            Content::Preparing { .. } => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(Spinner::new())
                .into_any_element(),
            Content::ImageUnavailable => div()
                .text_color(cx.theme().danger)
                .child(tr(
                    language,
                    "图片无法解码或已丢失",
                    "Image missing or unreadable",
                ))
                .into_any_element(),
        };
        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(body)
    }
}

fn readonly_text(text: String, window: &mut Window, cx: &mut App) -> Entity<EditorState> {
    cx.new(|cx| {
        EditorState::new(window, cx)
            .line_number(false)
            .default_value(text)
    })
}

fn text_surface(input: &Entity<EditorState>, language: LanguagePreference, cx: &App) -> AnyElement {
    let font = &crate::design_system::active_fonts(cx).preview;
    Editor::new(input)
        .readonly(true)
        .appearance(false)
        .bordered(false)
        .size_full()
        .font_family(font.family.clone())
        .text_size(font.size)
        .aria_label(tr(language, "正文", "Content"))
        .accessibility_id("detail-text")
        .into_any_element()
}

struct FileRow {
    path: SharedString,
    size: Option<SharedString>,
    status: (&'static str, &'static str),
    unavailable: bool,
}

impl From<FilePreviewEntry> for FileRow {
    fn from(entry: FilePreviewEntry) -> Self {
        let status = if !entry.exists {
            ("文件不存在", "Missing file")
        } else if entry.metadata_error.is_some() {
            ("无法读取", "Unavailable")
        } else if entry.is_dir {
            ("文件夹", "Folder")
        } else {
            ("文件", "File")
        };
        Self {
            path: entry.original_path.into(),
            size: entry.size.map(|bytes| format_bytes(bytes).into()),
            status,
            unavailable: !entry.exists || entry.metadata_error.is_some(),
        }
    }
}

impl FileRow {
    fn render(&self, index: usize, language: LanguagePreference, cx: &App) -> Div {
        let theme = cx.theme();
        let font = &crate::design_system::active_fonts(cx).preview;
        div()
            .flex_none()
            .w_full()
            .p(px(visual::SPACE_2))
            .rounded(theme.radius)
            .bg(theme.group_box)
            .child(
                Label::new(self.path.clone())
                    .id(("detail-path", index))
                    .selectable(true)
                    .font_family(font.family.clone())
                    .text_size(font.size)
                    .line_height(font.size * visual::COPY_LINE_HEIGHT)
                    .whitespace_normal(),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(visual::SPACE_2))
                    .text_size(px(visual::TEXT_SMALL))
                    .text_color(if self.unavailable {
                        theme.danger
                    } else {
                        theme.muted_foreground
                    })
                    .child(tr(language, self.status.0, self.status.1))
                    .when_some(self.size.clone(), |row, size| row.child(size)),
            )
    }
}

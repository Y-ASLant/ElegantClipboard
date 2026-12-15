mod heading_hint;
mod task_paste;

use super::content_editor::ContentEditorWindow;
use super::*;
use gpui_kit::component::input::Editor;
use markdown_editor::{
    BlockEditor, BlockEditorEvent, BlockEditorState, ClipboardPolicy, SubmitPolicy,
};

pub(super) const HEADING_LABELS: [&str; 6] = ["H1", "H2", "H3", "H4", "H5", "H6"];

pub(super) enum EditorDocument {
    Plain {
        input: Entity<EditorState>,
        original: Rope,
    },
    Markdown {
        input: Entity<BlockEditorState>,
        importing: bool,
        // Markdown serialization can normalize whitespace and list markers. Opening a note,
        // undoing an edit or changing only its reminder must not rewrite its original bytes.
        original: SharedString,
        canonical: SharedString,
    },
}

impl EditorDocument {
    pub(super) fn new(
        todo: bool,
        window: &mut Window,
        cx: &mut Context<ContentEditorWindow>,
    ) -> (Entity<Self>, Subscription) {
        let (document, subscription) = if todo {
            let input = cx.new(|cx| {
                BlockEditorState::new(window, cx)
                    .with_clipboard_policy(ClipboardPolicy::Host)
                    .with_submit_policy(SubmitPolicy::ModifiedEnter)
            });
            let subscription =
                cx.subscribe_in(
                    &input,
                    window,
                    |view, input, event, window, cx| match event {
                        BlockEditorEvent::Changed { .. } | BlockEditorEvent::SelectionChanged => {
                            cx.notify()
                        }
                        BlockEditorEvent::SubmitRequested => view.save(window, cx),
                        BlockEditorEvent::PasteRequested { item, request } => {
                            view.paste_into_todo(input, request, item, window, cx);
                        }
                        _ => {}
                    },
                );
            (
                Self::Markdown {
                    input,
                    importing: false,
                    original: SharedString::default(),
                    canonical: SharedString::default(),
                },
                subscription,
            )
        } else {
            let input = cx.new(|cx| EditorState::new(window, cx).line_number(true));
            let subscription = cx.subscribe(&input, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            let original = input.read(cx).text().clone();
            (Self::Plain { input, original }, subscription)
        };
        (cx.new(|_| document), subscription)
    }

    pub(super) fn load(
        &mut self,
        text: SharedString,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), SharedString> {
        match self {
            Self::Plain { input, original } => {
                input.update(cx, |input, cx| input.set_value(text, window, cx));
                *original = input.read(cx).text().clone();
            }
            Self::Markdown {
                input,
                original,
                canonical,
                ..
            } => {
                let prepared = todo_checklist::parser_source(&text);
                input.update(cx, |input, cx| {
                    input.set_source(prepared.as_deref().unwrap_or(&text), cx)
                })?;
                *original = text;
                *canonical = input.read(cx).source_snapshot().text().clone();
            }
        }
        Ok(())
    }

    pub(super) fn importing(&self) -> bool {
        matches!(
            self,
            Self::Markdown {
                importing: true,
                ..
            }
        )
    }

    pub(super) fn set_importing(&mut self, pending: bool) {
        if let Self::Markdown { importing, .. } = self {
            *importing = pending;
        }
    }

    pub(super) fn is_dirty(&self, cx: &App) -> bool {
        match self {
            Self::Plain { input, original } => input.read(cx).text() != original,
            Self::Markdown {
                input,
                canonical,
                importing,
                ..
            } => *importing || input.read(cx).source_snapshot().text() != canonical,
        }
    }

    pub(super) fn text(&self, cx: &App) -> String {
        match self {
            Self::Plain { input, .. } => input.read(cx).text().to_string(),
            Self::Markdown {
                input,
                canonical,
                original,
                ..
            } => {
                let current = input.read(cx).source_snapshot();
                if current.text() == canonical {
                    original
                } else {
                    current.text()
                }
                .to_string()
            }
        }
    }

    pub(super) fn mark_todo_saved(&mut self, cx: &App) {
        if let Self::Markdown {
            input,
            original,
            canonical,
            ..
        } = self
        {
            let saved = input.read(cx).source_snapshot();
            if saved.text() != canonical {
                *original = saved.text().clone();
                *canonical = original.clone();
            }
        }
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Plain { input, .. } => input.update(cx, |input, cx| input.focus(window, cx)),
            Self::Markdown { input, .. } => input.read(cx).focus_handle(cx).focus(window, cx),
        }
    }

    pub(super) fn set_readonly(&self, readonly: bool, cx: &mut App) {
        match self {
            Self::Plain { input, .. } => {
                input.update(cx, |input, cx| input.set_readonly(readonly, cx))
            }
            Self::Markdown { input, .. } => {
                input.update(cx, |input, cx| input.set_readonly(readonly, cx))
            }
        }
    }

    pub(super) fn body(
        &self,
        editable: bool,
        input_editable: bool,
        language: LanguagePreference,
        cx: &App,
    ) -> AnyElement {
        match self {
            Self::Plain { input, .. } => Editor::new(input)
                .appearance(false)
                .bordered(false)
                .h_full()
                .font_family(cx.theme().font_family.clone())
                .text_size(cx.theme().font_size)
                .readonly(!input_editable)
                .aria_label(tr(language, "编辑文本", "Edit text"))
                .into_any_element(),
            Self::Markdown { input, .. } => {
                let scroll = input
                    .read(cx)
                    .scroll_handle()
                    .expect("block editor owns its scroll handle");
                let paste_input = input.clone();
                let surface = div()
                    .id("todo-document")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .capture_action(move |_: &gpui_kit::component::input::Paste, _, cx| {
                        cx.stop_propagation();
                        task_paste::paste(&paste_input, cx);
                    })
                    .font_family(cx.theme().font_family.clone())
                    .text_size(cx.theme().font_size)
                    .child(
                        BlockEditor::new(input)
                            .image_source(todo_asset_images::resolver(cx))
                            .min_h_full()
                            .pl(heading_hint::gutter(cx))
                            .pr(px(visual::SPACE_4))
                            .py(px(visual::SPACE_3)),
                    )
                    .vertical_scrollbar(&scroll);
                heading_hint::viewport(input, editable, surface)
            }
        }
    }
}

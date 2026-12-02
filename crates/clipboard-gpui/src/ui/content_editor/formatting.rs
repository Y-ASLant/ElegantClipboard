use super::*;
use crate::ui::editor_document::HEADING_LABELS;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::{
    menu::{DropdownMenu, PopupMenuItem},
    separator::Separator,
    toolbar::Toolbar,
};
use markdown_editor::{
    BlockEditorModel, BlockEditorState, BlockKind, BlockSelection, EditorCommand, MarkKind,
    MarkState,
};

fn multiple_blocks(model: &BlockEditorModel) -> bool {
    matches!(model.selection(), BlockSelection::Text { anchor, head } if anchor.block != head.block)
}

// A task is a property of the nearest list item, not of the paragraph holding the caret.
fn in_task(model: &BlockEditorModel) -> bool {
    let doc = model.document();
    let mut block = model.caret().and_then(|pos| doc.block(pos.block));
    while let Some(current) = block {
        if let BlockKind::ListItem { checked, .. } = current.kind() {
            return checked.is_some();
        }
        block = current.parent();
    }
    false
}

// Buttons, toggles and menu items supply different event types, but all edits
// must preserve the selection and return focus to the editor.
fn on_edit<E>(
    input: &Entity<BlockEditorState>,
    edit: impl Fn(&mut BlockEditorState, &mut Context<BlockEditorState>) + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    let input = input.clone();
    move |_, window, cx| {
        input.update(cx, |editor, cx| {
            if !editor.is_readonly() && !editor.is_composing() {
                edit(editor, cx);
                editor.focus(window, cx);
            }
        });
    }
}

fn on_format<E>(
    input: &Entity<BlockEditorState>,
    command: EditorCommand,
    language: LanguagePreference,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    on_edit(input, move |editor, cx| {
        if let Err(error) = editor.run(command.clone(), cx) {
            ClipboardView::show_desktop_notice(
                format!(
                    "{}: {error:?}",
                    tr(language, "无法更改格式", "Could not change formatting")
                ),
                cx,
            );
        }
    })
}

fn paragraph_style(
    input: &Entity<BlockEditorState>,
    language: LanguagePreference,
    disabled: bool,
    kind: Option<BlockKind>,
    multi: bool,
) -> impl IntoElement + use<> {
    let paragraph = tr(language, "正文", "Text");
    let label = if multi {
        tr(language, "多段", "Selection")
    } else {
        match kind {
            Some(BlockKind::Heading {
                level: level @ 1..=6,
            }) => HEADING_LABELS[(level - 1) as usize],
            Some(BlockKind::CodeBlock) => tr(language, "代码块", "Code block"),
            Some(BlockKind::TableCell) => tr(language, "表格", "Table"),
            Some(BlockKind::Paragraph) => paragraph,
            _ => tr(language, "选区", "Selection"),
        }
    };
    let tip = tr(language, "段落样式", "Paragraph style");
    let input = input.clone();
    Button::new("note-paragraph-style")
        .small()
        .ghost()
        .w(rems(6.))
        .dropdown_caret(true)
        .label(label)
        .tooltip(tip)
        .accessibility_label(format!("{tip}: {label}"))
        .disabled(
            disabled
                || !matches!(
                    kind,
                    Some(BlockKind::Paragraph | BlockKind::Heading { .. } | BlockKind::CodeBlock)
                ),
        )
        .dropdown_menu(move |mut menu, _, _| {
            for (level, label) in std::iter::once(paragraph).chain(HEADING_LABELS).enumerate() {
                let target = if level == 0 {
                    BlockKind::Paragraph
                } else {
                    BlockKind::Heading { level: level as u8 }
                };
                menu = menu.item(
                    PopupMenuItem::new(label)
                        .checked(!multi && kind == Some(target))
                        .on_click(on_format(
                            &input,
                            EditorCommand::SetBlockKind(target),
                            language,
                        )),
                );
            }
            menu
        })
}

fn add_formatting(
    mut bar: Toolbar,
    input: &Entity<BlockEditorState>,
    disabled: bool,
    language: LanguagePreference,
    model: &BlockEditorModel,
) -> Toolbar {
    let kind = model.block_kind_at_caret();
    let multi = multiple_blocks(model);
    let marks_disabled = disabled
        || !matches!(
            kind,
            Some(BlockKind::Paragraph | BlockKind::Heading { .. } | BlockKind::TableCell)
        );
    bar = bar
        .content(paragraph_style(input, language, disabled, kind, multi))
        .content(Separator::vertical().h_4());
    for (id, mark, icon, name, key) in [
        (
            "note-bold",
            MarkKind::Bold,
            AssetIcon::Bold,
            tr(language, "粗体", "Bold"),
            "B",
        ),
        (
            "note-italic",
            MarkKind::Italic,
            AssetIcon::Italic,
            tr(language, "斜体", "Italic"),
            "I",
        ),
        (
            "note-strike",
            MarkKind::Strikethrough,
            AssetIcon::Strikethrough,
            tr(language, "删除线", "Strikethrough"),
            "",
        ),
        (
            "note-code",
            MarkKind::Code,
            AssetIcon::Code,
            tr(language, "行内代码", "Inline code"),
            "E",
        ),
    ] {
        let style = model.mark_state(mark);
        let mut tip = name.to_owned();
        if !key.is_empty() {
            tip.push_str(if cfg!(target_os = "macos") {
                " · ⌘"
            } else {
                " · Ctrl+"
            });
            tip.push_str(key);
        }
        if style == MarkState::Mixed {
            tip.push_str(tr(language, "（部分选中）", " (mixed selection)"));
        }
        bar = bar.child(
            Toggle::new(id)
                .ghost()
                .icon(icon)
                .tooltip(tip)
                .checked(style == MarkState::On)
                .disabled(marks_disabled)
                .on_click(on_format(input, EditorCommand::ToggleMark(mark), language)),
        );
    }
    bar.content(Separator::vertical().h_4()).child(
        Toggle::new("note-task-list")
            .ghost()
            .icon(AssetIcon::ListTodo)
            .tooltip(tr(language, "任务清单", "Task list"))
            .checked(in_task(model))
            .disabled(
                disabled
                    || multi
                    || !matches!(kind, Some(BlockKind::Paragraph | BlockKind::Heading { .. })),
            )
            .on_click(on_format(input, EditorCommand::ToggleTask, language)),
    )
}

fn icon_button(id: &'static str, icon: AssetIcon, label: &'static str) -> Button {
    Button::new(id)
        .icon(icon)
        .tooltip(label)
        .accessibility_label(label)
}

impl ContentEditorWindow {
    pub(super) fn note_toolbar(
        &self,
        editing: bool,
        busy: bool,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let EditorDocument::Markdown {
            input, importing, ..
        } = self.editor.read(cx)
        else {
            return None;
        };
        let state = input.read(cx);
        let model = state.model();
        let language = self.language;
        let disabled = busy || *importing || state.is_readonly() || state.is_composing();
        let mut bar = Toolbar::new("note-formatting").small();
        if editing {
            bar = add_formatting(bar, input, disabled, language, model);
        }
        let insert = tr(language, "插入图片", "Insert image");
        let save = tr(language, "保存", "Save");
        let save_tip = if *importing {
            tr(language, "正在插入图片", "Inserting images…").into()
        } else {
            format!("{save} · {}", save_shortcut_label())
        };
        bar = bar
            .child(
                icon_button("note-insert-image", AssetIcon::Image, insert)
                    .disabled(!self.loaded || *importing || busy)
                    .on_click(cx.listener(|this, _, window, cx| this.pick_images(window, cx))),
            )
            .content(div().flex_1())
            .child(
                Button::new("editor-save")
                    .icon(AssetIcon::Save)
                    .tooltip(save_tip)
                    .accessibility_label(save)
                    .disabled(!editing || busy)
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            );
        if editing {
            bar = bar
                .child(
                    icon_button("note-undo", AssetIcon::Undo2, tr(language, "撤销", "Undo"))
                        .disabled(disabled || !model.can_undo())
                        .on_click(on_edit(input, BlockEditorState::undo)),
                )
                .child(
                    icon_button("note-redo", AssetIcon::Redo2, tr(language, "重做", "Redo"))
                        .disabled(disabled || !model.can_redo())
                        .on_click(on_edit(input, BlockEditorState::redo)),
                );
        }
        Some(
            div()
                .flex_none()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(bar),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{in_task, multiple_blocks};
    use markdown_editor::{BlockEditorModel, BlockPosition, BlockSelection};

    #[test]
    fn format_state_follows_the_nearest_item_and_the_selection_head() {
        let mut model =
            BlockEditorModel::from_markdown("- [x] outer\n  - inner\n\nnormal", Default::default())
                .unwrap();
        let blocks: Vec<_> = model
            .document()
            .leaves()
            .map(|b| BlockPosition::new(b.id(), 0))
            .collect();
        let [outer, inner, normal] = blocks.as_slice() else {
            panic!("expected two list leaves and a paragraph")
        };
        model.set_selection(BlockSelection::caret(*outer)).unwrap();
        assert!(in_task(&model));
        model
            .set_selection(BlockSelection::Text {
                anchor: *normal,
                head: *inner,
            })
            .unwrap();
        assert!(multiple_blocks(&model));
        assert!(!in_task(&model));
    }
}

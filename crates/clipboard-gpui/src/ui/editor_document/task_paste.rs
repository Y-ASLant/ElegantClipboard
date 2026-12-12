use crate::ui::todo_checklist;
use gpui_kit::{App, ClipboardEntry, Entity};
use markdown_editor::{
    BlockEditorModel, BlockEditorState, BlockKind, BlockSelection, MarkKind, MarkState,
};

// External single-line tasks need the editor's block-copy format to import as a list.
const BLOCK_MARKDOWN: &str = "gpui-kit/block-editor/blocks-markdown/v1";

pub(super) fn paste(input: &Entity<BlockEditorState>, cx: &mut App) {
    if input.read(cx).is_readonly() {
        return;
    }
    let Some(mut item) = cx.read_from_clipboard() else {
        return;
    };
    input.update(cx, |state, cx| {
        let mut plain = false;
        if let [ClipboardEntry::String(string)] = item.entries.as_mut_slice()
            && matches!(string.metadata.as_deref(), None | Some(BLOCK_MARKDOWN))
        {
            let prepared = todo_checklist::parser_source(&string.text);
            if prepared.is_some() || (string.metadata.is_none() && task_line(&string.text)) {
                match state.selection() {
                    BlockSelection::Text { .. } if accepts_blocks(state.model()) => {
                        if let Some(markdown) = prepared {
                            string.text = markdown;
                        }
                        string.metadata = Some(BLOCK_MARKDOWN.into());
                    }
                    // Never feed parser-only markup to the editor's plain-text fallback.
                    BlockSelection::Text { .. } => plain = true,
                    _ => {}
                }
            }
        }
        state.paste(item, plain, cx);
    });
}

fn accepts_blocks(model: &BlockEditorModel) -> bool {
    let BlockSelection::Text { anchor, head } = model.selection() else {
        return false;
    };
    let document = model.document();
    [anchor, head].into_iter().all(|pos| {
        document.block(pos.block).is_some_and(|block| {
            matches!(
                block.kind(),
                BlockKind::Paragraph | BlockKind::Heading { .. }
            )
        })
    }) && model.mark_state(MarkKind::Code) != MarkState::On
}

fn task_line(text: &str) -> bool {
    let line = text.trim_end_matches(['\r', '\n']);
    let unindented = line.trim_start_matches(' ');
    if line.len() - unindented.len() > 3 || unindented.contains(['\r', '\n']) {
        return false;
    }
    let Some((bullet, rest)) = unindented.split_once([' ', '\t']) else {
        return false;
    };
    if !matches!(bullet, "-" | "*" | "+")
        && !bullet
            .strip_suffix(['.', ')'])
            .is_some_and(|n| (1..=9).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    rest.trim_start_matches([' ', '\t'])
        .split_at_checked(3)
        .is_some_and(|(marker, rest)| {
            matches!(marker, "[ ]" | "[x]" | "[X]")
                && (rest.is_empty() || rest.starts_with([' ', '\t']))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use markdown_editor::BlockKind::{ListItem, Root};
    use markdown_editor::BlockPosition;

    #[test]
    fn pasted_tasks_are_one_undoable_block_edit_outside_code() {
        let open = |s| BlockEditorModel::from_markdown(s, Default::default()).unwrap();
        let mut model = open("before");
        model
            .set_selection(BlockSelection::caret(model.document().last_caret()))
            .unwrap();
        assert!(accepts_blocks(&model));
        let pasted = todo_checklist::parser_source("- [x] done\n- [ ]").unwrap();
        assert!(model.paste_blocks(&pasted).unwrap());
        // The caret continues outside the pasted list. Check editable content,
        // not how the serializer represents the empty paragraph at the end.
        let blocks: Vec<_> = model
            .document()
            .leaves()
            .map(|leaf| (leaf.parent().unwrap().kind(), leaf.text().unwrap()))
            .collect();
        assert_eq!(
            blocks,
            [
                (Root, "before"),
                (
                    ListItem {
                        checked: Some(true)
                    },
                    "done"
                ),
                (
                    ListItem {
                        checked: Some(false)
                    },
                    ""
                ),
                (Root, ""),
            ]
        );
        assert_eq!(model.caret(), Some(model.document().last_caret()));
        assert!(!model.source().contains("[]()"));
        assert!(model.undo());
        assert_eq!(model.source(), "before");

        for literal in ["```\ncode\n```", "`code`"] {
            let mut model = open(literal);
            let block = model.document().first_caret().block;
            model
                .set_selection(BlockSelection::caret(BlockPosition::new(block, 2)))
                .unwrap();
            assert!(!accepts_blocks(&model));
        }
    }

    #[test]
    fn distinguishes_single_tasks_from_literal_text_and_code() {
        assert!(task_line("- [x] sd"));
        assert!(task_line("- [ ]"));
        assert!(task_line("1. [X] 中文\r\n"));
        for text in [
            "- [x]suffix",
            "    - [x] code",
            "prefix - [ ] text",
            "- [ ] a\n- [x] b",
            "- 中文",
        ] {
            assert!(!task_line(text), "{text}");
        }
    }
}

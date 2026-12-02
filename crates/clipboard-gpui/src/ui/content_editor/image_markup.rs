use anyhow::{Result, ensure};
use gpui_kit::{ClipboardItem, Context};
use markdown_editor::{
    BlockEditorModel, BlockEditorState, BlockKind, BlockSelection, ClipboardPolicy,
};

use clipboard_core::todo_assets::URI_PREFIX;
const HEX: &[u8; 16] = b"0123456789ABCDEF";

fn escape_byte(out: &mut String, b: u8) {
    out.push('%');
    out.push(HEX[(b >> 4) as usize] as char);
    out.push(HEX[(b & 15) as usize] as char);
}

fn unsafe_display(ch: char) -> bool {
    ch.is_control() || matches!(ch, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub(super) fn append(out: &mut String, key: &str, name: &str) {
    let label = if name.trim().is_empty() || name.chars().any(unsafe_display) {
        "image"
    } else {
        name
    };
    out.reserve(6 + URI_PREFIX.len() + key.len() + label.len());
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str("![");
    for ch in label.chars() {
        if matches!(
            ch,
            '\\' | '[' | ']' | '`' | '*' | '_' | '~' | '$' | '&' | '<' | '>' | '|'
        ) {
            // 0.4.1 writes decoded image alt text verbatim on save, unlike
            // ordinary link labels. Keep delimiter bytes inert on *reopen* too.
            escape_byte(out, ch as u8);
        } else {
            out.push(ch);
        }
    }
    out.push_str("](");
    out.push_str(URI_PREFIX);
    out.push_str(key);
    out.push(')');
}

fn can_insert_image(model: &BlockEditorModel) -> bool {
    let BlockSelection::Text { anchor, head } = model.selection() else {
        return true;
    };
    let doc = model.document();
    let inline = |kind| {
        matches!(
            kind,
            BlockKind::Paragraph | BlockKind::Heading { .. } | BlockKind::TableCell
        )
    };
    let supports_images = |id| doc.block(id).is_some_and(|block| inline(block.kind()));
    if anchor.block == head.block {
        return supports_images(anchor.block);
    }
    if supports_images(anchor.block) && supports_images(head.block) {
        return true;
    }
    // A whole-document replacement starts fresh. Otherwise, rich paste uses
    // the first selected leaf, which must accept inline images (unlike code).
    let first = doc.first_caret();
    let last = doc.last_caret();
    if (*anchor == first && *head == last) || (*head == first && *anchor == last) {
        return true;
    }
    doc.leaves()
        .find(|leaf| leaf.id() == anchor.block || leaf.id() == head.block)
        .is_some_and(|leaf| inline(leaf.kind()))
}

pub(super) fn insert(
    input: &mut BlockEditorState,
    markdown: String,
    cx: &mut Context<BlockEditorState>,
) -> Result<()> {
    ensure!(
        !input.is_readonly() && !input.is_composing(),
        "Editor is not ready for attachments"
    );
    ensure!(
        can_insert_image(input.model()),
        "Select an editable text paragraph or table cell to insert attachments"
    );
    // BlockEditorState 0.4.1 exposes rich inline paste only via the editor's
    // versioned copy format; untagged text containing just a link is literal.
    // Bypass host interception for this one already-admitted, in-memory item.
    const INLINE_MARKDOWN: &str = "gpui-kit/block-editor/inline-markdown/v1";
    let item = ClipboardItem::new_string_with_metadata(markdown, INLINE_MARKDOWN.to_owned());
    let revision = input.revision();
    input.set_clipboard_policy(ClipboardPolicy::Editor);
    input.paste(item, false, cx);
    input.set_clipboard_policy(ClipboardPolicy::Host);
    ensure!(
        input.revision() != revision,
        "Attachments could not be inserted at this selection"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use markdown_editor::BlockPosition;

    const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn images_replace_selection_round_trip_and_undo() {
        let model = |s: &str| BlockEditorModel::from_markdown(s, Default::default()).unwrap();
        let mut editor = model("keep SELECT tail");
        let block = editor.document().first_caret().block;
        let selection = BlockSelection::Text {
            anchor: BlockPosition::new(block, 11),
            head: BlockPosition::new(block, 5),
        };
        editor.set_selection(selection.clone()).unwrap();
        let mut marks = String::new();
        append(&mut marks, KEY, "图 [1].png");
        append(&mut marks, KEY, "x]y.png");
        assert!(editor.paste_inline_markdown(&marks).unwrap());
        let saved = editor.source();
        assert_eq!(saved.matches(&format!("{URI_PREFIX}{KEY})")).count(), 2);
        for state in [&editor, &model(&saved)] {
            assert_eq!(
                state.document().leaves().next().unwrap().text(),
                Some("keep \u{fffc} \u{fffc} tail")
            );
        }
        assert!(editor.undo());
        assert_eq!(editor.source(), "keep SELECT tail");
        assert_eq!(editor.selection(), &selection);
    }
}

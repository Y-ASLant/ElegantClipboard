use gpui_kit::base::text::editor_host::{BlockNode, parse_markdown};
use std::ops::Range;

fn marker(bytes: &[u8]) -> bool {
    matches!(bytes, [b'[', b' ' | b'\t' | b'x' | b'X', b']'])
}

/// GFM needs a body to recognize a task. An empty link satisfies the grammar but
/// contributes no inline nodes, text, or marks to the renderer or editor model.
/// Only the parser sees it: native editing, undo, drag export and storage do not.
pub(super) fn parser_source(source: &str) -> Option<String> {
    if !source.split(['\n', '\r']).any(|line| {
        let bytes = line.trim_end_matches([' ', '\t']).as_bytes();
        marker(&bytes[bytes.len().saturating_sub(3)..])
    }) {
        return None;
    }
    let nodes = parse_markdown(source, Default::default()).ok()?;
    let mut output = String::new();
    let mut copied = 0;
    visit_items(&nodes, source, &mut |space| {
        if copied == 0 {
            output.reserve(source.len() + 5);
        }
        output.push_str(&source[copied..space.start]);
        output.push_str(" []()");
        copied = space.end;
    });
    if copied == 0 {
        return None;
    }
    output.push_str(&source[copied..]);
    Some(output)
}

fn visit_items(nodes: &[BlockNode], source: &str, replace: &mut impl FnMut(Range<usize>)) {
    for node in nodes {
        let children = match node {
            BlockNode::ListItem {
                children,
                checked,
                span,
                ..
            } => {
                if checked.is_none()
                    && let Some(item) = span
                    && let Some(first @ BlockNode::Paragraph(paragraph)) = children.first()
                    && let Some(body) = first.span()
                    && !source[item.start..body.start].contains(['\r', '\n'])
                    && marker(
                        source[body.start..body.end]
                            .trim_end_matches([' ', '\t'])
                            .as_bytes(),
                    )
                    // A resolved shortcut reference such as `[x]` is a link, not a bare marker.
                    && paragraph.children().iter().all(|run| {
                        run.mark_runs().iter().all(|(_, mark)| mark.link.is_none())
                    })
                {
                    let end = body.start + 3;
                    let tail = &source[end..];
                    let spaces = tail.len() - tail.trim_start_matches([' ', '\t']).len();
                    replace(end..end + spaces);
                }
                children
            }
            BlockNode::List { children, .. } | BlockNode::Blockquote { children, .. } => children,
            _ => continue,
        };
        visit_items(children, source, replace);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use markdown_editor::{BlockEditorModel, BlockKind, EditOrigin};

    fn open(source: &str) -> BlockEditorModel {
        let prepared = parser_source(source);
        BlockEditorModel::from_markdown(prepared.as_deref().unwrap_or(source), Default::default())
            .unwrap()
    }

    fn items(model: &BlockEditorModel) -> Vec<(Option<bool>, &str)> {
        model
            .document()
            .leaves()
            .filter_map(|leaf| {
                let BlockKind::ListItem { checked } = leaf.parent()?.kind() else {
                    return None;
                };
                Some((checked, leaf.text()?))
            })
            .collect()
    }

    #[test]
    fn preview_contains_a_native_checkbox_row_even_without_a_label() {
        let source = "# 更新项目文档\n\n- [ ] first\n- [x] second\n- [ ]";
        let nodes = parse_markdown(&parser_source(source).unwrap(), Default::default()).unwrap();
        let [BlockNode::Heading { .. }, BlockNode::List { children, .. }] = nodes.as_slice() else {
            panic!("expected heading and checklist");
        };
        let rows: Vec<_> = children
            .iter()
            .map(|item| {
                let BlockNode::ListItem {
                    checked, children, ..
                } = item
                else {
                    panic!("expected list item");
                };
                let [BlockNode::Paragraph(label)] = children.as_slice() else {
                    panic!("the renderer needs a paragraph to draw a row");
                };
                (
                    *checked,
                    label
                        .children()
                        .iter()
                        .map(|run| run.text())
                        .collect::<String>(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (Some(false), "first".to_string()),
                (Some(true), "second".to_string()),
                (Some(false), String::new())
            ]
        );
    }

    #[test]
    fn blank_tasks_survive_typing_undo_and_reopening_without_parser_markup() {
        for (raw, checked, saved_marker) in
            [("- [ ]", false, "- [ ] "), ("* [X] \t", true, "- [x] ")]
        {
            let mut model = open(raw);
            assert_eq!(items(&model), [(Some(checked), "")]);
            assert_eq!(model.source(), saved_marker);
            assert!(!model.can_undo());
            model.insert_text("写笔记", EditOrigin::Typing).unwrap();
            let saved = model.source();
            assert_eq!(saved, format!("{saved_marker}写笔记"));
            assert_eq!(items(&open(&saved)), [(Some(checked), "写笔记")]);
            assert!(model.undo());
            assert_eq!(model.source(), saved_marker);
            assert_eq!(items(&open(saved_marker)), [(Some(checked), "")]);
        }
    }

    #[test]
    fn nested_tasks_keep_their_list_depth_and_do_not_rewrite_code_or_literals() {
        let raw = concat!(
            "# 更新项目文档\r\n\r\n- list\r\n  - [ ]\r\n  - [x] done\r\n",
            "- `- [ ]`\r\n- \\[x] \r\n\r\n> 1. [X]\r\n\r\n",
            "```md\r\n- [x]\r\n```\r\n\r\n    - [ ]\r\n\r\n- [ref]\r\n\r\n[ref]: /target",
        );
        assert_eq!(
            parser_source(raw).unwrap(),
            raw.replace("\r\n  - [ ]\r", "\r\n  - [ ] []()\r")
                .replace("> 1. [X]\r", "> 1. [X] []()\r")
        );
        let model = open(raw);
        let saved = model.source();
        assert!(!saved.contains("[]()"));
        for model in [&model, &open(&saved)] {
            let mut tasks = model.document().leaves().filter_map(|leaf| {
                let parent = leaf.parent()?;
                let BlockKind::ListItem {
                    checked: Some(checked),
                } = parent.kind()
                else {
                    return None;
                };
                Some((checked, leaf.text()?, parent.parent()?.parent()?.kind()))
            });
            let nested = BlockKind::ListItem { checked: None };
            assert_eq!(tasks.next(), Some((false, "", nested)));
            assert_eq!(tasks.next(), Some((true, "done", nested)));
            assert_eq!(tasks.next(), Some((true, "", BlockKind::Blockquote)));
            assert_eq!(tasks.next(), None);
        }
    }

    #[test]
    fn ordinary_items_links_code_and_paragraph_continuations_are_not_tasks() {
        let raw = "- [x]\n\n[x]: /link\n\n- ` [ ] `\n- \\[ ]\n-\n  [ ]\n- leading [ ]\n- [ ] not empty\n\n~~~\n- [ ]\n~~~\n\n    - [x]";
        assert_eq!(parser_source(raw), None);
    }
}

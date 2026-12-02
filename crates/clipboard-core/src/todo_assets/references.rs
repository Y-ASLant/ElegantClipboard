use super::{URI_PREFIX, image_key};
use anyhow::{Context, Result};
use html5ever::tokenizer::{
    BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, states::RawKind,
};
use markdown::{ParseOptions, mdast::Node};
use rusqlite::Connection;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

fn remember(url: &str, keys: &mut HashSet<String>) {
    if let Some(key) = image_key(url)
        && !keys.contains(key)
    {
        keys.insert(key.to_owned());
    }
}

// The editor reads inline HTML images too. Links and code are not images.
struct HtmlImages<'a>(RefCell<&'a mut HashSet<String>>);

impl TokenSink for HtmlImages<'_> {
    type Handle = ();

    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        if let Token::TagToken(tag) = token
            && tag.kind == TagKind::StartTag
        {
            match tag.name.as_ref() {
                "img" => {
                    if let Some(src) = tag.attrs.iter().find(|a| &*a.name.local == "src") {
                        remember(&src.value, &mut self.0.borrow_mut());
                    }
                }
                "script" => return TokenSinkResult::RawData(RawKind::ScriptData),
                "style" | "pre" => return TokenSinkResult::RawData(RawKind::Rawtext),
                "title" | "textarea" => return TokenSinkResult::RawData(RawKind::Rcdata),
                _ => {}
            }
        }
        TokenSinkResult::Continue
    }
}

fn collect(text: &str, keys: &mut HashSet<String>) -> Result<()> {
    // markdown-rs 1.0.0 can panic on malformed input (wooorm/markdown-rs#275).
    // Never sweep or back up a partial set of references after a parse failure.
    let root = std::panic::catch_unwind(|| markdown::to_mdast(text, &ParseOptions::gfm()))
        .ok()
        .context("无法解析待办中的附件引用")?
        .map_err(|e| anyhow::anyhow!("无法解析待办中的附件引用：{e}"))?;
    let mut definitions = HashMap::new();
    let mut image_refs = HashSet::new();
    let mut stack = vec![&root];
    while let Some(node) = stack.pop() {
        match node {
            Node::Image(image) => remember(&image.url, keys),
            Node::ImageReference(image) => {
                image_refs.insert(image.identifier.as_str());
            }
            Node::Definition(def) => {
                // First definition wins, even if it points to an unmanaged URL.
                definitions
                    .entry(def.identifier.as_str())
                    .or_insert(def.url.as_str());
            }
            Node::Html(html) => {
                let input = BufferQueue::default();
                input.push_back(html.value.as_str().into());
                let tokenizer = Tokenizer::new(HtmlImages(RefCell::new(keys)), Default::default());
                let _ = tokenizer.feed(&input);
                tokenizer.end();
            }
            _ => {}
        }
        if let Some(children) = node.children() {
            stack.extend(children.iter().rev());
        }
    }
    for reference in image_refs {
        if let Some(url) = definitions.get(reference) {
            remember(url, keys);
        }
    }
    Ok(())
}

pub(crate) fn referenced_keys(connection: &Connection) -> Result<HashSet<String>> {
    let mut keys = HashSet::new();
    // Escapes and character references in link destinations are decoded by the parser.
    let mut stmt = connection.prepare(
        r"SELECT text FROM todos WHERE instr(text, ?1) OR instr(text, '&') OR instr(text, '\')",
    )?;
    let mut rows = stmt.query([URI_PREFIX])?;
    while let Some(row) = rows.next()? {
        collect(row.get_ref(0)?.as_str()?, &mut keys)?;
    }
    Ok(keys)
}

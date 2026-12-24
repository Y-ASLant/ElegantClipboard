use crate::{
    History,
    database::{ClipboardItem, ContentType},
};
use anyhow::{Result, anyhow};
use std::path::PathBuf;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePreviewEntry {
    pub original_path: String,
    pub resolved_path: String,
    pub exists: bool,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub metadata_error: Option<String>,
}

/// 完整预览与悬停预览的内容载荷。worker 线程构造后经事件通道移动到 UI 线程。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewContent {
    Text(String),
    Image(PathBuf),
    Files(Vec<FilePreviewEntry>),
    /// 富文本条目的纯文本表示（RTF 或缺 HTML 原文的旧数据）。
    RichText(String),
    /// HTML 原文（优先取 StartFragment 片段），由 gpui-kit TextView 渲染。
    Html(String),
}

/// Manual preview of one stored record. Bodies move into `content`; HTML also
/// keeps its plain representation in `item.text_content`. Copy by ID, not from
/// these display fields, to preserve the original clipboard formats.
#[derive(Debug)]
pub struct HistoryDetail {
    pub item: ClipboardItem,
    pub content: PreviewContent,
}

/// ASCII 大小写不敏感的子串查找（无分配；按字节扫描，命中点必在 needle 边界，
/// 对 UTF-8 haystack 需额外验证命中处是字符边界才可信）。
fn find_ignore_ascii_case(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    (0..=haystack.len() - needle.len()).find(|&offset| {
        haystack.is_char_boundary(offset)
            && haystack.is_char_boundary(offset + needle.len())
            && haystack[offset..offset + needle.len()].eq_ignore_ascii_case(needle)
    })
}

/// Windows 剪贴板 HTML Format 的片段标记（大小写不敏感处理）。
fn html_preview_fragment(mut html: String) -> String {
    const START: &str = "<!--startfragment-->";
    const END: &str = "<!--endfragment-->";
    let Some(start) = find_ignore_ascii_case(&html, START) else {
        return html;
    };
    let content_start = start + START.len();
    let Some(end) = find_ignore_ascii_case(&html[content_start..], END) else {
        return html;
    };
    if !html[content_start..content_start + end].trim().is_empty() {
        html.truncate(content_start + end);
        html.replace_range(..content_start, "");
    }
    html
}

fn take_preview_content(item: &mut ClipboardItem) -> Result<PreviewContent> {
    match item.kind() {
        Some(ContentType::Files) => Ok(PreviewContent::Files(History::file_preview_entries(item)?)),
        Some(ContentType::Html | ContentType::Rtf) => {
            if item.content_type == "html"
                && let Some(html) = item.html_content.take().filter(|value| !value.is_empty())
            {
                return Ok(PreviewContent::Html(html_preview_fragment(html)));
            }
            Ok(PreviewContent::RichText(
                item.text_content
                    .take()
                    .or_else(|| item.preview.take())
                    .unwrap_or_else(|| "[富文本内容，无纯文本预览]".into()),
            ))
        }
        Some(ContentType::Image) => {
            let path = item
                .image_path
                .take()
                .ok_or_else(|| anyhow!("图片路径缺失"))?;
            let path = PathBuf::from(path);
            if !path.is_file() {
                anyhow::bail!("图片文件已丢失，无法预览");
            }
            Ok(PreviewContent::Image(path))
        }
        _ => Ok(PreviewContent::Text(
            item.text_content
                .take()
                .ok_or_else(|| anyhow!("记录没有可预览的文本"))?,
        )),
    }
}

impl History {
    pub fn preview_content(&self, id: i64) -> Result<PreviewContent> {
        take_preview_content(&mut self.item(id)?)
    }

    /// A missing row is distinct from a row whose body cannot be loaded.
    pub fn detail(&self, id: i64) -> Result<Option<HistoryDetail>> {
        let Some(mut item) = self.repo.get_by_id(id)? else {
            return Ok(None);
        };
        // Legacy imports may not have stored the plain representation at capture.
        if item.html_content.is_some()
            && item.text_content.as_deref().is_none_or(str::is_empty)
            && item.kind().is_some_and(ContentType::is_text_like)
        {
            item.text_content =
                crate::html_text::item_plain_text(&item)?.map(std::borrow::Cow::into_owned);
        }
        let content = take_preview_content(&mut item)?;
        item.html_content = None;
        item.rtf_content = None;
        item.file_payload = None;
        item.file_paths = None;
        Ok(Some(HistoryDetail { item, content }))
    }
}

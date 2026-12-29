use anyhow::Result;
use clipboard_rs::{Clipboard, ClipboardContext};

#[cfg(windows)]
pub(super) const HTML_FORMAT: &str = "HTML Format";

/// Keep the Windows envelope from the same read as the searchable document.
pub(super) struct HtmlCapture {
    pub html: String,
    pub cf_html: Option<Vec<u8>>,
}

pub(super) fn read_html(clipboard: &ClipboardContext) -> Result<HtmlCapture> {
    #[cfg(windows)]
    {
        let bytes = super::read_content::retry_clipboard_read(|| clipboard.get_buffer(HTML_FORMAT))
            .map_err(|error| anyhow::anyhow!("读取剪贴板 HTML 失败：{error}"))?;
        let parsed = parse_cf_html(&bytes)?;
        Ok(HtmlCapture {
            html: parsed.html.to_owned(),
            cf_html: parsed.replayable.then_some(bytes),
        })
    }
    #[cfg(not(windows))]
    {
        let html = super::read_content::retry_clipboard_read(|| clipboard.get_html())
            .map_err(|error| anyhow::anyhow!("读取剪贴板 HTML 失败：{error}"))?;
        Ok(HtmlCapture {
            html,
            cf_html: None,
        })
    }
}

#[cfg(any(windows, test))]
struct ParsedHtml<'a> {
    html: &'a str,
    replayable: bool,
}

#[cfg(any(windows, test))]
fn parse_cf_html(bytes: &[u8]) -> Result<ParsedHtml<'_>> {
    use anyhow::{Context, bail};
    let bytes = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    let mut start_html = None;
    let mut end_html = None;
    let mut start_fragment = None;
    let mut end_fragment = None;
    for line in bytes.split(|byte| *byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.starts_with(b"<") {
            break;
        }
        let Some(separator) = line.iter().position(|byte| *byte == b':') else {
            break;
        };
        let slot = match &line[..separator] {
            b"StartHTML" => &mut start_html,
            b"EndHTML" => &mut end_html,
            b"StartFragment" => &mut start_fragment,
            b"EndFragment" => &mut end_fragment,
            _ => continue,
        };
        if slot.is_some() {
            bail!("剪贴板 HTML 偏移字段重复");
        }
        let value = std::str::from_utf8(&line[separator + 1..])?
            .trim()
            .parse::<i64>()
            .context("剪贴板 HTML 偏移无效")?;
        *slot = Some(value);
    }
    let offsets = match (start_html, end_html) {
        (Some(start), Some(end)) if start >= 0 && end >= 0 => Some((start, end)),
        (None, None) if bytes.starts_with(b"<") => None,
        (Some(-1), Some(-1)) | (None, None) => Some((
            start_fragment.context("剪贴板 HTML 缺少起始偏移")?,
            end_fragment.context("剪贴板 HTML 缺少结束偏移")?,
        )),
        _ => bail!("剪贴板 HTML 起止偏移不完整"),
    };
    let (start, end) = offsets.unwrap_or((0, bytes.len() as i64));
    let start = usize::try_from(start).context("剪贴板 HTML 起始偏移无效")?;
    let end = usize::try_from(end).context("剪贴板 HTML 结束偏移无效")?;
    let body = bytes.get(start..end).context("剪贴板 HTML 偏移超出范围")?;
    let html = std::str::from_utf8(body).context("剪贴板 HTML 偏移不在 UTF-8 字符边界")?;
    // A malformed selection must not discard a usable document or be forwarded to another app.
    let replayable = match (start_fragment, end_fragment) {
        (None, None) => offsets.is_some(),
        (Some(a), Some(b)) if a >= start as i64 && a <= b && b <= end as i64 => {
            html.is_char_boundary(a as usize - start) && html.is_char_boundary(b as usize - start)
        }
        _ => false,
    };
    Ok(ParsedHtml { html, replayable })
}

/// The native payload can outlive a merge or come from a legacy backup.
/// Use it only when the offsets are safe and the document still matches.
#[cfg(any(windows, test))]
pub(super) fn cf_html_for_write<'a>(
    html: &str,
    mut originals: impl Iterator<Item = &'a [u8]>,
) -> std::borrow::Cow<'a, [u8]> {
    if let Some(raw) = originals
        .find(|raw| parse_cf_html(raw).is_ok_and(|parsed| parsed.replayable && parsed.html == html))
    {
        return std::borrow::Cow::Borrowed(raw);
    }
    std::borrow::Cow::Owned(encode_cf_html(html))
}

#[cfg(any(windows, test))]
fn encode_cf_html(html: &str) -> Vec<u8> {
    use std::io::Write;
    const HEADER: usize = b"Version:1.0\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n".len();
    // Older rows may have lost only the header. Keep existing markers and their context.
    let marked = html.find("<!--StartFragment").and_then(|start| {
        let from = start + html[start..].find("-->")? + 3;
        let to = from + html[from..].find("<!--EndFragment")?;
        Some((from, to))
    });
    let (prefix, suffix, from, to) = match marked {
        Some((from, to)) => ("", "", from, to),
        None => (
            "<html><body><!--StartFragment-->",
            "<!--EndFragment--></body></html>",
            0,
            html.len(),
        ),
    };
    let base = HEADER + prefix.len();
    let end = base + html.len() + suffix.len();
    let mut bytes = Vec::with_capacity(end + 1);
    write!(bytes, "Version:1.0\r\nStartHTML:{HEADER:010}\r\nEndHTML:{end:010}\r\nStartFragment:{:010}\r\nEndFragment:{:010}\r\n", base + from, base + to)
        .expect("writing to Vec cannot fail");
    debug_assert_eq!(bytes.len(), HEADER);
    bytes.extend_from_slice(prefix.as_bytes());
    bytes.extend_from_slice(html.as_bytes());
    bytes.extend_from_slice(suffix.as_bytes());
    bytes.push(0);
    bytes
}

/// `SourceURL` from the CF_HTML header only (before the first `<`).
#[cfg(any(windows, test))]
pub(crate) fn source_url_from_cf_html(data: &[u8]) -> Option<String> {
    let head = String::from_utf8_lossy(&data[..data.len().min(4096)]);
    head.split('<')
        .next()?
        .lines()
        .find_map(|line| line.strip_prefix("SourceURL:"))
        .map(str::trim)
        .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::{cf_html_for_write, encode_cf_html, parse_cf_html, source_url_from_cf_html};

    fn payload(html: &str) -> (Vec<u8>, usize) {
        let header = "Version:1.0\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\n";
        let start = header.len();
        let bytes = format!(
            "Version:1.0\r\nStartHTML:{start:010}\r\nEndHTML:{:010}\r\n{html}\0",
            start + html.len()
        )
        .into_bytes();
        (bytes, start)
    }

    #[test]
    fn preserves_unicode_and_rejects_partial_characters_and_invalid_ranges() {
        let html = "<p>中文😀</p>";
        let (bytes, start) = payload(html);
        assert_eq!(parse_cf_html(&bytes).unwrap().html, html);
        for (begin, end) in [
            (start + 4, start + html.len()),
            (start, start + 4),
            (start + 8, start + 3),
            (start, bytes.len() + 10),
        ] {
            let modified = String::from_utf8(bytes.clone())
                .unwrap()
                .replacen(
                    &format!("StartHTML:{start:010}"),
                    &format!("StartHTML:{begin:010}"),
                    1,
                )
                .replacen(
                    &format!("EndHTML:{:010}", start + html.len()),
                    &format!("EndHTML:{end:010}"),
                    1,
                );
            assert!(parse_cf_html(modified.as_bytes()).is_err());
        }
    }

    #[test]
    fn accepts_fragment_without_html_context_and_rejects_incomplete_headers() {
        let header = "Version:1.0\nStartHTML:-1\nEndHTML:-1\nStartFragment:0000000000\nEndFragment:0000000000\n";
        let start = header.len();
        let bytes = format!(
            "Version:1.0\nStartHTML:-1\nEndHTML:-1\nStartFragment:{start:010}\nEndFragment:{:010}\n<b>片段</b>",
            start + "<b>片段</b>".len()
        );
        assert_eq!(parse_cf_html(bytes.as_bytes()).unwrap().html, "<b>片段</b>");
        assert_eq!(
            parse_cf_html(b"<p>plain</p>\0").unwrap().html,
            "<p>plain</p>"
        );
        for bytes in [
            b"StartHTML:0\n<p>missing end</p>".as_slice(),
            b"StartHTML:nope\nEndHTML:20\n".as_slice(),
            b"StartHTML:0\nStartHTML:0\nEndHTML:0\n".as_slice(),
        ] {
            assert!(parse_cf_html(bytes).is_err());
        }
    }

    #[test]
    fn header_source_url_ignores_body_and_non_http() {
        assert_eq!(
            source_url_from_cf_html(
                b"Version:0.9\r\nStartHTML:0000000105\r\nSourceURL:https://example.com/a?b=1\r\n<html>SourceURL:https://wrong.example</html>"
            ),
            Some("https://example.com/a?b=1".into())
        );
        assert_eq!(
            source_url_from_cf_html(b"Version:0.9\r\nSourceURL:about:blank\r\n<html>"),
            None
        );
        assert_eq!(
            source_url_from_cf_html(b"Version:0.9\r\n<html></html>"),
            None
        );
    }

    #[test]
    fn stale_or_broken_envelopes_rebuild_selection_without_wrapping_the_document() {
        let html =
            "<html><body>前<!--StartFragment--><b>选择</b><!--EndFragment-->后</body></html>";
        let stale = encode_cf_html("<b>obsolete</b>");
        let original = encode_cf_html(html);
        let first = original
            .windows(3)
            .position(|w| w == "选".as_bytes())
            .unwrap();
        let mut broken = String::from_utf8(original).unwrap();
        let offset = broken.find("StartFragment:").unwrap() + "StartFragment:".len();
        broken.replace_range(offset..offset + 10, &format!("{:010}", first + 1));
        let bytes = cf_html_for_write(html, [stale.as_slice(), broken.as_bytes()].into_iter());
        let raw = std::str::from_utf8(&bytes).unwrap();
        let offset = |key: &str| {
            raw.lines()
                .find_map(|line| line.strip_prefix(key))
                .unwrap()
                .parse::<usize>()
                .unwrap()
        };
        assert_eq!(
            &raw[offset("StartFragment:")..offset("EndFragment:")],
            "<b>选择</b>"
        );
        assert_eq!(&raw[offset("StartHTML:")..offset("EndHTML:")], html);
        assert_eq!(raw.matches("<!--StartFragment").count(), 1);
    }

    #[test]
    fn parse_cf_html_keeps_header_source_url() {
        let body = "<p>x</p>";
        let make = |start: usize, end: usize| {
            format!(
                "Version:0.9\r\nStartHTML:{start:010}\r\nEndHTML:{end:010}\r\nSourceURL:https://example.com/a?b=1\r\n"
            )
        };
        let start = make(0, 0).len();
        let header = make(start, start + body.len());
        assert_eq!(header.len(), start);
        let raw = format!("{header}{body}");
        let parsed = parse_cf_html(raw.as_bytes()).unwrap();
        assert_eq!(parsed.html, body);
        assert_eq!(
            source_url_from_cf_html(raw.as_bytes()).as_deref(),
            Some("https://example.com/a?b=1")
        );
    }
}

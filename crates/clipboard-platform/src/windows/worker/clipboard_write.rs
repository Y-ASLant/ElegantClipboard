use super::image_tmp::ensure_temp_png;
use crate::service::{
    read_content::RTF_FORMAT, read_formats::is_drop_effect, read_html::HTML_FORMAT,
};
use anyhow::{Context, Result, anyhow, bail};
use clipboard_core::database::ClipboardItem;
use clipboard_rs::Clipboard;
use std::{path::Path, thread};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

// clipboard-rs opens/closes the clipboard inside each setter and getter. Do not
// wrap those calls in another clipboard guard: closing a nested guard releases
// the OS clipboard lock. Verify the content across a stable sequence instead.
pub(super) fn verified_copy_sequence(
    mut sequence: impl FnMut() -> u32,
    mut matches: impl FnMut() -> bool,
) -> Result<u32> {
    for _ in 0..4 {
        let before = sequence();
        if before == 0 {
            bail!("无法确认复制内容的剪贴板序列号，请重试");
        }
        let content_matches = matches();
        let after = sequence();
        if before == after {
            if !content_matches {
                bail!("复制内容写回后校验失败，请重试");
            }
            return Ok(after);
        }
        thread::yield_now();
    }
    bail!("复制内容写回后剪贴板持续变化，请重试")
}

// GlobalSize 包括终止符及可能的零填充。不能按第一个 NUL 截断：\bin 可含任意字节。
fn rtf_payload(bytes: &[u8]) -> &[u8] {
    let len = bytes
        .iter()
        .rposition(|&byte| byte != 0)
        .map_or(0, |i| i + 1);
    &bytes[..len]
}

fn native_payload_matches(name: &str, actual: &[u8], expected: &[u8]) -> bool {
    if name.eq_ignore_ascii_case(RTF_FORMAT) {
        let expected = rtf_payload(expected);
        !expected.is_empty() && rtf_payload(actual) == expected
    } else {
        actual == expected
    }
}

/// 主格式已在同一会话中写完。按系统注册 ID 跳过旧记录里的重复格式，
/// 避免大小写不同的旧副本覆盖主格式；附加格式逐条写入并读回，不影响主格式校验。
pub(super) fn write_native_formats_locked<'a>(
    formats: impl Iterator<Item = (&'a str, &'a [u8])>,
) -> Option<String> {
    let mut failed = Vec::new();
    let mut actual = Vec::new();
    for (name, data) in formats {
        let Some(format) = clipboard_win::register_format(name) else {
            failed.push(name);
            continue;
        };
        let id = format.get();
        if clipboard_win::raw::is_format_avail(id) {
            continue;
        }
        actual.clear();
        if clipboard_win::raw::set_without_clear(id, data).is_err()
            || clipboard_win::raw::get_vec(id, &mut actual).is_err()
            || !native_payload_matches(name, &actual, data)
        {
            failed.push(name);
        }
    }
    (!failed.is_empty()).then(|| format!("部分原生格式未写回：{}", failed.join("、")))
}

/// 清空、主格式和附加格式写入持有同一系统锁，不能在两次会话之间追加到别人的剪贴板。
pub(super) fn write_with_extras(
    extras: &[(String, Vec<u8>)],
    ignored_sequence: &mut u32,
    write_primary: impl FnOnce() -> Result<()>,
) -> Result<Option<String>> {
    let clipboard = clipboard_win::Clipboard::new_attempts(10)
        .map_err(|error| anyhow!("打开剪贴板失败：{error}"))?;
    clipboard_win::raw::empty().map_err(|error| anyhow!("清空剪贴板失败：{error}"))?;
    let result = write_primary().map(|()| {
        write_native_formats_locked(
            extras
                .iter()
                // 旧记录和导入备份也可能带有剪切标记。恢复用户原剪贴板不走此路径。
                .filter(|(name, _)| !is_drop_effect(name))
                .map(|(name, data)| (name.as_str(), data.as_slice())),
        )
    });
    drop(clipboard);
    // 即使只写入了部分主格式，也要屏蔽本次写入的监听回声。
    *ignored_sequence = unsafe { GetClipboardSequenceNumber() };
    result
}

pub(super) fn write_html_locked(bytes: &[u8]) -> Result<()> {
    let format = clipboard_win::register_format(HTML_FORMAT).context("注册 HTML 剪贴板格式失败")?;
    clipboard_win::raw::set_without_clear(format.get(), bytes)
        .map_err(|error| anyhow!("写入 HTML 格式失败：{error}"))
}

pub(super) fn write_rtf_locked(rtf: &[u8]) -> Result<()> {
    let format = clipboard_win::register_format(RTF_FORMAT).context("注册 RTF 剪贴板格式失败")?;
    clipboard_win::raw::set_without_clear(format.get(), rtf)
        .map_err(|error| anyhow!("写入 RTF 格式失败：{error}"))
}

pub(super) fn write_rich_clipboard(
    text: Option<&str>,
    html: Option<&[u8]>,
    rtf: Option<&[u8]>,
    extras: &[(String, Vec<u8>)],
    ignored_sequence: &mut u32,
) -> Result<Option<String>> {
    if text.is_none() && html.is_none() && rtf.is_none() {
        bail!("富文本记录没有可写回的有效格式");
    }

    write_with_extras(extras, ignored_sequence, || {
        if let Some(text) = text {
            clipboard_win::raw::set_string_with(text, clipboard_win::options::NoClear)
                .map_err(|error| anyhow!("写入纯文本格式失败：{error}"))?;
        }
        if let Some(html) = html {
            write_html_locked(html)?;
        }
        if let Some(rtf) = rtf {
            write_rtf_locked(rtf)?;
        }
        Ok(())
    })
}

/// 图片写回：先生成 24 位 CF_DIB，再打开剪贴板。QQ 的「以图片形式发送」要这份现成位图。
/// 同时写 PNG 和临时文件 CF_HDROP。单 guard：empty → CF_DIB → PNG → CF_HDROP。
pub(super) fn write_image_with_file(
    item: &ClipboardItem,
    data_dir: &Path,
    png: &[u8],
    extras: &[(String, Vec<u8>)],
    ignored_sequence: &mut u32,
) -> Result<Option<String>> {
    let dib = crate::cf_dib::from_png(png)?;
    let hex = item.content_hash.trim_start_matches("image:");
    let temp_path = ensure_temp_png(data_dir, hex, png)?;
    let temp_string = temp_path.to_string_lossy().into_owned();
    write_with_extras(extras, ignored_sequence, || {
        clipboard_win::raw::set_without_clear(8, &dib)
            .map_err(|error| anyhow!("写入图片位图格式失败：{error}"))?;
        let png_format = clipboard_win::register_format("PNG")
            .context("注册 PNG 剪贴板格式失败")?
            .get();
        clipboard_win::raw::set_without_clear(png_format, png)
            .map_err(|error| anyhow!("写入 PNG 格式失败：{error}"))?;
        clipboard_win::raw::set_file_list_with(
            std::slice::from_ref(&temp_string),
            clipboard_win::options::NoClear,
        )
        .map_err(|error| anyhow!("写入图片文件格式失败：{error}"))
    })
}

pub(super) fn rtf_clipboard_matches(
    clipboard: &clipboard_rs::ClipboardContext,
    expected: &[u8],
) -> bool {
    clipboard
        .get_buffer(RTF_FORMAT)
        .is_ok_and(|actual| native_payload_matches(RTF_FORMAT, &actual, expected))
}

pub(super) fn rich_clipboard_matches(
    clipboard: &clipboard_rs::ClipboardContext,
    text: Option<&str>,
    html: Option<&[u8]>,
    rtf: Option<&[u8]>,
) -> bool {
    let html_matches = html.is_none_or(|expected| {
        crate::service::read_content::retry_clipboard_read(|| clipboard.get_buffer(HTML_FORMAT))
            .is_ok_and(|actual| {
                actual
                    .strip_prefix(expected)
                    .is_some_and(|padding| padding.iter().all(|&b| b == 0))
            })
    });
    let rtf_matches = rtf.is_none_or(|expected| rtf_clipboard_matches(clipboard, expected));
    let text_matches = text.is_none_or(|expected| {
        clipboard
            .get_text()
            .ok()
            .is_some_and(|actual| actual == expected)
    });
    html_matches && rtf_matches && text_matches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_confirmation_requires_matching_content_and_a_nonzero_sequence() {
        // An external writer can replace our content before the first sequence
        // read. A stable sequence alone must not report that copy as successful.
        assert!(verified_copy_sequence(|| 42, || false).is_err());
        assert!(verified_copy_sequence(|| 0, || true).is_err());
        assert_eq!(verified_copy_sequence(|| 42, || true).unwrap(), 42);
    }

    #[test]
    fn rtf_padding_does_not_hide_changes_after_embedded_binary_nul() {
        let expected = b"{\\rtf1\\bin2 \0\xff}\0";
        for actual in [
            b"{\\rtf1\\bin2 \0\xff}".as_slice(),
            b"{\\rtf1\\bin2 \0\xff}\0\0\0",
        ] {
            assert!(native_payload_matches(RTF_FORMAT, actual, expected));
            assert!(native_payload_matches("rich text format", expected, actual));
            assert!(!native_payload_matches("Custom", actual, expected));
        }
        for actual in [
            b"{\\rtf1\\bin2 \0\xfe}\0".as_slice(),
            b"{\\rtf1\\bin2 \0",
            b"{\\rtf1\\bin2 \0\xff}\0x",
        ] {
            assert!(!native_payload_matches(RTF_FORMAT, actual, expected));
        }
        assert!(!native_payload_matches(RTF_FORMAT, b"", b"\0"));
    }
}

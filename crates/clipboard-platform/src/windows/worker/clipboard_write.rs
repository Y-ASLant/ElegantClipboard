use super::image_tmp::ensure_temp_png;
use crate::service::{
    clipboard_window::ClipboardWindow,
    read_content::{RTF_FORMAT, retry_clipboard_read},
    read_formats::is_drop_effect,
    read_html::HTML_FORMAT,
};
use anyhow::{Context, Result, anyhow, bail};
use clipboard_core::database::ClipboardItem;
use clipboard_rs::Clipboard;
use std::{path::Path, thread};
use windows::Win32::{
    Foundation::HGLOBAL,
    System::{
        DataExchange::GetClipboardSequenceNumber,
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
    },
};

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
    let window = ClipboardWindow::new()?;
    let clipboard = retry_clipboard_read(|| window.open())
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
    // Windows 关闭会话时可能合成位图格式并推进序列。先采样，再确认这仍是本次写入，
    // 避免把刚好抢在 CloseClipboard 之后的外部复制当作自己的监听回声。
    let sequence = unsafe { GetClipboardSequenceNumber() };
    if !window.owns_clipboard() {
        bail!("复制过程中剪贴板已被其他应用修改，请重试");
    }
    if sequence == 0 {
        bail!("无法确认复制内容的剪贴板序列号，请重试");
    }
    *ignored_sequence = sequence;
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

fn matches_with_zero_padding(actual: &[u8], expected: &[u8]) -> bool {
    actual
        .strip_prefix(expected)
        .is_some_and(|padding| padding.iter().all(|&b| b == 0))
}

fn png_matches_locked(format: u32, expected: &[u8]) -> clipboard_win::SysResult<bool> {
    let handle = HGLOBAL(clipboard_win::raw::get_clipboard_data(format)?.as_ptr());
    // PNG 是本次会话刚写入的 HGLOBAL。只在锁内借用，不再复制一份大图。
    unsafe {
        let data = GlobalLock(handle);
        if data.is_null() {
            return Err(clipboard_win::ErrorCode::last_system());
        }
        let len = GlobalSize(handle);
        let result = if len == 0 {
            Err(clipboard_win::ErrorCode::last_system())
        } else {
            let actual = std::slice::from_raw_parts(data.cast::<u8>(), len);
            Ok(matches_with_zero_padding(actual, expected))
        };
        let _ = GlobalUnlock(handle);
        result
    }
}

fn verify_png_read(mut read: impl FnMut() -> clipboard_win::SysResult<bool>) -> Result<()> {
    // 持有系统剪贴板时不睡眠、不嵌套打开会话。只短暂重试取句柄或锁内存失败。
    let mut retries = 3;
    loop {
        match read() {
            Ok(true) => return Ok(()),
            Ok(false) => bail!("图片写回后 PNG 内容不一致，请重试"),
            Err(error) if retries > 0 && matches!(error.raw_code(), 0 | 5) => {
                retries -= 1;
                thread::yield_now();
            }
            Err(error) => bail!("读取写回的 PNG 失败：{error}"),
        }
    }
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
        .map_err(|error| anyhow!("写入图片文件格式失败：{error}"))?;
        verify_png_read(|| png_matches_locked(png_format, png))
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
        retry_clipboard_read(|| clipboard.get_buffer(HTML_FORMAT))
            .is_ok_and(|actual| matches_with_zero_padding(&actual, expected))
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
    fn png_readback_allows_only_zero_padding_after_the_entire_payload() {
        let png = b"\x89PNG\0\x01\0";
        assert!(matches_with_zero_padding(png, png));
        assert!(matches_with_zero_padding(b"\x89PNG\0\x01\0\0\0", png));
        for actual in [
            b"\x89PNG\0\x01".as_slice(),
            b"\x89PNG\0\x02\0",
            b"\x89PNG\0\x01\0\0x",
        ] {
            assert!(!matches_with_zero_padding(actual, png));
        }
    }

    #[test]
    fn png_readback_retries_transient_errors_but_not_corruption_or_a_lost_lock() {
        let error = |code| Err(clipboard_win::ErrorCode::new_system(code));
        let mut reads = [error(0), error(5), Ok(true)].into_iter();
        verify_png_read(|| reads.next().unwrap()).unwrap();
        for failure in [Ok(false), error(1418), error(6)] {
            let mut reads = [failure, Ok(true)].into_iter();
            assert!(verify_png_read(|| reads.next().unwrap()).is_err());
        }
        assert!(verify_png_read(|| error(5)).is_err());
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

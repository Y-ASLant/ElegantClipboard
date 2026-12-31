use super::CapturedClipboard;
use crate::source_app;
use anyhow::Result;
use clipboard_core::NativeFormatCapture;
use clipboard_core::preferences::CaptureFormatPreference;
use clipboard_core::{MAX_FILE_PATHS, MAX_PATH_LIST_BYTES, MAX_TEXT_BYTES};
#[cfg(not(windows))]
use clipboard_core::{MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS};
#[cfg(not(windows))]
use clipboard_rs::common::RustImage;
use clipboard_rs::{Clipboard, ClipboardContext, ContentFormat};
use std::{
    thread,
    time::{Duration, Instant},
};

const READ_RETRY_BUDGET: Duration = Duration::from_millis(250);
const READ_RETRY_DELAY: Duration = Duration::from_millis(20);

/// 重试完整读取；每次尝试都必须重新打开会话，并在返回前关闭。
/// Windows 的 5 表示打开时被占用，1418 表示读取时没有有效的打开会话。
/// 不在外层持有 clipboard_win guard：嵌套会话的关闭会释放系统剪贴板锁。
pub(crate) fn retry_clipboard_read<T, E: ToString>(
    mut read: impl FnMut() -> Result<T, E>,
) -> Result<T, E> {
    let deadline = Instant::now() + READ_RETRY_BUDGET;
    loop {
        match read() {
            Err(error) if is_retryable_read_error(&error) => {
                let now = Instant::now();
                if now >= deadline {
                    return Err(error);
                }
                thread::sleep(READ_RETRY_DELAY.min(deadline - now));
            }
            result => return result,
        }
    }
}

#[cfg(windows)]
fn is_retryable_read_error<E: ToString>(error: &E) -> bool {
    // clipboard-rs 将 Win32 错误转换成字符串，按完整错误码匹配，不依赖系统语言。
    // OSError(0)：源应用广播了格式但 GetClipboardData/GlobalLock 返回 NULL 且无错误码，
    // 常见于延迟渲染（微信 CF_DIBV5）；在预算内重试可能等到真实数据。
    // failed to fill whole buffer：PNG/位图句柄已有但 Global 数据尚未写满。
    let message = error.to_string();
    [
        "OSError(0)",
        "OSError(5)",
        "OSError(1418)",
        "failed to fill whole buffer",
    ]
    .iter()
    .any(|code| message.contains(code))
}

#[cfg(target_os = "macos")]
fn is_retryable_read_error<E: ToString>(error: &E) -> bool {
    // 不能假设 NSPasteboard 的 changeCount 与 items/data 是同一原子快照：
    // 轮询可能正好落在写入提交间隙，先看到序列号/类型但暂时读不到载荷。
    let message = error.to_string();
    [
        "NSPasteboard#pasteboardItems errored",
        "NSPasteboard#types errored",
        "No string found",
        "no data",
        "no files",
        "no image data",
    ]
    .iter()
    .any(|text| message.contains(text))
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn is_retryable_read_error<E: ToString>(_: &E) -> bool {
    false
}

#[cfg(windows)]
pub(crate) const RTF_FORMAT: &str = "Rich Text Format";
#[cfg(target_os = "linux")]
pub(crate) const RTF_FORMAT: &str = "text/rtf";
#[cfg(target_os = "macos")]
pub(crate) const RTF_FORMAT: &str = "public.rtf";
/// 一次监听线程读取的完整快照：主内容、来源应用与额外原生格式。
pub(super) struct ClipboardSnapshot {
    pub(super) content: Option<CapturedClipboard>,
    pub(super) source: Option<source_app::SourceApp>,
    pub(super) warning: Option<&'static str>,
    pub(super) extra: Vec<NativeFormatCapture>,
    pub(super) formats: Vec<String>,
}

/// 主内容、采集警告和用于保留选区及来源网址的原始 CF_HTML。
type ContentRead = (
    Option<CapturedClipboard>,
    Option<&'static str>,
    Option<Vec<u8>>,
);

pub(super) fn read_content(
    clipboard: &ClipboardContext,
    allowed: &CaptureFormatPreference,
    #[cfg(target_os = "linux")] formats: Option<&[String]>,
) -> Result<ContentRead> {
    if allowed.allows_files() && clipboard.has(ContentFormat::Files) {
        #[cfg(target_os = "linux")]
        let paths = super::file_list::read_files(clipboard)?;
        #[cfg(windows)]
        let paths = super::file_list::read_files()?;
        #[cfg(target_os = "macos")]
        let paths = retry_clipboard_read(|| clipboard.get_files())
            .map_err(|error| anyhow::anyhow!("读取剪贴板文件失败：{error}"))?;
        if paths.is_empty()
            || paths.len() > MAX_FILE_PATHS
            || paths.iter().map(String::len).sum::<usize>() > MAX_PATH_LIST_BYTES
        {
            anyhow::bail!("文件路径列表为空或超过限制，本次复制未保存");
        }
        return Ok((Some(CapturedClipboard::Files(paths)), None, None));
    }
    let html_capture = allowed
        .allows_html()
        .then(|| {
            clipboard
                .has(ContentFormat::Html)
                .then(|| super::read_html::read_html(clipboard).ok())
                .flatten()
                .filter(|capture| !capture.html.is_empty())
        })
        .flatten();
    let (html, cf_html) = html_capture
        .map(|capture| (Some(capture.html), capture.cf_html))
        .unwrap_or_default();
    let rtf = allowed
        .allows_rtf()
        .then(|| {
            clipboard
                .has(ContentFormat::Rtf)
                .then(|| retry_clipboard_read(|| clipboard.get_buffer(RTF_FORMAT)).ok())
                .flatten()
                .filter(|value| !value.is_empty())
        })
        .flatten();
    #[cfg(target_os = "linux")]
    let text = allowed
        .allows_text()
        .then(|| linux_text(clipboard, formats))
        .transpose()?
        .flatten();
    #[cfg(not(target_os = "linux"))]
    let text = allowed
        .allows_text()
        .then(|| {
            clipboard
                .has(ContentFormat::Text)
                .then(|| retry_clipboard_read(|| clipboard.get_text()).ok())
                .flatten()
                .filter(|value| !value.is_empty())
        })
        .flatten();
    if allowed.allows_image()
        && prefer_image(html.as_deref(), rtf.as_deref(), text.as_deref())
        && clipboard.has(ContentFormat::Image)
        && let Ok(image) = read_image(clipboard)
    {
        return Ok((Some(image), None, cf_html));
    }
    if html.is_some() || rtf.is_some() || text.is_some() {
        return text_content(html, rtf, text, cf_html);
    }
    if allowed.allows_image() && clipboard.has(ContentFormat::Image) {
        match read_image(clipboard) {
            // 源应用广播了图片格式但数据读不到（微信 CF_DIBV5 延迟渲染/空句柄，
            // 重试后仍 OSError(0) 或不完整 PNG）：复制本身成功，静默跳过。
            Err(error) if is_missing_image_data(&error) => Ok((None, None, None)),
            result => Ok((Some(result?), None, cf_html)),
        }
    } else {
        Ok((None, None, None))
    }
}

fn text_content(
    html: Option<String>,
    rtf: Option<Vec<u8>>,
    text: Option<String>,
    cf_html: Option<Vec<u8>>,
) -> Result<ContentRead> {
    let rich = html.is_some() || rtf.is_some();
    if rich {
        let bytes = html.as_ref().map_or(0, String::len)
            + rtf.as_ref().map_or(0, Vec::len)
            + text.as_ref().map_or(0, String::len);
        if bytes <= MAX_TEXT_BYTES {
            return Ok((
                Some(CapturedClipboard::Rich { html, rtf, text }),
                None,
                cf_html,
            ));
        }
    }
    let Some(text) = text else {
        anyhow::bail!("富文本超过 1 MiB 且没有纯文本，未保存");
    };
    if text.len() > MAX_TEXT_BYTES {
        anyhow::bail!("文本超过 1 MiB，未保存");
    }
    // 降级后仍从同一次读取提取 SourceURL；只有 Rich 才会保存原始 HTML 格式。
    let warning = rich.then_some("富文本超过 1 MiB，按纯文本保存");
    Ok((Some(CapturedClipboard::Text(text)), warning, cf_html))
}

#[cfg(windows)]
fn is_missing_image_data(error: &anyhow::Error) -> bool {
    super::read_image::is_missing_image_data(error)
}

#[cfg(not(windows))]
fn is_missing_image_data(_: &anyhow::Error) -> bool {
    false
}

fn prefer_image(html: Option<&str>, rtf: Option<&[u8]>, text: Option<&str>) -> bool {
    rtf.is_none()
        && text.is_none()
        && html.is_some_and(|html| {
            clipboard_core::html_text::is_image_only_html(html).unwrap_or(false)
        })
}

#[cfg(windows)]
fn read_image(clipboard: &ClipboardContext) -> Result<CapturedClipboard> {
    super::read_image::read_image(clipboard)
}

#[cfg(not(windows))]
fn read_image(clipboard: &ClipboardContext) -> Result<CapturedClipboard> {
    let image = retry_clipboard_read(|| clipboard.get_image())
        .map_err(|error| anyhow::anyhow!("读取剪贴板图片失败：{error}"))?;
    let (width, height) = image.get_size();
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
        anyhow::bail!("图片尺寸无效或超过 2500 万像素");
    }
    let png = image
        .to_png()
        .map_err(|error| anyhow::anyhow!("编码剪贴板图片失败：{error}"))?;
    if png.get_bytes().len() > MAX_IMAGE_BYTES {
        anyhow::bail!("图片超过 50 MiB，未保存");
    }
    Ok(CapturedClipboard::Image {
        png: png.get_bytes().to_vec(),
        width,
        height,
    })
}

#[cfg(target_os = "linux")]
fn linux_text(clipboard: &ClipboardContext, formats: Option<&[String]>) -> Result<Option<String>> {
    let fetched;
    let formats = match formats {
        Some(formats) => formats,
        None => {
            fetched = clipboard
                .available_formats()
                .map_err(|error| anyhow::anyhow!("读取文本格式失败：{error}"))?;
            &fetched
        }
    };
    for format in [
        "UTF8_STRING",
        "text/plain;charset=utf-8",
        "text/plain;charset=UTF-8",
        "text/plain",
        "STRING",
    ] {
        if !formats.iter().any(|available| available == format) {
            continue;
        }
        let bytes = clipboard
            .get_buffer(format)
            .map_err(|error| anyhow::anyhow!("读取剪贴板文本失败：{error}"))?;
        if bytes.len() > MAX_TEXT_BYTES {
            anyhow::bail!("文本超过 1 MiB，未保存");
        }
        let text = if format == "STRING" {
            bytes.into_iter().map(char::from).collect()
        } else {
            String::from_utf8(bytes)
                .map_err(|error| anyhow::anyhow!("剪贴板文本不是 UTF-8：{error}"))?
        };
        return Ok((!text.is_empty()).then_some(text));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::prefer_image;

    #[test]
    fn oversized_rich_text_keeps_the_source_url_but_only_saves_plain_text() {
        use super::super::read_html::source_url_from_cf_html;
        use super::{CapturedClipboard, MAX_TEXT_BYTES, text_content};

        let html = format!("<p>{}</p>", "a".repeat(MAX_TEXT_BYTES));
        let header = |start: usize| {
            format!(
                "Version:1.0\r\nStartHTML:{start:010}\r\nEndHTML:{:010}\r\nSourceURL:https://example.org/x\r\n",
                start + html.len()
            )
        };
        let raw = format!("{}{html}", header(header(0).len())).into_bytes();
        let (content, warning, envelope) =
            text_content(Some(html), None, Some("x".into()), Some(raw)).unwrap();
        assert!(matches!(content, Some(CapturedClipboard::Text(text)) if text == "x"));
        assert!(warning.is_some());
        assert_eq!(
            envelope
                .as_deref()
                .and_then(source_url_from_cf_html)
                .as_deref(),
            Some("https://example.org/x")
        );
    }

    #[test]
    fn rich_text_limit_is_inclusive_and_fallback_requires_usable_text() {
        use super::{CapturedClipboard, MAX_TEXT_BYTES, text_content};

        let at_limit = text_content(
            Some("a".repeat(MAX_TEXT_BYTES - 1)),
            None,
            Some("x".into()),
            None,
        )
        .unwrap();
        assert!(matches!(
            at_limit,
            (Some(CapturedClipboard::Rich { .. }), None, _)
        ));
        assert!(text_content(None, Some(vec![0; MAX_TEXT_BYTES + 1]), None, None).is_err());
        assert!(text_content(None, None, Some("x".repeat(MAX_TEXT_BYTES + 1)), None).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn clipboard_read_recovers_from_access_denied_and_missing_session() {
        use super::retry_clipboard_read;

        for codes in [[5, 1418], [1418, 5], [0, 5], [0, 1418]] {
            let mut calls = 0;
            let result = retry_clipboard_read(|| {
                let error = codes.get(calls).copied();
                calls += 1;
                match error {
                    Some(code) => Err(format!("Get files error, code = OSError({code})")),
                    None => Ok(7),
                }
            });
            assert_eq!(result, Ok(7));
            assert_eq!(calls, 3);
        }
    }

    #[cfg(windows)]
    #[test]
    fn clipboard_read_stops_on_nonretryable_errors_even_after_a_retry() {
        use super::retry_clipboard_read;

        for error in [
            "invalid file list",
            "OSError(50)",
            "OSError(14180)",
            "OSError(100)",
        ] {
            for retry_first in [false, true] {
                let mut calls = 0;
                let result: Result<(), &str> = retry_clipboard_read(|| {
                    calls += 1;
                    if retry_first && calls == 1 {
                        Err("Get files error, code = OSError(1418)")
                    } else {
                        Err(error)
                    }
                });
                assert_eq!(result, Err(error));
                assert_eq!(calls, if retry_first { 2 } else { 1 });
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn persistent_missing_session_returns_the_last_error_within_the_retry_budget() {
        use super::retry_clipboard_read;

        let mut calls = 0;
        let result: Result<(), String> = retry_clipboard_read(|| {
            calls += 1;
            Err(format!("attempt {calls}: OSError(1418)"))
        });
        assert!(calls > 1);
        assert_eq!(result, Err(format!("attempt {calls}: OSError(1418)")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn pasteboard_write_commit_gaps_are_retried() {
        use super::retry_clipboard_read;

        for error in [
            "NSPasteboard#pasteboardItems errored",
            "NSPasteboard#types errored",
            "No string found",
            "no data",
            "no files",
            "no image data",
        ] {
            let mut calls = 0;
            let result = retry_clipboard_read(|| {
                calls += 1;
                if calls == 1 { Err(error) } else { Ok(7) }
            });
            assert_eq!(result, Ok(7));
            assert_eq!(calls, 2);
        }
    }

    #[test]
    fn image_markup_preserves_pixels_without_displacing_document_text_or_rtf() {
        let html = Some("<html><body><img src='blob:image'></body></html>");
        assert!(prefer_image(html, None, None));
        assert!(!prefer_image(html, None, Some(" \n")));
        assert!(!prefer_image(html, None, Some("正文")));
        assert!(!prefer_image(html, Some(b"{\\rtf1 image}"), None));
        assert!(!prefer_image(Some("<p>正文<img src=x></p>"), None, None));
        assert!(!prefer_image(None, None, None));
    }
}

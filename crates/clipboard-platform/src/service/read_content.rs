use super::CapturedClipboard;
use crate::source_app;
use anyhow::Result;
use clipboard_core::NativeFormatCapture;
use clipboard_core::preferences::CaptureFormatPreference;
use clipboard_core::{MAX_FILE_PATHS, MAX_PATH_LIST_BYTES, MAX_TEXT_BYTES};
#[cfg(not(windows))]
use clipboard_core::{MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS};
#[cfg(not(target_os = "linux"))]
use clipboard_rs::ContentFormat;
#[cfg(target_os = "linux")]
use clipboard_rs::RustImageData;
#[cfg(not(windows))]
use clipboard_rs::common::RustImage;
use clipboard_rs::{Clipboard, ClipboardContext};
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
pub(super) fn read_content(
    clipboard: &ClipboardContext,
    allowed: &CaptureFormatPreference,
    #[cfg(target_os = "linux")] formats: Option<&[String]>,
) -> Result<(
    Option<CapturedClipboard>,
    Option<&'static str>,
    Option<String>,
)> {
    #[cfg(target_os = "linux")]
    let fetched_formats;
    #[cfg(target_os = "linux")]
    let linux_formats = match formats {
        Some(formats) => formats,
        None => {
            fetched_formats = super::read_formats::formats(clipboard)?;
            &fetched_formats
        }
    };
    #[cfg(target_os = "linux")]
    if allowed.allows_files()
        && let Some(paths) = super::file_list::read_files(clipboard, linux_formats, allowed)?
    {
        if paths.is_empty()
            || paths.len() > MAX_FILE_PATHS
            || paths.iter().map(String::len).sum::<usize>() > MAX_PATH_LIST_BYTES
        {
            anyhow::bail!("文件路径列表为空或超过限制，本次复制未保存");
        }
        return Ok((Some(CapturedClipboard::Files(paths)), None, None));
    }
    #[cfg(not(target_os = "linux"))]
    if allowed.allows_files() && clipboard.has(ContentFormat::Files) {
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
    #[cfg(target_os = "linux")]
    let html_capture = allowed
        .allows_html()
        .then(|| linux_html(clipboard, linux_formats, allowed))
        .flatten();
    #[cfg(not(target_os = "linux"))]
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
    let source_url = html_capture
        .as_ref()
        .and_then(|capture| capture.source_url.clone());
    let html = html_capture.map(|capture| capture.html);
    #[cfg(target_os = "linux")]
    let rtf = allowed
        .allows_rtf()
        .then(|| linux_rtf(clipboard, linux_formats, allowed))
        .flatten();
    #[cfg(not(target_os = "linux"))]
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
        .then(|| linux_text(clipboard, linux_formats, allowed))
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
    #[cfg(target_os = "linux")]
    let linux_images = if allowed.allows_image() {
        linux_image_formats(linux_formats, allowed)
    } else {
        Vec::new()
    };
    #[cfg(target_os = "linux")]
    if prefer_image(html.as_deref(), rtf.as_deref(), text.as_deref())
        && !linux_images.is_empty()
        && let Ok(image) = linux_read_image(clipboard, &linux_images)
    {
        return Ok((Some(image), None, source_url));
    }
    #[cfg(not(target_os = "linux"))]
    if allowed.allows_image()
        && prefer_image(html.as_deref(), rtf.as_deref(), text.as_deref())
        && clipboard.has(ContentFormat::Image)
        && let Ok(image) = read_image(clipboard)
    {
        return Ok((Some(image), None, source_url));
    }
    let mut warning = None;
    if html.is_some() || rtf.is_some() {
        let bytes = html.as_ref().map_or(0, String::len)
            + rtf.as_ref().map_or(0, Vec::len)
            + text.as_ref().map_or(0, String::len);
        if bytes <= MAX_TEXT_BYTES {
            return Ok((
                Some(CapturedClipboard::Rich { html, rtf, text }),
                None,
                source_url,
            ));
        }
        if text.is_none() {
            anyhow::bail!("富文本超过 1 MiB 且没有纯文本，未保存");
        }
        warning = Some("富文本超过 1 MiB，按纯文本保存");
    }
    if let Some(text) = text {
        if text.len() > MAX_TEXT_BYTES {
            anyhow::bail!("文本超过 1 MiB，未保存");
        }
        return Ok((Some(CapturedClipboard::Text(text)), warning, source_url));
    }
    #[cfg(target_os = "linux")]
    if !linux_images.is_empty() {
        return Ok((
            Some(linux_read_image(clipboard, &linux_images)?),
            None,
            source_url,
        ));
    }
    #[cfg(not(target_os = "linux"))]
    if allowed.allows_image() && clipboard.has(ContentFormat::Image) {
        match read_image(clipboard) {
            // 源应用广播了图片格式但数据读不到（微信 CF_DIBV5 延迟渲染/空句柄，
            // 重试后仍 OSError(0) 或不完整 PNG）：复制本身成功，静默跳过。
            Err(error) if is_missing_image_data(&error) => return Ok((None, None, source_url)),
            result => return Ok((Some(result?), None, source_url)),
        }
    }
    Ok((None, None, source_url))
}

#[cfg(windows)]
fn is_missing_image_data(error: &anyhow::Error) -> bool {
    super::read_image::is_missing_image_data(error)
}

#[cfg(all(not(windows), not(target_os = "linux")))]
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
fn encode_captured_image(image: clipboard_rs::RustImageData) -> Result<CapturedClipboard> {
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

#[cfg(target_os = "macos")]
fn read_image(clipboard: &ClipboardContext) -> Result<CapturedClipboard> {
    let image = retry_clipboard_read(|| clipboard.get_image())
        .map_err(|error| anyhow::anyhow!("读取剪贴板图片失败：{error}"))?;
    encode_captured_image(image)
}

#[cfg(target_os = "linux")]
fn linux_html(
    clipboard: &ClipboardContext,
    formats: &[String],
    allowed: &CaptureFormatPreference,
) -> Option<super::read_html::HtmlCapture> {
    let mut html_formats = formats
        .iter()
        .filter_map(|name| {
            let priority = match name.as_str() {
                "text/html" => 0,
                "text/html;charset=utf-8" => 1,
                "text/html;charset=UTF-8" => 2,
                other if CaptureFormatPreference::is_utf8_html(other) => 3,
                _ => return None,
            };
            Some((priority, name))
        })
        .collect::<Vec<_>>();
    html_formats.sort_unstable();
    for (_, format) in html_formats {
        if !allowed.includes(format)
            && !(CaptureFormatPreference::is_utf8_html(format)
                && (allowed.includes("text/html")
                    || allowed
                        .names
                        .iter()
                        .any(|name| CaptureFormatPreference::is_utf8_html(name))))
        {
            continue;
        }
        let Ok(bytes) = clipboard.get_buffer(format) else {
            continue;
        };
        let Ok(html) = String::from_utf8(bytes) else {
            continue;
        };
        if !html.is_empty() {
            return Some(super::read_html::HtmlCapture {
                html,
                source_url: None,
            });
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn linux_rtf(
    clipboard: &ClipboardContext,
    formats: &[String],
    allowed: &CaptureFormatPreference,
) -> Option<Vec<u8>> {
    for candidate in ["text/rtf", "application/rtf", "text/richtext"] {
        if !formats.iter().any(|name| name == candidate) || !allowed.includes(candidate) {
            continue;
        }
        if let Ok(bytes) = clipboard.get_buffer(candidate)
            && !bytes.is_empty()
        {
            return Some(bytes);
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn linux_image_formats<'a>(
    formats: &'a [String],
    allowed: &CaptureFormatPreference,
) -> Vec<&'a str> {
    ["image/png", "image/jpeg", "image/bmp"]
        .into_iter()
        .filter(|candidate| {
            allowed.includes(candidate) && formats.iter().any(|name| name == candidate)
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn linux_read_image(
    clipboard: &ClipboardContext,
    candidates: &[&str],
) -> Result<CapturedClipboard> {
    let mut last_error = None;
    for format in candidates {
        match clipboard
            .get_buffer(format)
            .map_err(|error| anyhow::anyhow!("读取剪贴板图片失败：{error}"))
            .and_then(|bytes| {
                RustImageData::from_bytes(&bytes)
                    .map_err(|error| anyhow::anyhow!("解析剪贴板图片失败：{error}"))
            })
            .and_then(encode_captured_image)
        {
            Ok(captured) => return Ok(captured),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| anyhow::anyhow!("读取剪贴板图片失败")))
}

#[cfg(target_os = "linux")]
fn linux_text(
    clipboard: &ClipboardContext,
    formats: &[String],
    allowed: &CaptureFormatPreference,
) -> Result<Option<String>> {
    // Wayland offers are unordered. Prefer canonical names and request the exact spelling.
    let mut text_formats = formats
        .iter()
        .filter_map(|name| {
            let priority = match name.as_str() {
                "UTF8_STRING" => 0,
                "text/plain;charset=utf-8" => 1,
                "text/plain;charset=UTF-8" => 2,
                "text/plain" => 4,
                "STRING" => 5,
                other if CaptureFormatPreference::is_utf8_plain_text(other) => 3,
                _ => return None,
            };
            Some((priority, name))
        })
        .collect::<Vec<_>>();
    text_formats.sort_unstable();
    for (_, format) in text_formats {
        if !allowed.includes(format)
            && !(CaptureFormatPreference::is_utf8_plain_text(format)
                && allowed
                    .names
                    .iter()
                    .any(|name| CaptureFormatPreference::is_utf8_plain_text(name)))
        {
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
        if !text.is_empty() {
            return Ok(Some(text));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::prefer_image;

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

use super::CapturedClipboard;
use super::read_content::{ClipboardSnapshot, RTF_FORMAT, read_content};
use super::read_html::{HTML_FORMAT, source_url_from_cf_html};
use crate::source_app;
use anyhow::Result;
use clipboard_core::preferences::CaptureFormatPreference;
use clipboard_core::{MAX_NATIVE_FORMAT_BYTES, MAX_NATIVE_FORMAT_TOTAL_BYTES, NativeFormatCapture};
use clipboard_rs::ClipboardContext;

/// 内部格式注册名黑名单：OLE 私有、Shell、浏览器内部与隐私标记格式。
/// 这些格式要么无法跨应用还原，要么会膨胀数据库，不参与保真采集。
const NATIVE_FORMAT_BLACKLIST: &[&str] = &[
    // 隐私标记（privacy.rs 已检查，绝不保存）。
    "CanIncludeInClipboardHistory",
    "ExcludeClipboardContentFromMonitorProcessing",
    "CanUploadToCloudClipboard",
    // OLE/COM 结构化存储私有格式。
    "Ole Private Data",
    "Object Descriptor",
    "ObjectLink",
    "OwnerLink",
    "Link Source",
    "Link Source Descriptor",
    "Embedded Object",
    "Embed Source",
    "Native",
    "Link",
    // Shell/文件拖放私有数据（CF_HDROP 已由 Files 主采集表示）。
    "Shell IDList Array",
    "FileDrop",
    "FileName",
    "FileNameW",
    "DropDescription",
    "DropHandlerClipboardFormat",
    "DragContext",
    "DragImageBits",
    "InShellDragLoop",
    "Shell Object Offsets",
    // Chromium/浏览器内部格式。
    "Chromium internal source URL",
    "Chromium Web Custom MIME Data Format",
    "Chromium data flavor web custom format",
    // Firefox 内部格式。
    "application/x-moz-nativeimage",
    "application/x-moz-file",
    "text/x-moz-url-priv",
    // Office 挥发格式（很大且仅在本机 Office 内有意义）。
    "Artful Glk Paste",
    "Microsoft Word 8.0 Document",
    "Microsoft Word Document",
];

/// 标准 CF_* 常量格式 ID：EnumClipboardFormats 对它们的 GetClipboardFormatName
/// 返回值不可靠，黑名单按 ID 匹配。CF_HDROP(15)/CF_DIB(8)/CF_DIBV5(17)/CF_BITMAP(2)
/// 已由主采集（文件/图片）表示；文本类 1/7/13 由 Text 表示；其余为元数据或设备格式。
const BLACKLISTED_STANDARD_IDS: &[u32] = &[
    1,  // CF_TEXT
    2,  // CF_BITMAP
    3,  // CF_METAFILEPICT
    7,  // CF_OEMTEXT
    8,  // CF_DIB
    9,  // CF_PALETTE
    13, // CF_UNICODETEXT
    14, // CF_ENHMETAFILE
    15, // CF_HDROP
    16, // CF_LOCALE
    17, // CF_DIBV5
];

fn format_name(format: u32) -> Option<String> {
    let mut buffer = [0u16; 256];
    // SAFETY: buffer 是有效的输出缓冲；格式必须已打开剪贴板后枚举。
    let length = unsafe {
        windows::Win32::System::DataExchange::GetClipboardFormatNameW(format, &mut buffer)
    };
    if length == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..length as usize]))
}

// A cut is an instruction for one Shell transfer, not a property of the saved files.
pub(super) fn is_drop_effect(name: &str) -> bool {
    name.eq_ignore_ascii_case("Preferred DropEffect")
}

fn is_private_name(name: &str) -> bool {
    matches!(
        name,
        "CanIncludeInClipboardHistory"
            | "ExcludeClipboardContentFromMonitorProcessing"
            | "CanUploadToCloudClipboard"
    )
}

fn is_blacklisted_name(name: &str) -> bool {
    NATIVE_FORMAT_BLACKLIST
        .iter()
        .any(|item| item.eq_ignore_ascii_case(name))
}

fn captured_format_name(format: u32) -> Option<String> {
    let standard = match format {
        1 => "CF_TEXT",
        2 => "CF_BITMAP",
        3 => "CF_METAFILEPICT",
        4 => "CF_SYLK",
        5 => "CF_DIF",
        6 => "CF_TIFF",
        7 => "CF_OEMTEXT",
        8 => "CF_DIB",
        9 => "CF_PALETTE",
        10 => "CF_PENDATA",
        11 => "CF_RIFF",
        12 => "CF_WAVE",
        13 => "CF_UNICODETEXT",
        14 => "CF_ENHMETAFILE",
        15 => "CF_HDROP",
        17 => "CF_DIBV5",
        0x0081 => "CF_DSPTEXT",
        0x0082 => "CF_DSPBITMAP",
        0x0083 => "CF_DSPMETAFILEPICT",
        0x008e => "CF_DSPENHMETAFILE",
        // Locale and owner-display are clipboard metadata, not content.
        16 | 0x0080 => return None,
        _ => {
            let name = format_name(format)?;
            return (!is_blacklisted_name(&name)).then_some(name);
        }
    };
    Some(standard.into())
}

fn captured_formats(_guard: &clipboard_win::Clipboard) -> Vec<String> {
    clipboard_win::EnumFormats::new()
        .filter_map(captured_format_name)
        .collect()
}

pub(super) fn read_clipboard(
    clipboard: &ClipboardContext,
    allowed: &CaptureFormatPreference,
) -> Result<ClipboardSnapshot> {
    if super::privacy::excludes_history(clipboard)? {
        return Ok(ClipboardSnapshot {
            content: None,
            source: None,
            warning: None,
            extra: Vec::new(),
            formats: Vec::new(),
        });
    }
    let mut source = source_app::clipboard_source();
    let (content, warning, cf_html) = read_content(clipboard, allowed)?;
    let mut extra = Vec::new();
    if let Some(data) = cf_html {
        if let Some(source) = source.as_mut()
            && let Some(url) = source_url_from_cf_html(&data)
        {
            source.detail = Some(url);
        }
        // 主列只保存文档，选区字节偏移和 SourceURL 只在原始信封中。
        if matches!(content, Some(CapturedClipboard::Rich { .. }))
            && data.len() <= MAX_NATIVE_FORMAT_BYTES
        {
            extra.push(NativeFormatCapture {
                name: HTML_FORMAT.into(),
                data,
            });
        }
    }
    let formats = content.as_ref().map_or_else(Vec::new, |primary| {
        read_extra_in_session(allowed, primary, &mut extra)
    });
    Ok(ClipboardSnapshot {
        content,
        source,
        warning,
        extra,
        formats,
    })
}

/// 额外格式枚举需要独立短会话；主读取（clipboard_rs）已关闭其会话，
/// 序列号稳定性由调用方的 read_stable_capture 保证。
fn read_extra_in_session(
    allowed: &CaptureFormatPreference,
    primary: &CapturedClipboard,
    captures: &mut Vec<NativeFormatCapture>,
) -> Vec<String> {
    let Ok(_guard) = clipboard_win::Clipboard::new_attempts(10) else {
        return Vec::new();
    };
    enum_formats_once(allowed, primary, captures)
}

// 只跳过主内容实际保存的表示。富文本附带的 PNG、图片附带的 HTML 仍是额外格式。
fn is_primary_format(primary: &CapturedClipboard, name: &str) -> bool {
    match primary {
        CapturedClipboard::Rich { html, rtf, .. } => {
            (html.is_some() && name.eq_ignore_ascii_case(HTML_FORMAT))
                || (rtf.is_some() && name.eq_ignore_ascii_case(RTF_FORMAT))
        }
        CapturedClipboard::Image { .. } => name.eq_ignore_ascii_case("PNG"),
        // 解析失败或超出正文上限的 HTML 不应从附加格式重新进入纯文本记录。
        CapturedClipboard::Text(_) => name.eq_ignore_ascii_case(HTML_FORMAT),
        CapturedClipboard::Files(_) => false,
    }
}

/// 单次枚举同时产出 captured_formats（显示名）与实际载荷，
/// 避免 EnumFormats + GetClipboardFormatNameW 各跑两遍。
fn enum_formats_once(
    allowed: &CaptureFormatPreference,
    primary: &CapturedClipboard,
    captures: &mut Vec<NativeFormatCapture>,
) -> Vec<String> {
    let mut formats = Vec::new();
    let mut total: usize = captures.iter().map(|item| item.data.len()).sum();
    for format in clipboard_win::EnumFormats::new() {
        if let Some(name) = captured_format_name(format)
            && allowed.includes(&name)
        {
            formats.push(name);
        }
        if BLACKLISTED_STANDARD_IDS.contains(&format) {
            continue;
        }
        let Some(name) = format_name(format) else {
            continue;
        };
        if !allowed.includes(&name)
            || is_private_name(&name)
            || (allowed.all && is_blacklisted_name(&name))
            || is_primary_format(primary, &name)
        {
            continue;
        }
        let mut data = Vec::new();
        if clipboard_win::raw::get_vec(format, &mut data).is_err() {
            continue;
        }
        if data.is_empty()
            || data.len() > MAX_NATIVE_FORMAT_BYTES
            || total + data.len() > MAX_NATIVE_FORMAT_TOTAL_BYTES
        {
            continue;
        }
        total += data.len();
        captures.push(NativeFormatCapture { name, data });
    }
    formats
}

/// 瞬时确认只重读主内容与实际格式名；额外载荷沿用原始快照。
/// 返回 (内容, 格式名, 内容是否不可判定)：图片等格式广播了但读不到时为 true，
/// 调用方此时不能凭空内容判定条目被取代。
pub(super) fn read_current_capture(
    clipboard: &ClipboardContext,
    allowed: &CaptureFormatPreference,
) -> Result<(Option<CapturedClipboard>, Vec<String>, bool)> {
    if super::privacy::excludes_history(clipboard)? {
        return Ok((None, Vec::new(), false));
    }
    let content = read_content(clipboard, allowed)?.0;
    let formats: Vec<String> = clipboard_win::Clipboard::new_attempts(10)
        .map(|guard| {
            captured_formats(&guard)
                .into_iter()
                .filter(|name| allowed.includes(name))
                .collect()
        })
        .unwrap_or_default();
    let undecidable = content.is_none()
        && allowed.allows_image()
        && formats
            .iter()
            .any(|name| matches!(name.as_str(), "CF_DIB" | "CF_DIBV5" | "CF_BITMAP" | "PNG"));
    Ok((content, formats, undecidable))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_captured_primary_payloads_are_excluded_from_extras() {
        let rich = CapturedClipboard::Rich {
            html: Some("<b>table</b>".into()),
            rtf: None,
            text: None,
        };
        assert!(is_primary_format(&rich, "html FORMAT"));
        assert!(!is_primary_format(&rich, RTF_FORMAT));
        assert!(!is_primary_format(&rich, "PNG"));
        assert!(!is_primary_format(&rich, "text/html"));
        let fallback = CapturedClipboard::Text("table".into());
        assert!(is_primary_format(&fallback, "HTML Format"));
    }
}

//! 仅由已切换到独立窗口站的主程序调用，不读取或写入交互桌面剪贴板。
use super::scenarios::{wait_copied, wait_for, wait_item, wait_snapshot_by_preview};
use anyhow::{Context, Result, anyhow};
use clipboard_core::{History, NativeFormatCapture};
use clipboard_platform::{Command, CopyMode, CopyPurpose, Event, Service};
use clipboard_rs::{Clipboard, ClipboardContent, ClipboardContext};
use std::path::Path;

pub(super) const NATIVE_FORMAT_NAME: &str = "ElegantClipboard Regression Native";

pub(super) fn run(
    service: &Service,
    events: &async_channel::Receiver<Event>,
    clipboard: &ClipboardContext,
    data_dir: &Path,
) -> Result<()> {
    // 无效字节偏移不应使 watcher 持锁 panic；同一次复制仍可保留其纯文本。
    let header = "Version:1.0\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\n";
    let start = header.len();
    let malformed = format!(
        "Version:1.0\r\nStartHTML:{start:010}\r\nEndHTML:{:010}\r\n中\0",
        start + 1
    );
    clipboard
        .set(vec![
            ClipboardContent::Text("offset boundary fallback".into()),
            ClipboardContent::Other("HTML Format".into(), malformed.into_bytes()),
        ])
        .map_err(|error| anyhow!("写入隔离 HTML 边界样本失败：{error}"))?;
    wait_snapshot_by_preview(events, "offset boundary fallback")?;
    clipboard
        .set_text("watcher survived invalid HTML".into())
        .map_err(|error| anyhow!("写入隔离监听存活样本失败：{error}"))?;
    wait_snapshot_by_preview(events, "watcher survived invalid HTML")?;
    println!("invalid HTML boundary and watcher recovery ok");

    let png = encoded_image(2, 2)?;
    // 同一图片附带两个名称不同、内容相同且超过内联上限的格式。
    let shared = vec![0x5a; 96 * 1024];
    let alias = super::scenarios::NATIVE_FORMAT_NAME;
    clipboard
        .set(vec![
            ClipboardContent::Html(
                "<html><body><img src='blob:isolated-regression'></body></html>".into(),
            ),
            // clipboard-rs 的 Image 写入会清空已设置的格式，直接写 PNG 保留同一批数据。
            ClipboardContent::Other("PNG".into(), png.clone()),
            ClipboardContent::Other(NATIVE_FORMAT_NAME.into(), shared.clone()),
            ClipboardContent::Other(alias.into(), shared.clone()),
        ])
        .map_err(|error| anyhow!("写入隔离单图 HTML 失败：{error}"))?;
    let item = wait_item(events, "单图 HTML", |item| {
        item.content_type == "image" && item.image_width == Some(2) && item.image_height == Some(2)
    })?;
    let raw = clipboard
        .get_buffer(alias)
        .map_err(|e| anyhow!("read input alias: {e}"))?;
    assert!(raw.starts_with(&shared));
    assert!(
        clipboard
            .get_buffer(NATIVE_FORMAT_NAME)
            .map_err(|e| anyhow!("read input native format: {e}"))?
            == raw
    );
    let path = item.image_path.as_deref().context("图片未保存为像素附件")?;
    let history = History::open(data_dir.join("clipboard.db"))?;
    let extras = history.native_formats_for_copy(item.id)?;
    assert!(
        !extras
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("PNG"))
    );
    for expected in [NATIVE_FORMAT_NAME, alias] {
        assert!(
            extras
                .iter()
                .any(|(name, data)| name == expected && *data == raw),
            "missing or mismatched {expected}"
        );
    }
    println!("duplicate large native image formats captured ok");
    // 旧版额外保存的 PNG 不能覆盖磁盘上的新图片，其他附加表示仍须保留。
    history.attach_native_formats(
        item.id,
        vec![
            NativeFormatCapture {
                name: "png".into(),
                data: png,
            },
            NativeFormatCapture {
                name: NATIVE_FORMAT_NAME.into(),
                data: b"image metadata".to_vec(),
            },
        ],
    )?;
    drop(history);
    // 外部编辑原附件后，写回必须使用解码后的实际尺寸而不是数据库旧尺寸。
    std::fs::write(path, encoded_image(1, 1)?)?;
    service.send(Command::Copy {
        id: item.id,
        mode: CopyMode::Original,
        purpose: CopyPurpose::Copy,
    })?;
    wait_copied(events, item.id, CopyPurpose::Copy)?;
    let dib: Vec<u8> = clipboard_win::get_clipboard(clipboard_win::formats::RawData(8))
        .map_err(|error| anyhow!("读回隔离 DIB 失败：{error}"))?;
    assert_eq!(i32::from_le_bytes(dib[4..8].try_into()?), 1);
    assert_eq!(i32::from_le_bytes(dib[8..12].try_into()?), 1);
    assert_eq!(
        clipboard.get_buffer("PNG").map_err(|e| anyhow!("{e}"))?,
        std::fs::read(path)?
    );
    assert_eq!(
        clipboard
            .get_buffer(NATIVE_FORMAT_NAME)
            .map_err(|e| anyhow!("{e}"))?,
        b"image metadata"
    );
    assert!(
        clipboard
            .get_buffer(alias)
            .map_err(|e| anyhow!("read restored alias: {e}"))?
            == raw
    );
    println!("image clipboard uses decoded dimensions ok");

    let text = "native payload original";
    let native = NATIVE_FORMAT_NAME;
    clipboard
        .set(vec![
            ClipboardContent::Text(text.into()),
            ClipboardContent::Other(native.into(), b"original structured payload".to_vec()),
        ])
        .map_err(|error| anyhow!("写入隔离原生格式失败：{error}"))?;
    let id = wait_snapshot_by_preview(events, text)?;
    assert!(
        History::open(data_dir.join("clipboard.db"))?
            .native_formats_for_copy(id)?
            .iter()
            .any(|(name, _)| name == native)
    );
    service.send(Command::Copy {
        id,
        mode: CopyMode::PlainText,
        purpose: CopyPurpose::Copy,
    })?;
    wait_copied(events, id, CopyPurpose::Copy)?;
    assert!(
        !clipboard
            .available_formats()
            .map_err(|error| anyhow!("{error}"))?
            .iter()
            .any(|name| name == native)
    );
    service.send(Command::Copy {
        id,
        mode: CopyMode::Transform(clipboard_core::TextTransform::Uppercase),
        purpose: CopyPurpose::Copy,
    })?;
    wait_copied(events, id, CopyPurpose::Copy)?;
    assert_eq!(
        clipboard.get_text().map_err(|error| anyhow!("{error}"))?,
        text.to_uppercase()
    );
    assert!(
        !clipboard
            .available_formats()
            .map_err(|error| anyhow!("{error}"))?
            .iter()
            .any(|name| name == native)
    );
    println!("plain and transformed copies exclude native payloads ok");

    // 失败请求的快照不能由后一次纯文本粘贴取走；外部新复制也不能被恢复覆盖。
    service.send(Command::SetRestoreClipboard(true))?;
    wait_for(events, "启用剪贴板恢复", |event| {
        matches!(event, Event::RestoreClipboardSaved(Ok(true))).then_some(())
    })?;
    clipboard
        .set_text("original stash".into())
        .map_err(|error| anyhow!("{error}"))?;
    service.send(Command::Copy {
        id,
        mode: CopyMode::Original,
        purpose: CopyPurpose::Paste { request_id: 8001 },
    })?;
    wait_copied(events, id, CopyPurpose::Paste { request_id: 8001 })?;
    service.send(Command::CancelPaste { request_id: 8001 })?;
    clipboard
        .set_text("new user copy".into())
        .map_err(|error| anyhow!("{error}"))?;
    service.send(Command::Copy {
        id,
        mode: CopyMode::PlainText,
        purpose: CopyPurpose::Paste { request_id: 8002 },
    })?;
    let sequence = wait_copied(events, id, CopyPurpose::Paste { request_id: 8002 })?;
    service.send(Command::RestoreStashedClipboard {
        request_id: 8002,
        clipboard_sequence: sequence,
    })?;
    wait_for(events, "跳过失效的剪贴板恢复", |event| {
        matches!(event, Event::ClipboardRestored(Ok(false))).then_some(())
    })?;
    assert_eq!(
        clipboard.get_text().map_err(|error| anyhow!("{error}"))?,
        text
    );
    println!("cancelled request cannot restore into a later paste ok");

    clipboard
        .set_text("matching request stash".into())
        .map_err(|error| anyhow!("{error}"))?;
    service.send(Command::Copy {
        id,
        mode: CopyMode::Original,
        purpose: CopyPurpose::Paste { request_id: 8003 },
    })?;
    let sequence = wait_copied(events, id, CopyPurpose::Paste { request_id: 8003 })?;
    service.send(Command::RestoreStashedClipboard {
        request_id: 8003,
        clipboard_sequence: sequence,
    })?;
    wait_for(events, "恢复剪贴板", |event| {
        matches!(event, Event::ClipboardRestored(Ok(true))).then_some(())
    })?;
    assert_eq!(
        clipboard.get_text().map_err(|error| anyhow!("{error}"))?,
        "matching request stash"
    );
    println!("matching clipboard restoration ok");

    let purpose = CopyPurpose::Paste { request_id: 8005 };
    service.send(Command::Copy {
        id,
        mode: CopyMode::PreferPlainText,
        purpose,
    })?;
    let sequence = wait_copied(events, id, purpose)?;
    assert_eq!(
        clipboard.get_text().map_err(|error| anyhow!("{error}"))?,
        text
    );
    assert!(
        !clipboard
            .available_formats()
            .map_err(|error| anyhow!("{error}"))?
            .iter()
            .any(|name| name == native)
    );
    service.send(Command::RestoreStashedClipboard {
        request_id: 8005,
        clipboard_sequence: sequence,
    })?;
    wait_for(events, "默认纯文本粘贴后恢复剪贴板", |event| {
        matches!(event, Event::ClipboardRestored(Ok(true))).then_some(())
    })?;
    assert_eq!(
        clipboard.get_text().map_err(|error| anyhow!("{error}"))?,
        "matching request stash"
    );
    println!("preferred plain-text paste excludes native formats and restores clipboard ok");

    service.send(Command::Copy {
        id,
        mode: CopyMode::Original,
        purpose: CopyPurpose::Paste { request_id: 8004 },
    })?;
    let sequence = wait_copied(events, id, CopyPurpose::Paste { request_id: 8004 })?;
    clipboard
        .set_text("external content stays".into())
        .map_err(|error| anyhow!("{error}"))?;
    service.send(Command::RestoreStashedClipboard {
        request_id: 8004,
        clipboard_sequence: sequence,
    })?;
    wait_for(events, "跳过失效的剪贴板恢复", |event| {
        matches!(event, Event::ClipboardRestored(Ok(false))).then_some(())
    })?;
    assert_eq!(
        clipboard.get_text().map_err(|error| anyhow!("{error}"))?,
        "external content stays"
    );
    println!("external clipboard content survives restoration request ok");
    html_selection_roundtrip(service, events, clipboard)?;
    service.send(Command::SetRestoreClipboard(false))?;
    wait_for(events, "停用剪贴板恢复", |event| {
        matches!(event, Event::RestoreClipboardSaved(Ok(false))).then_some(())
    })?;
    Ok(())
}

fn html_selection_roundtrip(
    service: &Service,
    events: &async_channel::Receiver<Event>,
    clipboard: &ClipboardContext,
) -> Result<()> {
    let before = "<html><body>不要复制<!--StartFragment-->";
    let selection = "<strong>选区 Ω</strong>";
    let after = "<!--EndFragment-->上下文</body></html>";
    let header = |a: usize, b: usize, c: usize, d: usize| {
        format!(
            "Version:1.0\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\nSourceURL:https://example.org/selection\r\n"
        )
    };
    let start = header(0, 0, 0, 0).len();
    let from = start + before.len();
    let to = from + selection.len();
    let head = header(start, to + after.len(), from, to);
    let bytes = format!("{head}{before}{selection}{after}\0").into_bytes();
    clipboard
        .set(vec![
            ClipboardContent::Text("选区 Ω".into()),
            ClipboardContent::Other("HTML Format".into(), bytes),
        ])
        .map_err(|e| anyhow!("{e}"))?;
    let id = wait_snapshot_by_preview(events, "选区 Ω")?;
    let html = || {
        clipboard
            .get_buffer("HTML Format")
            .map_err(|e| anyhow!("{e}"))
    };
    let original = html()?;
    for mode in [CopyMode::Html, CopyMode::Original] {
        service.send(Command::Copy {
            id,
            mode,
            purpose: CopyPurpose::Copy,
        })?;
        wait_copied(events, id, CopyPurpose::Copy)?;
        assert_eq!(html()?, original);
        assert_eq!(
            clipboard.has(clipboard_rs::ContentFormat::Text),
            mode == CopyMode::Original
        );
    }
    let purpose = CopyPurpose::Paste { request_id: 8006 };
    service.send(Command::Copy {
        id,
        mode: CopyMode::PreferPlainText,
        purpose,
    })?;
    let clipboard_sequence = wait_copied(events, id, purpose)?;
    assert!(!clipboard.has(clipboard_rs::ContentFormat::Html));
    assert_eq!(clipboard.get_text().map_err(|e| anyhow!("{e}"))?, "选区 Ω");
    service.send(Command::RestoreStashedClipboard {
        request_id: 8006,
        clipboard_sequence,
    })?;
    wait_for(events, "恢复 HTML 选区", |event| {
        matches!(event, Event::ClipboardRestored(Ok(true))).then_some(())
    })?;
    assert_eq!(html()?, original);
    println!("HTML selection offsets and SourceURL survive history and restoration");
    Ok(())
}

fn encoded_image(width: u32, height: u32) -> Result<Vec<u8>> {
    let image = image::RgbaImage::from_pixel(width, height, image::Rgba([17, 67, 131, 255]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

//! 隔离窗口站内的采集、复制和去重验证。

use anyhow::{Result, anyhow, bail};
use async_channel::{Receiver, TryRecvError};
use clipboard_core::{
    ContentCategory, TextTransform, database::ClipboardItem, preferences::DedupStrategy,
};
use clipboard_platform::{Command, CopyMode, CopyPurpose, Event, Service};
use clipboard_rs::{Clipboard, ClipboardContent, ClipboardContext};
use std::{
    thread,
    time::{Duration, Instant},
};

pub(super) const NATIVE_FORMAT_NAME: &str = "ElegantClipboard QA Native Format";

pub(super) fn wait_for<T>(
    events: &Receiver<Event>,
    operation: &str,
    mut select: impl FnMut(Event) -> Option<T>,
) -> Result<T> {
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        match events.try_recv() {
            Ok(
                Event::CommandFailed { message, .. }
                | Event::BackgroundError(message)
                | Event::Error(message)
                | Event::NoteSaved(Err(message))
                | Event::DedupStrategySaved(Err(message))
                | Event::RestoreClipboardSaved(Err(message))
                | Event::ClipboardRestored(Err(message)),
            ) => bail!("{operation}：{message}"),
            Ok(event) => {
                if let Some(value) = select(event) {
                    return Ok(value);
                }
            }
            Err(TryRecvError::Closed) => bail!("{operation}：事件通道已关闭"),
            Err(TryRecvError::Empty) => thread::sleep(Duration::from_millis(10)),
        }
    }
    bail!("等待{operation}超时")
}

// 记录插入后还要写来源与原生格式，只有工作线程发出快照后才能检查附件。
pub(super) fn wait_item(
    events: &Receiver<Event>,
    sample: &str,
    predicate: impl Fn(&ClipboardItem) -> bool,
) -> Result<ClipboardItem> {
    wait_for(events, sample, |event| match event {
        Event::Snapshot { items, .. } => items.into_iter().find(&predicate),
        _ => None,
    })
}

pub(super) fn wait_snapshot_by_preview(events: &Receiver<Event>, preview: &str) -> Result<i64> {
    Ok(wait_item(events, preview, |item| {
        item.preview.as_deref() == Some(preview)
    })?
    .id)
}

pub(super) fn wait_copied(events: &Receiver<Event>, id: i64, purpose: CopyPurpose) -> Result<u32> {
    wait_for(events, "复制回执", |event| {
        let Event::Copied {
            id: actual,
            purpose: received,
            clipboard_sequence,
            warning,
        } = event
        else {
            return None;
        };
        assert_eq!((actual, received), (id, purpose));
        assert_eq!(warning, None);
        Some(clipboard_sequence)
    })
}

pub(super) fn query(
    service: &Service,
    events: &Receiver<Event>,
    search: &str,
    generation: u64,
) -> Result<Vec<ClipboardItem>> {
    service.send(Command::Query {
        search: search.into(),
        favorite_only: false,
        category: ContentCategory::All,
        group_id: None,
        source_app: None,
        limit: clipboard_core::PAGE_SIZE,
        offset: 0,
        generation,
    })?;
    wait_for(events, "查询结果", |event| match event {
        Event::Snapshot {
            items,
            generation: reply,
            structural: false,
            ..
        } if generation == reply => Some(items),
        _ => None,
    })
}

/// 原生格式保真往返：带自定义注册格式的采集 → Copy 写回 → 枚举可见且字节一致。
pub(super) fn native_format_roundtrip(
    service: &Service,
    events: &Receiver<Event>,
    clipboard: &ClipboardContext,
    directory: &std::path::Path,
) -> Result<()> {
    let native_payload: Vec<u8> = (0..512u32).map(|value| (value % 251) as u8).collect();
    let native_name = NATIVE_FORMAT_NAME;
    let native_text = format!("native-fidelity-{}", std::process::id());
    clipboard
        .set(vec![
            ClipboardContent::Text(native_text.clone()),
            ClipboardContent::Other(native_name.into(), native_payload.clone()),
        ])
        .map_err(|error| anyhow!("写入原生格式样本失败：{error}"))?;
    let native_id = wait_snapshot_by_preview(events, &native_text)?;
    {
        let history = clipboard_core::History::open(directory.join("clipboard.db"))?;
        let stored = history.native_formats_for_copy(native_id)?;
        assert!(
            stored
                .iter()
                .any(|(name, data)| name == native_name && data == &native_payload),
            "额外原生格式应随条目入库"
        );
    }
    service.send(Command::Copy {
        id: native_id,
        mode: CopyMode::Original,
        purpose: CopyPurpose::Copy,
    })?;
    wait_copied(events, native_id, CopyPurpose::Copy)?;
    assert_eq!(
        clipboard
            .get_text()
            .map_err(|error| anyhow!("读回原生样本文本失败：{error}"))?,
        native_text
    );
    let roundtripped = clipboard_format_list()
        .filter(|formats| formats.iter().any(|name| name == native_name))
        .and_then(|_| clipboard.get_buffer(native_name).ok());
    assert_eq!(
        roundtripped.as_deref(),
        Some(native_payload.as_slice()),
        "自定义格式写回后应可按名称读回"
    );
    Ok(())
}

/// 瞬时内容：150ms 内覆盖写 → 仅最终内容入库。
pub(super) fn transient_filtering(
    events: &Receiver<Event>,
    clipboard: &ClipboardContext,
    directory: &std::path::Path,
) -> Result<()> {
    let prefix = format!("transient-{}-", std::process::id());
    clipboard
        .set_text(format!("{prefix}first"))
        .map_err(|error| anyhow!("写入瞬时首个样本失败：{error}"))?;
    thread::sleep(Duration::from_millis(150));
    let final_text = format!("{prefix}final");
    clipboard
        .set_text(final_text.clone())
        .map_err(|error| anyhow!("写入瞬时最终样本失败：{error}"))?;
    wait_snapshot_by_preview(events, &final_text)?;
    // 给被丢弃条目的确认窗口留出时间，再核对历史。
    thread::sleep(Duration::from_millis(600));
    let history = clipboard_core::History::open(directory.join("clipboard.db"))?;
    assert!(
        history
            .list(&format!("{prefix}first"), 100, false)?
            .is_empty(),
        "被覆盖的瞬时内容不应入库"
    );
    assert_eq!(
        history.list(&final_text, 100, false)?.len(),
        1,
        "最终内容应入库"
    );
    Ok(())
}

/// 用 EnumClipboardFormats 列出当前剪贴板全部格式名（独立短会话）。
fn clipboard_format_list() -> Option<Vec<String>> {
    let clipboard = clipboard_win::Clipboard::new_attempts(10).ok()?;
    let mut names = Vec::new();
    for format in clipboard_win::EnumFormats::new() {
        let mut buffer = [0u16; 256];
        // SAFETY: buffer 是有效的输出缓冲；剪贴板已打开。
        let length = unsafe {
            windows::Win32::System::DataExchange::GetClipboardFormatNameW(format, &mut buffer)
        };
        if length > 0 {
            names.push(String::from_utf16_lossy(&buffer[..length as usize]));
        }
    }
    drop(clipboard);
    Some(names)
}

/// 决策 0003 的四个变体：去重策略切换、文本转换复制、按格式复制、条目备注。
pub(super) fn core_paste_variants(
    service: &Service,
    events: &Receiver<Event>,
    clipboard: &ClipboardContext,
) -> Result<()> {
    // 备注持久化并参与搜索。
    service.send(Command::Capture("Note smoke".into()))?;
    let note_id = wait_snapshot_by_preview(events, "Note smoke")?;
    service.send(Command::SetNote {
        id: note_id,
        note: "smoke 备注".into(),
    })?;
    let saved = wait_for(events, "保存备注", |event| match event {
        Event::NoteSaved(Ok(id)) => Some(id),
        _ => None,
    })?;
    assert_eq!(saved, note_id);
    let matches = query(service, events, "smoke 备注", 92)?;
    assert_eq!(matches.len(), 1, "备注搜索应只返回目标记录");
    assert_eq!(matches[0].id, note_id);
    assert_eq!(matches[0].note.as_deref(), Some("smoke 备注"));
    query(service, events, "", 93)?;

    // 每次转换都从历史原文开始，不使用上一次写回的文本。
    for (transform, expected) in [
        (TextTransform::Uppercase, "NOTE SMOKE"),
        (TextTransform::InvertCase, "nOTE SMOKE"),
        (TextTransform::CapitalizeWords, "Note Smoke"),
        (TextTransform::CamelCase, "noteSmoke"),
        (TextTransform::Slugify, "note-smoke"),
    ] {
        service.send(Command::Copy {
            id: note_id,
            mode: CopyMode::Transform(transform),
            purpose: CopyPurpose::Copy,
        })?;
        wait_copied(events, note_id, CopyPurpose::Copy)?;
        assert_eq!(
            clipboard
                .get_text()
                .map_err(|error| anyhow!("读回转换文本失败：{error}"))?,
            expected
        );
    }

    // 按格式复制：先捕一条富文本，再分别取 HTML 与 RTF。
    service.send(Command::CaptureRich {
        html: Some("<b>format smoke</b>".into()),
        rtf: Some(b"{\\rtf1 format smoke}".as_slice().to_vec()),
        text: Some("format smoke".into()),
    })?;
    let rich_id = wait_snapshot_by_preview(events, "format smoke")?;
    service.send(Command::Copy {
        id: rich_id,
        mode: CopyMode::Html,
        purpose: CopyPurpose::Copy,
    })?;
    wait_copied(events, rich_id, CopyPurpose::Copy)?;
    assert!(
        clipboard
            .get_html()
            .map_err(|error| anyhow!("读回 HTML 失败：{error}"))?
            .contains("format smoke")
    );
    service.send(Command::Copy {
        id: rich_id,
        mode: CopyMode::Rtf,
        purpose: CopyPurpose::Copy,
    })?;
    wait_copied(events, rich_id, CopyPurpose::Copy)?;
    let rtf_actual = clipboard
        .get_buffer("Rich Text Format")
        .map_err(|error| anyhow!("读回 RTF 失败：{error}"))?;
    // 写回的 RTF 带系统惯例的 NUL 终止符。
    assert_eq!(
        rtf_actual
            .strip_suffix([0u8].as_slice())
            .unwrap_or(&rtf_actual),
        b"{\\rtf1 format smoke}".as_slice()
    );

    // 去重策略：always_new 下同文本产生新条目；切回后合并。
    let set_strategy = |strategy| -> Result<()> {
        service.send(Command::SetDedupStrategy(strategy))?;
        let saved = wait_for(events, "保存去重策略", |event| match event {
            Event::DedupStrategySaved(Ok(value)) => Some(value),
            _ => None,
        })?;
        assert_eq!(saved, strategy);
        Ok(())
    };
    set_strategy(DedupStrategy::AlwaysNew)?;
    service.send(Command::Capture("dedup smoke".into()))?;
    service.send(Command::Capture("dedup smoke".into()))?;
    let before = query(service, events, "dedup smoke", 94)?;
    assert_eq!(before.len(), 2, "always_new 应各存一条");
    set_strategy(DedupStrategy::MoveToTop)?;
    service.send(Command::Capture("dedup smoke".into()))?;
    let after = query(service, events, "dedup smoke", 95)?;
    assert_eq!(after.len(), 2, "move_to_top 不应新增第三条");
    assert_eq!(after[0].id, before[0].id);
    assert_eq!(after[0].access_count, before[0].access_count + 1);
    query(service, events, "", 96)?;
    Ok(())
}

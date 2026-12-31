#[cfg(not(windows))]
fn main() {
    eprintln!("此测试仅支持 Windows");
}

#[cfg(windows)]
mod station_guard;

#[cfg(windows)]
fn assert_rtf_payload(actual: &[u8], expected: &[u8]) {
    let end = expected.iter().rposition(|&byte| byte != 0).unwrap() + 1;
    let padding = actual
        .strip_prefix(&expected[..end])
        .expect("RTF 正文不一致");
    assert!(
        padding.iter().all(|&byte| byte == 0),
        "RTF 尾部存在非零数据"
    );
}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use anyhow::{Context, anyhow, bail};
    use clipboard_core::{NativeFormatCapture, PreviewContent};
    use clipboard_platform::{Command, CopyMode, CopyPurpose, Event, Service};
    use clipboard_rs::{
        Clipboard, ClipboardContent, ClipboardContext, ContentFormat, RustImageData,
        common::RustImage,
    };
    use std::{
        thread,
        time::{Duration, Instant},
    };
    use windows::{
        Win32::Foundation::HANDLE,
        Win32::System::DataExchange::GetClipboardSequenceNumber,
        Win32::System::StationsAndDesktops::{
            CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS, GetUserObjectInformationW,
            SetProcessWindowStation, SetThreadDesktop, UOI_NAME,
        },
        core::{PCWSTR, w},
    };

    // NULL creates or reopens the logon-session station; it is not a private
    // clipboard namespace. The mutex rejects overlapping runs of this example.
    let _station_guard = station_guard::StationGuard::acquire()?;
    let station = unsafe { CreateWindowStationW(PCWSTR::null(), 0, 0x37f, None) }?;
    let mut station_name = [0u16; 256];
    unsafe {
        GetUserObjectInformationW(
            HANDLE(station.0),
            UOI_NAME,
            Some(station_name.as_mut_ptr().cast()),
            std::mem::size_of_val(&station_name) as u32,
            None,
        )
    }?;
    let name_end = station_name
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(station_name.len());
    let station_name = String::from_utf16(&station_name[..name_end])?;
    if station_name.eq_ignore_ascii_case("WinSta0") {
        bail!("当前窗口站是交互窗口站，拒绝测试");
    }
    unsafe { SetProcessWindowStation(station) }?;
    let desktop = unsafe {
        CreateDesktopW(
            w!("ClipboardQA"),
            PCWSTR::null(),
            None,
            DESKTOP_CONTROL_FLAGS(0),
            0x1ff,
            None,
        )
    }?;
    unsafe { SetThreadDesktop(desktop) }?;

    let clipboard =
        ClipboardContext::new().map_err(|error| anyhow!("初始化隔离剪贴板失败：{error}"))?;
    clipboard
        .clear()
        .map_err(|error| anyhow!("重置隔离剪贴板失败：{error}"))?;
    println!("window station: {station_name}");
    let directory = tempfile::tempdir()?;
    {
        // 自定义样本格式必须显式加入名单，仍使用名单模式覆盖实际采集路径。
        let database =
            clipboard_core::database::Database::new(directory.path().join("clipboard.db"))?;
        let preferences = clipboard_core::preferences::Preferences::new(&database);
        let mut formats = preferences.capture_formats()?;
        for name in [
            scenarios::NATIVE_FORMAT_NAME,
            regressions::NATIVE_FORMAT_NAME,
            "Preferred DropEffect",
        ] {
            formats = formats.with_name(name).context("冒烟原生格式名无效")?;
        }
        preferences.set_capture_formats(formats)?;
    }
    let (service, events) = Service::start(Some(directory.path().to_owned()), true)?;
    thread::sleep(Duration::from_millis(500));

    let snapshot =
        |kind: &str| wait_item(&events, kind, |item| item.content_type == kind).map(|item| item.id);

    // Privacy probes write only to the private window station created above.
    let private_text = format!("private-history-{}", std::process::id());
    for (format, payload) in [
        ("ExcludeClipboardContentFromMonitorProcessing", vec![1]),
        ("CanIncludeInClipboardHistory", 0u32.to_le_bytes().to_vec()),
    ] {
        clipboard
            .set(vec![
                ClipboardContent::Text(private_text.clone()),
                ClipboardContent::Other(format.into(), payload),
            ])
            .map_err(|error| anyhow!("写入隔离隐私样本失败：{error}"))?;
        // Keep the marker in place beyond the 300 ms transient filter, so
        // the next sample cannot mask a missing privacy check.
        thread::sleep(Duration::from_millis(500));
        assert!(
            query(&service, &events, &private_text, 90)?.is_empty(),
            "private clipboard content entered history"
        );
    }
    query(&service, &events, "", 91)?;
    println!("clipboard privacy exclusions ok");

    let text = format!("isolated-text-{}", std::process::id());
    clipboard
        .set_text(text.clone())
        .map_err(|error| anyhow!("写入测试文本失败：{error}"))?;
    let mut notices = 0;
    let text_id = wait_for(&events, "外部文本采集", |event| match event {
        Event::ClipboardCaptured => {
            notices += 1;
            None
        }
        Event::Snapshot { items, .. } => items
            .iter()
            .find(|item| {
                item.content_type == "text" && item.preview.as_deref() == Some(text.as_str())
            })
            .map(|item| item.id),
        _ => None,
    })?;
    assert_eq!(notices, 1, "expected a monitored copy notification");
    service.send(Command::Copy {
        id: text_id,
        mode: CopyMode::Original,
        purpose: CopyPurpose::Paste { request_id: 1 },
    })?;
    let copied_sequence = wait_copied(&events, text_id, CopyPurpose::Paste { request_id: 1 })?;
    assert_ne!(copied_sequence, 0);
    assert_eq!(unsafe { GetClipboardSequenceNumber() }, copied_sequence);
    assert_eq!(
        clipboard
            .get_text()
            .map_err(|error| anyhow!("读回文本失败：{error}"))?,
        text
    );
    clipboard
        .set_text("clipboard changed before paste".into())
        .map_err(|error| anyhow!("模拟外部改写剪贴板失败：{error}"))?;
    assert_ne!(unsafe { GetClipboardSequenceNumber() }, copied_sequence);
    println!("text capture/copy ok");

    let html = "<b>rich smoke</b>";
    let rtf = b"{\\rtf1\\bin2 \x00\xff rich smoke}\0";
    service.send(Command::CaptureRich {
        html: Some(html.into()),
        rtf: Some(rtf.to_vec()),
        text: Some("rich smoke".into()),
    })?;
    let rich_id = snapshot("html")?;
    service.send(Command::Preview {
        id: rich_id,
        generation: 1,
    })?;
    let preview = wait_for(&events, "富文本预览", |event| match event {
        Event::Preview {
            id,
            generation: 1,
            result,
        } if id == rich_id => Some(result),
        _ => None,
    })?;
    assert_eq!(
        preview.map_err(anyhow::Error::msg)?,
        PreviewContent::Html(html.into())
    );
    service.send(Command::Copy {
        id: rich_id,
        mode: CopyMode::Original,
        purpose: CopyPurpose::Copy,
    })?;
    wait_copied(&events, rich_id, CopyPurpose::Copy)?;
    assert_eq!(
        clipboard
            .get_text()
            .map_err(|error| anyhow!("读回富文本纯文本失败：{error}"))?,
        "rich smoke"
    );
    assert!(
        clipboard
            .get_html()
            .map_err(|error| anyhow!("读回 HTML 失败：{error}"))?
            .contains(html)
    );
    println!(
        "rich formats: {:?}",
        clipboard
            .available_formats()
            .map_err(|error| anyhow!("列出富文本格式失败：{error}"))?
    );
    assert_rtf_payload(
        &clipboard
            .get_buffer("Rich Text Format")
            .map_err(|error| anyhow!("读回 RTF 失败：{error}"))?,
        rtf,
    );
    println!("rich capture/copy ok");

    service.send(Command::Copy {
        id: rich_id,
        mode: CopyMode::PlainText,
        purpose: CopyPurpose::Copy,
    })?;
    wait_copied(&events, rich_id, CopyPurpose::Copy)?;
    assert_eq!(
        clipboard
            .get_text()
            .map_err(|error| anyhow!("读回纯文本失败：{error}"))?,
        "rich smoke"
    );
    assert!(!clipboard.has(ContentFormat::Html));
    assert!(!clipboard.has(ContentFormat::Rtf));
    println!("rich plain-text copy ok");

    // 目标偏好只改变本次写入；同一记录随后仍能按原格式粘贴。
    for (request_id, mode) in [(901, CopyMode::PreferPlainText), (902, CopyMode::Original)] {
        let purpose = CopyPurpose::Paste { request_id };
        service.send(Command::Copy {
            id: rich_id,
            mode,
            purpose,
        })?;
        wait_copied(&events, rich_id, purpose)?;
        assert_eq!(
            clipboard.get_text().map_err(|error| anyhow!("{error}"))?,
            "rich smoke"
        );
        assert_eq!(
            clipboard.has(ContentFormat::Html),
            mode == CopyMode::Original
        );
        assert_eq!(
            clipboard.has(ContentFormat::Rtf),
            mode == CopyMode::Original
        );
    }
    println!("preferred plain-text paste keeps rich history intact");

    let observed_html = "<b>observed rich snapshot</b>";
    let observed_rtf = b"{\\rtf1 observed rich snapshot}\0\0\0";
    let observed_png = include_bytes!("../../tests/fixtures/test.png").as_slice();
    clipboard
        .set(vec![
            ClipboardContent::Html(observed_html.into()),
            ClipboardContent::Other("Rich Text Format".into(), observed_rtf.to_vec()),
            ClipboardContent::Other("PNG".into(), observed_png.to_vec()),
            ClipboardContent::Text("observed rich snapshot".into()),
        ])
        .map_err(|error| anyhow!("写入监听富文本样本失败：{error}"))?;
    wait_item(&events, "多格式监听采集", |item| {
        item.content_type == "html" && item.preview.as_deref() == Some("observed rich snapshot")
    })?;
    let history = clipboard_core::History::open(directory.path().join("clipboard.db"))?;
    let rows = history.list("observed rich snapshot", 100, false)?;
    let observed = history.item(rows.first().context("缺少监听富文本记录")?.id)?;
    let clipboard_html = clipboard.get_html().map_err(|error| anyhow!("{error}"))?;
    assert!(clipboard_html.contains(observed_html));
    assert_eq!(
        observed.html_content.as_deref(),
        Some(clipboard_html.as_str())
    );
    assert_eq!(
        observed.text_content.as_deref(),
        Some("observed rich snapshot")
    );
    assert_rtf_payload(
        &clipboard_core::rich::decode_rtf_for_clipboard(observed.rtf_content.as_deref().unwrap())
            .context("缺少监听 RTF")?,
        observed_rtf,
    );
    let extras = history.native_formats_for_copy(observed.id)?;
    for primary in ["HTML Format", "Rich Text Format"] {
        assert!(
            observed
                .formats
                .iter()
                .any(|n| n.eq_ignore_ascii_case(primary))
        );
    }
    assert!(
        !extras
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case("Rich Text Format"))
    );
    let original_html = clipboard
        .get_buffer("HTML Format")
        .map_err(|e| anyhow!("{e}"))?;
    assert!(
        extras
            .iter()
            .any(|(n, bytes)| n.eq_ignore_ascii_case("HTML Format") && *bytes == original_html)
    );
    assert!(
        extras
            .iter()
            .any(|(n, data)| { n.eq_ignore_ascii_case("PNG") && data.as_slice() == observed_png })
    );

    // 模拟旧记录：同名原始载荷已与主内容不一致，不能覆盖主内容或参与附加校验。
    history.attach_native_formats(
        observed.id,
        ["HTML Format", "rich text format"]
            .into_iter()
            .map(|name| NativeFormatCapture {
                name: name.into(),
                data: b"obsolete".to_vec(),
            })
            .collect(),
    )?;
    let purpose = CopyPurpose::Paste { request_id: 220 };
    service.send(Command::Copy {
        id: observed.id,
        mode: CopyMode::Original,
        purpose,
    })?;
    wait_copied(&events, observed.id, purpose)?;
    assert!(
        clipboard
            .get_html()
            .map_err(|e| anyhow!("{e}"))?
            .contains(observed_html)
    );
    assert_rtf_payload(
        &clipboard
            .get_buffer("Rich Text Format")
            .map_err(|e| anyhow!("{e}"))?,
        observed_rtf,
    );
    assert_eq!(
        clipboard.get_buffer("PNG").map_err(|e| anyhow!("{e}"))?,
        observed_png
    );

    // 附加 RTF 只有填充字节，校验失败要有警告，但不能阻止已校验的纯文本粘贴。
    history.attach_native_formats(
        text_id,
        vec![NativeFormatCapture {
            name: "Rich Text Format".into(),
            data: vec![0; 8],
        }],
    )?;
    let purpose = CopyPurpose::Paste { request_id: 221 };
    service.send(Command::Copy {
        id: text_id,
        mode: CopyMode::Original,
        purpose,
    })?;
    wait_for(&events, "附加格式校验警告", |event| {
        let Event::Copied {
            id,
            purpose: actual,
            clipboard_sequence,
            warning,
        } = event
        else {
            return None;
        };
        assert_eq!((id, actual), (text_id, purpose));
        assert!(warning.is_some_and(|message| message.contains("Rich Text Format")));
        assert_ne!(clipboard_sequence, 0);
        assert_eq!(clipboard_sequence, unsafe { GetClipboardSequenceNumber() });
        Some(())
    })?;
    assert_eq!(clipboard.get_text().map_err(|e| anyhow!("{e}"))?, text);
    drop(history);
    clipboard
        .set(vec![ClipboardContent::Other(
            "Rich Text Format".into(),
            b"\\*\\datastore\0".to_vec(),
        )])
        .map_err(|error| anyhow!("写入异常 RTF 样本失败：{error}"))?;
    let malformed_id = snapshot("rtf")?;
    service.send(Command::Copy {
        id: malformed_id,
        mode: CopyMode::Original,
        purpose: CopyPurpose::Copy,
    })?;
    wait_copied(&events, malformed_id, CopyPurpose::Copy)?;
    assert_rtf_payload(
        &clipboard
            .get_buffer("Rich Text Format")
            .map_err(|error| anyhow!("{error}"))?,
        b"\\*\\datastore\0",
    );
    println!("observed rich snapshot and malformed RTF roundtrip ok");

    let image_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/test.png");
    let image = RustImageData::from_path(image_path.to_str().context("测试图片路径不是 UTF-8")?)
        .map_err(|error| anyhow!("读取测试图片失败：{error}"))?;
    clipboard
        .set_image(image)
        .map_err(|error| anyhow!("写入测试图片失败：{error}"))?;
    let image_id = snapshot("image")?;
    let purpose = CopyPurpose::Paste { request_id: 222 };
    service.send(Command::Copy {
        id: image_id,
        mode: CopyMode::Original,
        purpose,
    })?;
    let sequence = wait_copied(&events, image_id, purpose)?;
    assert_ne!(sequence, 0);
    assert_eq!(sequence, unsafe { GetClipboardSequenceNumber() });
    let files = clipboard.get_files().map_err(|e| anyhow!("{e}"))?;
    let [path] = files.as_slice() else {
        bail!("图片粘贴应同时提供一个 PNG 文件");
    };
    let png = std::fs::read(path)?;
    let actual = clipboard.get_buffer("PNG").map_err(|e| anyhow!("{e}"))?;
    assert!(
        actual
            .strip_prefix(png.as_slice())
            .is_some_and(|padding| padding.iter().all(|&byte| byte == 0))
    );
    let image = clipboard
        .get_image()
        .map_err(|error| anyhow!("读回图片失败：{error}"))?;
    assert_eq!(image.get_size(), (128, 128));
    println!("image capture/paste sequence, PNG and file ok");

    let file = directory.path().join("file.txt");
    std::fs::write(&file, "isolated file")?;
    let file = file.to_str().context("测试文件路径不是 UTF-8")?.to_owned();
    let effect = clipboard_win::register_format("Preferred DropEffect").context("注册剪切标记")?;
    {
        let _guard = clipboard_win::Clipboard::new_attempts(10).map_err(|e| anyhow!("{e}"))?;
        clipboard_win::raw::empty().map_err(|e| anyhow!("{e}"))?;
        clipboard_win::raw::set_file_list_with(
            std::slice::from_ref(&file),
            clipboard_win::options::NoClear,
        )
        .map_err(|e| anyhow!("{e}"))?;
        clipboard_win::raw::set_without_clear(effect.get(), &2u32.to_le_bytes())
            .map_err(|e| anyhow!("{e}"))?;
    }
    let file_id = snapshot("files")?;
    assert!(clipboard_win::raw::is_format_avail(effect.get()));
    let history = clipboard_core::History::open(directory.path().join("clipboard.db"))?;
    assert!(
        !history
            .native_formats_for_copy(file_id)?
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("Preferred DropEffect"))
    );
    // 旧记录也必须按复制处理，不让资源管理器移动原文件。
    history.attach_native_formats(
        file_id,
        vec![NativeFormatCapture {
            name: "preferred DROPeffect".into(),
            data: 2u32.to_le_bytes().to_vec(),
        }],
    )?;
    drop(history);
    service.send(Command::Copy {
        id: file_id,
        mode: CopyMode::Original,
        purpose: CopyPurpose::Copy,
    })?;
    wait_copied(&events, file_id, CopyPurpose::Copy)?;
    assert!(!clipboard_win::raw::is_format_avail(effect.get()));
    assert_eq!(
        clipboard
            .get_files()
            .map_err(|error| anyhow!("读回文件失败：{error}"))?,
        vec![file.clone()]
    );
    println!("files capture/copy ok");

    service.send(Command::Copy {
        id: file_id,
        mode: CopyMode::Paths,
        purpose: CopyPurpose::Copy,
    })?;
    wait_copied(&events, file_id, CopyPurpose::Copy)?;
    assert_eq!(
        clipboard
            .get_text()
            .map_err(|error| anyhow!("读回文件路径文本失败：{error}"))?,
        file
    );
    assert!(!clipboard.has(ContentFormat::Files));
    println!("file path copy ok");

    service.send(Command::Merge {
        ids: vec![text_id, rich_id, file_id],
        purpose: CopyPurpose::Copy,
    })?;
    let merged_sequence = wait_for(&events, "合并复制", |event| match event {
        Event::Merged {
            purpose,
            clipboard_sequence,
            item_count,
        } => {
            assert_eq!(purpose, CopyPurpose::Copy);
            assert_eq!(item_count, 3);
            Some(clipboard_sequence)
        }
        _ => None,
    })?;
    assert_ne!(merged_sequence, 0);
    assert_eq!(unsafe { GetClipboardSequenceNumber() }, merged_sequence);
    assert_eq!(
        clipboard
            .get_text()
            .map_err(|error| anyhow!("读回合并文本失败：{error}"))?,
        format!("{text}\nrich smoke\n{file}")
    );
    assert_eq!(
        clipboard
            .get_files()
            .map_err(|error| anyhow!("读回合并文件失败：{error}"))?,
        vec![file]
    );
    println!("merged text/files copy ok");

    clipboard
        .set_text("x".repeat(clipboard_core::MAX_TEXT_BYTES + 1))
        .map_err(|error| anyhow!("写入超限测试文本失败：{error}"))?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match events.try_recv() {
            Ok(Event::BackgroundError(message)) => {
                assert!(message.contains("文本超过 1 MiB"), "{message}");
                break;
            }
            Ok(Event::Error(message)) => bail!("超限采集被报告为操作错误：{message}"),
            _ => {}
        }
        if Instant::now() >= deadline {
            bail!("等待超限采集错误超时");
        }
        thread::sleep(Duration::from_millis(10));
    }
    println!("capture error isolation ok");

    native_format_roundtrip(&service, &events, &clipboard, directory.path())?;
    println!("native format fidelity roundtrip ok");
    transient_filtering(&events, &clipboard, directory.path())?;
    println!("transient window filtering ok");
    core_paste_variants(&service, &events, &clipboard)?;
    println!("dedup/transform/format/note variants ok");
    regressions::run(&service, &events, &clipboard, directory.path())?;
    println!("cross-platform regression roundtrips ok");

    drop(service);
    println!("isolated clipboard roundtrip passed");
    Ok(())
}

#[cfg(windows)]
mod regressions;
#[cfg(windows)]
mod scenarios;

#[cfg(windows)]
use scenarios::{
    core_paste_variants, native_format_roundtrip, query, transient_filtering, wait_copied,
    wait_for, wait_item,
};

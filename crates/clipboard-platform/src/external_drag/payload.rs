use crate::drag_content::{DragContent, DragFile, DropFiles, read_png, validate_image};
use anyhow::{Context, Result, bail, ensure};
use clipboard_core::{History, database::ClipboardItem};
use std::{
    borrow::Cow,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::{Arc, LazyLock},
};
use windows::Win32::{
    Foundation::{E_UNEXPECTED, STG_E_READFAULT},
    Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
    System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT},
    UI::Shell::{FD_ATTRIBUTES, FD_FILESIZE, FD_UNICODE, FILEDESCRIPTORW, FILEGROUPDESCRIPTORW},
};

/// Each format is rendered once per drag, shared across the OLE object and its owner.
#[derive(Clone, Debug)]
pub struct PreparedExternalDrag {
    pub(super) formats: Arc<Vec<(u16, Arc<GlobalFormat>)>>,
    pub(super) file_contents: Option<(u16, Arc<String>)>,
}

#[derive(Debug)]
struct Rendered {
    bytes: Vec<u8>,
    files: Option<DropFiles>,
}

type Renderer = Box<dyn FnOnce() -> Result<Rendered> + Send + Sync>;

#[derive(Debug)]
pub(super) struct GlobalFormat(LazyLock<Result<Rendered>, Renderer>);

impl GlobalFormat {
    fn deferred(render: impl FnOnce() -> Result<Vec<u8>> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self(LazyLock::new(Box::new(move || {
            Ok(Rendered {
                bytes: render()?,
                files: None,
            })
        }))))
    }

    fn drop_files(create: impl FnOnce() -> Result<DropFiles> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self(LazyLock::new(Box::new(move || {
            let files = create()?;
            Ok(Rendered {
                bytes: file_drop(&files.paths)?,
                files: Some(files),
            })
        }))))
    }

    pub(super) fn bytes(&self) -> windows::core::Result<&[u8]> {
        // A decoder failure (including a panic) must never unwind through IDataObject.
        let rendered = catch_unwind(AssertUnwindSafe(|| LazyLock::force(&self.0)))
            .map_err(|_| E_UNEXPECTED)?;
        Ok(&rendered.as_ref().map_err(|_| STG_E_READFAULT)?.bytes)
    }
}

impl PreparedExternalDrag {
    /// Never render a format just to extend the lifetime of a dropped file.
    pub(crate) fn dropped_files(&self) -> Option<&DropFiles> {
        self.formats
            .iter()
            .find_map(|(_, format)| LazyLock::get(&format.0)?.as_ref().ok()?.files.as_ref())
    }
}

pub(crate) fn prepare_content(content: DragContent) -> Result<PreparedExternalDrag> {
    match content {
        DragContent::Single(item) => prepare_item(Cow::Owned(*item)),
        DragContent::Text(text) => prepare_text(Some(text), None, None, true),
        DragContent::Files(files) => prepare_files(files),
    }
}

pub fn prepare_external_drag(item: &ClipboardItem) -> Result<PreparedExternalDrag> {
    prepare_item(Cow::Borrowed(item))
}

fn prepare_item(item: Cow<'_, ClipboardItem>) -> Result<PreparedExternalDrag> {
    match item.content_type.as_str() {
        "files" => {
            let paths = History::file_paths_for_copy(&item)?;
            for path in &paths {
                if !Path::new(path).is_absolute() || !Path::new(path).exists() {
                    bail!("拖放源文件或文件夹已不存在：{path}");
                }
            }
            prepare_files(paths.into_iter().map(DragFile::Original).collect())
        }
        "image" => prepare_image(item.image_path.as_deref().context("图片文件路径缺失")?),
        "text" | "url" | "html" | "rtf" => {
            let virtual_file = item.content_type == "text";
            match item {
                Cow::Owned(item) => prepare_text(
                    item.text_content,
                    item.html_content,
                    item.rtf_content,
                    virtual_file,
                ),
                Cow::Borrowed(item) => prepare_text(
                    item.text_content.clone(),
                    item.html_content.clone(),
                    item.rtf_content.clone(),
                    virtual_file,
                ),
            }
        }
        kind => bail!("记录类型 {kind} 不支持拖放"),
    }
}

fn prepare_files(files: Vec<DragFile>) -> Result<PreparedExternalDrag> {
    ensure!(!files.is_empty(), "拖放文件列表为空");
    let drop = GlobalFormat::drop_files(move || DropFiles::materialize(&files));
    Ok(PreparedExternalDrag {
        formats: Arc::new(vec![(CF_HDROP.0, drop)]),
        file_contents: None,
    })
}

fn prepare_image(path: &str) -> Result<PreparedExternalDrag> {
    let path = Path::new(path);
    validate_image(path)?;
    let path = path.to_owned();
    let png = GlobalFormat::deferred(move || read_png(&path));
    let file_source = Arc::clone(&png);
    let drop = GlobalFormat::drop_files(move || DropFiles::from_png(file_source.bytes()?));
    let bitmap_source = Arc::clone(&png);
    let dib = GlobalFormat::deferred(move || crate::cf_dib::from_png(bitmap_source.bytes()?));
    Ok(PreparedExternalDrag {
        // QQ prefers a disposable file, not the stored history path.
        formats: Arc::new(vec![
            (CF_HDROP.0, drop),
            (CF_DIB.0, dib),
            (registered_format("PNG")?, png),
        ]),
        file_contents: None,
    })
}

pub fn prepare_plain_text(text: &str) -> Result<PreparedExternalDrag> {
    let text = text.trim();
    ensure!(!text.is_empty(), "没有可拖放的内容");
    prepare_text(Some(text.to_owned()), None, None, false)
}

fn prepare_text(
    text: Option<String>,
    html: Option<String>,
    rtf: Option<String>,
    virtual_file: bool,
) -> Result<PreparedExternalDrag> {
    let mut formats = Vec::new();
    let mut file_contents = None;
    if let Some(text) = text.filter(|text| !text.is_empty()) {
        ensure!(!text.contains('\0'), "拖放文本包含无效的空字符");
        let text = Arc::new(text);
        let unicode = Arc::clone(&text);
        formats.push((
            CF_UNICODETEXT.0,
            GlobalFormat::deferred(move || Ok(crate::instance::to_wide_bytes(&unicode))),
        ));
        if virtual_file {
            let size = u32::try_from(text.len()).context("拖放文本超过内存流大小限制")?;
            formats.push((
                registered_format("FileGroupDescriptorW")?,
                GlobalFormat::deferred(move || Ok(text_descriptor(size))),
            ));
            file_contents = Some((registered_format("FileContents")?, text));
        }
    }
    if let Some(html) = html.filter(|html| !html.is_empty()) {
        ensure!(!html.contains('\0'), "HTML 拖放内容包含无效的空字符");
        formats.push((
            registered_format("HTML Format")?,
            GlobalFormat::deferred(move || Ok(html_format(&html))),
        ));
    }
    if let Some(rtf) = rtf.filter(|rtf| !rtf.is_empty()) {
        formats.push((
            registered_format("Rich Text Format")?,
            GlobalFormat::deferred(move || {
                clipboard_core::rich::decode_rtf_for_clipboard(&rtf).context("拖放 RTF 内容无效")
            }),
        ));
    }
    ensure!(!formats.is_empty(), "记录没有可拖放的内容");
    Ok(PreparedExternalDrag {
        formats: Arc::new(formats),
        file_contents,
    })
}

fn text_descriptor(size: u32) -> Vec<u8> {
    let name = chrono::Local::now()
        .format("EC-%Y%m%d-%H%M%S-%3f.txt")
        .to_string();
    let mut filename = [0; 260];
    for (unit, value) in filename.iter_mut().zip(name.encode_utf16()) {
        *unit = value;
    }
    let group = FILEGROUPDESCRIPTORW {
        cItems: 1,
        fgd: [FILEDESCRIPTORW {
            dwFlags: (FD_ATTRIBUTES.0 | FD_FILESIZE.0 | FD_UNICODE.0) as u32,
            dwFileAttributes: FILE_ATTRIBUTE_NORMAL.0,
            nFileSizeLow: size,
            cFileName: filename,
            ..Default::default()
        }],
    };
    // 两个结构均为 packed(1)，未指定的字段已清零，可按 Shell 的原生布局复制。
    unsafe {
        std::slice::from_raw_parts(std::ptr::from_ref(&group).cast::<u8>(), size_of_val(&group))
    }
    .to_vec()
}

#[cfg(test)]
impl PreparedExternalDrag {
    pub(super) fn formats_only(formats: Vec<(u16, Vec<u8>)>) -> Self {
        let formats = formats
            .into_iter()
            .map(|(id, bytes)| (id, GlobalFormat::deferred(move || Ok(bytes))))
            .collect();
        Self {
            formats: Arc::new(formats),
            file_contents: None,
        }
    }
}

fn registered_format(name: &str) -> Result<u16> {
    Ok(clipboard_win::register_format(name)
        .context("注册拖放格式失败")?
        .get() as u16)
}

fn file_drop(paths: &[String]) -> Result<Vec<u8>> {
    if paths.is_empty() {
        bail!("拖放文件列表为空");
    }
    // DROPFILES: pFiles, POINT, fNC, fWide. Explicit serialization avoids padding.
    let mut bytes: Vec<u8> = [20u32, 0, 0, 0, 1]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    for path in paths {
        ensure!(!path.contains('\0'), "拖放路径包含无效的空字符");
        bytes.extend(path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    bytes.extend([0, 0]);
    Ok(bytes)
}

fn html_format(fragment: &str) -> Vec<u8> {
    let prefix = "<html><body><!--StartFragment-->";
    let suffix = "<!--EndFragment--></body></html>";
    let header = |start, end, fragment_start, fragment_end| {
        format!(
            "Version:1.0\r\nStartHTML:{start:010}\r\nEndHTML:{end:010}\r\nStartFragment:{fragment_start:010}\r\nEndFragment:{fragment_end:010}\r\n"
        )
    };
    let start = header(0, 0, 0, 0).len();
    let fragment_start = start + prefix.len();
    let fragment_end = fragment_start + fragment.len();
    let end = fragment_end + suffix.len();
    let mut bytes = header(start, end, fragment_start, fragment_end).into_bytes();
    bytes.extend_from_slice(prefix.as_bytes());
    bytes.extend_from_slice(fragment.as_bytes());
    bytes.extend_from_slice(suffix.as_bytes());
    bytes.push(0);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::external_drag::data_object::{data_object, format_etc};
    use windows::Win32::{
        Foundation::S_OK,
        System::Com::{DATADIR_GET, FORMATETC, IDataObject},
    };

    fn probe_formats(object: &IDataObject) -> Result<()> {
        let enumeration = unsafe { object.EnumFormatEtc(DATADIR_GET.0 as u32) }?;
        let mut entry = [FORMATETC::default()];
        while unsafe { enumeration.Next(&mut entry, None) } == S_OK {
            assert_eq!(unsafe { object.QueryGetData(&entry[0]) }, S_OK);
        }
        Ok(())
    }

    #[test]
    fn image_probes_do_not_read_pixels_and_first_request_rechecks_size() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("source.png");
        image::RgbaImage::new(2, 2).save(&path)?;
        let object = data_object(prepare_image(path.to_str().unwrap())?);
        probe_formats(&object)?;
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)?
            .set_len(clipboard_core::MAX_IMAGE_BYTES as u64 + 1)?;
        for id in [registered_format("PNG")?, CF_DIB.0, CF_HDROP.0] {
            let error = unsafe { object.GetData(&format_etc(id)) }.err().unwrap();
            assert_eq!(error.code(), STG_E_READFAULT);
        }
        Ok(())
    }

    #[test]
    fn files_only_probes_do_not_snapshot_a_disappearing_image() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("source.png");
        image::RgbaImage::new(2, 2).save(&path)?;
        let prepared = prepare_content(DragContent::Files(vec![DragFile::Image(
            path.to_string_lossy().into_owned(),
        )]))?;
        let object = data_object(prepared);
        probe_formats(&object)?;
        std::fs::remove_file(path)?;
        let error = unsafe { object.GetData(&format_etc(CF_HDROP.0)) }
            .err()
            .unwrap();
        assert_eq!(error.code(), STG_E_READFAULT);
        Ok(())
    }
}

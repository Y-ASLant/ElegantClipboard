//! Outbound history data, independent of the native transfer protocol.
use anyhow::{Context, Result, ensure};
use clipboard_core::{
    History, MAX_FILE_PATHS, MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS, MAX_PATH_LIST_BYTES,
    database::{ClipboardItem, ContentType},
    html_text,
};
use std::{
    collections::HashSet,
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, Write},
    path::Path,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use tempfile::TempPath;

/// Keep only transferable data, not the list metadata or source application.
pub(crate) enum DragContent {
    Text {
        kind: ContentType,
        text: Option<String>,
        html: Option<String>,
        rtf: Option<String>,
    },
    Image(String),
    Files(Vec<DragFile>),
}

pub(crate) enum DragFile {
    Original(String),
    Image(String),
    Text(String),
    RichText(Vec<u8>),
}

impl DragContent {
    pub(crate) fn load(history: &History, ids: &[i64], files_only: bool) -> Result<Self> {
        ensure!(!ids.is_empty(), "没有选中可拖放的记录");
        if ids.len() > 1 {
            let mut seen = HashSet::with_capacity(ids.len());
            ensure!(
                ids.iter().all(|id| seen.insert(*id)),
                "拖放列表包含重复记录"
            );
        }
        let single = ids.len() == 1 && !files_only;
        let mut files = Vec::with_capacity(if single { 0 } else { ids.len() });
        let mut text_bytes = 0;
        let mut merge = !files_only;
        for &id in ids {
            let item = history.item(id)?;
            let kind = item
                .kind()
                .with_context(|| format!("记录类型 {} 不支持拖放", item.content_type))?;
            match kind {
                ContentType::Files => {
                    merge = false;
                    for path in History::file_paths_for_copy(&item)? {
                        validate_original(&path)?;
                        files.push(DragFile::Original(path));
                    }
                }
                ContentType::Image => {
                    let path = item.image_path.context("图片文件路径缺失")?;
                    validate_image(Path::new(&path))?;
                    if single {
                        return Ok(Self::Image(path));
                    }
                    merge = false;
                    files.push(DragFile::Image(path));
                }
                ContentType::Text | ContentType::Url | ContentType::Html | ContentType::Rtf => {
                    if single {
                        return Ok(Self::Text {
                            kind,
                            text: item.text_content.filter(|s| !s.is_empty()),
                            html: item.html_content.filter(|s| !s.is_empty()),
                            rtf: item.rtf_content.filter(|s| !s.is_empty()),
                        });
                    }
                    let file = text_file(item)?;
                    if let DragFile::Text(text) = &file {
                        text_bytes += text.len();
                        ensure!(text_bytes <= 32 * 1024 * 1024, "拖放文本合计超过 32 MiB");
                    } else {
                        merge = false;
                    }
                    files.push(file);
                }
            }
            ensure!(
                merge || files.len() <= MAX_FILE_PATHS,
                "拖放文件不能超过 {MAX_FILE_PATHS} 项"
            );
        }
        if !merge {
            return Ok(Self::Files(files));
        }

        // Mixed drops keep one file per record. Only an all-text selection reaches here.
        let mut merged = String::with_capacity(text_bytes + files.len() - 1);
        for file in files {
            if let DragFile::Text(text) = file {
                if !merged.is_empty() {
                    merged.push('\n');
                }
                merged.push_str(&text);
            }
        }
        Ok(Self::Text {
            kind: ContentType::Text,
            text: Some(merged),
            html: None,
            rtf: None,
        })
    }
}

fn text_file(mut item: ClipboardItem) -> Result<DragFile> {
    if let Some(text) = item.text_content.take().filter(|text| !text.is_empty()) {
        return Ok(DragFile::Text(text));
    }
    if let Some(text) = html_text::item_plain_text(&item)? {
        return Ok(DragFile::Text(text.into_owned()));
    }
    // Some sources publish RTF without a plain-text representation.
    item.rtf_content
        .as_deref()
        .and_then(clipboard_core::rich::decode_rtf_for_clipboard)
        .map(DragFile::RichText)
        .with_context(|| format!("记录 {} 没有可拖放的文本", item.id))
}

fn validate_original(name: &str) -> Result<()> {
    let path = Path::new(name);
    ensure!(
        path.is_absolute() && path.try_exists()?,
        "拖放源文件或文件夹已不存在：{name}"
    );
    Ok(())
}

fn image_size(metadata: &std::fs::Metadata) -> Result<usize> {
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_IMAGE_BYTES as u64,
        "拖放图片无效或超过 50 MiB"
    );
    Ok(metadata.len() as usize)
}

fn validate_image(path: &Path) -> Result<()> {
    let metadata = path
        .metadata()
        .with_context(|| format!("无法读取拖放图片：{}", path.display()))?;
    image_size(&metadata)?;
    Ok(())
}

// Recheck the opened file: it may have changed since the format probe.
fn open_image(path: &Path) -> Result<(File, usize)> {
    let file = File::open(path).with_context(|| format!("无法读取拖放图片：{}", path.display()))?;
    let size = image_size(&file.metadata()?)?;
    Ok((file, size))
}

pub(crate) fn read_image(path: &Path) -> Result<Vec<u8>> {
    let (file, size) = open_image(path)?;
    let mut bytes = Vec::with_capacity(size);
    file.take(MAX_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_IMAGE_BYTES, "拖放图片超过 50 MiB");
    Ok(bytes)
}

fn validate_png(reader: impl BufRead + Seek) -> Result<()> {
    let (width, height) =
        image::ImageReader::with_format(reader, image::ImageFormat::Png).into_dimensions()?;
    ensure!(
        width > 0 && height > 0 && u64::from(width) * u64::from(height) <= MAX_IMAGE_PIXELS,
        "图片尺寸无效或超过 2500 万像素"
    );
    Ok(())
}

#[cfg(windows)]
pub(crate) fn read_png(path: &Path) -> Result<Vec<u8>> {
    let bytes = read_image(path)?;
    validate_png(io::Cursor::new(&bytes))?;
    Ok(bytes)
}

// File-only drops need neither a pixel buffer nor a second in-memory PNG.
fn export_image(path: &Path) -> Result<TempPath> {
    let (mut source, size) = open_image(path)?;
    validate_png(BufReader::new(&mut source))?;
    source.rewind()?;
    let mut file = temporary_file(".png")?;
    let copied = io::copy(&mut source.take(size as u64 + 1), &mut file)?;
    ensure!(copied == size as u64, "拖放图片在读取时发生变化");
    Ok(file.into_temp_path())
}

pub(crate) type DropFileLease = (Instant, Arc<[TempPath]>);

/// Only temporary exports belong to us. Never delete paths from file history.
#[derive(Debug)]
pub(crate) struct DropFiles {
    pub paths: Vec<String>,
    temporary: Arc<[TempPath]>,
}

impl DropFiles {
    pub(crate) fn materialize(files: &[DragFile]) -> Result<Self> {
        ensure!(
            !files.is_empty() && files.len() <= MAX_FILE_PATHS,
            "拖放文件数量无效"
        );
        let mut paths = Vec::with_capacity(files.len());
        let mut temporary = Vec::new();
        let mut originals = HashSet::new();
        for file in files {
            let export = match file {
                DragFile::Original(name) => {
                    if !originals.insert(name) {
                        continue;
                    }
                    validate_original(name)?;
                    paths.push(name.clone());
                    continue;
                }
                DragFile::Image(path) => export_image(Path::new(path))?,
                DragFile::Text(text) => export_file(".txt", text.as_bytes())?,
                DragFile::RichText(bytes) => export_file(".rtf", bytes)?,
            };
            paths.push(
                export
                    .to_str()
                    .context("拖放临时路径不是 Unicode")?
                    .to_owned(),
            );
            temporary.push(export);
        }
        ensure!(
            paths.iter().map(String::len).sum::<usize>() <= MAX_PATH_LIST_BYTES,
            "拖放文件路径超过 1 MiB"
        );
        Ok(Self {
            paths,
            temporary: temporary.into(),
        })
    }

    #[cfg(windows)]
    pub(crate) fn from_png(png: &[u8]) -> Result<Self> {
        let file = export_file(".png", png)?;
        Ok(Self {
            paths: vec![
                file.to_str()
                    .context("拖放临时路径不是 Unicode")?
                    .to_owned(),
            ],
            temporary: Arc::from([file]),
        })
    }

    // Some consumers open the paths after the native drop returns. Only the
    // successful drop's temporary paths need to outlive the transfer, not its pixels.
    pub(crate) fn retain(&self, leases: &mpsc::Sender<DropFileLease>) {
        if !self.temporary.is_empty() {
            let _ = leases.send((
                Instant::now() + Duration::from_secs(30),
                self.temporary.clone(),
            ));
        }
    }
}

fn temporary_file(extension: &str) -> Result<tempfile::NamedTempFile> {
    tempfile::Builder::new()
        .prefix("elegant-clipboard-drag-")
        .suffix(extension)
        .tempfile()
        .context("无法创建拖放临时文件")
}

fn export_file(extension: &str, bytes: &[u8]) -> Result<TempPath> {
    let mut file = temporary_file(extension)?;
    file.write_all(bytes).context("无法写入拖放临时文件")?;
    file.flush()?;
    Ok(file.into_temp_path())
}

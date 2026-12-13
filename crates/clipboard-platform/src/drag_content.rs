//! Outbound history data, independent of the native transfer protocol.
use anyhow::{Context, Result, ensure};
use clipboard_core::{
    History, MAX_FILE_PATHS, MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS, MAX_PATH_LIST_BYTES,
    database::ClipboardItem, html_text,
};
use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Write},
    path::Path,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use tempfile::TempPath;

pub(crate) enum DragContent {
    Single(Box<ClipboardItem>),
    Text(String),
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
        if let [id] = ids
            && !files_only
        {
            return Ok(Self::Single(Box::new(history.item(*id)?)));
        }
        let mut seen = HashSet::with_capacity(ids.len());
        let mut files = Vec::with_capacity(ids.len());
        let mut text_bytes = 0;
        let mut all_text = true;
        for &id in ids {
            ensure!(seen.insert(id), "拖放列表包含重复记录");
            let mut item = history.item(id)?;
            match item.content_type.as_str() {
                "files" => {
                    all_text = false;
                    for path in History::file_paths_for_copy(&item)? {
                        validate_original(&path)?;
                        files.push(DragFile::Original(path));
                    }
                }
                "image" => {
                    all_text = false;
                    let path = item.image_path.context("图片文件路径缺失")?;
                    validate_image(Path::new(&path))?;
                    files.push(DragFile::Image(path));
                }
                "text" | "url" | "html" | "rtf" => {
                    let text = match item.text_content.take().filter(|text| !text.is_empty()) {
                        Some(text) => Some(text),
                        None => html_text::item_plain_text(&item)?.map(|text| text.into_owned()),
                    };
                    if let Some(text) = text {
                        text_bytes += text.len();
                        ensure!(text_bytes <= 32 * 1024 * 1024, "拖放文本合计超过 32 MiB");
                        files.push(DragFile::Text(text));
                    } else {
                        // Some sources publish RTF without a plain-text representation.
                        let rtf = item
                            .rtf_content
                            .as_deref()
                            .and_then(clipboard_core::rich::decode_rtf_for_clipboard)
                            .with_context(|| format!("记录 {id} 没有可拖放的文本"))?;
                        all_text = false;
                        files.push(DragFile::RichText(rtf));
                    }
                }
                other => anyhow::bail!("记录类型 {other} 不支持拖放"),
            }
            if files_only || !all_text {
                ensure!(
                    files.len() <= MAX_FILE_PATHS,
                    "拖放文件不能超过 {MAX_FILE_PATHS} 项"
                );
            }
        }
        if files_only || !all_text {
            return Ok(Self::Files(files));
        }
        // Only plain-text batches are joined. A mixed drop must keep every record.
        let mut merged = String::with_capacity(text_bytes + files.len() - 1);
        for file in files {
            if let DragFile::Text(text) = file {
                if !merged.is_empty() {
                    merged.push('\n');
                }
                merged.push_str(&text);
            }
        }
        Ok(Self::Text(merged))
    }
}

fn validate_original(name: &str) -> Result<()> {
    let path = Path::new(name);
    ensure!(
        path.is_absolute() && path.try_exists()?,
        "拖放源文件或文件夹已不存在：{name}"
    );
    Ok(())
}

pub(crate) fn validate_image(path: &Path) -> Result<()> {
    let metadata = path
        .metadata()
        .with_context(|| format!("无法读取拖放图片：{}", path.display()))?;
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_IMAGE_BYTES as u64,
        "拖放图片无效或超过 50 MiB"
    );
    Ok(())
}

pub(crate) fn read_image(path: &Path) -> Result<Vec<u8>> {
    let file = File::open(path).with_context(|| format!("无法读取拖放图片：{}", path.display()))?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_IMAGE_BYTES as u64,
        "拖放图片无效或超过 50 MiB"
    );
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_IMAGE_BYTES, "拖放图片超过 50 MiB");
    Ok(bytes)
}

pub(crate) fn read_png(path: &Path) -> Result<Vec<u8>> {
    let bytes = read_image(path)?;
    let (width, height) =
        image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::Png)
            .into_dimensions()?;
    ensure!(
        width > 0 && height > 0 && u64::from(width) * u64::from(height) <= MAX_IMAGE_PIXELS,
        "图片尺寸无效或超过 2500 万像素"
    );
    Ok(bytes)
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
                DragFile::Image(path) => export_file(".png", &read_png(Path::new(path))?)?,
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

fn export_file(extension: &str, bytes: &[u8]) -> Result<TempPath> {
    let mut file = tempfile::Builder::new()
        .prefix("elegant-clipboard-drag-")
        .suffix(extension)
        .tempfile()
        .context("无法创建拖放临时文件")?;
    file.write_all(bytes).context("无法写入拖放临时文件")?;
    file.flush()?;
    Ok(file.into_temp_path())
}

use crate::drag_content::{DragContent, DropFiles, read_image};
use anyhow::{Context, Result, bail};
use clipboard_core::{History, MAX_IMAGE_PIXELS, database::ClipboardItem};
use std::{path::Path, sync::Arc};

type EncodedFormat = (&'static str, Arc<[u8]>);

#[derive(Clone, Debug)]
pub struct PreparedExternalDrag {
    pub(super) formats: Arc<Vec<EncodedFormat>>,
    files: Option<Arc<DropFiles>>,
}

impl PreparedExternalDrag {
    pub(crate) fn dropped_files(&self) -> Option<&DropFiles> {
        self.files.as_deref()
    }
}

pub(crate) fn prepare_content(content: DragContent) -> Result<PreparedExternalDrag> {
    match content {
        DragContent::Single(item) => prepare_external_drag(&item),
        DragContent::Text(text) => plain_text(&text),
        DragContent::Files(files) => {
            let files = DropFiles::materialize(&files)?;
            let uris = file_uris(&files.paths)?;
            Ok(PreparedExternalDrag {
                formats: Arc::new(vec![("text/uri-list", uris.into())]),
                files: Some(Arc::new(files)),
            })
        }
    }
}

pub fn prepare_external_drag(item: &ClipboardItem) -> Result<PreparedExternalDrag> {
    let mut formats: Vec<EncodedFormat> = Vec::new();
    match item.content_type.as_str() {
        "files" => {
            let paths = History::file_paths_for_copy(item)?;
            formats.push(("text/uri-list", file_uris(&paths)?.into()));
        }
        "image" => {
            let path = item
                .image_path
                .as_deref()
                .context("Image path is missing")?;
            formats.push(("text/uri-list", file_uris(&[path.to_owned()])?.into()));
            let bytes = read_image(Path::new(path))?;
            let mut reader =
                image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(MAX_IMAGE_PIXELS * 4);
            reader.limits(limits);
            let image = reader.decode()?;
            if u64::from(image.width()) * u64::from(image.height()) > MAX_IMAGE_PIXELS {
                bail!("Drag image exceeds 25 million pixels");
            }
            let mut png = std::io::Cursor::new(Vec::new());
            image.write_to(&mut png, image::ImageFormat::Png)?;
            formats.push(("image/png", png.into_inner().into()));
        }
        "text" | "url" | "html" | "rtf" => {
            if let Some(text) = item.text_content.as_deref().filter(|text| !text.is_empty()) {
                let bytes: Arc<[u8]> = text.as_bytes().into();
                formats.push(("text/plain;charset=utf-8", bytes.clone()));
                formats.push(("UTF8_STRING", bytes));
            }
            if let Some(html) = item.html_content.as_deref().filter(|text| !text.is_empty()) {
                formats.push(("text/html", html.as_bytes().into()));
            }
            if let Some(rtf) = item
                .rtf_content
                .as_deref()
                .and_then(clipboard_core::rich::decode_rtf_for_clipboard)
            {
                formats.push(("text/rtf", rtf.into()));
            }
        }
        kind => bail!("Unsupported drag item type: {kind}"),
    }
    if formats.is_empty() {
        bail!("Item has no transferable content");
    }
    Ok(PreparedExternalDrag {
        formats: Arc::new(formats),
        files: None,
    })
}

pub fn prepare_plain_text(text: &str) -> Result<PreparedExternalDrag> {
    plain_text(text.trim())
}

fn plain_text(text: &str) -> Result<PreparedExternalDrag> {
    if text.is_empty() {
        bail!("Item has no transferable content");
    }
    let bytes: Arc<[u8]> = text.as_bytes().into();
    Ok(PreparedExternalDrag {
        formats: Arc::new(vec![
            ("text/plain;charset=utf-8", bytes.clone()),
            ("UTF8_STRING", bytes),
        ]),
        files: None,
    })
}

fn file_uris(paths: &[String]) -> Result<Vec<u8>> {
    if paths.is_empty() {
        bail!("File list is empty");
    }
    let mut result = String::new();
    for path in paths {
        let file = Path::new(path);
        if !file.is_absolute() || !file.exists() {
            bail!("Drag source no longer exists: {path}");
        }
        let uri = url::Url::from_file_path(file)
            .map_err(|_| anyhow::anyhow!("Invalid file path: {path}"))?;
        result.push_str(uri.as_str());
        result.push_str("\r\n");
    }
    Ok(result.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uris_escape_delimiters_and_reject_missing_sources() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("a #é.txt");
        std::fs::write(&file, b"drag payload").unwrap();
        let uri =
            String::from_utf8(file_uris(&[file.to_str().unwrap().to_owned()]).unwrap()).unwrap();
        assert!(uri.ends_with("/a%20%23%C3%A9.txt\r\n"));
        std::fs::remove_file(&file).unwrap();
        assert!(file_uris(&[file.to_str().unwrap().to_owned()]).is_err());
        assert!(file_uris(&[]).is_err());
    }
}

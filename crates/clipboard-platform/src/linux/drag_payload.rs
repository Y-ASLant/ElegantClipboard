use crate::drag_content::{DragContent, DropFiles, read_image};
use anyhow::{Result, bail};
use clipboard_core::MAX_IMAGE_PIXELS;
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
    let mut formats: Vec<EncodedFormat> = Vec::new();
    let mut files = None;
    match content {
        DragContent::Files(entries) => {
            let drop = DropFiles::materialize(&entries)?;
            formats.push(("text/uri-list", file_uris(&drop.paths)?.into()));
            files = Some(Arc::new(drop));
        }
        DragContent::Image(path) => {
            formats.push((
                "text/uri-list",
                file_uris(std::slice::from_ref(&path))?.into(),
            ));
            let bytes = read_image(Path::new(&path))?;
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
        DragContent::Text {
            text, html, rtf, ..
        } => {
            if let Some(text) = text {
                let bytes: Arc<[u8]> = text.into_bytes().into();
                formats.push(("text/plain;charset=utf-8", bytes.clone()));
                formats.push(("UTF8_STRING", bytes));
            }
            if let Some(html) = html {
                formats.push(("text/html", html.into_bytes().into()));
            }
            if let Some(rtf) = rtf
                .as_deref()
                .and_then(clipboard_core::rich::decode_rtf_for_clipboard)
            {
                formats.push(("text/rtf", rtf.into()));
            }
        }
    }
    if formats.is_empty() {
        bail!("Item has no transferable content");
    }
    Ok(PreparedExternalDrag {
        formats: Arc::new(formats),
        files,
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

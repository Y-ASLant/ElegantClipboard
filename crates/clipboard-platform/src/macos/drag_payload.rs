use crate::drag_content::{DragContent, DropFiles, read_image};
use anyhow::{Context, Result, bail};
use clipboard_core::{History, database::ClipboardItem};
use std::{path::Path, sync::Arc};

#[derive(Clone, Debug)]
pub struct PreparedExternalDrag(pub(super) Arc<Vec<DragItem>>, Option<Arc<DropFiles>>);

impl PreparedExternalDrag {
    pub(crate) fn dropped_files(&self) -> Option<&DropFiles> {
        self.1.as_deref()
    }
}

pub(crate) fn prepare_content(content: DragContent) -> Result<PreparedExternalDrag> {
    match content {
        DragContent::Single(item) => prepare_external_drag(&item),
        DragContent::Text(text) => plain_text(text.into_bytes()),
        DragContent::Files(files) => {
            let mut files = DropFiles::materialize(&files)?;
            let items = files
                .paths
                .drain(..)
                .map(|path| DragItem {
                    path: Some(path),
                    formats: Vec::new(),
                })
                .collect();
            Ok(PreparedExternalDrag(Arc::new(items), Some(Arc::new(files))))
        }
    }
}

#[derive(Debug)]
pub(super) struct DragItem {
    pub path: Option<String>,
    pub formats: Vec<(&'static str, Vec<u8>)>,
}

pub fn prepare_external_drag(item: &ClipboardItem) -> Result<PreparedExternalDrag> {
    let mut items = Vec::new();
    match item.content_type.as_str() {
        "files" => {
            for path in History::file_paths_for_copy(item)? {
                validate_path(&path)?;
                items.push(DragItem {
                    path: Some(path),
                    formats: Vec::new(),
                });
            }
        }
        "image" => {
            let path = item.image_path.as_deref().context("图片文件路径缺失")?;
            validate_path(path)?;
            let bytes = read_image(Path::new(path))?;
            let format = match image::guess_format(&bytes)? {
                image::ImageFormat::Png => "public.png",
                image::ImageFormat::Jpeg => "public.jpeg",
                image::ImageFormat::Tiff => "public.tiff",
                _ => bail!("macOS 拖放图片需要 PNG、JPEG 或 TIFF 格式"),
            };
            items.push(DragItem {
                path: Some(path.to_owned()),
                formats: vec![(format, bytes)],
            });
        }
        "text" | "url" | "html" | "rtf" => {
            let mut formats = Vec::new();
            if let Some(text) = item.text_content.as_deref().filter(|text| !text.is_empty()) {
                formats.push(("public.utf8-plain-text", text.as_bytes().to_vec()));
                if item.content_type == "url" {
                    formats.push(("public.url", text.as_bytes().to_vec()));
                }
            }
            if let Some(html) = item.html_content.as_deref().filter(|text| !text.is_empty()) {
                formats.push(("public.html", html.as_bytes().to_vec()));
            }
            if let Some(rtf) = item
                .rtf_content
                .as_deref()
                .and_then(clipboard_core::rich::decode_rtf_for_clipboard)
            {
                formats.push(("public.rtf", rtf));
            }
            if !formats.is_empty() {
                items.push(DragItem {
                    path: None,
                    formats,
                });
            }
        }
        kind => bail!("记录类型 {kind} 不支持拖放"),
    }
    if items.is_empty() {
        bail!("记录没有可拖放的内容")
    }
    Ok(PreparedExternalDrag(Arc::new(items), None))
}

pub fn prepare_plain_text(text: &str) -> Result<PreparedExternalDrag> {
    plain_text(text.trim().as_bytes().to_vec())
}

fn plain_text(text: Vec<u8>) -> Result<PreparedExternalDrag> {
    if text.is_empty() {
        bail!("记录没有可拖放的内容");
    }
    Ok(PreparedExternalDrag(
        Arc::new(vec![DragItem {
            path: None,
            formats: vec![("public.utf8-plain-text", text)],
        }]),
        None,
    ))
}

fn validate_path(path: &str) -> Result<()> {
    if !Path::new(path).is_absolute() || !Path::new(path).exists() {
        bail!("拖放源文件或文件夹已不存在：{path}");
    }
    Ok(())
}

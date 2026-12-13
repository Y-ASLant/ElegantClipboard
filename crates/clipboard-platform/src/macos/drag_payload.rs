use crate::drag_content::{DragContent, DropFiles, read_image};
use anyhow::{Result, bail};
use clipboard_core::database::ContentType;
use std::{path::Path, sync::Arc};

#[derive(Clone, Debug)]
pub struct PreparedExternalDrag(pub(super) Arc<Vec<DragItem>>, Option<Arc<DropFiles>>);

impl PreparedExternalDrag {
    pub(crate) fn dropped_files(&self) -> Option<&DropFiles> {
        self.1.as_deref()
    }
}

#[derive(Debug)]
pub(super) struct DragItem {
    pub path: Option<String>,
    pub formats: Vec<(&'static str, Vec<u8>)>,
}

pub(crate) fn prepare_content(content: DragContent) -> Result<PreparedExternalDrag> {
    let mut items = Vec::new();
    let mut files = None;
    match content {
        DragContent::Files(entries) => {
            let mut drop = DropFiles::materialize(&entries)?;
            items.extend(drop.paths.drain(..).map(|path| DragItem {
                path: Some(path),
                formats: Vec::new(),
            }));
            files = Some(Arc::new(drop));
        }
        DragContent::Image(path) => {
            validate_path(&path)?;
            let bytes = read_image(Path::new(&path))?;
            let format = match image::guess_format(&bytes)? {
                image::ImageFormat::Png => "public.png",
                image::ImageFormat::Jpeg => "public.jpeg",
                image::ImageFormat::Tiff => "public.tiff",
                _ => bail!("macOS 拖放图片需要 PNG、JPEG 或 TIFF 格式"),
            };
            items.push(DragItem {
                path: Some(path),
                formats: vec![(format, bytes)],
            });
        }
        DragContent::Text {
            kind,
            text,
            html,
            rtf,
        } => {
            let mut formats = Vec::new();
            if let Some(text) = text {
                let bytes = text.into_bytes();
                if kind == ContentType::Url {
                    formats.push(("public.utf8-plain-text", bytes.clone()));
                    formats.push(("public.url", bytes));
                } else {
                    formats.push(("public.utf8-plain-text", bytes));
                }
            }
            if let Some(html) = html {
                formats.push(("public.html", html.into_bytes()));
            }
            if let Some(rtf) = rtf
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
    }
    if items.is_empty() {
        bail!("记录没有可拖放的内容")
    }
    Ok(PreparedExternalDrag(Arc::new(items), files))
}

fn validate_path(path: &str) -> Result<()> {
    if !Path::new(path).is_absolute() || !Path::new(path).exists() {
        bail!("拖放源文件或文件夹已不存在：{path}");
    }
    Ok(())
}

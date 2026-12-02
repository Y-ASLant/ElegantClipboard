use super::*;
use clipboard_core::{MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS, todo_assets};
use image::{DynamicImage, Frame, ImageDecoder, ImageReader, RgbaImage};
use std::{io::Cursor, sync::Arc};

/// All TODO surfaces, including detached windows and drag previews, belong to one profile.
#[derive(Clone)]
pub(super) struct TodoAssetRoot(pub Arc<Path>);
impl Global for TodoAssetRoot {}

pub(super) fn resolver(cx: &App) -> impl Fn(&SharedUri) -> ImageSource + Send + Sync + 'static {
    let root = cx.global::<TodoAssetRoot>().0.clone();
    move |uri| {
        let Some(key) = todo_assets::image_key(uri.as_ref()) else {
            // Viewing a note must never fetch a tracking URL or read an arbitrary local path.
            return gpui_kit::assets::IconName::Image.path().into();
        };
        let key = SharedString::from(key.to_owned());
        let root = root.clone();
        ImageSource::Custom(Arc::new(move |window, cx| {
            let slot = window.use_keyed_state(key.clone(), cx, |_, cx: &mut Context<Preview>| {
                let root = root.clone();
                let key = key.clone();
                let load = cx
                    .background_executor()
                    .spawn(async move { load_image(&root, &key) });
                cx.on_release(|preview, cx| {
                    if let Some(Ok(image)) = preview.image.take() {
                        cx.drop_image(image, None);
                    }
                })
                .detach();
                let task = cx.spawn(async move |slot, cx| {
                    let result = load.await;
                    let _ = slot.update(cx, |slot, cx| {
                        slot.image = Some(result);
                        cx.notify();
                    });
                });
                Preview {
                    image: None,
                    _load: task,
                }
            });
            slot.read(cx).image.clone()
        }))
    }
}

// The decoded pixels and atlas entry live only while the image is on a rendered surface.
struct Preview {
    image: Option<Result<Arc<RenderImage>, ImageCacheError>>,
    _load: Task<()>,
}

fn load_image(root: &Path, key: &str) -> Result<Arc<RenderImage>, ImageCacheError> {
    let bytes = todo_assets::read_stored_image(root, key)?;
    let mut pixels = decode_preview(&bytes)?;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

pub(super) fn validate_image(bytes: &[u8]) -> anyhow::Result<()> {
    anyhow::ensure!(bytes.len() <= MAX_IMAGE_BYTES, "Image exceeds size limit");
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    if reader.format().is_none() {
        parse_svg(bytes)?;
    } else {
        let (width, height) = reader.into_dimensions()?;
        check_size(width, height)?;
    }
    Ok(())
}

fn parse_svg(bytes: &[u8]) -> anyhow::Result<resvg::usvg::Tree> {
    // Disable external resources and recursive image embeds. from_str also excludes SVGZ.
    let opts = resvg::usvg::Options {
        image_href_resolver: resvg::usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(|_, _, _| None),
        },
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(std::str::from_utf8(bytes)?, &opts)?;
    let size = tree.size().to_int_size();
    check_size(size.width(), size.height())?;
    Ok(tree)
}

fn decode_preview(bytes: &[u8]) -> anyhow::Result<RgbaImage> {
    anyhow::ensure!(bytes.len() <= MAX_IMAGE_BYTES, "Image exceeds size limit");
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    if reader.format().is_none() {
        let tree = parse_svg(bytes)?;
        let size = tree.size().to_int_size();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height())
            .ok_or_else(|| anyhow::anyhow!("Invalid SVG dimensions"))?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        let pixels = RgbaImage::from_fn(size.width(), size.height(), |x, y| {
            let p = pixmap.pixels()[(y * size.width() + x) as usize].demultiply();
            image::Rgba([p.red(), p.green(), p.blue(), p.alpha()])
        });
        return Ok(pixels);
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_IMAGE_PIXELS * 8);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

fn check_size(width: u32, height: u32) -> anyhow::Result<()> {
    anyhow::ensure!(
        (1..=MAX_IMAGE_PIXELS).contains(&(u64::from(width) * u64::from(height))),
        "Image exceeds pixel limit"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::decode_preview;

    #[test]
    fn svg_preview_renders_shapes_without_loading_linked_images() {
        let preview = decode_preview(br##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="2" height="1"><rect width="1" height="1" fill="#f00"/><image x="1" width="1" height="1" xlink:href="data:image/svg+xml,%3Csvg%20xmlns='http://www.w3.org/2000/svg'%20width='1'%20height='1'%3E%3Crect%20width='1'%20height='1'/%3E%3C/svg%3E"/></svg>"##).unwrap();
        assert_eq!(preview.as_raw(), &[255, 0, 0, 255, 0, 0, 0, 0]);
        assert!(decode_preview(br#"<svg xmlns="http://www.w3.org/2000/svg" width="100000" height="100000"><rect width="1" height="1"/></svg>"#).is_err());
    }
}

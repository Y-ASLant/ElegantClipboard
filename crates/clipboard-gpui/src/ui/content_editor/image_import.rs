use super::image_markup;
use super::*;
use crate::ui::todo_asset_images;
use clipboard_core::todo_assets;

pub(super) enum Intake {
    Bitmap(Image),
    Paths(ExternalPaths),
}

pub(super) struct ImportedImages {
    pub markdown: String,
    pub skipped: usize,
}

impl Intake {
    pub(super) fn store(self, root: &Path) -> anyhow::Result<ImportedImages> {
        let mut markdown = String::new();
        let mut skipped = 0;
        match self {
            Self::Bitmap(image) => {
                todo_asset_images::validate_image(&image.bytes)?;
                let key = todo_assets::store_bytes(root, &image.bytes)?;
                image_markup::append(
                    &mut markdown,
                    &key,
                    &format!("image.{}", image.format.extension()),
                );
            }
            Self::Paths(paths) => {
                for path in paths.paths() {
                    let bytes = todo_assets::read_image_file(path)?;
                    if todo_asset_images::validate_image(&bytes).is_err() {
                        skipped += 1;
                        continue;
                    }
                    let key = todo_assets::store_bytes(root, &bytes)?;
                    let name = path.file_name().expect("an opened file has a basename");
                    image_markup::append(&mut markdown, &key, &name.to_string_lossy());
                }
            }
        }
        Ok(ImportedImages { markdown, skipped })
    }
}

#[cfg(test)]
mod tests {
    use super::Intake;
    use clipboard_core::todo_assets;
    use gpui_kit::ExternalPaths;
    use std::fs;

    #[test]
    fn only_actual_images_become_managed_inline_objects() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let fake = root.join("not-an-image.png");
        fs::write(&fake, b"ordinary document")?;
        let load = |paths: &[std::path::PathBuf]| {
            Intake::Paths(ExternalPaths(paths.iter().cloned().collect())).store(&root)
        };
        let rejected = load(std::slice::from_ref(&fake))?;
        assert!(rejected.markdown.is_empty());
        assert!(!root.join(todo_assets::DIRECTORY).exists());
        let picture = root.join("picture without extension");
        let bytes = br#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="3"><rect width="2" height="3"/></svg>"#;
        fs::write(&picture, bytes)?;
        let result = load(&[fake, picture.clone()])?;
        fs::remove_file(picture)?;
        assert_eq!(result.skipped, 1);
        assert!(
            result
                .markdown
                .starts_with("![picture without extension](todo-asset:")
        );
        let entries: Vec<_> =
            fs::read_dir(root.join(todo_assets::DIRECTORY))?.collect::<std::io::Result<_>>()?;
        assert_eq!(entries.len(), 1);
        assert_eq!(fs::read(entries[0].path())?, bytes);
        Ok(())
    }
}

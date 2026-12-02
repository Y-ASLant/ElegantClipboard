use super::image_import::{ImportedImages, Intake};
use super::image_markup;
use super::*;
use crate::ui::todo_asset_images::TodoAssetRoot;
use markdown_editor::{BlockEditorState, PasteRequest};

impl ContentEditorWindow {
    pub(in crate::ui) fn paste_into_todo(
        &mut self,
        input: &Entity<BlockEditorState>,
        request: &PasteRequest,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !input.read(cx).is_paste_current(request) {
            return;
        }
        // File managers can include a thumbnail alongside the paths. Import the actual
        // pictures, not a thumbnail or the path text of an unsupported file.
        let source = if let Some(paths) = item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(paths) if !paths.paths().is_empty() => Some(paths),
            _ => None,
        }) {
            Intake::Paths(paths.clone())
        } else if let Some(image) = item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(image),
            _ => None,
        }) {
            if image.bytes.len() > clipboard_core::MAX_IMAGE_BYTES {
                input.update(cx, |state, cx| state.apply_paste(request, None, cx));
                ClipboardView::show_desktop_notice(
                    tr(
                        self.language,
                        "图片超过 50 MiB，未插入",
                        "Image exceeds 50 MiB; not inserted",
                    ),
                    cx,
                );
                return;
            }
            Intake::Bitmap(image.clone())
        } else {
            input.update(cx, |state, cx| {
                state.apply_paste(request, item.text().as_deref(), cx)
            });
            return;
        };

        self.editor.update(cx, |doc, _| doc.set_importing(true));
        self.set_readonly(true, cx);
        cx.notify();
        let root = cx.global::<TodoAssetRoot>().0.clone();
        let job = cx
            .background_executor()
            .spawn(async move { source.store(&root) });
        let input = input.clone();
        let request = request.clone();
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.finish_image_import(&input, &request, result, window, cx);
            });
        })
        .detach();
    }

    fn finish_image_import(
        &mut self,
        input: &Entity<BlockEditorState>,
        request: &PasteRequest,
        imported: anyhow::Result<ImportedImages>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |doc, _| doc.set_importing(false));
        let save = std::mem::take(&mut self.save_after_import);
        let editable = self
            .owner
            .upgrade()
            .is_some_and(|owner| self.edit_session_ready(owner.read(cx), window));
        self.set_readonly(!editable, cx);
        let current = input.update(cx, |state, cx| state.apply_paste(request, None, cx));
        let inserted = imported.and_then(|images| {
            anyhow::ensure!(
                !images.markdown.is_empty(),
                "{}",
                tr(
                    self.language,
                    "仅支持有效图片（最多 2500 万像素）",
                    "Only valid images up to 25 megapixels can be inserted"
                )
            );
            anyhow::ensure!(
                current,
                "{}",
                tr(
                    self.language,
                    "编辑位置已变化，请重试",
                    "The editing position changed; please retry"
                )
            );
            input.update(cx, |state, cx| {
                image_markup::insert(state, images.markdown, cx)
            })?;
            Ok(images.skipped)
        });
        match inserted {
            Ok(skipped) => {
                if skipped > 0 {
                    ClipboardView::show_desktop_notice(
                        tr(
                            self.language,
                            "已插入图片，其余文件不受支持",
                            "Images inserted; other files were skipped",
                        ),
                        cx,
                    );
                }
                if save {
                    self.save(window, cx);
                }
            }
            Err(error) => ClipboardView::show_desktop_notice(
                format!(
                    "{}: {error:#}",
                    tr(self.language, "未插入图片", "Image not inserted")
                ),
                cx,
            ),
        }
        self.release_idle_desk_session(window, cx);
        cx.notify();
    }

    pub(super) fn pick_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let EditorDocument::Markdown { input, .. } = self.editor.read(cx) else {
            return;
        };
        let input = input.clone();
        let state = input.read(cx);
        let target = (state.revision(), state.selection().clone());
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr(self.language, "选择图片", "Select images").into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let picked = picker.await;
            let _ = view.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    let state = input.read(cx);
                    if state.revision() != target.0 || state.selection() != &target.1 {
                        ClipboardView::show_desktop_notice(
                            tr(
                                this.language,
                                "编辑位置已变化，请重新选择图片",
                                "The editing position changed; select the images again",
                            ),
                            cx,
                        );
                        return;
                    }
                    this.drop_files(&ExternalPaths(paths.into_iter().collect()), window, cx);
                }
                Ok(Ok(None)) => {}
                Ok(Err(error)) => ClipboardView::show_desktop_notice(
                    format!(
                        "{}: {error}",
                        tr(this.language, "无法选择图片", "Could not select images")
                    ),
                    cx,
                ),
                Err(_) => ClipboardView::show_desktop_notice(
                    tr(
                        this.language,
                        "图片选择已中断",
                        "Image picker was interrupted",
                    ),
                    cx,
                ),
            });
        })
        .detach();
    }

    pub(super) fn drop_files(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.loaded || paths.paths().is_empty() || self.editor.read(cx).importing() {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let view = owner.read(cx);
        if view.todo_mutation_pending()
            || view.editor_discard_open
            || !self.begin_desk_edit(window, cx)
        {
            return;
        }
        let EditorDocument::Markdown { input, .. } = self.editor.read(cx) else {
            return;
        };
        let input = input.clone();
        input.update(cx, |state, cx| {
            state.set_readonly(false, cx);
            state.focus(window, cx);
            state.paste(
                ClipboardItem {
                    entries: vec![ClipboardEntry::ExternalPaths(paths.clone())],
                },
                false,
                cx,
            );
        });
    }
}

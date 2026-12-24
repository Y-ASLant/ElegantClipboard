use super::*;

fn load_detail(
    history: &clipboard_core::History,
    id: i64,
) -> Result<Option<Box<clipboard_core::HistoryDetail>>> {
    let Some(mut detail) = history.detail(id)? else {
        return Ok(None);
    };
    // Older imports can lack dimensions. Read only the header, never decode
    // a full bitmap on the worker or rewrite the stored record.
    if let clipboard_core::PreviewContent::Image(path) = &detail.content
        && (detail.item.image_width.unwrap_or(0) <= 0 || detail.item.image_height.unwrap_or(0) <= 0)
    {
        let (width, height) = image::image_dimensions(path)?;
        detail.item.image_width = Some(i64::from(width));
        detail.item.image_height = Some(i64::from(height));
    }
    Ok(Some(Box::new(detail)))
}

pub(super) fn handle(worker: &mut Worker, command: Command) -> Result<()> {
    // Resolve the destination and read it in one worker turn so no capture
    // or reorder can shift the page in between.
    let command = match command {
        Command::LocateInTimeline {
            id,
            group_id,
            generation,
        } => Command::Query {
            search: String::new(),
            favorite_only: false,
            category: clipboard_core::ContentCategory::All,
            group_id,
            source_app: None,
            limit: clipboard_core::HISTORY_PAGE_ROWS as i64,
            offset: worker.history.timeline_page_offset(id, group_id)?,
            generation,
        },
        other => other,
    };
    match command {
        Command::Query {
            search,
            favorite_only,
            category,
            group_id,
            source_app,
            limit,
            offset,
            generation,
        } => {
            let reason = if generation != worker.generation
                || favorite_only != worker.favorite_only
                || search != worker.search
                || group_id != worker.group_id
                || source_app != worker.source_app
                || category != worker.category
            {
                super::SnapshotReason::Scope
            } else {
                super::SnapshotReason::Page
            };
            worker.search = search;
            worker.favorite_only = favorite_only;
            worker.category = category;
            worker.group_id = group_id;
            worker.source_app = source_app;
            worker.limit = limit;
            worker.offset = offset;
            worker.generation = generation;
            return worker.send_snapshot(reason);
        }
        Command::HistorySources {
            search,
            favorite_only,
            category,
            group_id,
            generation,
        } => {
            let result = worker
                .history
                .sources(HistoryScope {
                    search: &search,
                    favorite_only,
                    category,
                    group_id,
                    source_app: None,
                })
                .map_err(|error| error.to_string());
            return worker.send_event(Event::HistorySources { generation, result });
        }
        Command::Capture(text) => {
            worker
                .history
                .capture_with_media(&text, &worker.images_dir)?;
        }
        Command::CaptureRich { html, rtf, text } => {
            worker.history.capture_rich(
                html.as_deref(),
                rtf.as_deref(),
                text.as_deref(),
                &worker.images_dir,
            )?;
        }
        Command::CaptureFiles(paths) => {
            worker.capture_files(&paths)?;
        }
        Command::CaptureImage { png, width, height } => {
            worker
                .history
                .capture_image(&png, width, height, &worker.images_dir)?;
        }
        Command::ObservedCapture {
            content,
            source,
            extra,
            formats,
            silent,
            ..
        } => {
            worker.handle_observed_capture(content, extra, formats, source, silent)?;
            worker.snapshot_pending = true;
            return worker.flush_capture_snapshot();
        }
        Command::Merge { ids, purpose } => return worker.handle_merge(ids, purpose),
        Command::RevealInExplorer(id) => {
            let item = worker.history.item(id)?;
            let paths = item_paths_for_action(&item)?;
            reveal_in_explorer(Path::new(&paths[0]))?;
            worker.send_event(Event::Status(if paths.len() == 1 {
                "已在资源管理器中定位".into()
            } else {
                format!("已在资源管理器中定位第一项，共 {} 项", paths.len())
            }))?;
            return Ok(());
        }
        Command::SaveAs { id, destination } => {
            let result = worker
                .history
                .item(id)
                .and_then(|item| save_item_as(&item, &destination))
                .map(|_| destination)
                .map_err(|error| error.to_string());
            worker.send_event(Event::SavedAs { id, result })?;
            return Ok(());
        }
        Command::PrepareExternalDrag {
            ids,
            files_only,
            token,
        } => {
            let result = crate::drag_content::DragContent::load(&worker.history, &ids, files_only)
                .and_then(crate::external_drag::prepare_content)
                .map_err(|error| format!("{error:#}"));
            return worker.send_event(Event::ExternalDragPrepared { token, result });
        }
        Command::Copy { id, mode, purpose } => return worker.handle_copy(id, mode, purpose),
        Command::RestoreStashedClipboard {
            request_id,
            clipboard_sequence,
        } => return worker.handle_restore_stash(request_id, clipboard_sequence),
        Command::CancelPaste { request_id } => {
            worker.cancel_paste_stash(request_id);
            return Ok(());
        }
        Command::Preview { id, generation } => {
            return worker.handle_preview(id, generation, false);
        }
        Command::HoverPreview { id, generation } => {
            return worker.handle_preview(id, generation, true);
        }
        Command::Detail { id, generation } => {
            let result = load_detail(&worker.history, id).map_err(|error| error.to_string());
            return worker.send_event(Event::Detail {
                id,
                generation,
                result,
            });
        }
        Command::EditContent { id, generation } => {
            let result = worker
                .history
                .item(id)
                .and_then(|item| {
                    let kind = item.kind().context("该类型记录不支持文本编辑")?;
                    anyhow::ensure!(kind.is_text_like(), "该类型记录不支持文本编辑");
                    let text = item.text_content.context("记录没有可编辑的纯文本")?;
                    Ok(if kind.is_rich() {
                        clipboard_core::PreviewContent::RichText(text)
                    } else {
                        clipboard_core::PreviewContent::Text(text)
                    })
                })
                .map_err(|error| error.to_string());
            return worker.send_event(Event::Preview {
                id,
                generation,
                result,
            });
        }
        Command::EditText {
            id,
            expected_hash,
            new_text,
            generation,
        } => {
            let result = worker
                .history
                .edit_text(id, &expected_hash, &new_text, &worker.images_dir)
                .map_err(|error| error.to_string());
            if matches!(&result, Ok(Some(_))) {
                worker.snapshot()?;
            }
            worker.send_event(Event::TextEdited {
                id,
                generation,
                result,
            })?;
            return Ok(());
        }
        Command::Delete(id) => {
            let outcome = worker.history.delete_with_media(id, &worker.images_dir)?;
            let refresh = worker.snapshot().context("记录已删除，但列表刷新失败");
            worker.send_event(Event::ItemDeleted { id, outcome })?;
            if let Err(error) = refresh {
                worker.send_event(Event::BackgroundError(error.to_string()))?;
            }
            return Ok(());
        }
        Command::DeleteBatch {
            ids,
            group_id,
            generation,
        } => return worker.handle_delete_batch(ids, group_id, generation),
        Command::ClearHistory {
            group_id,
            generation,
        } => return worker.handle_clear_history(group_id, generation),
        Command::ClearAllHistory => return worker.handle_clear_all(),
        Command::ToggleFavorite(id) => {
            worker.history.toggle_favorite(id)?;
        }
        Command::SetFavorite { id, favorite } => {
            if !worker.history.set_favorite(id, favorite)? {
                return Ok(());
            }
            let message = if favorite {
                "已添加到收藏"
            } else {
                "已取消收藏"
            };
            worker.send_event(Event::Status(message.into()))?;
        }
        Command::TogglePin { id, favorite_only } => {
            worker.history.toggle_pin(id, favorite_only)?;
        }
        Command::BumpToTop(id) => {
            worker.history.bump_to_top(id)?;
        }
        Command::ResolveQuickPaste {
            request_id,
            slot,
            favorite,
            group_id,
        } => {
            let result = worker
                .history
                .quick_paste_item_id(slot, favorite, group_id)
                .map_err(|error| error.to_string())
                .and_then(|item| item.ok_or_else(|| format!("槽位 {slot} 没有可用的历史记录")));
            worker.send_event(Event::QuickPasteResolved { request_id, result })?;
            return Ok(());
        }
        Command::Reorder {
            from,
            to,
            after,
            favorite_only,
            group_id,
            generation,
        } => {
            return worker.handle_reorder(from, to, after, favorite_only, group_id, generation);
        }
        Command::CreateGroup(name) => return worker.handle_create_group(name),
        Command::ReorderGroup { from, to, after } => {
            return worker.handle_reorder_group(from, to, after);
        }
        Command::RenameGroup { id, name } => return worker.handle_rename_group(id, name),
        Command::DeleteGroup { id, generation } => {
            return worker.handle_delete_group(id, generation);
        }
        Command::MoveToGroup {
            id,
            source_group_id,
            target_group_id,
            generation,
        } => {
            return worker.handle_move_to_group(id, source_group_id, target_group_id, generation);
        }
        _ => unreachable!("history command routed incorrectly"),
    }
    worker.snapshot()
}

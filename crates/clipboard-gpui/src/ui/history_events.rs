use super::*;

pub(super) struct HistorySnapshot {
    pub(super) items: Vec<DbClipboardItem>,
    pub(super) total: i64,
    pub(super) offset: usize,
    pub(super) structural: bool,
    pub(super) generation: u64,
    pub(super) all_page: Option<(Vec<DbClipboardItem>, i64)>,
}

impl HistorySnapshot {
    fn apply(self, history: &mut HistoryState) -> bool {
        let applied = history.apply(
            self.items,
            self.total,
            self.offset,
            self.structural,
            self.generation,
        );
        if let Some((items, total)) = self.all_page {
            history.remember_all_page(items, total, self.generation);
        }
        applied
    }
}

enum HistoryAnchor {
    Bottom,
    Row(usize, Pixels),
}

impl HistoryAnchor {
    fn capture(offsets: &[Pixels], y: Pixels, viewport: Pixels) -> Self {
        // End can reach the bottom while the last page still contains placeholders.
        // GPUI rounds the scroll limit to hundredths of a logical pixel.
        if y < px(0.)
            && viewport > px(0.)
            && offsets
                .last()
                .is_some_and(|end| *end + y <= viewport + px(0.01))
        {
            return Self::Bottom;
        }
        let (index, partial) = history_top_row(offsets, y);
        Self::Row(index, partial)
    }

    fn restore(self, offsets: &[Pixels], viewport: Pixels) -> Pixels {
        let limit = (offsets.last().copied().unwrap_or_default() - viewport).max(px(0.));
        let Self::Row(index, partial) = self else {
            return -limit;
        };
        let index = index.min(offsets.len().saturating_sub(2));
        let top = offsets[index];
        let bottom = offsets.get(index + 1).copied().unwrap_or(top);
        -(top + partial.min((bottom - top - px(1.)).max(px(0.)))).min(limit)
    }
}

/// Keep the authoritative reset and subsequent wanted pages in delivery order
/// while the native drag holds its source row and geometry stable.
#[derive(Default)]
pub(super) struct DeferredSnapshots(Vec<HistorySnapshot>);

impl DeferredSnapshots {
    pub(super) fn has_page(&self, offset: usize, generation: u64) -> bool {
        self.0
            .iter()
            .any(|page| page.offset == offset && page.generation == generation)
    }

    fn push(&mut self, snapshot: HistorySnapshot, wants_page: impl Fn(usize) -> bool) {
        self.0.retain(|old| {
            !snapshot.structural
                && old.generation == snapshot.generation
                && (old.structural || (wants_page(old.offset) && old.offset != snapshot.offset))
        });
        if snapshot.structural || wants_page(snapshot.offset) {
            self.0.push(snapshot);
        }
    }

    fn apply(&mut self, history: &mut HistoryState) -> bool {
        let mut changed = false;
        for page in self.0.drain(..) {
            changed |= page.apply(history);
        }
        changed
    }
}

impl ClipboardView {
    /// 以下 `apply_*` 为 `apply_event` 按事件域拆分的处理函数；
    /// 返回 `false` 表示该事件在此提前结束（跳过末尾的确认弹窗同步）。
    pub(super) fn apply_groups(&mut self, groups: Vec<Group>, cx: &mut Context<Self>) -> bool {
        if self.history.group_id().is_some()
            && !groups
                .iter()
                .any(|group| Some(group.id) == self.history.group_id())
        {
            self.release_history_drag(cx);
            self.reset_selection();
            if let Some(reload) = self.history.set_group(None) {
                self.scroll_to_top();
                self.arm_history_query(reload, false, cx);
            }
        }
        self.groups = groups;
        true
    }

    pub(super) fn apply_group_reordered(&mut self, result: Result<(), String>) -> bool {
        self.group_reorder_pending = false;
        match result {
            Ok(()) => {
                self.is_error = false;
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(self.language, "分组排序失败", "Failed to reorder groups")
                ));
                self.is_error = true;
            }
        }
        true
    }

    pub(super) fn apply_group_created(
        &mut self,
        result: Result<Group, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.apply_group_saved(result, false, window, cx)
    }

    pub(super) fn apply_group_renamed(
        &mut self,
        result: Result<Group, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.apply_group_saved(result, true, window, cx)
    }

    /// 创建与重命名共用同一套对话框收尾流程，仅焦点处理不同。
    fn apply_group_saved(
        &mut self,
        result: Result<Group, String>,
        renamed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.group_save_pending = false;
        match result {
            Ok(group) => {
                self.group_editor_open = false;
                self.group_rename_id = None;
                self.group_edit_error = None;
                window.close_dialog(cx);
                self.group_name_input
                    .update(cx, |input, cx| input.set_value("", window, cx));
                if renamed {
                    window.focus(&self.list_focus, cx);
                } else {
                    self.select_group(Some(group.id), window, cx);
                }
                self.is_error = false;
            }
            Err(error) => {
                let failure = if renamed {
                    ("重命名分组失败", "Failed to rename group")
                } else {
                    ("创建分组失败", "Failed to create group")
                };
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(self.language, failure.0, failure.1)
                ));
                self.is_error = true;
                self.group_edit_error = Some(self.message.clone());
                window.refresh();
            }
        }
        true
    }

    pub(super) fn apply_group_deleted(
        &mut self,
        result: Result<usize, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.group_delete_pending = false;
        if matches!(self.confirmation, Some(HistoryConfirmation::Group(_))) {
            self.close_history_confirmation(window, cx);
        }
        match result {
            Ok(_) => {
                // 编辑弹窗内嵌的删除确认走同一结果：成功一并收掉编辑弹窗。
                if self.group_editor_open && self.group_editor_confirming_delete {
                    self.group_editor_open = false;
                    self.group_editor_confirming_delete = false;
                    self.group_rename_id = None;
                    self.group_edit_error = None;
                    self.group_name_input
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    window.close_dialog(cx);
                }
                window.focus(&self.list_focus, cx);
                self.is_error = false;
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(self.language, "删除分组失败", "Failed to delete group")
                ));
                self.is_error = true;
                // 内嵌确认态保留并把错误回填到弹窗。
                if self.group_editor_open && self.group_editor_confirming_delete {
                    self.group_edit_error = Some(self.message.clone());
                    window.refresh();
                }
            }
        }
        true
    }

    pub(super) fn apply_item_deleted(
        &mut self,
        id: i64,
        outcome: clipboard_core::DeletionOutcome,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.external_drag.is_some() {
            // Preserve frozen rows until the drag session releases its source.
            self.drag_deleted_ids.insert(id);
        } else if self.history.apply_deleted(id) {
            self.reconcile_history_rows(cx);
        }
        self.report_deletion(outcome, cx);
        true
    }

    fn report_deletion(&mut self, outcome: clipboard_core::DeletionOutcome, cx: &App) {
        self.is_error = outcome.cleanup_warning.is_some();
        if let Some(warning) = outcome.cleanup_warning {
            self.set_feedback_message(format!(
                "{}: {warning}",
                tr(
                    self.language,
                    "部分附件未能回收",
                    "Some attachments could not be removed",
                )
            ));
        } else if outcome.deleted > 0 {
            Notice::Deletion
                .show_desktop_notice(tr(self.language, "已删除历史记录", "History deleted"), cx);
        }
    }

    pub(super) fn apply_history_cleared(
        &mut self,
        result: Result<clipboard_core::DeletionOutcome, String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match result {
            Ok(outcome) => self.report_deletion(outcome, cx),
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(self.language, "清理历史失败", "Failed to clear history")
                ));
                self.is_error = true;
            }
        }
        true
    }

    pub(super) fn apply_all_history_cleared(
        &mut self,
        result: Result<clipboard_core::DeletionOutcome, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.clear_all_pending = false;
        match result {
            Ok(outcome) => {
                self.reset_selection();
                self.group_move_id = None;
                self.report_deletion(outcome, cx);
                self.clear_all_error = None;
                if let Some(handle) = self.settings_window {
                    cx.spawn(async move |_, cx| {
                        cx.update(|cx| {
                            let _ = handle.update(cx, |_, window, cx| window.close_dialog(cx));
                        });
                    })
                    .detach();
                }
                self.refresh_daily_counts(cx);
                self.refresh_data_size(cx);
                window.focus(&self.list_focus, cx);
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "删除全部历史失败",
                        "Failed to delete all history"
                    )
                ));
                self.is_error = true;
                self.clear_all_error = Some(self.message.clone());
                cx.refresh_windows();
            }
        }
        true
    }

    pub(super) fn apply_batch_deleted(
        &mut self,
        result: Result<clipboard_core::DeletionOutcome, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.batch_pending = false;
        if self.confirmation == Some(HistoryConfirmation::Selection) {
            self.close_history_confirmation(window, cx);
        }
        match result {
            Ok(outcome) => {
                self.reset_selection();
                self.report_deletion(outcome, cx);
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "批量删除失败",
                        "Failed to delete selected items"
                    )
                ));
                self.is_error = true;
            }
        }
        true
    }

    pub(super) fn apply_item_moved(&mut self, result: Result<(), String>) -> bool {
        self.group_move_pending = false;
        match result {
            Ok(()) => {
                self.group_move_id = None;
                self.is_error = false;
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(self.language, "移动分组失败", "Failed to move item")
                ));
                self.is_error = true;
            }
        }
        true
    }

    pub(super) fn apply_snapshot(
        &mut self,
        snapshot: HistorySnapshot,
        cx: &mut Context<Self>,
    ) -> bool {
        if snapshot.generation != self.history.generation {
            if snapshot.structural && self.history.favorite_only() {
                self.history.invalidate_all_view();
            }
            return true;
        }
        if snapshot.structural {
            self.request_history_sources(cx);
            self.pending_pages.clear();
        } else {
            self.retire_history_pages(snapshot.offset, snapshot.items.len());
        }
        if self.external_drag.is_some() && !self.history.loading {
            self.drag_snapshots
                .push(snapshot, |offset| self.history.items.wants_page(offset));
            return true;
        }
        if snapshot.apply(&mut self.history) {
            self.history_snapshot_applied(cx);
        }
        true
    }

    /// A worker reply and an immediately restored view both need matching geometry
    /// and card assets before the list renders.
    pub(super) fn history_snapshot_applied(&mut self, cx: &mut Context<Self>) {
        if self.scroll_to_top_generation.take() == Some(self.history.generation) {
            self.scroll_to_top();
        }
        if self.history_reply_missed {
            self.history_reply_missed = false;
            self.is_error = false;
            self.message.clear();
            self.feedback_pending = false;
        }
        self.row_search = self.history_search.clone();
        self.reconcile_history_rows(cx);
        self.finish_locate();
    }

    pub(super) fn finish_drag_updates(&mut self, cx: &mut Context<Self>) {
        let applied = self.drag_snapshots.apply(&mut self.history);
        let mut deleted = false;
        for id in self.drag_deleted_ids.drain() {
            deleted |= self.history.apply_deleted(id);
        }
        let inline_resized = self.translation.flush_inline_layout();
        if applied {
            self.history_snapshot_applied(cx);
        } else if deleted {
            self.reconcile_history_rows(cx);
        } else if inline_resized {
            self.rebuild_rows_keeping_scroll();
        }
    }

    pub(super) fn rebuild_rows_keeping_scroll(&mut self) {
        let viewport = self.scroll.bounds().size.height;
        let anchor = HistoryAnchor::capture(&self.row_offsets, self.scroll.offset().y, viewport);
        self.rebuild_row_layout();
        self.scroll
            .set_offset(point(px(0.), anchor.restore(&self.row_offsets, viewport)));
    }

    fn reconcile_history_rows(&mut self, cx: &mut Context<Self>) {
        self.rebuild_rows_keeping_scroll();
        if self
            .hover_preview
            .id
            .is_some_and(|id| self.history.item_index(id).is_none())
        {
            self.close_hover_preview("history_reconciled", cx);
        }
        self.refresh_file_card_info(cx);
        self.sync_image_assets(cx);
        if !self.selected_ids.is_empty() || self.selection_anchor.is_some() {
            let known: HashSet<_> = self
                .history
                .items
                .known_ids()
                .filter(|id| self.selected_ids.contains(id) || self.selection_anchor == Some(*id))
                .collect();
            self.selected_ids.retain(|id| known.contains(id));
            self.selection_anchor = self.selection_anchor.filter(|id| known.contains(id));
        }
        if !self.group_move_pending
            && self
                .group_move_id
                .is_some_and(|id| self.history.item_index(id).is_none())
        {
            self.group_move_id = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DbClipboardItem, DeferredSnapshots, HistoryAnchor, HistorySnapshot, HistoryState, px,
    };
    use clipboard_core::{HISTORY_PAGE_ROWS, History};

    #[test]
    fn end_follows_measured_rows_but_scrolling_away_releases_the_bottom() {
        let viewport = px(160.);
        let placeholders = [px(0.), px(80.), px(160.), px(240.)];
        let measured = [px(0.), px(120.), px(280.), px(400.)];
        let end = HistoryAnchor::capture(&placeholders, px(-80.), viewport);
        assert_eq!(end.restore(&measured, viewport), px(-240.));

        let away = HistoryAnchor::capture(&measured, px(-145.), viewport);
        let resized = [px(0.), px(100.), px(250.), px(360.)];
        assert_eq!(away.restore(&resized, viewport), px(-125.));
        let short = HistoryAnchor::capture(&placeholders[..3], px(0.), viewport);
        assert_eq!(short.restore(&measured, viewport), px(0.));
    }

    #[test]
    fn drag_release_replays_only_pages_after_the_latest_reset_at_their_absolute_offsets() {
        let dir = tempfile::tempdir().unwrap();
        let db = History::open(dir.path().join("clipboard.db")).unwrap();
        let row = db.item(db.capture("row").unwrap().unwrap()).unwrap();
        let page = HISTORY_PAGE_ROWS;
        let snapshot = |id, offset, structural| HistorySnapshot {
            items: vec![DbClipboardItem { id, ..row.clone() }],
            total: (4 * page) as i64,
            offset,
            structural,
            generation: 0,
            all_page: None,
        };
        let mut history = HistoryState::default();
        assert!(snapshot(1, 0, true).apply(&mut history));
        let mut queue = DeferredSnapshots::default();
        queue.push(snapshot(2, page, false), |_| true);
        assert!(queue.apply(&mut history));
        assert_eq!(history.item_index(1), Some(0));
        assert_eq!(history.item_index(2), Some(page));

        queue.push(snapshot(3, 3 * page, false), |_| true);
        queue.push(snapshot(4, 0, true), |_| true);
        queue.push(snapshot(5, 2 * page, false), |_| true);
        queue.push(snapshot(6, page, false), |_| true);
        assert!(!queue.has_page(3 * page, 0));
        assert!(queue.has_page(2 * page, 0));
        assert!(queue.apply(&mut history));
        assert_eq!(
            history.items.known_rows().collect::<Vec<_>>(),
            [(0, 4), (page, 6), (2 * page, 5)]
        );
        assert!(!queue.apply(&mut history));
    }
}

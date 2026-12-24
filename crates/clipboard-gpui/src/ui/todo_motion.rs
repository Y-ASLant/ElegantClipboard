use super::*;
use std::collections::HashMap;

impl ClipboardView {
    /// Snapshot the complete item slot, including a section header when present.
    pub(super) fn capture_todo_positions(&self, cx: &App) -> Option<HashMap<i64, Pixels>> {
        let layout = self.todo_layout.borrow();
        if cx.reduce_motion() || layout.ids.is_empty() || !layout.has_current_filter() {
            return None;
        }
        let scroll = self.todo_scroll.offset().y;
        let progress = self
            .drag_motion
            .started
            .map_or(1., |_| self.drag_motion.progress.get());
        Some(
            layout
                .ids
                .iter()
                .copied()
                .enumerate()
                .map(|(index, id)| {
                    let (from, to) = self.drag_motion.offsets(index, &layout.drag_offsets);
                    let offset = if self
                        .drag_motion
                        .to
                        .is_some_and(|shift| shift.source == index)
                    {
                        to // The dragged card was hidden; let it appear directly at its destination.
                    } else {
                        from + (to - from) * progress
                    };
                    (id, layout.card_top(index) + scroll + px(offset))
                })
                .collect(),
        )
    }

    pub(super) fn start_todo_slide(
        &mut self,
        before: HashMap<i64, Pixels>,
        cx: &mut Context<Self>,
    ) {
        let layout = self.todo_layout.borrow();
        if before.len() != layout.ids.len() || !layout.ids.iter().all(|id| before.contains_key(id))
        {
            self.todo_move_offsets.clear();
            return;
        }
        let scroll = self.todo_scroll.offset().y;
        let offsets: HashMap<_, _> = layout
            .ids
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(index, id)| {
                let offset = before[&id] - layout.card_top(index) - scroll;
                (offset != px(0.)).then_some((id, f32::from(offset)))
            })
            .collect();
        drop(layout);
        if offsets.is_empty() {
            return;
        }
        self.todo_motion_revision = self.todo_motion_revision.wrapping_add(1);
        let revision = self.todo_motion_revision;
        self.todo_move_offsets = offsets;
        self.todo_motion_task = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(visual::DRAG_MOTION_DURATION)
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.todo_motion_revision == revision {
                    this.todo_move_offsets.clear();
                    this.list_surface.update(cx, |_, cx| cx.notify());
                }
            });
        }));
    }
}

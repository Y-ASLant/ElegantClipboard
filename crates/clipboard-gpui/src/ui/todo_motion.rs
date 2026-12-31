use super::*;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum TodoMove {
    Row(f32),
    Card(f32),
}

pub(super) struct TodoPositions {
    tops: HashMap<i64, Pixels>,
    section_heads: [Option<i64>; 2],
    reorder: bool,
}

impl TodoPositions {
    pub(super) fn capture(
        layout: &todo_layout::TodoListLayout,
        scroll: Pixels,
        drag: Option<&DragMotionState>,
    ) -> Self {
        let progress = drag
            .filter(|drag| drag.started.is_some())
            .map_or(1., |drag| drag.progress.get());
        let tops = layout
            .ids
            .iter()
            .copied()
            .enumerate()
            .map(|(index, id)| {
                let Some(drag) = drag else {
                    return (id, layout.offsets[index] + scroll);
                };
                // Dragging never crosses a section, so its header stays fixed.
                let (from, to) = drag.offsets(index, &layout.drag_offsets);
                let offset = if drag.to.is_some_and(|shift| shift.source == index) {
                    to // The hidden source appears directly at its destination.
                } else {
                    from + (to - from) * progress
                };
                (id, layout.drag_offsets[index] + scroll + px(offset))
            })
            .collect();
        Self {
            tops,
            section_heads: layout.section_heads(),
            reorder: drag.is_some(),
        }
    }

    pub(super) fn offsets(
        mut self,
        layout: &todo_layout::TodoListLayout,
        scroll: Pixels,
    ) -> HashMap<i64, TodoMove> {
        if self.tops.len() != layout.ids.len() {
            return HashMap::new();
        }
        // A surviving header can change owners. Keep both cards at their
        // painted positions while translating each new row as a unit.
        if !self.reorder {
            for (old, new) in self.section_heads.into_iter().zip(layout.section_heads()) {
                if let (Some(old), Some(new)) = (old, new)
                    && old != new
                    && let [Some(from), Some(to)] = self.tops.get_disjoint_mut([&old, &new])
                {
                    *from += px(todo_layout::SECTION_HEIGHT);
                    *to -= px(todo_layout::SECTION_HEIGHT);
                }
            }
        }
        let mut offsets = HashMap::new();
        for (index, &id) in layout.ids.iter().enumerate() {
            let Some(&before) = self.tops.get(&id) else {
                return HashMap::new();
            };
            let top = if self.reorder {
                layout.drag_offsets[index]
            } else {
                layout.offsets[index]
            };
            let offset = f32::from(before - (top + scroll));
            if offset != 0. {
                let movement = if self.reorder {
                    TodoMove::Card(offset)
                } else {
                    TodoMove::Row(offset)
                };
                offsets.insert(id, movement);
            }
        }
        offsets
    }
}

impl ClipboardView {
    pub(super) fn capture_todo_positions(&self, cx: &App) -> Option<TodoPositions> {
        let layout = self.todo_layout.borrow();
        if cx.reduce_motion() || layout.ids.is_empty() || !layout.has_current_filter() {
            return None;
        }
        Some(TodoPositions::capture(
            &layout,
            self.todo_scroll.offset().y,
            self.todo_reorder_pending.then_some(&self.drag_motion),
        ))
    }

    pub(super) fn start_todo_slide(&mut self, before: TodoPositions, cx: &mut Context<Self>) {
        self.todo_move_offsets =
            before.offsets(&self.todo_layout.borrow(), self.todo_scroll.offset().y);
        if self.todo_move_offsets.is_empty() {
            return;
        }
        self.todo_motion_revision = self.todo_motion_revision.wrapping_add(1);
        let revision = self.todo_motion_revision;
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

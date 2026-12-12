use super::todo_card::TodoDragSnapshot;
use super::*;

#[derive(Clone)]
pub(super) struct TodoDrag {
    pub id: i64,
    pub snapshot: TodoDragSnapshot,
    pub size: Rc<Cell<gpui_kit::Size<Pixels>>>,
    pub native_preview: bool,
}

impl TodoDrag {
    pub(super) fn render_card(&self, cx: &App) -> AnyElement {
        drag_visual::drag_card(self.size.get(), self.snapshot.layout.density, cx)
            .child(self.snapshot.drag_surface(self.id, cx))
            .into_any_element()
    }
}

impl Render for TodoDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.native_preview {
            div().into_any_element()
        } else {
            self.render_card(cx)
        }
    }
}

impl ClipboardView {
    pub(super) fn valid_todo_drag(&self, drag: &TodoDrag, _cx: &App) -> bool {
        !self.todos_pending
            && !self.todo_reorder_pending
            && self.todos_open
            && self.todo_layout.borrow().has_current_filter()
            && self.todo_layout.borrow().indexes.contains_key(&drag.id)
    }

    pub(super) fn todo_drag_target(
        &mut self,
        drag: &TodoDrag,
        list_top: Pixels,
        pointer_y: Pixels,
        _cx: &App,
    ) -> Option<DropTarget> {
        let layout = self.todo_layout.borrow();
        if !layout.has_current_filter() {
            return None;
        }
        let source = *layout.indexes.get(&drag.id)?;
        let content_y = pointer_y - list_top - self.todo_scroll.offset().y;
        let rows = layout.reorder_range(source)?;
        let section_top = layout.card_top(rows.start);
        if content_y < section_top || content_y >= layout.offsets[rows.end] {
            self.drag_motion.hovered = None;
            return None;
        }
        let drag_y = content_y - section_top + layout.drag_offsets[rows.start];
        self.drag_motion.hover_target(
            source,
            |index| layout.ids.get(index).map(|&id| (id, rows.contains(&index))),
            &layout.drag_offsets,
            drag_y,
            self.todo_drop_target,
        )
    }

    pub(super) fn scroll_todo_drag(&mut self, cx: &mut Context<Self>) {
        self.list_smooth_scroll.reset();
        let current = self.todo_scroll.offset();
        let layout = self.todo_layout.borrow();
        let height = self
            .todo_drag_source_id()
            .and_then(|id| layout.indexes.get(&id).copied())
            .map(|index| layout.drag_offsets[index + 1] - layout.drag_offsets[index])
            .unwrap_or_else(|| self.memo_card_layout().estimated_row_height());
        let step = height * f32::from(self.card_drag_direction);
        drop(layout);
        let y = (current.y - step).clamp(-self.todo_scroll.max_offset().y, px(0.));
        if y != current.y {
            self.todo_scroll.set_offset(point(current.x, y));
            self.list_surface.update(cx, |_, cx| cx.notify());
        }
    }

    pub(super) fn drop_todo(&mut self, drag: &TodoDrag, cx: &mut Context<Self>) {
        let Some(target) = self
            .todo_drop_target
            .take()
            .filter(|target| target.id != drag.id)
        else {
            cx.notify();
            return;
        };
        if !self.valid_todo_drag(drag, cx) {
            self.set_feedback_message(
                tr(
                    self.language,
                    "待办列表已变化，请重新拖动",
                    "The TODO list changed; drag again.",
                )
                .into(),
            );
            self.is_error = true;
            cx.notify();
            return;
        }
        if self.send(
            Command::ReorderTodo {
                from: drag.id,
                to: target.id,
                after: target.after,
            },
            cx,
        ) {
            let layout = self.todo_layout.borrow();
            self.drag_motion.update(
                Some((drag.id, target)),
                |id| layout.indexes.get(&id).copied(),
                &layout.drag_offsets,
            );
            drop(layout);
            self.todo_reorder_pending = true;
            self.todo_drop_target = Some(target);
        }
        cx.notify();
    }
}

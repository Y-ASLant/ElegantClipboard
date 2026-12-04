use super::*;

impl ClipboardView {
    pub(super) fn focus_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub(super) fn passive_search_caret(&self) -> impl IntoElement + use<> {
        let search = self.search.clone();
        canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                if window.is_window_active() {
                    return;
                }
                let input = search.read(cx);
                if !input.focus_handle(cx).is_focused(window) || !input.selected_range().is_empty()
                {
                    return;
                }
                // Kit hides its native caret when the panel deliberately leaves OS focus elsewhere.
                let Some(geometry) = input.prepaint_caret_geometry() else {
                    return;
                };
                let mut caret = geometry.cursor_bounds();
                caret.origin.x = window.pixel_snap_point(caret.origin).x;
                let caret = caret.intersect(&geometry.input_bounds());
                if caret.size.width > px(0.) && caret.size.height > px(0.) {
                    window.paint_quad(fill(caret, cx.theme().caret));
                }
            },
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn handle_search_input(
        &mut self,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            self.todo_layout.borrow_mut().invalidate_filter();
        }
        if self.todos_open && matches!(event, InputEvent::Change) {
            self.close_memo_preview(cx);
            self.sync_todo_layout(window, cx);
            cx.notify();
            return;
        }
        // Enter on the kept search text leaves the located view and searches again.
        let resume = self.located.is_some()
            && !self.todos_open
            && matches!(event, InputEvent::PressEnter { .. });
        if matches!(event, InputEvent::Change) || resume {
            self.located = None;
            self.locate_id = None;
            self.cancel_sequence(cx);
            self.close_hover_preview("search_changed", cx);
            self.reset_selection();
            self.sync_confirmation_dialog(window, cx);
            self.release_history_drag(cx);
            let reload = self.history.begin_search();
            self.scroll_to_top();
            self.arm_history_query(reload, true, cx);
            cx.notify();
        } else if matches!(event, InputEvent::PressEnter { .. })
            && !self.todos_open
            && !self.batch_mode
            && let Some(id) = self.history.selected
        {
            // Same path as list Enter / card click: paste when a target exists.
            self.activate_row(id, false, window, cx);
        }
    }
}

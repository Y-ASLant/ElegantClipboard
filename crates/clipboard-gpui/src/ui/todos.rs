use super::category_tabs::ToolbarTab;
use super::history_scroll_top::FloatingAction;
use super::todo_drag::TodoDrag;
use super::*;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::menu::PopupMenuItem;

impl ClipboardView {
    pub(super) fn select_toolbar_tab(
        &mut self,
        tab: ToolbarTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match tab {
            ToolbarTab::Todos => self.open_todos(window, cx),
            ToolbarTab::Category(filter) => self.select_category(filter, window, cx),
        }
    }

    pub(super) fn open_todos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.todo_preference.value.enabled
            || self.todos_open
            || self.group_delete_pending
            || self.group_reorder_pending
        {
            return;
        }
        self.release_history_drag(cx);
        self.drag_motion = DragMotionState::default();
        self.cancel_sequence(cx);
        self.close_hover_preview("todos", cx);
        self.close_history_confirmation(window, cx);
        self.group_move_id = None;
        if self.located.take().is_some() && !self.search.read(cx).value().is_empty() {
            self.history.invalidate_all_view();
        }
        self.locate_id = None;
        self.located_matches.clear();
        self.reset_selection();
        if self.batch_mode {
            self.exit_batch_mode(cx);
        }
        self.todos_open = true;
        self.selected_todo = None;
        self.sync_search_prompt(window, cx);
        self.sync_todo_layout(window, cx);
        self.scroll_to_top();
        self.load_todos(cx);
        cx.notify();
    }

    pub(super) fn load_todos(&mut self, cx: &mut Context<Self>) {
        if !self.todo_mutation_pending() && self.send(Command::ListTodos, cx) {
            self.todos_pending = true;
            cx.notify();
        }
    }
    pub(super) fn sync_search_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = if self.todos_open {
            tr(self.language, "搜索待办", "Search TODOs")
        } else {
            tr(self.language, "搜索剪贴板历史", "Search history")
        };
        self.search.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx)
        });
    }

    pub(super) fn select_todo(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.selected_todo == Some(id) {
            return;
        }
        self.selected_todo = Some(id);
        cx.notify();
    }

    pub(super) fn select_adjacent_todo(
        &mut self,
        direction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_todo_layout(window, cx);
        let layout = self.todo_layout.borrow();
        let current = layout.selected_index(self.selected_todo);
        if direction < 0 && current.unwrap_or(0) == 0 {
            drop(layout);
            self.search
                .update(cx, |search, cx| search.focus(window, cx));
            return;
        }
        let next = current.map_or(0, |index| index.saturating_add_signed(direction));
        let next = next.min(layout.ids.len().saturating_sub(1));
        let Some(&id) = layout.ids.get(next) else {
            return;
        };
        drop(layout);
        self.selected_todo = Some(id);
        self.todo_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn edit_selected_todo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.todo_mutation_pending()
            && let Some(id) = self.selected_todo
        {
            self.open_todo_editor(Some(id), window, cx);
        }
    }

    pub(super) fn remove_todo(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.todo_draft == Some(todo_editor::TodoDraft::Edit(id)) {
            let message = self.editor_draft_blocker(cx).unwrap_or_else(|| {
                tr(
                    self.language,
                    "请先关闭待办编辑器，然后重试。",
                    "Close the TODO editor, then try again.",
                )
            });
            self.reveal_editor(message, cx);
            return;
        }
        if !self.todo_mutation_pending() && self.send(Command::DeleteTodo(id), cx) {
            self.todos_pending = true;
            cx.notify();
        }
    }

    fn remove_selected_todo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.todos_open || self.todo_mutation_pending() {
            return;
        }
        self.sync_todo_layout(window, cx);
        let id = {
            let layout = self.todo_layout.borrow();
            layout
                .selected_index(self.selected_todo)
                .map(|index| layout.ids[index])
        };
        if let Some(id) = id {
            self.remove_todo(id, cx);
        }
    }

    pub(super) fn open_todo_menu(
        entity: Entity<Self>,
        id: i64,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (pending, editor_unavailable, pinned, language, main) =
            entity.update(cx, |view, cx| {
                view.selected_todo = Some(id);
                cx.notify();
                (
                    view.todo_mutation_pending(),
                    view.todo_editor_unavailable(),
                    view.todos.iter().any(|todo| todo.id == id && todo.pinned),
                    view.language,
                    view.main_window,
                )
            });
        menu_window::HistoryMenuWindow::open(
            position,
            window,
            cx,
            entity.clone(),
            move |menu, _, _| {
                let (pin_icon, pin_label) = todo_pin_action(language, pinned);
                menu.min_w(px(180.))
                    .max_w(px(280.))
                    .item(
                        PopupMenuItem::new(pin_label)
                            .icon(Icon::new(pin_icon).size(px(visual::ICON_SIZE)))
                            .disabled(pending)
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |view, cx| {
                                        view.close_history_menu(cx);
                                        view.set_todo_pinned(id, !pinned, cx);
                                    });
                                }
                            }),
                    )
                    .item(
                        PopupMenuItem::new(tr(language, "编辑", "Edit"))
                            .icon(Icon::new(IconName::FileText).size(px(visual::ICON_SIZE)))
                            .disabled(pending || editor_unavailable)
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    let entity = entity.clone();
                                    cx.defer(move |cx| {
                                        let _ = main.update(cx, |_, window, cx| {
                                            entity.update(cx, |view, cx| {
                                                view.open_todo_editor(Some(id), window, cx);
                                            });
                                        });
                                    });
                                }
                            }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(tr(language, "移除", "Remove"))
                            .icon(
                                Icon::new(gpui_kit::assets::IconName::Trash)
                                    .size(px(visual::ICON_SIZE)),
                            )
                            .disabled(pending)
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |view, cx| view.remove_todo(id, cx));
                                }
                            }),
                    )
            },
        );
    }

    pub(super) fn set_todo_status(&mut self, id: i64, status: TodoStatus, cx: &mut Context<Self>) {
        if !self.todo_mutation_pending() && self.send(Command::SetTodoStatus { id, status }, cx) {
            self.todos_pending = true;
            cx.notify();
        }
    }

    pub(super) fn todo_mutation_pending(&self) -> bool {
        self.todos_pending || self.todo_reorder_pending
    }

    pub(super) fn set_todo_pinned(&mut self, id: i64, pinned: bool, cx: &mut Context<Self>) {
        if !self.todo_mutation_pending() && self.send(Command::SetTodoPinned { id, pinned }, cx) {
            self.todos_pending = true;
            cx.notify();
        }
    }

    pub(super) fn apply_todos(
        &mut self,
        todos: Vec<Todo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut reflow = None;
        if self.todos != todos {
            if let Some(id) = self.memo_preview
                && self
                    .todos
                    .iter()
                    .find(|todo| todo.id == id)
                    .is_some_and(|before| {
                        todos
                            .iter()
                            .find(|todo| todo.id == id)
                            .is_none_or(|after| before.text != after.text)
                    })
            {
                self.close_memo_preview(cx);
            }
            if self.todos_open && self.memo_preview.is_none() {
                reflow = self.capture_todo_positions(cx);
            }
            self.todo_revision = self.todo_revision.wrapping_add(1);
            self.todo_layout
                .borrow_mut()
                .retain_row_heights(&self.todos, &todos);
            self.todos = todos;
        }
        if self.todo_reorder_pending {
            self.drag_motion = DragMotionState::default();
        }
        self.todos_pending = false;
        self.todo_reorder_pending = false;
        self.todo_drop_target = None;
        if self.todos_open {
            self.sync_todo_layout(window, cx);
            if let Some(positions) = reflow {
                self.start_todo_slide(positions, cx);
            }
        }
        self.sync_todo_desk_content(cx);
        true
    }

    pub(super) fn render_todos(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.language;
        let layout = self.todo_layout.borrow();
        let empty = layout.ids.is_empty();
        let has_query = !self.search.read(cx).value().trim().is_empty();
        let measure_index = layout
            .offsets
            .partition_point(|offset| *offset <= -self.todo_scroll.offset().y)
            .saturating_sub(1);
        let sizes = layout.sizes.clone();
        let viewport = self.drag_viewport.clone();
        div()
            .id("todo-list")
            .key_context("TodoList")
            .track_focus(&self.list_focus)
            .on_action(cx.listener(|this, _: &NextTodo, window, cx| {
                this.select_adjacent_todo(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousTodo, window, cx| {
                this.select_adjacent_todo(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &EditSelectedTodo, window, cx| {
                this.edit_selected_todo(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RemoveSelectedTodo, window, cx| {
                this.remove_selected_todo(window, cx);
            }))
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                canvas(
                    move |bounds, _, _| viewport.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<TodoDrag>, _, cx| {
                if this.external_drag.is_none() {
                    let drag = external_drag::CardDrag::Todo(Rc::new(event.drag(cx).clone()));
                    this.update_card_drag_target(&drag, event.event.position, cx);
                }
            }))
            .on_drop(cx.listener(|this, drag: &TodoDrag, _, cx| {
                if this.external_drag.is_none() {
                    this.drop_todo(drag, cx);
                }
            }))
            .child(if empty {
                super::todo_card::todo_empty(
                    if self.todos.is_empty() {
                        tr(language, "还没有待办", "No TODOs yet.")
                    } else if has_query {
                        tr(
                            language,
                            "没有匹配的待办，试试其他关键词。",
                            "No matching TODOs. Try another keyword.",
                        )
                    } else {
                        tr(
                            language,
                            "已完成的待办已隐藏。",
                            "Completed TODOs are hidden.",
                        )
                    },
                    cx,
                )
                .into_any_element()
            } else {
                div()
                    .id("todo-scroll-container")
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        v_virtual_list(
                            cx.entity(),
                            "todo-virtual-list",
                            sizes,
                            |this, visible, window, cx| {
                                let card = this.memo_card_layout();
                                let now = chrono::Local::now().naive_local();
                                visible
                                    .map(|index| {
                                        this.render_todo_item(index, card, now, window, cx)
                                    })
                                    .collect()
                            },
                        )
                        .track_scroll(&self.todo_scroll)
                        .with_item_to_measure_index(measure_index)
                        .size_full(),
                    )
                    .child(
                        div()
                            .id("todo-scrollbar-rail")
                            .absolute()
                            .right_0()
                            .top_0()
                            .bottom_0()
                            .w(px(visual::SCROLLBAR_RAIL_WIDTH))
                            .vertical_scrollbar(&self.todo_scroll),
                    )
                    .into_any_element()
            })
            .child(self.render_floating_action(FloatingAction::AddTodo, cx))
    }
}

pub(super) fn todo_pin_action(
    language: LanguagePreference,
    pinned: bool,
) -> (AssetIconName, &'static str) {
    if pinned {
        (AssetIconName::PinOff, tr(language, "取消置顶", "Unpin"))
    } else {
        (AssetIconName::Pin, tr(language, "置顶", "Pin"))
    }
}

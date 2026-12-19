//! Native window placement for dragged TODOs; the editor owns the content.
use super::content_editor::ContentEditorWindow;
use super::editor_window::editor_title;
use super::todo_editor::{TodoDraft, TodoEditorSource};
use super::*;
use clipboard_core::TodoDeskNote;
use std::time::Duration;

const NOTE_WIDTH: f32 = 420.;
const NOTE_HEIGHT: f32 = 340.;

#[derive(Default)]
pub(super) struct TodoDesk {
    windows: HashMap<i64, OpenDeskNote>,
    opening: HashMap<i64, OpeningDeskNote>,
    next_request: u64,
}

struct OpeningDeskNote {
    request: u64,
    origin: (i32, i32),
    source: TodoEditorSource,
    focus: bool,
    edit: Cell<bool>,
}

struct OpenDeskNote {
    window: AnyWindowHandle,
    editor: WeakEntity<ContentEditorWindow>,
    source: TodoEditorSource,
    origin: (i32, i32),
    move_save: Option<Task<()>>,
}

impl ClipboardView {
    pub(super) fn place_todo_desk_note(&mut self, id: i64, x: i32, y: i32, cx: &mut Context<Self>) {
        if self.send(Command::PlaceTodoDeskNote { id, x, y }, cx)
            && let Some(open) = self.todo_desk.windows.get_mut(&id)
        {
            open.move_save = None;
        }
    }

    pub(super) fn edit_open_todo_desk_note(&self, id: i64, cx: &mut Context<Self>) -> bool {
        if let Some(note) = self.todo_desk.opening.get(&id) {
            note.edit.set(true);
            return true;
        }
        let Some(note) = self.todo_desk.windows.get(&id) else {
            return false;
        };
        let handle = note.window;
        let editor = note.editor.clone();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                if !native_window::is_window_shown(window)
                    || native_window::is_window_minimized(window)
                {
                    native_window::set_window_visible(window, true);
                }
                native_window::raise_front(window);
                native_window::activate_for_input(window);
                let _ = editor.update(cx, |editor, cx| editor.edit_source(window, cx));
            });
        });
        true
    }

    pub(super) fn request_close_todo_desk_note(
        &mut self,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((&id, note)) = self
            .todo_desk
            .windows
            .iter_mut()
            .find(|(_, note)| note.window == window)
        else {
            return false;
        };
        note.move_save = None;
        let _ = self.send(Command::RemoveTodoDeskNote(id), cx);
        true
    }

    fn todo_desk_note_moved(&mut self, id: i64, window: &Window, cx: &mut Context<Self>) {
        let Some(note) = self.todo_desk.windows.get_mut(&id) else {
            return;
        };
        if note.window != window.window_handle()
            || native_window::is_window_minimized(window)
            || !matches!(window.window_bounds(), WindowBounds::Windowed(_))
        {
            return;
        }
        let Some(hwnd) = native_window::window_id(window) else {
            return;
        };
        let Ok(origin) = clipboard_platform::external_drag::window_screen_origin(hwnd) else {
            return;
        };
        if origin == note.origin {
            return;
        }
        note.origin = origin;
        note.move_save = Some(cx.spawn(async move |owner, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let _ = owner.update(cx, |view, cx| {
                if let Some(note) = view.todo_desk.windows.get(&id)
                    && note.origin == origin
                {
                    let _ = view.send(
                        Command::MoveTodoDeskNote {
                            id,
                            x: origin.0,
                            y: origin.1,
                        },
                        cx,
                    );
                }
            });
        }));
    }

    pub(super) fn apply_todo_desk_notes(
        &mut self,
        notes: Vec<TodoDeskNote>,
        placed: Option<i64>,
        cx: &mut Context<Self>,
    ) -> bool {
        let present = |id: &i64| notes.binary_search_by_key(id, |note| note.todo_id).is_ok();
        self.todo_desk.opening.retain(|id, _| present(id));
        self.todo_desk.windows.retain(|id, open| {
            let keep = present(id);
            if !keep {
                let _ = open
                    .window
                    .update(cx, |_, window, _| window.remove_window());
            }
            keep
        });
        for note in notes {
            let id = note.todo_id;
            let focus = placed == Some(id);
            if let Some(open) = self.todo_desk.windows.get_mut(&id) {
                // 摆放回执到达前，用户可能又移动了窗口。保留这次更新的坐标。
                if focus
                    && open.move_save.is_none()
                    && let Some(origin) =
                        place_desk_window(open.window, note.x, note.y, None, true, cx)
                {
                    open.origin = origin;
                }
                continue;
            }
            let source = TodoEditorSource {
                title: note.title.into(),
                text: note.text.into(),
                reminder_at: note.reminder_at,
            };
            if let Some(opening) = self.todo_desk.opening.get_mut(&id) {
                opening.origin = (note.x, note.y);
                opening.source = source;
                opening.focus |= focus;
                continue;
            }
            self.todo_desk.next_request = self.todo_desk.next_request.wrapping_add(1);
            let request = self.todo_desk.next_request;
            self.todo_desk.opening.insert(
                id,
                OpeningDeskNote {
                    request,
                    origin: (note.x, note.y),
                    source: source.clone(),
                    focus,
                    edit: Cell::new(false),
                },
            );
            open_todo_desk_note(id, request, source, self.language, cx);
        }
        true
    }

    pub(super) fn sync_todo_desk_content(&mut self, cx: &mut Context<Self>) {
        if self.todo_desk.windows.is_empty() && self.todo_desk.opening.is_empty() {
            return;
        }
        for todo in &self.todos {
            let (source, window) = if let Some(open) = self.todo_desk.windows.get_mut(&todo.id) {
                (&mut open.source, Some((open.window, &open.editor)))
            } else if let Some(pending) = self.todo_desk.opening.get_mut(&todo.id) {
                (&mut pending.source, None)
            } else {
                continue;
            };
            if source.title.as_ref() == todo.title
                && source.text.as_ref() == todo.text
                && source.reminder_at == todo.reminder_at
            {
                continue;
            }
            *source = TodoEditorSource {
                title: todo.title.as_str().into(),
                text: todo.text.as_str().into(),
                reminder_at: todo.reminder_at,
            };
            if let Some((handle, editor)) = window
                && self.editor_window != Some(handle)
            {
                let source = source.clone();
                let editor = editor.clone();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        let _ = editor
                            .update(cx, |editor, cx| editor.load_desk_source(source, window, cx));
                    });
                });
            }
        }
    }

    pub(super) fn refresh_todo_desk(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme;
        for note in self.todo_desk.windows.values() {
            let _ = note.window.update(cx, |_, window, cx| {
                apply_theme(theme, window, cx);
                let _ = note.editor.update(cx, |_, cx| cx.notify());
            });
        }
    }
}

fn open_todo_desk_note(
    id: i64,
    request: u64,
    source: TodoEditorSource,
    language: LanguagePreference,
    cx: &mut Context<ClipboardView>,
) {
    let draft = TodoDraft::Edit(id);
    let editor_owner = cx.entity();
    let title = editor_title(language, Some(draft));
    let editor_source = source.clone();
    let opening = gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size(px(NOTE_WIDTH), px(NOTE_HEIGHT)),
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..TitleBar::title_bar_options()
            }),
            focus: false,
            show: false,
            is_movable: true,
            window_min_size: Some(size(px(NOTE_WIDTH), px(NOTE_HEIGHT))),
            app_id: Some("com.aslant.ElegantClipboard.todo-desk".into()),
            ..TitleBar::window_options()
        },
        cx,
        move |window, cx| {
            let view = editor_owner.read(cx);
            let theme = view.theme;
            window.set_window_title(editor_title(view.language, Some(draft)));
            apply_theme(theme, window, cx);
            #[cfg(windows)]
            acrylic::init_window_effect(window_effect::active(cx), window, cx);
            cx.new(|cx| {
                let handle = window.window_handle();
                let weak_owner = editor_owner.downgrade();
                cx.on_release(move |_, cx| {
                    let _ = weak_owner.update(cx, |view, _| {
                        let windows = &mut view.todo_desk.windows;
                        if windows.get(&id).is_some_and(|note| note.window == handle) {
                            windows.remove(&id);
                        }
                    });
                })
                .detach();
                let weak_owner = editor_owner.downgrade();
                cx.observe_window_bounds(window, move |_, window, cx| {
                    let _ = weak_owner.update(cx, |view, cx| {
                        view.todo_desk_note_moved(id, window, cx);
                    });
                })
                .detach();
                ContentEditorWindow::new(
                    &editor_owner,
                    Some((draft, editor_source)),
                    true,
                    window,
                    cx,
                )
            })
        },
    );
    cx.spawn(async move |owner, cx| {
        let opened = opening.await;
        cx.update(|cx| {
            let pending = owner.upgrade().and_then(|owner| {
                let pending = owner.update(cx, |view, cx| {
                    let opening = &mut view.todo_desk.opening;
                    if opening.get(&id)?.request != request {
                        return None;
                    }
                    let pending = opening.remove(&id)?;
                    // Other pending builders can still hold the owner after the panel closed.
                    if view.exiting.get() {
                        return None;
                    }
                    view.main_window
                        .downcast::<gpui_kit::base::Root>()?
                        .read(cx)
                        .ok()?;
                    Some(pending)
                })?;
                Some((owner, pending))
            });
            let (handle, editor) = match opened {
                Ok(opened) => opened,
                Err(error) => {
                    tracing::warn!(todo_id = id, ?error, "Could not open a TODO desk note");
                    return;
                }
            };
            let Some((owner, pending)) = pending else {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
                return;
            };
            if source.title != pending.source.title
                || source.text != pending.source.text
                || source.reminder_at != pending.source.reminder_at
            {
                let latest = pending.source.clone();
                let _ = handle.update(cx, |_, window, cx| {
                    editor.update(cx, |editor, cx| editor.load_desk_source(latest, window, cx));
                });
            }
            let (x, y) = pending.origin;
            let Some(origin) = place_desk_window(
                handle,
                x,
                y,
                Some((NOTE_WIDTH, NOTE_HEIGHT)),
                pending.focus,
                cx,
            ) else {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
                return;
            };
            owner.update(cx, |this, cx| {
                this.todo_desk.windows.insert(
                    id,
                    OpenDeskNote {
                        window: handle,
                        editor: editor.downgrade(),
                        source: pending.source,
                        origin,
                        move_save: None,
                    },
                );
                if pending.edit.get() && !this.todo_editor_unavailable() {
                    this.edit_open_todo_desk_note(id, cx);
                }
                cx.notify();
            });
        });
    })
    .detach();
}

fn place_desk_window(
    window: AnyWindowHandle,
    x: i32,
    y: i32,
    client_size: Option<(f32, f32)>,
    focus: bool,
    cx: &mut App,
) -> Option<(i32, i32)> {
    let Some(hwnd) = window
        .update(cx, |_, native, _| native_window::window_id(native))
        .ok()
        .flatten()
    else {
        tracing::warn!("Native TODO note placement is unavailable");
        return None;
    };
    if let Err(error) = clipboard_platform::external_drag::show_window_at(hwnd, x, y, client_size) {
        tracing::warn!(%error, "Could not place TODO note");
        return None;
    }
    if focus {
        let _ = window.update(cx, |_, window, _| {
            native_window::activate_for_input(window);
        });
    }
    Some(clipboard_platform::external_drag::window_screen_origin(hwnd).unwrap_or((x, y)))
}

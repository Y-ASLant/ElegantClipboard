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
    focus_on_open: Option<i64>,
}

struct OpenDeskNote {
    window: AnyWindowHandle,
    editor: Entity<ContentEditorWindow>,
    source: TodoEditorSource,
    status: TodoStatus,
    origin: (i32, i32),
    move_save: Option<Task<()>>,
}

impl TodoDesk {
    pub(super) fn status(&self, id: i64) -> Option<TodoStatus> {
        self.windows.get(&id).map(|note| note.status)
    }
}

impl ClipboardView {
    pub(super) fn place_todo_desk_note(&mut self, id: i64, x: i32, y: i32, cx: &mut Context<Self>) {
        if !self.send(Command::PlaceTodoDeskNote { id, x, y }, cx) {
            return;
        }
        if let Some(open) = self.todo_desk.windows.get_mut(&id) {
            open.move_save = None;
            let window = open.window;
            let owner = cx.weak_entity();
            cx.defer(move |cx| {
                let Some(origin) = place_desk_window(window, x, y, None, true, cx) else {
                    return;
                };
                let _ = owner.update(cx, |view, _| {
                    if let Some(note) = view.todo_desk.windows.get_mut(&id) {
                        note.origin = origin;
                        note.move_save = None;
                    }
                });
            });
        } else {
            self.todo_desk.focus_on_open = Some(id);
        }
    }

    pub(super) fn edit_open_todo_desk_note(&self, id: i64, cx: &mut Context<Self>) -> bool {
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
                editor.update(cx, |editor, cx| editor.edit_source(window, cx));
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
        if native_window::is_window_minimized(window)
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
                        Command::PlaceTodoDeskNote {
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
        cx: &mut Context<Self>,
    ) -> bool {
        let wanted: HashMap<i64, TodoDeskNote> =
            notes.into_iter().map(|note| (note.todo_id, note)).collect();
        let stale: Vec<i64> = self
            .todo_desk
            .windows
            .keys()
            .copied()
            .filter(|id| !wanted.contains_key(id))
            .collect();
        for id in stale {
            self.close_todo_desk_note(id, cx);
        }
        let mut fresh = Vec::new();
        for note in wanted.into_values() {
            if !self.todo_desk.windows.contains_key(&note.todo_id) {
                // A drop opens an interactive window; startup restoration never takes focus.
                let focus = self
                    .todo_desk
                    .focus_on_open
                    .take_if(|id| *id == note.todo_id)
                    .is_some();
                fresh.push((note, focus));
            }
        }
        if !fresh.is_empty() {
            let theme = self.theme;
            let owner = cx.weak_entity();
            cx.defer(move |cx| {
                let Some(owner) = owner.upgrade() else {
                    return;
                };
                for (note, focus) in fresh {
                    open_todo_desk_note(&owner, note, theme, focus, cx);
                }
            });
        }
        true
    }

    pub(super) fn sync_todo_desk_content(&mut self, cx: &mut Context<Self>) {
        if self.todo_desk.windows.is_empty() {
            return;
        }
        for todo in &self.todos {
            let Some(open) = self.todo_desk.windows.get_mut(&todo.id) else {
                continue;
            };
            open.status = todo.status;
            if open.source.title.as_ref() == todo.title
                && open.source.text.as_ref() == todo.text
                && open.source.reminder_at == todo.reminder_at
            {
                continue;
            }
            open.source = TodoEditorSource {
                title: todo.title.as_str().into(),
                text: todo.text.as_str().into(),
                reminder_at: todo.reminder_at,
            };
            if self.editor_window != Some(open.window) {
                let source = open.source.clone();
                let handle = open.window;
                let editor = open.editor.clone();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        editor.update(cx, |editor, cx| editor.load_desk_source(source, window, cx));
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
                note.editor.update(cx, |_, cx| cx.notify());
            });
        }
    }

    fn close_todo_desk_note(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(open) = self.todo_desk.windows.remove(&id) {
            let _ = open
                .window
                .update(cx, |_, window, _| window.remove_window());
        }
    }
}

fn open_todo_desk_note(
    owner: &Entity<ClipboardView>,
    note: TodoDeskNote,
    theme: clipboard_core::preferences::ThemePreference,
    focus: bool,
    cx: &mut App,
) {
    let id = note.todo_id;
    let (x, y) = (note.x, note.y);
    let draft = TodoDraft::Edit(id);
    let title = editor_title(owner.read(cx).language, Some(draft));
    let source = TodoEditorSource {
        title: note.title.into(),
        text: note.text.into(),
        reminder_at: note.reminder_at,
    };
    let editor_owner = owner.clone();
    let editor_source = source.clone();
    let opened = gpui_kit::open_window(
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
            apply_theme(theme, window, cx);
            cx.new(|cx| {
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
    let Ok((handle, editor)) = opened else {
        tracing::warn!("Could not open a TODO desk note");
        return;
    };
    let origin = place_desk_window(handle, x, y, Some((NOTE_WIDTH, NOTE_HEIGHT)), focus, cx)
        .unwrap_or((x, y));
    owner.update(cx, |this, cx| {
        this.todo_desk.windows.insert(
            id,
            OpenDeskNote {
                window: handle,
                editor,
                source,
                status: note.status,
                origin,
                move_save: None,
            },
        );
        cx.notify();
    });
}

fn place_desk_window(
    window: AnyWindowHandle,
    x: i32,
    y: i32,
    client_size: Option<(f32, f32)>,
    focus: bool,
    cx: &mut App,
) -> Option<(i32, i32)> {
    let hwnd = window
        .update(cx, |_, native, _| native_window::window_id(native))
        .ok()
        .flatten()?;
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

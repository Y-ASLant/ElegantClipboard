use super::todo_editor::{TodoDraft, TodoEditorSource};
use super::*;

pub(super) const CONTEXT: &str = "ContentEditor";
const EDITOR_WIDTH: f32 = 640.;
const EDITOR_HEIGHT: f32 = 480.;
const EDITOR_MIN_WIDTH: f32 = 420.;
const EDITOR_MIN_HEIGHT: f32 = 280.;

actions!(content_editor, [SaveContentEditor, CancelContentEditor]);

pub(super) fn bind_keys(cx: &mut App) {
    // Route ordinary keyboard paste through the same action as the native paste menu.
    // Keep BlockEditor's explicit paste-as-plain-text shortcut independent.
    cx.bind_keys([KeyBinding::new(
        if cfg!(target_os = "macos") {
            "cmd-v"
        } else {
            "ctrl-v"
        },
        gpui_kit::component::input::Paste,
        Some("BlockEditor"),
    )]);
    cx.bind_keys([
        KeyBinding::new("escape", CancelContentEditor, Some(CONTEXT)),
        KeyBinding::new("ctrl-enter", SaveContentEditor, Some(CONTEXT)),
        KeyBinding::new("ctrl-s", SaveContentEditor, Some(CONTEXT)),
    ]);
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-enter", SaveContentEditor, Some(CONTEXT)),
        KeyBinding::new("cmd-s", SaveContentEditor, Some(CONTEXT)),
    ]);
}

pub(super) fn editor_title(language: LanguagePreference, todo: Option<TodoDraft>) -> &'static str {
    match todo {
        Some(TodoDraft::New) => tr(language, "添加待办", "Add TODO"),
        Some(TodoDraft::Edit(_)) => tr(language, "编辑待办", "Edit TODO"),
        None => tr(language, "编辑内容", "Edit content"),
    }
}

pub(super) fn save_shortcut_label() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "⌘S"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Ctrl+S"
    }
}

pub(super) fn request_standalone_editor_close(
    owner: &WeakEntity<ClipboardView>,
    window: &mut Window,
    cx: &mut App,
) {
    if owner
        .update(cx, |owner, cx| {
            if owner.editor_window == Some(window.window_handle()) {
                owner.request_editor_close(false, window, cx)
            } else {
                !owner.request_close_todo_desk_note(window.window_handle(), cx)
            }
        })
        .unwrap_or(true)
    {
        window.remove_window();
    }
}

impl ClipboardView {
    pub(super) fn lower_main_for_editor(&mut self, window: &Window) {
        if let Some(level) = native_window::lower_for_editor(window) {
            self.editor_main_level = Some(level);
        }
    }

    pub(super) fn yield_panel_to_active_editor(&mut self, editor: &Window, cx: &mut Context<Self>) {
        if self.editor_main_level.is_some() || self.editor_window != Some(editor.window_handle()) {
            return;
        }
        let _ = self.main_window.update(cx, |_, main, _| {
            if native_window::is_window_shown(main) && !native_window::is_window_minimized(main) {
                self.lower_main_for_editor(main);
            }
        });
        if self.editor_main_level.is_some() {
            // Removing TOPMOST can put the panel first in the normal band.
            native_window::raise_front(editor);
        }
    }

    pub(super) fn restore_main_after_editor(&mut self, cx: &mut Context<Self>) {
        if self.editor_main_level.is_none() {
            return;
        }
        let main = self.main_window;
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, cx| {
                let _ = owner.update(cx, |view, _| {
                    if view.editor_window.is_none()
                        && let Some(level) = view.editor_main_level.take()
                        && native_window::is_window_shown(window)
                        && !native_window::is_window_minimized(window)
                    {
                        native_window::restore_after_editor(window, level);
                    }
                });
            });
        });
    }

    pub(super) fn open_editor_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        todo_source: Option<TodoEditorSource>,
    ) {
        let display_id = window.display(cx).map(|display| display.id());
        let bounds = Bounds::centered(display_id, size(px(EDITOR_WIDTH), px(EDITOR_HEIGHT)), cx);
        let todo = self.todo_draft;
        // Text requests already advance the generation in PreviewState::open.
        // Reopening even the same TODO draft must invalidate its earlier builder.
        if todo.is_some() {
            self.editor.generation = self.editor.generation.wrapping_add(1);
        }
        let generation = self.editor.generation;
        let current = move |view: &ClipboardView| {
            !view.exiting.get()
                && view.editor_window.is_none()
                && view.editor.generation == generation
                && view.todo_draft == todo
                && (todo.is_some() || view.editor_source_hash.is_some())
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: Some(TitlebarOptions {
                title: Some(editor_title(self.language, todo).into()),
                ..TitleBar::title_bar_options()
            }),
            window_min_size: Some(size(px(EDITOR_MIN_WIDTH), px(EDITOR_MIN_HEIGHT))),
            focus: false,
            show: false,
            app_id: Some("com.aslant.ElegantClipboard.editor".into()),
            ..TitleBar::window_options()
        };
        let owner = cx.weak_entity();
        let opening = cx.open_window(options, move |window, cx| {
            // The editor constructor installs its document on the owner. A stale
            // request must close without ever constructing that editor.
            let Some(owner) = owner.upgrade().filter(|owner| current(owner.read(cx))) else {
                window.remove_window();
                let empty = cx.new(|_| gpui_kit::Empty);
                return cx.new(|cx| gpui_kit::base::Root::new(empty, window, cx));
            };
            let view = owner.read(cx);
            let (theme, effect, title) = (
                view.theme,
                view.window_effect.value,
                editor_title(view.language, todo),
            );
            apply_theme(theme, window, cx);
            acrylic::init_window_effect(effect, window, cx);
            window.set_window_title(title);
            owner.update(cx, |view, cx| {
                view.editor_window = Some(window.window_handle());
                cx.notify();
            });
            let editor = cx.new(|cx| {
                content_editor::ContentEditorWindow::new(
                    &owner,
                    todo.zip(todo_source),
                    false,
                    window,
                    cx,
                )
            });
            cx.new(|cx| gpui_kit::base::Root::new(editor, window, cx))
        });
        cx.spawn(async move |owner, cx| {
            match opening.await {
                Ok(handle) => {
                    let _ = handle.update(cx, |_, editor, cx| {
                        let Some(owner) = owner.upgrade().filter(|owner| {
                            let view = owner.read(cx);
                            !view.exiting.get()
                                && view.editor_window == Some(editor.window_handle())
                        }) else {
                            editor.remove_window();
                            return;
                        };
                        // Drop the non-activating panel's topmost level before showing the editor.
                        let main = owner.read(cx).main_window;
                        if main
                            .update(cx, |_, window, cx| {
                                owner.update(cx, |view, _| view.lower_main_for_editor(window));
                            })
                            .is_err()
                        {
                            editor.remove_window();
                            return;
                        }
                        native_window::set_window_visible(editor, true);
                        native_window::raise_front(editor);
                        native_window::activate_for_input(editor);
                    });
                }
                Err(error) => {
                    let _ = owner.update(cx, |view, cx| {
                        if current(view) {
                            view.fail_content_editor_open(error, cx);
                            view.restore_main_after_editor(cx);
                        }
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn close_content_editor_from_window(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.editor_pending() || self.todo_edit_saving {
            return false;
        }
        if self.request_close_todo_desk_note(window.window_handle(), cx) {
            return false;
        }
        let focus = self.list_focus.clone();
        let main = self.main_window;
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, cx| {
                if !window.has_active_dialog(cx) {
                    window.focus(&focus, cx);
                }
            });
        });
        cx.notify();
        true
    }

    fn fail_content_editor_open(&mut self, error: impl std::fmt::Debug, cx: &mut Context<Self>) {
        self.editor_window = None;
        self.release_editor_session();
        self.set_feedback_message(format!(
            "{}: {error:?}",
            tr(
                self.language,
                "无法打开编辑窗口",
                "Unable to open the editor"
            )
        ));
        self.is_error = true;
        cx.notify();
    }
}

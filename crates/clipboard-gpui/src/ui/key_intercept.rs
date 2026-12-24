use super::*;
#[cfg(any(windows, target_os = "linux"))]
use clipboard_platform::key_intercept::PanelKeyboardScope;
#[cfg(target_os = "linux")]
use clipboard_platform::key_intercept::{InterceptedKey, PanelInput};
#[cfg(windows)]
use clipboard_platform::key_intercept::{PanelInput, PanelInputEvent};

impl ClipboardView {
    #[cfg(windows)]
    pub(super) fn key_intercept_events(
        receiver: async_channel::Receiver<PanelInputEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let main_window = window.window_handle();
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(event) = receiver.recv().await {
                let delivered = match event {
                    PanelInputEvent::Input {
                        session,
                        input,
                        is_held,
                        search_only,
                    } => cx.update(|window, cx| {
                        let Some(view) = view.upgrade() else { return };
                        let panel = view.read(cx);
                        if !panel
                            .key_interceptor
                            .as_ref()
                            .is_some_and(|hook| hook.accepts_input(session))
                        {
                            return;
                        }
                        if search_only && !panel.passive_search_focused(window, cx) {
                            return;
                        }
                        match input {
                            PanelInput::Shortcut {
                                key,
                                control,
                                shift,
                            } => {
                                Self::dispatch_passive_shortcut(
                                    &view,
                                    shortcut_keystroke(key, control, shift),
                                    is_held,
                                    window,
                                    cx,
                                );
                            }
                            PanelInput::Text {
                                text,
                                unmodified_space,
                            } => {
                                view.update(cx, |panel, cx| {
                                    panel.handle_passive_text(
                                        text,
                                        unmodified_space,
                                        is_held,
                                        window,
                                        cx,
                                    );
                                });
                            }
                        }
                    }),
                    PanelInputEvent::Dismiss(session) => {
                        update_clipboard_window(&view, main_window, cx, |this, window, cx| {
                            if this
                                .key_interceptor
                                .as_ref()
                                .is_some_and(|hook| hook.has_left(session))
                            {
                                this.paste_state.set_target(None);
                                this.interrupt_paste_except(None);
                                this.hide_window(window, cx);
                            }
                        })
                    }
                };
                if delivered.is_err() {
                    return;
                }
            }
        })
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn passive_search_focused(&self, window: &Window, cx: &App) -> bool {
        self.window_show_task.is_none()
            && !window.is_window_active()
            && !self.onboarding_visible()
            && !self.legacy_migration_visible()
            && self.search.read(cx).focus_handle(cx).is_focused(window)
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub(super) fn sync_panel_keyboard_scope(&self, window: &Window, cx: &App) {
        if let Some(hook) = &self.key_interceptor {
            let scope = if self.panel_keyboard_capture.value {
                PanelKeyboardScope::Full
            } else if self.passive_search_focused(window, cx) {
                PanelKeyboardScope::Search
            } else {
                PanelKeyboardScope::Navigation
            };
            hook.set_keyboard_scope(scope);
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn dispatch_passive_shortcut(
        view: &Entity<Self>,
        keystroke: gpui_kit::Keystroke,
        is_held: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if keystroke.key == "a"
            && keystroke.modifiers.control
            && !keystroke.modifiers.shift
            && view.read(cx).passive_search_focused(window, cx)
        {
            view.update(cx, |view, cx| {
                view.search
                    .update(cx, |input, cx| input.select_all(window, cx));
            });
            return;
        }
        window.dispatch_event(
            gpui_kit::PlatformInput::KeyDown(KeyDownEvent {
                keystroke,
                is_held,
                prefer_character_input: false,
            }),
            cx,
        );
        let view = view.read(cx);
        if !view.panel_keyboard_capture.value {
            view.sync_panel_keyboard_scope(window, cx);
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn handle_passive_text(
        &mut self,
        text: String,
        unmodified_space: bool,
        is_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.onboarding_visible() || self.legacy_migration_visible() {
            return;
        }
        if self.panel_keyboard_capture.value && self.list_focus.is_focused(window) {
            // TodoList shares the history focus handle, not its shortcuts.
            if unmodified_space && !self.todos_open {
                self.handle_history_space(is_held, window, cx);
                return;
            }
            self.focus_search(window, cx);
        }
        if self.search.read(cx).focus_handle(cx).is_focused(window) {
            self.search
                .update(cx, |search, cx| search.replace(text, window, cx));
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn key_intercept_events(
        receiver: async_channel::Receiver<InterceptedKey>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(key) = receiver.recv().await {
                if cx
                    .update(|window, cx| {
                        let Some(view) = view.upgrade() else { return };
                        if key.search_only && !view.read(cx).passive_search_focused(window, cx) {
                            return;
                        }
                        match key.input {
                            PanelInput::Shortcut {
                                key: shortcut,
                                control,
                                shift,
                            } => {
                                Self::dispatch_passive_shortcut(
                                    &view,
                                    shortcut_keystroke(shortcut, control, shift),
                                    key.is_held,
                                    window,
                                    cx,
                                );
                            }
                            PanelInput::Text {
                                character,
                                unmodified_space,
                            } => {
                                view.update(cx, |view, cx| {
                                    view.handle_passive_text(
                                        character.to_string(),
                                        unmodified_space,
                                        key.is_held,
                                        window,
                                        cx,
                                    );
                                });
                            }
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
    }

    pub(super) fn focus_search_for_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_search(window, cx);
        #[cfg(any(windows, target_os = "linux"))]
        window.defer(cx, |window, _| native_window::activate_for_input(window));
        #[cfg(target_os = "macos")]
        if !window.is_window_active() {
            native_window::activate_for_input(window);
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn shortcut_keystroke(key: impl Into<String>, control: bool, shift: bool) -> gpui_kit::Keystroke {
    gpui_kit::Keystroke {
        modifiers: gpui_kit::Modifiers {
            control,
            shift,
            ..Default::default()
        },
        key: key.into(),
        key_char: None,
    }
}

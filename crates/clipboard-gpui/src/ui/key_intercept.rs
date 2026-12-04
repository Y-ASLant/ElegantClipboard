use super::*;
#[cfg(target_os = "linux")]
use clipboard_platform::key_intercept::{self, InterceptedKey, InterceptedText};
#[cfg(windows)]
use clipboard_platform::key_intercept::{PanelInput, PanelInputEvent, PanelKeyboardScope};

#[cfg(target_os = "linux")]
const ACTIVATION_POLL: Duration = Duration::from_millis(20);
#[cfg(target_os = "linux")]
const ACTIVATION_ATTEMPTS: usize = 25;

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
                                window.dispatch_event(
                                    gpui_kit::PlatformInput::KeyDown(KeyDownEvent {
                                        keystroke: shortcut_keystroke(key, control, shift),
                                        is_held,
                                        prefer_character_input: false,
                                    }),
                                    cx,
                                );
                                let panel = view.read(cx);
                                if !panel.panel_keyboard_capture.value {
                                    panel.sync_panel_keyboard_scope(window, cx);
                                }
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

    #[cfg(windows)]
    fn passive_search_focused(&self, window: &Window, cx: &App) -> bool {
        self.window_show_task.is_none()
            && !window.is_window_active()
            && !self.onboarding_visible()
            && !self.legacy_migration_visible()
            && self.search.read(cx).focus_handle(cx).is_focused(window)
    }

    #[cfg(windows)]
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

    #[cfg(windows)]
    fn handle_passive_text(
        &mut self,
        text: String,
        unmodified_space: bool,
        is_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from_list = self.panel_keyboard_capture.value && self.list_focus.is_focused(window);
        if unmodified_space && self.batch_mode && from_list {
            if !is_held {
                self.toggle_focused_batch_mark(window, cx);
            }
            return;
        }
        if self.onboarding_visible() || self.legacy_migration_visible() {
            return;
        }
        if from_list {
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
        let main_window = window.window_handle();
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(key) = receiver.recv().await {
                let delivered = match key {
                    // Bound actions update ClipboardView themselves, so the view must
                    // not be leased while the keystroke is dispatched.
                    InterceptedKey::Shortcut {
                        key,
                        control,
                        shift,
                    } => cx.update(|window, cx| {
                        window.dispatch_keystroke(shortcut_keystroke(key, control, shift), cx);
                    }),
                    InterceptedKey::Text(key) => {
                        update_clipboard_window(&view, main_window, cx, |this, window, cx| {
                            this.handle_typed_key(key, window, cx);
                        })
                    }
                };
                if delivered.is_err() {
                    return;
                }
            }
        })
    }

    #[cfg(target_os = "linux")]
    fn handle_typed_key(
        &mut self,
        key: InterceptedText,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if key.unmodified_space
            && self.batch_mode
            && self.list_focus.is_focused(window)
            && self.typing_activation.is_none()
        {
            if !key.is_held {
                self.toggle_focused_batch_mark(window, cx);
            }
            return;
        }
        let from_list = self.list_focus.is_focused(window) && !self.onboarding_visible();
        key.queue_for_replay();
        if self.typing_activation.is_some() {
            return;
        }
        // Typing from the list searches; a focused dialog or editor input keeps focus.
        if from_list {
            self.search.update(cx, |input, cx| input.focus(window, cx));
        }
        if window.is_window_active() {
            finish_typed_keys(true);
        } else {
            self.activate_for_input(window, cx);
        }
    }

    pub(super) fn focus_search_for_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_search(window, cx);
        #[cfg(target_os = "linux")]
        self.activate_for_input(window, cx);
        #[cfg(windows)]
        window.defer(cx, |window, _| native_window::activate_for_input(window));
        #[cfg(target_os = "macos")]
        if !window.is_window_active() {
            native_window::activate_for_input(window);
        }
    }

    /// Text input needs real focus for the IME; navigation works without it.
    #[cfg(target_os = "linux")]
    fn activate_for_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.is_window_active() {
            return;
        }
        native_window::activate_for_input(window);
        if self.typing_activation.is_some() {
            return;
        }
        let main = window.window_handle();
        self.typing_activation = Some(cx.spawn_in(window, async move |view, cx| {
            let mut active = false;
            for _ in 0..ACTIVATION_ATTEMPTS {
                cx.background_executor().timer(ACTIVATION_POLL).await;
                active = update_clipboard_window(&view, main, cx, |_, window, _| {
                    window.is_window_active()
                })
                .unwrap_or(false);
                if active {
                    break;
                }
            }
            finish_typed_keys(active);
            let _ = view.update(cx, |this, _| this.typing_activation = None);
        }));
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

/// Replay keys typed before activation, or drop them if focus never arrived.
#[cfg(target_os = "linux")]
fn finish_typed_keys(active: bool) {
    if !active {
        key_intercept::discard_pending_text();
    } else if let Err(error) = key_intercept::replay_pending_text() {
        tracing::warn!(%error, "Could not replay typed keys");
    }
}

use super::{
    translation_events::{TranslationStatus, translation_error},
    *,
};
use clipboard_platform::TranslationSource;
use gpui_kit::component::alert::Alert;

pub(super) struct TranslationWindow {
    owner: WeakEntity<ClipboardView>,
    original: Entity<TextareaState>,
    output: Entity<TextareaState>,
    focus: FocusHandle,
    source_id: Option<u64>,
    output_id: Option<u64>,
    pinned: bool,
    _subscriptions: [Subscription; 2],
}

impl TranslationWindow {
    fn new(owner: &Entity<ClipboardView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let subscription = cx.observe_in(owner, window, |this, owner, window, cx| {
            this.sync_document(&owner, window, cx);
            cx.notify();
        });
        let release =
            cx.observe_release_in(owner, window, |_, _, window, _| window.remove_window());
        let mut this = Self {
            owner: owner.downgrade(),
            original: cx.new(|cx| TextareaState::new(window, cx)),
            output: cx.new(|cx| TextareaState::new(window, cx)),
            focus,
            source_id: None,
            output_id: None,
            pinned: false,
            _subscriptions: [subscription, release],
        };
        this.sync_document(owner, window, cx);
        window_lifecycle::bind_satellite_release(owner.downgrade(), window, cx);
        this
    }

    fn sync_document(
        &mut self,
        owner: &Entity<ClipboardView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = owner.read(cx).translation.document.as_ref() else {
            return;
        };
        let id = document.id;
        let source = (self.source_id != Some(id)).then(|| document.original.clone());
        let output = match &document.status {
            TranslationStatus::Ready(result) if self.output_id != Some(id) => {
                Some(result.text.clone())
            }
            _ => None,
        };
        if let Some(source) = source {
            self.original
                .update(cx, |input, cx| input.set_value(source, window, cx));
            self.output
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.source_id = Some(id);
            self.output_id = None;
        }
        if let Some(output) = output {
            self.output
                .update(cx, |input, cx| input.set_value(output, window, cx));
            self.output_id = Some(id);
        }
    }

    fn copy(&self, translated: bool, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |owner, cx| {
            let Some(document) = &owner.translation.document else {
                return;
            };
            let text = if translated {
                let TranslationStatus::Ready(result) = &document.status else {
                    return;
                };
                result.text.clone()
            } else {
                document.original.to_string()
            };
            owner.copy_translation(text, translated, cx);
        });
    }

    fn translate(&self, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |owner, cx| {
            if let Some(document) = &owner.translation.document {
                owner.start_translation(TranslationSource::Text(document.original.to_string()), cx);
            }
        });
    }
}

impl Render for TranslationWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let owner = owner.read(cx);
        let language = owner.language;
        let Some(document) = &owner.translation.document else {
            return div().into_any_element();
        };
        let state = &document.status;
        let pending = owner.translation.busy();
        let label = |zh, en| tr(language, zh, en);
        let source_label = label("原文", "Original");
        let output_label = label("译文", "Translation");
        let copy_original = Button::new("translation-copy-original")
            .small()
            .outline()
            .label(label("复制原文", "Copy original"))
            .on_click(cx.listener(|this, _, _, cx| this.copy(false, cx)));
        let copy_translation = matches!(state, TranslationStatus::Ready(_)).then(|| {
            Button::new("translation-copy-result")
                .small()
                .outline()
                .label(label("复制译文", "Copy translation"))
                .on_click(cx.listener(|this, _, _, cx| this.copy(true, cx)))
        });
        let description = match state {
            TranslationStatus::Loading => Some(label("正在翻译…", "Translating…")),
            TranslationStatus::Preview => Some(label(
                "确认选区后点击「翻译」发送给服务商。",
                "Confirm the selection, then choose Translate to send it to the provider.",
            )),
            _ => None,
        };
        let label_retry = if matches!(state, TranslationStatus::Preview) {
            label("翻译", "Translate")
        } else {
            label("重新翻译", "Translate again")
        };
        let error = match state {
            TranslationStatus::Failed(error) => Some(translation_error(language, *error)),
            _ => None,
        };
        let direction = match state {
            TranslationStatus::Ready(result) => {
                Some(format!("{} → {}", result.from.code(), result.to.code()))
            }
            _ => None,
        };
        let pin_label = if self.pinned {
            label("取消置顶", "Unpin window")
        } else {
            label("置顶", "Pin window")
        };
        let pin = (native_window::window_id(window).is_some()).then(|| {
            Button::new("translation-pin")
                .ghost()
                .small()
                .icon(Icon::new(if self.pinned {
                    gpui_kit::assets::IconName::PinOff
                } else {
                    gpui_kit::assets::IconName::Pin
                }))
                .tooltip(pin_label)
                .accessibility_label(pin_label)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.pinned = !this.pinned;
                    native_window::set_above(window, this.pinned);
                    cx.notify();
                }))
        });
        window_shell(cx)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, key: &KeyDownEvent, window, cx| {
                if key.keystroke.key == "escape" {
                    cx.stop_propagation();
                    window.remove_window();
                }
            }))
            .child(
                TitleBar::new().bg(cx.theme().sidebar).child(
                    div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_between()
                        .gap(px(visual::SPACE_2))
                        .child(label("翻译结果", "Translation result"))
                        .children(pin),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(visual::SPACE_3))
                    .p(px(visual::SPACE_4))
                    .child(text_header(source_label, cx).child(copy_original))
                    .child(
                        Textarea::new(&self.original)
                            .readonly(true)
                            .aria_label(source_label)
                            .h(relative(0.33)),
                    )
                    .child(
                        text_header(output_label, cx)
                            .children(direction)
                            .children(copy_translation),
                    )
                    .when_some(description, |body, text| {
                        body.child(
                            div()
                                .text_color(cx.theme().muted_foreground)
                                .text_sm()
                                .child(text),
                        )
                    })
                    .when_some(error, |body, error| {
                        body.child(
                            Alert::error("translation-error", error)
                                .small()
                                .whitespace_normal(),
                        )
                    })
                    .when(self.output_id == Some(document.id), |body| {
                        body.child(
                            Textarea::new(&self.output)
                                .readonly(true)
                                .aria_label(output_label)
                                .flex_1()
                                .min_h_0(),
                        )
                    })
                    .child(
                        div().mt_auto().flex().justify_end().child(
                            Button::new("translation-retry")
                                .primary()
                                .label(label_retry)
                                .disabled(pending || !owner.translation.config.enabled)
                                .loading(matches!(state, TranslationStatus::Loading))
                                .on_click(cx.listener(|this, _, _, cx| this.translate(cx))),
                        ),
                    ),
            )
            .into_any_element()
    }
}

fn text_header(label: &'static str, cx: &App) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(visual::SPACE_2))
        .child(
            div()
                .text_sm()
                .font_medium()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
}

impl ClipboardView {
    pub(super) fn show_translation_window(&mut self, window: &Window, cx: &mut Context<Self>) {
        let display_id = window.display(cx).map(|display| display.id());
        let weak_owner = cx.weak_entity();
        cx.defer(move |cx| {
            let Some(owner) = weak_owner.upgrade() else {
                return;
            };
            let view = owner.read(cx);
            let existing = view.translation.window;
            if view.exiting.get()
                || view.translation.document.is_none()
                || existing.is_some_and(|handle| {
                    handle
                        .update(cx, |_, window, _| native_window::activate_for_input(window))
                        .is_ok()
                })
            {
                owner.update(cx, |view, _| {
                    view.translation.finish_window_open();
                });
                return;
            }
            if existing.is_some() {
                owner.update(cx, |view, _| view.translation.window = None);
            }
            let view = owner.read(cx);
            let title = tr(view.language, "翻译结果", "Translation result");
            let theme = view.theme;
            let effect = view.window_effect.value;
            let main = view.main_window;
            let bounds = Bounds::centered(display_id, size(px(580.), px(480.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id,
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    ..TitleBar::title_bar_options()
                }),
                window_min_size: Some(size(px(360.), px(330.))),
                focus: false,
                show: true,
                app_id: Some("com.aslant.ElegantClipboard.translation".into()),
                ..TitleBar::window_options()
            };
            let opening = gpui_kit::open_window(options, cx, move |window, cx| {
                apply_theme(theme, window, cx);
                acrylic::init_window_effect(effect, window, cx);
                window.set_window_title(title);
                cx.new(|cx| TranslationWindow::new(&owner, window, cx))
            });
            cx.spawn(async move |cx| {
                let handle = opening.await.ok().map(|(handle, _)| handle);
                let accepted =
                    update_clipboard_window(&weak_owner, main, cx, |view, window, cx| {
                        view.accept_translation_window(handle, window, cx)
                    });
                if !matches!(accepted, Ok(true))
                    && let Some(handle) = handle
                {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            })
            .detach();
        });
    }

    fn accept_translation_window(
        &mut self,
        handle: Option<AnyWindowHandle>,
        main: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.translation.finish_window_open()
            || self.exiting.get()
            || self.translation.window.is_some()
        {
            return false;
        }
        let Some(handle) = handle else {
            self.translation.document = None;
            Notice::Error.show_desktop_notice(
                tr(
                    self.language,
                    "无法打开翻译窗口",
                    "Could not open the translation window",
                ),
                cx,
            );
            return false;
        };
        if handle
            .update(cx, |_, window, _| native_window::activate_for_input(window))
            .is_err()
        {
            self.translation.document = None;
            return false;
        }
        self.translation.window = Some(handle);
        if native_window::is_window_shown(main) {
            self.hide_visible_window(main, cx);
        }
        true
    }
}

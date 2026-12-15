use super::{
    settings_translation::language_label,
    translation_events::{TranslationStatus, translation_error},
    *,
};
use clipboard_platform::TranslationSource;
use gpui_kit::component::{separator::Separator, spinner::Spinner, toolbar::Toolbar};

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
        let label = |zh, en| tr(language, zh, en);
        let source_label = label("原文", "Original");
        let output_label = label("译文", "Translation");
        let (from, to) = match state {
            TranslationStatus::Ready(result) => (
                Some(language_label(result.from, language)),
                Some(language_label(result.to, language)),
            ),
            _ => (None, None),
        };
        let copy_button = |id: &'static str, tip: &'static str, translated| {
            Button::new(id)
                .icon(IconName::Copy)
                .tooltip(tip)
                .accessibility_label(tip)
                .on_click(cx.listener(move |this, _, _, cx| this.copy(translated, cx)))
        };
        let translate = || {
            Button::new("translation-retry")
                .disabled(owner.translation.busy() || !owner.translation.config.enabled)
                .on_click(cx.listener(|this, _, _, cx| this.translate(cx)))
        };
        let source_header =
            text_header("translation-source", source_label, from, cx).child(copy_button(
                "translation-copy-original",
                label("复制原文", "Copy original"),
                false,
            ));
        let output_header = text_header("translation-output", output_label, to, cx);
        let inset = gpui_kit::component::Size::Medium.input_px();
        let status = || {
            div()
                .id("translation-status")
                .flex_1()
                .min_h_0()
                .px(inset)
                .pt(px(visual::SPACE_2))
                .text_color(cx.theme().muted_foreground)
                .whitespace_normal()
                .overflow_y_scrollbar()
        };
        let (output_header, output) = match state {
            TranslationStatus::Ready(_) => {
                let retry = label("重新翻译", "Translate again");
                let header = output_header
                    .child(
                        translate()
                            .icon(IconName::RotateCw)
                            .tooltip(retry)
                            .accessibility_label(retry),
                    )
                    .child(copy_button(
                        "translation-copy-result",
                        label("复制译文", "Copy translation"),
                        true,
                    ));
                let text = reading_area(&self.output, output_label, cx.theme().font_size + px(2.));
                (header, text.into_any_element())
            }
            TranslationStatus::Loading => (
                output_header,
                status()
                    .child(
                        h_flex()
                            .gap(px(visual::SPACE_2))
                            .child(Spinner::new().small().color(cx.theme().primary))
                            .child(label("正在翻译…", "Translating…")),
                    )
                    .into_any_element(),
            ),
            TranslationStatus::Preview => (
                output_header.content(
                    translate()
                        .small()
                        .primary()
                        .label(label("翻译", "Translate")),
                ),
                status()
                    .child(label(
                        "确认选区后点击「翻译」发送给服务商。",
                        "Confirm the selection, then choose Translate to send it to the provider.",
                    ))
                    .into_any_element(),
            ),
            TranslationStatus::Failed(error) => (
                output_header.child(
                    translate()
                        .icon(IconName::RotateCw)
                        .label(label("重试", "Retry")),
                ),
                status()
                    .child(
                        Alert::error("translation-error", translation_error(language, *error))
                            .small()
                            .whitespace_normal(),
                    )
                    .into_any_element(),
            ),
        };
        let pin_label = if self.pinned {
            label("取消置顶", "Unpin window")
        } else {
            label("置顶", "Pin window")
        };
        let pin = (native_window::window_id(window).is_some()).then(|| {
            h_flex()
                .h_full()
                .flex_none()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Button::new("translation-pin")
                        .ghost()
                        .size(px(34.))
                        .p_0()
                        .rounded(px(0.))
                        .selected(self.pinned)
                        .icon(Icon::new(gpui_kit::assets::IconName::Pin).small())
                        .tooltip(pin_label)
                        .accessibility_label(pin_label)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.pinned = !this.pinned;
                            native_window::set_above(window, this.pinned);
                            cx.notify();
                        })),
                )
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
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .p(px(visual::SPACE_3))
                    .child(
                        v_flex()
                            .h(relative(0.44))
                            .flex_none()
                            .child(source_header)
                            .child(reading_area(
                                &self.original,
                                source_label,
                                cx.theme().font_size,
                            )),
                    )
                    .child(
                        div()
                            .mx(inset)
                            .my(px(visual::SPACE_2))
                            .child(Separator::horizontal().h_px()),
                    )
                    .child(output_header)
                    .child(output),
            )
            .into_any_element()
    }
}

fn text_header(
    id: &'static str,
    label: &'static str,
    language: Option<&'static str>,
    cx: &App,
) -> Toolbar {
    Toolbar::new(id)
        .p_0()
        .pl(gpui_kit::component::Size::Medium.input_px())
        .min_h(px(visual::CONTROL_HEIGHT_COMPACT))
        .content(div().flex_none().font_medium().child(label))
        .content(
            div()
                .flex_1()
                .min_w_0()
                .pl(px(visual::SPACE_1))
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .children(language),
        )
}

fn reading_area(input: &Entity<TextareaState>, label: &'static str, font_size: Pixels) -> Textarea {
    Textarea::new(input)
        .readonly(true)
        .aria_label(label)
        .appearance(false)
        .flex_1()
        .min_h_0()
        .text_size(font_size)
        .line_height(relative(visual::COPY_LINE_HEIGHT))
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
            let bounds = Bounds::centered(display_id, size(px(580.), px(380.)), cx);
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

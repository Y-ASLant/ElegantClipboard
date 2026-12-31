use super::*;
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::{spinner::Spinner, tooltip::Tooltip};

fn search_suffix_width(viewport: Pixels, rem: Pixels, prompt: Option<Pixels>) -> Pixels {
    // Kit Medium has 6px between prefix, editor and suffix. Its cleanable input
    // adds an unpadded xsmall (0.75rem) button and one more gap inside the suffix.
    let gap = px(6.);
    let inset =
        px(PAGE_PADDING + visual::BORDER_WIDTH) + gpui_kit::component::Size::Medium.input_px();
    let mut usable = viewport - inset * 2. - px(visual::ICON_SIZE) - gap * 2.;
    let editor = if let Some(width) = prompt {
        width + px(visual::SPACE_1)
    } else {
        usable -= rem * 0.75 + gap;
        rem * 5.5
    };
    usable - editor.max(usable * 0.45)
}

fn history_count_label(
    language: LanguagePreference,
    total: i64,
    search: &str,
    show_total: bool,
) -> Option<String> {
    if !search.trim().is_empty() {
        return Some(match language {
            LanguagePreference::English if total == 1 => " · 1 match".into(),
            LanguagePreference::English => format!(" · {total} matches"),
            LanguagePreference::Chinese => format!(" · 匹配 {total} 条"),
        });
    }
    show_total.then(|| match language {
        LanguagePreference::English => format!(" · {total} items"),
        LanguagePreference::Chinese => format!(" · {total} 条"),
    })
}

impl ClipboardView {
    pub(super) fn set_feedback_message(&mut self, message: String) {
        self.message = message;
        self.feedback_pending = true;
    }

    pub(super) fn schedule_feedback(cx: &mut Context<Self>) {
        let owner = cx.weak_entity();
        // 等观察者释放视图借用后，再投递设置或系统通知。
        cx.defer(move |cx| {
            let _ = owner.update(cx, |this, cx| this.show_feedback(cx));
        });
    }

    fn show_feedback(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.feedback_pending) || self.message.is_empty() {
            return;
        }
        let notice = if self.is_error {
            Notice::Error
        } else {
            Notice::Activity
        };
        notice.show_desktop_notice(self.message.as_str(), cx);
    }

    pub(super) fn render_search_status(&self, window: &Window, cx: &Context<Self>) -> Div {
        let input = self.search.read(cx);
        let rem = window.rem_size();
        let prompt = (input.text().len() == 0).then(|| {
            visual::toolbar_text_width(
                input.presentation().placeholder().clone(),
                visual::FILTER_LABEL_SIZE.to_pixels(rem),
                window,
                cx,
            )
        });
        let measure = |text: &SharedString| {
            visual::toolbar_text_width(text.clone(), px(visual::TEXT_SMALL), window, cx).ceil()
        };
        let (mode, compact, icon) = self.paste_mode_labels(window);
        let (mut detail, count) = self.search_detail(input);
        let (full, mut detail_width) = if detail.is_empty() {
            (mode.clone(), px(0.))
        } else {
            let label = SharedString::from(format!("{mode}{detail}"));
            (label, measure(&detail))
        };
        let icon_width = px(visual::ICON_SIZE);
        let mut icon_only = !self.todos_open && !self.display.value.show_paste_target;
        let mut compact_width = if icon_only {
            icon_width
        } else {
            measure(&compact)
        };
        let gap = px(visual::SPACE_2);
        let mut available = search_suffix_width(window.viewport_size().width, rem, prompt);
        let mut suffix = h_flex()
            .flex_none()
            .gap(gap)
            .text_size(px(visual::TEXT_SMALL))
            .text_color(cx.theme().muted_foreground);
        if !self.todos_open && !self.batch_mode {
            let (width, filter) = self.render_source_filter(
                available - gap - compact_width - detail_width,
                window,
                cx,
            );
            available -= width + gap;
            suffix = suffix.child(filter);
        }

        // Keep the number and the paste/copy distinction ahead of longer labels.
        if compact_width + detail_width > available
            && let Some(count) = count
        {
            detail = format!(" · {count}").into();
            detail_width = measure(&detail);
        }
        if compact_width + detail_width > available {
            icon_only = true;
            compact_width = icon_width;
        }
        let show_detail = !detail.is_empty() && compact_width + detail_width <= available;
        let show_spinner = !show_detail && !detail.is_empty() && count.is_none();
        let status = h_flex()
            .id("search-status")
            .role(gpui_kit::Role::Status)
            .aria_label(full.clone())
            .whitespace_nowrap();
        let status = if icon_only {
            status.child(Icon::new(icon).size(icon_width).flex_none())
        } else {
            let mode_width = available - detail_width;
            // Only ellipsize a long target if there's space for more than its prefix.
            let abbreviate =
                mode_width < px(10. * visual::TEXT_SMALL) && measure(&mode) > mode_width;
            let visible = if abbreviate { compact } else { mode };
            status.child(div().max_w(mode_width).truncate().child(visible))
        };
        suffix.child(
            status
                .when(show_detail, |row| row.child(detail))
                .when(show_spinner, |row| {
                    row.gap(px(visual::SPACE_1)).child(Spinner::new().xsmall())
                })
                .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx)),
        )
    }

    fn search_detail(&self, input: &InputState) -> (SharedString, Option<i64>) {
        if self.reorder_pending || self.todo_reorder_pending {
            return (tr(self.language, " · 正在保存", " · Saving").into(), None);
        }
        let (count, label) = if self.todos_open {
            let count = if input.value().trim().is_empty() {
                self.todos.len()
            } else {
                self.todo_layout.borrow().ids.len()
            } as i64;
            let label = match self.language {
                LanguagePreference::English => format!(" · {count} TODOs"),
                LanguagePreference::Chinese => format!(" · {count} 条待办"),
            };
            (count, label)
        } else if self.batch_mode {
            let count = self.selected_ids.len() as i64;
            let label = match self.language {
                LanguagePreference::English => format!(" · {count} selected"),
                LanguagePreference::Chinese => format!(" · 已选 {count} 条"),
            };
            (count, label)
        } else {
            // A debounced query keeps the previous snapshot drawable until its reply.
            if self.history_needs_reload() && self.history_search != self.row_search {
                return Default::default();
            }
            let count = self.history.total;
            let Some(label) = history_count_label(
                self.language,
                count,
                &self.history_search,
                self.display.value.show_item_count,
            ) else {
                return Default::default();
            };
            (count, label)
        };
        (label.into(), Some(count))
    }

    fn paste_mode_labels(&self, window: &Window) -> (SharedString, SharedString, KitIcon) {
        if self.todos_open {
            let label: SharedString = tr(self.language, "待办", "TODO").into();
            return (label.clone(), label, KitIcon::ListTodo);
        }
        let can_paste = self.paste_state.target().is_some_and(|target| {
            self._tray.is_some() && paste::is_external_target(window, target)
        });
        if can_paste {
            let label = match self.paste_state.target_label() {
                Some(name) if !name.is_empty() => if self.language == LanguagePreference::English {
                    format!("Will paste to {name}")
                } else {
                    format!("将贴回 {name}")
                }
                .into(),
                _ => tr(self.language, "将贴回原窗口", "Will paste back").into(),
            };
            (
                label,
                tr(self.language, "贴回", "Paste").into(),
                KitIcon::ClipboardPaste,
            )
        } else {
            (
                tr(self.language, "仅复制", "Copy only").into(),
                tr(self.language, "仅复制", "Copy").into(),
                KitIcon::Copy,
            )
        }
    }
}

impl Render for ClipboardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self
            .confirmation
            .is_some_and(|kind| !self.confirmation_active(kind) && !self.confirmation_pending(kind))
        {
            cx.defer_in(window, |view, window, cx| {
                view.sync_confirmation_dialog(window, cx);
            });
        }
        window_shell(cx)
            .child(pointer_press_layer(cx))
            .children(self.history_menu_probe(cx))
            .child(
                div()
                    .id("window-drag-handle")
                    .group("window-drag-handle")
                    .h(px(visual::WINDOW_DRAG_HEIGHT))
                    .pt(px(visual::WINDOW_TOP_RESIZE))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_grab()
                    .window_control_area(WindowControlArea::Drag)
                    .child(
                        div()
                            .w(px(48.))
                            .h(px(visual::SPACE_1))
                            .rounded_full()
                            .bg(cx.theme().muted_foreground.opacity(0.5))
                            // Leaving through the title bar can leave GPUI's last hitbox
                            // on the grip. Window leave still refreshes the hover flag.
                            .when(window.is_window_hovered(), |grip| {
                                grip.group_hover("window-drag-handle", |style| {
                                    style.bg(cx.theme().muted_foreground)
                                })
                            }),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_content(window, cx)),
            )
    }
}

fn pointer_press_layer(cx: &mut Context<ClipboardView>) -> impl IntoElement {
    let owner = cx.entity().downgrade();
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let owner = owner.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let _ = owner.update(cx, |this, cx| {
                    if event.button == MouseButton::Left {
                        this.history_press = None;
                        if this.onboarding_visible() {
                            this.cancel_onboarding_drag(window, cx);
                        } else {
                            // A new press cannot belong to a drag that missed MouseUp.
                            if this.card_drag_active(cx) {
                                this.cancel_card_drag(window, cx);
                            }
                            this.drag_release_pending = false;
                        }
                    }
                    this.close_history_menu(cx);
                });
            });
        },
    )
    .absolute()
    .size(px(0.))
}

#[cfg(test)]
mod search_width_tests {
    use super::{LanguagePreference, history_count_label, px, search_suffix_width};

    #[test]
    fn hidden_history_total_still_reports_search_matches_including_zero() {
        use LanguagePreference::{Chinese, English};

        assert_eq!(history_count_label(Chinese, 41, "  ", false), None);
        assert_eq!(
            history_count_label(Chinese, 0, "空", false).as_deref(),
            Some(" · 匹配 0 条")
        );
        assert_eq!(
            history_count_label(English, 1, "text", false).as_deref(),
            Some(" · 1 match")
        );
    }

    #[test]
    fn narrow_search_reserves_the_measured_prompt_and_the_clear_button() {
        let viewport = px(320.);
        let rem = px(18.);
        // 250px between prefix and trailing padding; the clear button takes
        // another 19.5px only while typing.
        let empty = search_suffix_width(viewport, rem, Some(px(122.)));
        let typing = search_suffix_width(viewport, rem, None);
        assert!(px(250.) - empty >= px(126.));
        assert!(px(226.5) - typing >= px(99.));
        // Active app icon + source clear + gap still leave room for "Paste · 99".
        assert!(empty.min(typing) >= px(48. + 8. + 60.));
    }
}

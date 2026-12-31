use super::*;

impl ClipboardView {
    pub(super) fn render_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(any(windows, target_os = "linux"))]
        if !self.panel_keyboard_capture.value {
            self.sync_panel_keyboard_scope(window, cx);
        }
        if self.legacy_migration_visible() {
            self.favorite_drop.bounds.set(None);
            native_window::set_click_activate_bounds(window, None);
            return self.render_legacy_migration(window, cx).into_any_element();
        }
        if self.onboarding_visible() {
            self.favorite_drop.bounds.set(None);
            native_window::set_click_activate_bounds(window, None);
            return self.render_onboarding(window, cx).into_any_element();
        }
        let chrome = self.list_chrome.clone();
        // GPUI's cached replay omits semantic nodes; rebuild for connected accessibility clients.
        let cache_subtrees = !window.is_a11y_active();
        // During a history drag, refresh the drop geometry and visual state rather than
        // replaying a previous prepaint (whose canvas would not run).
        let height = chrome
            .read(cx)
            .height
            .get()
            .filter(|_| cache_subtrees && !self.favorite_history_drag_active(cx));
        div()
            .key_context("ClipboardApp")
            .flex()
            .flex_col()
            .size_full()
            .capture_any_mouse_up(cx.listener(|this, event: &MouseUpEvent, _, cx| {
                if event.button == MouseButton::Left {
                    this.release_history_press(event.position, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &DismissOrHide, window, cx| {
                this.dismiss_or_hide(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                // X11/Windows can focus the search control without taking native focus.
                #[cfg(windows)]
                this.focus_search(window, cx);
                #[cfg(target_os = "linux")]
                if this.key_interceptor.is_some() {
                    this.focus_search(window, cx);
                    return;
                }
                #[cfg(not(windows))]
                this.focus_search_for_input(window, cx);
            }))
            .map(|root| {
                #[cfg(any(windows, target_os = "linux"))]
                let root =
                    root.on_action(cx.listener(|this, _: &ActivateSearchInput, window, cx| {
                        this.focus_search_for_input(window, cx);
                    }));
                root
            })
            .child(if let Some(height) = height {
                chrome
                    .cached(StyleRefinement::default().w_full().h(height))
                    .into_any_element()
            } else {
                chrome.into_any_element()
            })
            .child(div().flex_1().min_h_0().child(if cache_subtrees {
                self.list_surface
                    .clone()
                    .cached(StyleRefinement::default().size_full())
                    .into_any_element()
            } else {
                self.list_surface.clone().into_any_element()
            }))
            .into_any_element()
    }

    pub(super) fn render_list_chrome(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = gpui_kit::component::Size::Medium;
        let paused = self.monitoring && self.paused;
        // The larger hit target borrows padding on both sides of the search icon.
        // Exclude it from both the native activation region and the focus listener.
        let prefix_inset = if paused {
            size.input_px() + px(visual::BORDER_WIDTH + visual::ICON_SIZE + visual::SPACE_1)
        } else {
            px(0.)
        };
        let search = Input::new(&self.search)
            .accessibility_id("history-search")
            .aria_label(self.search.read(cx).presentation().placeholder().clone())
            .with_size(size)
            .text_size(visual::FILTER_LABEL_SIZE)
            .rounded(cx.theme().radius)
            .cleanable(true)
            .map(|input| {
                if !paused {
                    return input.prefix(Icon::new(IconName::Search).size(px(visual::ICON_SIZE)));
                }
                let hint = tr(
                    self.language,
                    "采集已暂停，点击恢复",
                    "Capture paused. Click to resume.",
                );
                input.prefix(
                    Button::new("resume-capture")
                        .ghost()
                        .with_size(px(visual::ICON_SIZE + 2. * visual::SPACE_1))
                        .mx(-px(visual::SPACE_1))
                        .p_0()
                        .icon(Icon::new(gpui_kit::assets::IconName::CirclePause))
                        .text_color(cx.theme().link)
                        .tooltip(hint)
                        .tooltip_placement(gpui_kit::component::Placement::Bottom)
                        .accessibility_label(hint)
                        .loading(self.pause_pending)
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.set_capture_paused(false, cx);
                        })),
                )
            })
            .suffix(self.render_search_status(window, cx));
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(
                div()
                    .w_full()
                    .px(px(PAGE_PADDING))
                    .pb(px(visual::SPACE_2))
                    .flex_none()
                    .child(
                        div()
                            .w_full()
                            .relative()
                            .key_context("HistorySearch")
                            .on_action(cx.listener(
                                |this, _: &FocusFirstHistoryItem, window, cx| {
                                    this.focus_first_history_item(window, cx);
                                },
                            ))
                            .when(cfg!(windows), |container| {
                                container.capture_any_mouse_down(cx.listener(
                                    move |_, event: &MouseDownEvent, window, cx| {
                                        if event.button == MouseButton::Left
                                            && event.position.x >= px(PAGE_PADDING) + prefix_inset
                                        {
                                            // Preserve Kit's own caret placement, even when it
                                            // consumes the press before the bubble phase.
                                            cx.defer_in(window, |this, window, cx| {
                                                // An embedded picker owns its own search input.
                                                if !this.source_picker.is_open() {
                                                    this.focus_search_for_input(window, cx);
                                                }
                                            });
                                        }
                                    },
                                ))
                            })
                            .when(!cfg!(windows), |container| {
                                container.on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                        if event.position.x >= px(PAGE_PADDING) + prefix_inset
                                            && !this.source_picker.is_open()
                                        {
                                            this.focus_search_for_input(window, cx);
                                        }
                                    }),
                                )
                            })
                            .child(Styled::h(search, px(visual::CONTROL_HEIGHT)))
                            .map(|container| {
                                #[cfg(any(windows, target_os = "linux"))]
                                let container = container
                                    .when(self.key_interceptor.is_some(), |container| {
                                        container.child(self.passive_search_caret())
                                    });
                                container
                            })
                            .child(
                                canvas(
                                    |bounds, window, _| {
                                        native_window::set_click_activate_bounds(
                                            window,
                                            Some(bounds),
                                        );
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0()
                                .left(prefix_inset),
                            ),
                    ),
            )
            .child(
                div()
                    .id("toolbar-row")
                    .w_full()
                    .px(px(PAGE_PADDING))
                    .pb(px((visual::LIST_CHROME_GAP
                        - visual::card_spacing(self.display.value.card_density))
                    .max(0.)))
                    .flex_none()
                    // Filters, mode controls, and the drag target share one row.
                    .child(self.render_toolbar_slot(window, cx)),
            )
            .into_any_element()
    }

    /// Filter row or a transient mode strip. Modes replace tabs; they do not stack under them.
    fn render_toolbar_slot(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.favorite_drop.bounds.set(None);
        if self.batch_mode {
            return visual::reveal(
                self.render_batch_strip(window, cx),
                (
                    "batch-toolbar",
                    self.history.group_id().unwrap_or(0) as usize,
                ),
                cx,
            );
        }
        if let Some(id) = self.group_move_id {
            return visual::reveal(
                self.render_move_strip(id, cx),
                ("group-move", id as usize),
                cx,
            );
        }
        if let Some((position, total)) = self.locate_progress().filter(|(_, total)| *total > 1) {
            return self
                .render_locate_strip(position, total, cx)
                .into_any_element();
        }
        if !self.todos_open && self.favorite_history_drag_active(cx) {
            return self
                .favorite_drop
                .strip(self.language, cx)
                .on_drop(cx.listener(|this, drag: &HistoryDrag, window, cx| {
                    if this.external_drag.is_none() {
                        this.drop_history_favorite_at(drag, window.mouse_position(), cx);
                    }
                }))
                .into_any_element();
        }
        self.render_filter_toolbar(window, cx).into_any_element()
    }

    fn render_filter_toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let available = window.viewport_size().width - px(PAGE_PADDING * 2.);
        let row = h_flex().w_full().gap(px(visual::SPACE_2));
        if self.todos_open {
            return row.child(self.render_category_filter(available, window, cx));
        }

        // Quick drops can finish before the replacement strip's first prepaint.
        let zone = self.favorite_drop.clone();
        let row = row
            .relative()
            .on_prepaint(move |bounds, window, _| zone.measure(bounds, window));
        if !self.display.value.groups_enabled {
            return row.child(self.render_category_filter(available, window, cx));
        }
        let (group_width, group) = self.render_group_select(window, cx);
        let category_width = available - group_width - px(visual::SPACE_2);
        row.child(self.render_category_filter(category_width, window, cx))
            .child(div().w(group_width).flex_none().child(group))
    }

    fn mode_button(id: impl Into<ElementId>) -> Button {
        let inner = visual::CONTROL_HEIGHT - 2. * (visual::SPACE_1 + visual::BORDER_WIDTH);
        Button::new(id).small().h(px(inner))
    }

    fn render_batch_strip(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let can_merge_or_sequence =
            self.selected_ids.len() >= 2 && !self.batch_pending && !self.paste_state.pending();
        let sequence_hotkey_off = self.shortcuts.sequence.trim().is_empty();
        let listening = self.global_shortcuts_active();
        let sequence_ready = can_merge_or_sequence
            && listening
            && self.paste_state.target().is_some()
            && self._tray.is_some()
            && !sequence_hotkey_off;
        let (merge_label, merge_hint) =
            if self.paste_state.target().is_some() && self._tray.is_some() {
                (
                    tr(self.language, "合并粘贴", "Merge paste"),
                    tr(
                        self.language,
                        "按列表顺序合并粘贴",
                        "Merge and paste in list order",
                    ),
                )
            } else {
                (
                    tr(self.language, "合并复制", "Merge copy"),
                    tr(
                        self.language,
                        "按列表顺序合并复制",
                        "Merge and copy in list order",
                    ),
                )
            };
        let sequence_order = tr(
            self.language,
            "按勾选序号依次粘贴",
            "Paste in numbered selection order",
        );
        let sequence_hint = if !listening {
            tr(
                self.language,
                "请先开启快捷键监听",
                "Enable global shortcuts first",
            )
        } else if sequence_hotkey_off {
            tr(
                self.language,
                "序列粘贴需要先在快捷键设置中启用推进键",
                "Set an advance hotkey in Shortcuts to use sequence paste",
            )
        } else {
            sequence_order
        };
        let sequence_status = self.paste_state.sequence_remaining().map(|remaining| {
            if self.language == LanguagePreference::English {
                format!("{remaining} left · {}", self.shortcuts.sequence)
            } else {
                format!("剩 {remaining} · {}", self.shortcuts.sequence)
            }
        });
        // Keep room for both four-character labels at the minimum window width.
        let (button_min_width, button_padding) = if window.viewport_size().width < px(400.) {
            let padding = if window.rem_size() > px(visual::TEXT_BODY) {
                visual::SPACE_1 / 2.
            } else {
                visual::SPACE_1
            };
            (visual::CONTROL_HEIGHT + visual::SPACE_3, padding)
        } else {
            (
                visual::CONTROL_HEIGHT + 2. * visual::SPACE_3,
                visual::SPACE_2,
            )
        };
        let button = |id, label: &'static str| {
            Self::mode_button(id)
                .outline()
                .min_w(px(button_min_width))
                .px(px(button_padding))
                .label(label)
        };
        let exit = button("batch-exit", tr(self.language, "退出", "Exit"))
            .tooltip(tr(self.language, "退出多选", "Exit multi-select"))
            .disabled(self.batch_pending)
            .on_click(cx.listener(|this, _, _, cx| this.exit_batch_mode(cx)));
        let invert = button(
            "batch-invert-selection",
            tr(self.language, "反选", "Invert"),
        )
        .tooltip(tr(
            self.language,
            "反选当前列表勾选",
            "Invert selection on the loaded list",
        ))
        .disabled(self.batch_pending || self.history.items.is_empty())
        .on_click(cx.listener(|this, _, _, cx| this.invert_batch_selection(cx)));
        let delete_disabled = self.batch_pending || self.selected_ids.is_empty();
        let actions = div()
            .ml_auto()
            .flex()
            .min_w_0()
            .items_center()
            .justify_end()
            .gap(px(visual::SPACE_1))
            .child(
                button("batch-merge", merge_label)
                    .flex_shrink_1()
                    .accessibility_label(merge_hint)
                    .tooltip(merge_hint)
                    .disabled(!can_merge_or_sequence)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.merge_selected(window, cx);
                    })),
            )
            .when(sequence_status.is_none(), |row| {
                row.child(
                    button("batch-sequence", tr(self.language, "序列粘贴", "Sequence"))
                        .flex_shrink_1()
                        .accessibility_label(sequence_order)
                        .tooltip(sequence_hint)
                        .disabled(!sequence_ready)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_sequence_paste(window, cx);
                        })),
                )
            })
            .child(
                button("batch-delete-open", tr(self.language, "删除", "Delete"))
                    .danger()
                    .when(!delete_disabled, |button| {
                        button.text_color(cx.theme().button_foreground)
                    })
                    .disabled(delete_disabled)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_history_confirmation(HistoryConfirmation::Selection, window, cx);
                    })),
            );
        let mut strip = Self::mode_chrome_strip(cx)
            .px(px(visual::SPACE_1))
            .gap(px(visual::SPACE_1))
            .child(exit)
            .child(invert);
        if let Some(status) = sequence_status {
            strip = strip.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(visual::TEXT_SMALL))
                    .text_color(cx.theme().muted_foreground)
                    .child(status),
            );
        }
        strip.child(actions)
    }

    fn render_move_strip(&self, id: i64, cx: &mut Context<Self>) -> Div {
        Self::mode_chrome_strip(cx).child(
            div().flex_1().min_w_0().overflow_x_scrollbar().child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(visual::SPACE_2))
                    .child(
                        Self::mode_button("move-group-cancel")
                            .ghost()
                            .label(tr(self.language, "取消", "Cancel"))
                            .disabled(self.group_move_pending)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.group_move_id = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(visual::TEXT_SMALL))
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(self.language, "移至", "Move to")),
                    )
                    .child(
                        Self::mode_button("move-group-default")
                            .outline()
                            .label(tr(self.language, "默认分组", "Default"))
                            .disabled(self.group_move_pending || self.history.group_id().is_none())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.move_to_group(id, None, cx);
                            })),
                    )
                    .children(self.groups.iter().map(|group| {
                        let target = Some(group.id);
                        Self::mode_button(("move-group", group.id as usize))
                            .outline()
                            .label(group.name.clone())
                            .disabled(self.group_move_pending || self.history.group_id() == target)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.move_to_group(id, target, cx);
                            }))
                    })),
            ),
        )
    }

    fn render_locate_strip(&self, position: usize, total: usize, cx: &mut Context<Self>) -> Div {
        Self::mode_chrome_strip(cx)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(visual::TEXT_SMALL))
                    .text_color(cx.theme().muted_foreground)
                    .child(if self.language == LanguagePreference::English {
                        format!("Match {position} of {total}")
                    } else {
                        format!("匹配 {position} / {total}")
                    }),
            )
            .child(
                Self::mode_button("locate-previous")
                    .outline()
                    .label(tr(self.language, "上一个", "Previous"))
                    .disabled(position <= 1)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.locate_step(-1, cx);
                    })),
            )
            .child(
                Self::mode_button("locate-next")
                    .outline()
                    .label(tr(self.language, "下一个", "Next"))
                    .disabled(position >= total)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.locate_step(1, cx);
                    })),
            )
    }

    fn mode_chrome_strip(cx: &App) -> Div {
        div()
            .w_full()
            .h(px(visual::CONTROL_HEIGHT))
            .px(px(visual::SPACE_2))
            .py(px(visual::SPACE_1))
            .rounded(cx.theme().radius)
            .bg(cx.theme().muted)
            .border_1()
            .border_color(crate::design_system::container_border(cx))
            .flex()
            .items_center()
            .gap(px(visual::SPACE_2))
    }
}

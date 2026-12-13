use super::*;

impl ClipboardView {
    /// 「移动到分组」是否可用：有待处理移动、或无分组且在默认分组时禁用。
    pub(super) fn group_move_disabled(&self) -> bool {
        self.group_move_pending || (self.groups.is_empty() && self.history.group_id().is_none())
    }

    /// 卡片摘要行文本：时间/类型、字符数、大小与失效提示。
    pub(super) fn row_summary(
        &self,
        item: &DbClipboardItem,
        kind: &'static str,
        file_count: usize,
        file_warning: Option<&'static str>,
        image_too_large: bool,
        file_total_size: Option<u64>,
    ) -> String {
        let is_image = item.content_type == "image";
        let is_files = item.content_type == "files";
        let detail = if is_image {
            None
        } else if is_files {
            if file_count == 0 {
                Some(tr(self.language, "路径不可用", "Paths unavailable").into())
            } else if self.language == LanguagePreference::English {
                Some(format!("{file_count} items"))
            } else {
                Some(format!("{file_count} 项"))
            }
        } else if !self.display.value.show_char_count {
            None
        } else if item.kind().is_some_and(|kind| kind.is_rich()) && item.char_count.is_none() {
            Some(tr(self.language, "纯文本未知", "Plain text unavailable").into())
        } else if self.language == LanguagePreference::English {
            Some(format!("{} characters", item.char_count.unwrap_or(0)))
        } else {
            Some(format!("{} 字符", item.char_count.unwrap_or(0)))
        };
        let mut summary = if self.display.value.show_time {
            format_card_time(
                &item.created_at,
                self.display.value.time_format,
                self.language,
                chrono::Local::now().naive_local(),
            )
        } else {
            kind.to_owned()
        };
        if card_note::note_title(item).is_some() {
            summary.push_str(tr(self.language, " · 备注", " · Note"));
        }
        if self.display.value.show_time
            && !is_image
            && !matches!(item.content_type.as_str(), "text" | "url")
        {
            summary.push_str(" · ");
            summary.push_str(kind);
        }
        if let Some(detail) = detail {
            summary.push_str(" · ");
            summary.push_str(&detail);
        }
        if self.display.value.show_byte_size {
            let size = if is_files {
                file_total_size
            } else {
                Some(item.byte_size.max(0) as u64)
            };
            if let Some(size) = size {
                summary.push_str(" · ");
                summary.push_str(&format_bytes(size));
            }
        }
        // Keep the warning on the leading edge when secondary fields are folded.
        if let Some(warning) = file_warning
            .or_else(|| image_too_large.then(|| tr(self.language, "图片过大", "Image too large")))
        {
            return format!("{warning} · {summary}");
        }
        summary
    }

    /// 卡片操作栏的公共按钮构造：ghost 小图标按钮，
    /// tooltip 与无障碍标签共用同一文案，点击时拦截冒泡。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn action_button(
        &self,
        name: &'static str,
        id: i64,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
        disabled: bool,
        selected: bool,
        cx: &Context<Self>,
        on_click: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        let label: SharedString = label.into();
        let button_radius = crate::card_radius::action_bar_button_radius(cx);
        Button::new((name, id as usize))
            .ghost()
            .xsmall()
            .size(px(visual::SPACE_6))
            .flex_shrink_1()
            .rounded(button_radius)
            .icon(icon.into().size(px(visual::ICON_SMALL)))
            .tooltip(label.clone())
            .accessibility_label(label)
            .selected(selected)
            .disabled(disabled)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                on_click(this, event, window, cx);
            }))
    }

    pub(super) fn toggle_history_pin(
        &mut self,
        id: i64,
        favorite_only: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.history.loading && self.history.favorite_only() == favorite_only {
            self.send(Command::TogglePin { id, favorite_only }, cx);
        }
    }

    /// Return the button strip's width even when hidden so the footer stays stable.
    pub(super) fn render_row_action_bar(
        &self,
        item: &DbClipboardItem,
        visible: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> (Pixels, Option<Div>) {
        if self.batch_mode {
            return (px(0.), None);
        }
        let can_translate =
            item.kind().is_some_and(|kind| kind.is_text_like()) && self.translation.config.enabled;
        let body_width = visual::history_body_width(
            window.viewport_size().width,
            self.display.value.card_density,
        );
        // Pin and delete stay reachable even alongside translation and the source filter.
        let count = 5 + usize::from(can_translate);
        let (button_width, gap) = if body_width < px(320.) {
            (px(visual::METADATA_ROW_HEIGHT), px(0.))
        } else {
            (px(visual::SPACE_6), px(visual::SPACE_1 * 0.5))
        };
        let width = button_width * count + gap * (count - 1);
        if !visible {
            return (width, None);
        }
        let id = item.id;
        let marked = self.selected_ids.contains(&id);
        let favorite = item.is_favorite;
        let favorite_only = self.history.favorite_only();
        let pinned = item.pinned_in(favorite_only);
        let translation_open = self.translation.inline_for(item).is_some();
        let bar = h_flex()
            .w(width)
            .flex_none()
            .h(px(visual::SPACE_6))
            .gap(gap)
            .text_color(cx.theme().foreground)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                }),
            )
            .child(self.action_button(
                "select",
                id,
                IconName::Check,
                if marked {
                    tr(
                        self.language,
                        "取消选择；Shift 点击可连选",
                        "Deselect; Shift-click to select a range",
                    )
                } else {
                    tr(
                        self.language,
                        "选择；Shift 点击可连选",
                        "Select; Shift-click to select a range",
                    )
                },
                self.batch_pending || self.history.loading,
                marked,
                cx,
                move |this, event, window, cx| {
                    this.toggle_selection(id, event.modifiers().shift, window, cx);
                },
            ))
            .child(self.action_button(
                "favorite",
                id,
                if favorite {
                    IconName::HeartOff
                } else {
                    IconName::Heart
                },
                if favorite {
                    tr(self.language, "取消收藏", "Unfavorite")
                } else {
                    tr(self.language, "收藏", "Favorite")
                },
                false,
                false,
                cx,
                move |this, _, _, cx| {
                    if this.send(Command::ToggleFavorite(id), cx) {
                        this.start_favorite_flash(id, cx);
                    }
                },
            ))
            .child(self.action_button(
                "pin",
                id,
                if pinned {
                    gpui_kit::assets::IconName::PinOff
                } else {
                    gpui_kit::assets::IconName::Pin
                },
                if pinned {
                    tr(self.language, "取消置顶", "Unpin")
                } else {
                    tr(self.language, "置顶", "Pin")
                },
                self.history.loading,
                false,
                cx,
                move |this, _, _, cx| {
                    this.toggle_history_pin(id, favorite_only, cx);
                },
            ))
            .when(can_translate, |bar| {
                bar.child(self.action_button(
                    "translate",
                    id,
                    gpui_kit::assets::IconName::Languages,
                    if translation_open {
                        tr(self.language, "收起译文", "Hide translation")
                    } else {
                        tr(self.language, "翻译", "Translate")
                    },
                    !translation_open && self.translation.busy(),
                    translation_open,
                    cx,
                    move |this, _, _, cx| {
                        this.toggle_inline_translation(id, cx);
                    },
                ))
            })
            .child(self.action_button(
                "copy",
                id,
                IconName::Copy,
                tr(self.language, "复制", "Copy"),
                self.paste_state.pending(),
                false,
                cx,
                move |this, _, _, cx| {
                    if this.history.loading
                        || this.batch_pending
                        || this.batch_mode
                        || this.paste_state.pending()
                        || !this
                            .history
                            .items
                            .iter()
                            .flatten()
                            .any(|item| item.id == id)
                    {
                        return;
                    }
                    this.history.selected = Some(id);
                    this.send(
                        Command::Copy {
                            id,
                            mode: CopyMode::Original,
                            purpose: CopyPurpose::Copy,
                        },
                        cx,
                    );
                    cx.notify();
                },
            ))
            .child(self.action_button(
                "delete",
                id,
                Icon::new(gpui_kit::assets::IconName::Trash).text_color(cx.theme().danger),
                tr(self.language, "删除", "Delete"),
                self.history.loading || self.batch_pending,
                false,
                cx,
                move |this, _, window, cx| this.request_delete_item(id, window, cx),
            ));
        (width, Some(bar))
    }
}

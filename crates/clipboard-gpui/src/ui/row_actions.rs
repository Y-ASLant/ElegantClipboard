use super::*;
use clipboard_core::preferences::{CardActionBarPosition, HistoryLayoutMode};

const OVERLAY_CHROME: f32 = visual::SPACE_1 + visual::BORDER_WIDTH * 2.;
const FOOTER_RESERVE: f32 = visual::SPACE_2 + visual::CONTROL_HEIGHT;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum ActionPosition {
    Footer,
    TopRight,
    BottomRight,
}

impl ActionPosition {
    pub(super) fn new(display: DisplayPreference, width: Pixels) -> Self {
        if display.action_bar_position == CardActionBarPosition::TopRight {
            Self::TopRight
        } else if display.layout_mode == HistoryLayoutMode::Masonry
            && width < px(2. * visual::CONTROL_HEIGHT_COMPACT + FOOTER_RESERVE)
        {
            Self::BottomRight
        } else {
            Self::Footer
        }
    }

    // Only the narrow bottom bar needs its own row to keep the source filter clickable.
    pub(super) fn extra_bottom_padding(self) -> f32 {
        if self == Self::BottomRight {
            visual::CONTROL_HEIGHT
        } else {
            0.
        }
    }
}

pub(super) struct ActionBar {
    pub(super) position: ActionPosition,
    pub(super) inset: Pixels,
    pub(super) right: Pixels,
    pub(super) width: Pixels,
    count: usize,
    button: Pixels,
    gap: Pixels,
}

impl ActionBar {
    pub(super) fn new(
        display: DisplayPreference,
        body_width: Pixels,
        pin_clearance: Pixels,
        can_translate: bool,
    ) -> Self {
        let position = ActionPosition::new(display, body_width);
        let padding = px(visual::card_padding(display.card_density));
        let inset = padding - px(visual::SPACE_1);
        let right = if position == ActionPosition::TopRight {
            inset.max(pin_clearance)
        } else {
            inset
        };
        let mut button = px(visual::CONTROL_HEIGHT_COMPACT);
        let gap = if body_width < px(320.) {
            px(0.)
        } else {
            px(visual::SPACE_1 * 0.5)
        };
        let mut count = 5 + usize::from(can_translate);
        if display.layout_mode == HistoryLayoutMode::Masonry {
            let budget = match position {
                ActionPosition::Footer => {
                    let mut budget = body_width - px(FOOTER_RESERVE);
                    if display.show_source_app {
                        budget -= px(visual::SPACE_2 + visual::ICON_SIZE);
                    }
                    if display.show_card_number {
                        budget -= px(visual::SPACE_2 + visual::SPACE_6);
                    }
                    budget
                }
                _ => body_width + padding * 2. - right - inset - px(OVERLAY_CHROME),
            };
            while count > 2 && button * count + gap * (count - 1) > budget {
                count -= 1;
            }
            if count == 2 {
                // Only the narrowest columns need to shrink pin and delete.
                button = button
                    .min((budget - gap) * 0.5)
                    .max(px(visual::METADATA_ROW_HEIGHT));
            }
        }
        Self {
            position,
            inset,
            right,
            width: button * count + gap * (count - 1),
            count,
            button,
            gap,
        }
    }

    pub(super) fn overlay_width(&self) -> Pixels {
        self.width + px(OVERLAY_CHROME)
    }
}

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
        let display = self.display.value;
        let mut summary = String::new();
        let mut append = |field: &str| {
            if !summary.is_empty() {
                summary.push_str(" · ");
            }
            summary.push_str(field);
        };
        // Keep the warning on the leading edge, even when all optional fields are off.
        if let Some(warning) = file_warning
            .or_else(|| image_too_large.then(|| tr(self.language, "图片过大", "Image too large")))
        {
            append(warning);
        }
        if display.show_time {
            append(&format_card_time(
                &item.created_at,
                display.time_format,
                self.language,
                chrono::Local::now().naive_local(),
            ));
        }
        if card_note::note_title(item).is_some() {
            append(tr(self.language, "备注", "Note"));
        }
        if display.show_content_type
            && (!display.show_time
                || (is_image && display.large_image)
                || !matches!(item.content_type.as_str(), "text" | "url" | "image"))
        {
            append(kind);
        }
        if let Some(detail) = detail {
            append(&detail);
        }
        if display.show_byte_size {
            let size = if is_files {
                file_total_size
            } else {
                Some(item.byte_size.max(0) as u64)
            };
            if let Some(size) = size {
                append(&format_bytes(size));
            }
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
        let icon: Icon = icon.into();
        let button_radius = crate::card_radius::action_bar_button_radius(cx);
        Button::new((name, id as usize))
            .ghost()
            .xsmall()
            .size(px(visual::SPACE_6))
            .flex_shrink_1()
            .rounded(button_radius)
            .icon(icon)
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

    pub(super) fn render_row_action_bar(
        &self,
        item: &DbClipboardItem,
        layout: &ActionBar,
        cx: &Context<Self>,
    ) -> Div {
        // Drop optional actions before shrinking the pin/delete hit targets.
        // Copy, favorite, select and translate remain in the row context menu.
        let count = layout.count;
        // Kit sizes the icon from Button's control size, independently of the hit box.
        let button = |button: Button| {
            button
                .with_size(gpui_kit::component::Size::Medium)
                .size(layout.button)
                .flex_none()
        };
        let id = item.id;
        let marked = self.selected_ids.contains(&id);
        let favorite = item.is_favorite;
        let favorite_only = self.history.favorite_only();
        let pinned = item.pinned_in(favorite_only);
        let translation_open = self.translation.inline_for(item).is_some();
        h_flex()
            .w(layout.width)
            .flex_none()
            .h(layout.button)
            .gap(layout.gap)
            .text_color(cx.theme().foreground)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                }),
            )
            .when(count >= 5, |bar| {
                bar.child(button(self.action_button(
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
                )))
            })
            .when(count >= 4, |bar| {
                bar.child(button(self.action_button(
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
                )))
            })
            .child(button(self.action_button(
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
            )))
            .when(count == 6, |bar| {
                bar.child(button(self.action_button(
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
                )))
            })
            .when(count >= 3, |bar| {
                bar.child(button(self.action_button(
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
                )))
            })
            .child(button(self.action_button(
                "delete",
                id,
                Icon::new(gpui_kit::assets::IconName::Trash).text_color(cx.theme().danger),
                tr(self.language, "删除", "Delete"),
                self.history.loading || self.batch_pending,
                false,
                cx,
                move |this, _, window, cx| this.request_delete_item(id, window, cx),
            )))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ActionBar, ActionPosition, CardActionBarPosition, CardDensity, DisplayPreference,
        FOOTER_RESERVE, HistoryLayoutMode, history_masonry::Columns, px, visual,
    };

    #[test]
    fn masonry_preserves_pin_delete_and_clears_the_marker_and_summary() {
        for viewport in [320., 420.] {
            for count in [2, 3] {
                for density in [
                    CardDensity::Compact,
                    CardDensity::Standard,
                    CardDensity::Spacious,
                ] {
                    let card = Columns::new(px(viewport), density, count).card_width;
                    let width = visual::history_card_body_width(card, density);
                    for position in [
                        CardActionBarPosition::Bottom,
                        CardActionBarPosition::TopRight,
                    ] {
                        let display = DisplayPreference {
                            layout_mode: HistoryLayoutMode::Masonry,
                            card_density: density,
                            action_bar_position: position,
                            ..Default::default()
                        };
                        for pin in [px(0.), px(35.)] {
                            let bar = ActionBar::new(display, width, pin, true);
                            assert!(bar.width >= px(2. * visual::METADATA_ROW_HEIGHT));
                            if bar.position == ActionPosition::Footer {
                                assert!(bar.width + px(FOOTER_RESERVE) <= width);
                            } else {
                                if position == CardActionBarPosition::TopRight {
                                    assert!(bar.right >= pin);
                                    assert_eq!(bar.position.extra_bottom_padding(), 0.);
                                } else {
                                    assert!(
                                        bar.position.extra_bottom_padding()
                                            >= f32::from(bar.button)
                                    );
                                }
                                assert!(
                                    bar.overlay_width() + bar.right + bar.inset
                                        <= card - px(2. * visual::BORDER_WIDTH)
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn narrow_list_keeps_all_actions_in_the_footer() {
        let display = DisplayPreference::default();
        let width = visual::history_body_width(px(320.), display.card_density);
        let bar = ActionBar::new(display, width, px(35.), true);
        assert!(bar.position == ActionPosition::Footer);
        assert_eq!(bar.count, 6);
    }
}

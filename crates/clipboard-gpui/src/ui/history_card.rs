use super::file_cards::{FileCardAvailability, FileCardKind};
use super::presentation::content_type_label;
use super::row_actions::{ActionBar, ActionPosition};
use super::*;

#[derive(Default)]
struct CardHover {
    content: bool,
    actions: bool,
}

impl ClipboardView {
    pub(super) fn render_row(
        &self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_row_with_height(index, self.row_sizes[index].height, window, cx)
    }

    pub(super) fn render_row_with_height(
        &self,
        index: usize,
        row_height: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(item) = self.history.items[index].as_ref() else {
            return self.render_skeleton_row(index, cx);
        };
        let id = item.id;
        let is_image = item.content_type == "image";
        let is_files = item.content_type == "files";
        let measured = self.history_layout.row(id);
        let file_info = self.file_card_info.get(&id);
        let thumbnail_path = if is_image {
            item.image_path.as_ref().map(PathBuf::from)
        } else {
            file_info.and_then(|info| info.image_path.clone())
        };
        let file_warning = file_info.and_then(|info| match info.availability {
            FileCardAvailability::Available => None,
            FileCardAvailability::Missing => {
                Some(tr(self.language, "源文件已失效", "Source file missing"))
            }
            FileCardAvailability::Unreadable => {
                Some(tr(self.language, "文件无法读取", "File unreadable"))
            }
        });
        let file_icon = if file_warning.is_some() {
            IconName::TriangleAlert
        } else if file_info
            .is_some_and(|info| matches!(info.kind, FileCardKind::Folder | FileCardKind::Multiple))
        {
            IconName::Folder
        } else {
            IconName::File
        };
        let image_too_large = file_info.is_some_and(|info| info.image_too_large);
        let kind = content_type_label(self.language, &item.content_type);
        let summary = self.row_summary(
            item,
            kind,
            measured.file_count,
            file_warning,
            image_too_large,
            file_info.and_then(|info| info.total_size),
        );
        let focused = self.history.selected == Some(id);
        let selected = focused && !self.batch_mode;
        let selection_order = self.selected_ids.get_index_of(&id).map(|index| index + 1);
        let marked = selection_order.is_some();
        let note = card_note::note_title(item);
        let search = self.row_search.as_ref();
        let card = drag_visual::HistoryCardSnapshot {
            is_image,
            is_files,
            is_pinned: item.pinned_in(self.history.favorite_only()),
            card_index: index,
            source_app_name: item
                .source_app_name
                .as_deref()
                .filter(|_| self.display.value.show_source_app)
                .map(|stored| {
                    source_app_visible_name(stored, false)
                        .trim()
                        .to_owned()
                        .into()
                }),
            source_app_icon: item
                .source_app_icon
                .as_deref()
                .filter(|_| self.display.value.show_source_app)
                .map(|path| path.to_owned().into()),
            display: DisplayPreference {
                show_card_number: self.display.value.show_card_number && !self.batch_mode,
                ..self.display.value
            },
            language: self.language,
            summary: summary.into(),
            title: drag_visual::CardText::searched(measured.title.clone(), search, cx),
            is_note: note.is_some(),
            source_match: card_note::matching_source(item, search)
                .map(|source| drag_visual::CardText::searched(source.to_owned(), search, cx)),
            thumbnail: thumbnail_path.as_ref().and_then(|path| {
                self.thumbnails
                    .source(&self.thumbnail_key(item, path.clone()))
            }),
            thumbnail_path,
            file_warning: file_warning.is_some(),
            file_icon,
            selected: selected || marked,
        };
        let hovered = window.use_keyed_state(("history-hover", id as usize), cx, |_, _| {
            CardHover::default()
        });
        let action_hover = hovered.clone();
        let is_hovered = hovered.read(cx).content || hovered.read(cx).actions;
        let hover_background = if is_hovered {
            cx.theme().list_hover
        } else {
            cx.theme().colors.list
        };
        // 定位标记不随悬停或选中变化：主题色描边加左侧色条。
        let located = self.located == Some(id);
        let locate_color = cx.theme().primary;
        let border = if located {
            locate_color
        } else if focused {
            cx.theme().list_active_border
        } else {
            crate::design_system::container_border(cx)
        };
        let motion = gpui_kit::base::motion::Transition::new(crate::design_system::MOTION_STANDARD)
            .easing(cx.theme().motion.easing_move.clone());
        // Hover and selection share one color transition so keyboard navigation
        // does not snap the card surface between two unrelated states.
        // Translucent surfaces still snap to avoid additive-alpha fringes.
        let background_target = if card.selected {
            cx.theme().list_active
        } else {
            hover_background
        };
        let background = if cx.theme().colors.list.a < 1. {
            background_target
        } else {
            let channel = if cx.theme().is_dark() {
                "history-surface-dark"
            } else {
                "history-surface-light"
            };
            visual::transition_color(
                ElementId::from((channel, id as usize)),
                background_target,
                motion.clone(),
                window,
                cx,
            )
        };
        let keyboard_actions =
            focused && self.keyboard_row_actions && self.list_focus.is_focused(window);
        let action_target = if (is_hovered || keyboard_actions) && !self.card_drag_active(cx) {
            1.0_f32
        } else {
            0.0
        };
        // A mouse move toward the bar must not dismiss a keyboard reveal.
        // Reduce-motion skips the fade and shows or hides the bar immediately.
        let action_opacity = if cx.reduce_motion() {
            action_target
        } else {
            gpui_kit::base::motion::transition(
                ElementId::from(("history-actions-opacity", id as usize)),
                action_target,
                motion,
                window,
                cx,
            )
        };
        let inline_translation = self.translation.inline_for(item);
        let body_width = self.history_layout.body_width();
        let clearance = if card.is_pinned {
            drag_visual::pin_marker_clearance(card.display.pin_marker_style, cx)
        } else {
            px(0.)
        };
        let layout = ActionBar::new(
            card.display,
            body_width,
            clearance,
            self.translation.config.enabled && item.kind().is_some_and(|kind| kind.is_text_like()),
        );
        let actions = (!self.batch_mode && action_opacity > 0.).then(|| {
            self.render_row_action_bar(item, &layout, cx)
                .id(("history-row-actions", id as usize))
                .block_mouse_except_scroll()
                .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                    action_hover.update(cx, |hovered, _| hovered.actions = *is_hovered);
                    if *is_hovered {
                        this.close_hover_preview("row_actions_hovered", cx);
                    }
                    cx.notify();
                }))
                .opacity(action_opacity)
        });
        let (action_width, actions, overlay) = match layout.position {
            ActionPosition::Footer => {
                let width = if self.batch_mode {
                    px(0.)
                } else {
                    layout.width
                };
                (width, actions.map(IntoElement::into_any_element), None)
            }
            ActionPosition::TopRight | ActionPosition::BottomRight => {
                let overlay = actions.map(|bar| {
                    let bar = if layout.position == ActionPosition::TopRight {
                        bar.top(layout.inset)
                    } else {
                        bar.bottom(layout.inset)
                    };
                    bar.absolute()
                        .right(layout.right)
                        .w(layout.overlay_width())
                        .h(px(visual::CONTROL_HEIGHT_COMPACT))
                        .px(px(visual::SPACE_1 * 0.5))
                        .rounded(crate::card_radius::card_radius(cx))
                        .bg(cx.theme().popover)
                        .text_color(cx.theme().popover_foreground)
                        .border_1()
                        .border_color(cx.theme().border)
                        .shadow(visual::control_shadow())
                });
                (px(0.), None, overlay)
            }
        };
        let surface = card
            .surface_at_width(
                Some(body_width),
                drag_visual::CardSurface::History {
                    background,
                    border,
                    translated: inline_translation.is_some(),
                    selection_order,
                    window,
                    action_width,
                    actions,
                    source_filter: (!self.batch_mode && self.display.value.show_source_app)
                        .then(|| cx.weak_entity()),
                },
                cx,
            )
            .children(overlay)
            .id(("history-card-surface", id as usize))
            .on_hover(cx.listener(move |this, is_hovered: &bool, window, cx| {
                hovered.update(cx, |hovered, _| hovered.content = *is_hovered);
                this.set_hover_source(id, *is_hovered, window, cx);
                cx.notify();
            }))
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                    // Native menus can close without changing this card's cached hover state.
                    if !this.hover_source_active {
                        this.set_hover_source(id, true, window, cx);
                    }
                    this.update_hover_anchor(id, event.position.y, cx);
                }),
            );
        let measured_size = Rc::new(Cell::new(size(px(0.), px(0.))));
        let drag_enabled = !self.reorder_pending
            && !self.history.loading
            && !self.batch_pending
            && (!self.batch_mode || marked);
        let live_drag_source = self.card_drag_active(cx) && self.drag_source_id() == Some(id);
        let card_spacing = visual::card_spacing(self.display.value.card_density);
        let bottom = self.history_row_bottom(index);
        let (source_height, source_bottom) = match inline_translation {
            Some(_) => (row_height - measured.inline_height - bottom, px(0.)),
            None => (row_height, bottom),
        };
        let entity = cx.entity();
        let card_flash = self
            .copy_flash
            .filter(|flash| flash.id == id && !cx.reduce_motion());
        let row = div()
            .id(("history-row", id as usize))
            .relative()
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                if hover_zoom_modifier(event.modifiers)
                    && this.zoom_hover_from_card(
                        id,
                        event.delta.pixel_delta(window.line_height()).y,
                        cx,
                    )
                {
                    cx.stop_propagation();
                }
            }))
            .h(source_height)
            .px(px(PAGE_PADDING))
            .pt(px(card_spacing))
            .pb(source_bottom)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.close_history_menu(cx);
                if !event.is_keyboard() && this.drag_release_pending {
                    return;
                }
                this.activate_row(id, event.modifiers().shift, window, cx);
            }))
            .when(drag_enabled, |row| {
                #[cfg(target_os = "linux")]
                let payload_owner = entity.clone();
                let favorite = item.is_favorite;
                let drag = HistoryDrag {
                    id,
                    batch_count: if self.batch_mode {
                        self.selected_ids.len()
                    } else {
                        0
                    },
                    files_only: Cell::new(false),
                    #[cfg(target_os = "linux")]
                    wayland_files: Default::default(),
                    pinned: card.is_pinned,
                    favorite_only: self.history.favorite_only(),
                    group_id: self.history.group_id(),
                    generation: self.history.generation,
                    card,
                    size: measured_size.clone(),
                    favorite_drop: self.favorite_drop.clone(),
                    native_preview: false,
                };
                let row = row
                    .cursor_grab()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, _| {
                            if !this.batch_mode {
                                this.history_press = Some((id, this.history.generation));
                            }
                        }),
                    )
                    .on_drag(drag, move |drag, offset, window, cx| {
                        // A nonactivating panel does not own Windows' keyboard queue.
                        #[cfg(windows)]
                        let files_only = input::control_pressed();
                        #[cfg(not(windows))]
                        let files_only = window.modifiers().control;
                        drag.files_only.set(files_only);
                        let mut preview = drag.clone();
                        preview.set_export_hint(files_only);
                        entity.update(cx, |this, cx| {
                            this.history_press = None;
                            this.favorite_drop.begin(drag.favorite_only, favorite);
                            this.close_hover_preview("card_drag_started", cx);
                            this.history.selected = Some(drag.id);
                            this.drop_target = None;
                            this.drag_motion.hovered = None;
                            this.start_card_drag_scroll(window, cx);
                            preview.native_preview = this.begin_card_drag(
                                external_drag::CardDrag::History(Rc::new(preview.clone())),
                                offset,
                                window,
                                cx,
                            );
                            this.history_drag_uses_gpui = !preview.native_preview;
                            cx.notify();
                        });
                        cx.new(|_| preview)
                    });
                #[cfg(target_os = "linux")]
                let row = row.external_drag_payload(move |drag: &HistoryDrag, window, cx| {
                    if native_window::window_id(window).is_some() {
                        return None;
                    }
                    payload_owner.update(cx, |owner, cx| owner.wayland_drag_payload(drag, cx))
                });
                row
            })
            .child(
                canvas(
                    move |bounds, _, _| measured_size.set(bounds.size),
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .when(located, |row| {
                row.child(
                    div()
                        .absolute()
                        .left(px(3.))
                        .top(px(card_spacing))
                        .bottom(source_bottom)
                        .w(px(4.))
                        .rounded_full()
                        .bg(locate_color),
                )
            })
            .child(surface.when_some(card_flash, |card, flash| {
                card.child(copy_flash::overlay(
                    flash.token,
                    flash.kind,
                    cx.theme().primary,
                ))
            }));
        let source = self.history_row_menu(row, item, cx);
        let row = div()
            .flex()
            .flex_col()
            .w_full()
            .h(row_height)
            .when(live_drag_source, |row| row.opacity(0.))
            .child(source)
            .when_some(inline_translation, |row, state| {
                row.pb(bottom)
                    .child(self.inline_translation_panel(id, state, border, cx))
            });
        let positioned = if self.display.value.layout_mode
            == clipboard_core::preferences::HistoryLayoutMode::List
            && let Some(offset) = self
                .reorder_offsets
                .get(&id)
                .filter(|_| !self.card_drag_active(cx))
        {
            visual::reflow(
                row,
                *offset,
                format!("reorder-feedback-{}-{id}", self.feedback_revision),
                window,
                cx,
            )
        } else {
            let (from, to) = self.drag_motion.offsets(index, &self.row_offsets);
            if from != 0. || to != 0. {
                visual::drag_yield(
                    row,
                    from,
                    to,
                    self.drag_motion.started,
                    self.drag_motion.progress.clone(),
                    cx,
                )
            } else {
                row.into_any_element()
            }
        };
        // VirtualList assigns its row root a fixed origin via prepaint_at. Move a child
        // within that root so relative offsets survive the list's positioning.
        div()
            .w_full()
            .h(row_height)
            .child(positioned)
            .into_any_element()
    }

    /// Rows whose page has not arrived yet render as fixed-height placeholders.
    /// They never carry data, so every interactive gesture naturally skips them.
    fn render_skeleton_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let spacing = visual::card_spacing(self.display.value.card_density);
        let padding = visual::card_padding(self.display.value.card_density);
        let height = self
            .row_sizes
            .get(index)
            .map(|size| size.height)
            .unwrap_or_else(|| px(visual::row_height(self.display.value.card_density, 1)));
        div()
            .w_full()
            .h(height)
            .px(px(PAGE_PADDING))
            .pt(px(spacing))
            .pb(self.history_row_bottom(index))
            .child(
                div()
                    .size_full()
                    .p(px(padding))
                    .rounded(crate::card_radius::card_radius(cx))
                    .border_1()
                    .border_color(cx.theme().border)
                    .flex()
                    .items_center()
                    .gap(px(visual::SPACE_3))
                    .child(
                        div()
                            .size(px(visual::SPACE_6))
                            .rounded(cx.theme().radius)
                            .bg(cx.theme().muted),
                    )
                    .child(
                        div()
                            .h(px(visual::TEXT_SMALL))
                            .w(px(160.))
                            .rounded_full()
                            .bg(cx.theme().muted),
                    ),
            )
            .into_any_element()
    }
}

use super::*;
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::{
    description_list::DescriptionList,
    input::Escape as EditorEscape,
    menu::{DropdownMenu, PopupMenuItem},
    spinner::Spinner,
    toolbar::Toolbar,
    tooltip::Tooltip,
};

pub(super) fn title(language: LanguagePreference) -> &'static str {
    tr(language, "剪贴板详情", "Clipboard details")
}

pub(super) struct DetailWindow {
    owner: WeakEntity<ClipboardView>,
    focus: FocusHandle,
    expanded: bool,
    _subscriptions: [Subscription; 2],
}

impl DetailWindow {
    pub(super) fn new(
        owner: &Entity<ClipboardView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let changes = cx.observe_in(owner, window, |_, _, _, cx| cx.notify());
        let release =
            cx.observe_release_in(owner, window, |_, _, window, _| window.remove_window());
        window_lifecycle::bind_satellite_release(owner.downgrade(), window, cx);
        Self {
            owner: owner.downgrade(),
            focus,
            expanded: false,
            _subscriptions: [changes, release],
        }
    }

    fn toggle_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |owner, cx| {
            let locked = !owner.detail.locked();
            owner.detail.cursor.locked = locked;
            native_window::set_above(window, locked);
            if !locked {
                let _ = owner.main_window.update(cx, |_, main, cx| {
                    if native_window::is_window_shown(main)
                        && !native_window::is_window_minimized(main)
                    {
                        placement::follow(main, window, cx);
                    }
                });
            }
            cx.notify();
        });
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !cx.has_active_drag() && !window.has_active_dialog(cx) {
            cx.stop_propagation();
            window.remove_window();
        }
    }

    fn header(
        &self,
        owner: &ClipboardView,
        document: Option<&Document>,
        cx: &Context<Self>,
    ) -> TitleBar {
        let language = owner.language;
        let label = move |zh, en| tr(language, zh, en);
        let locked = owner.detail.locked();
        let lock = if locked {
            label("取消固定，跟随列表", "Unlock and follow selection")
        } else {
            label("固定当前详情", "Lock this preview")
        };
        let mut tools = Toolbar::new("detail-actions").small().p_0().gap_1().child(
            icon_button("detail-lock", KitIcon::Pin, lock)
                .selected(locked)
                .disabled(!locked && document.is_none())
                .on_click(cx.listener(|this, _, window, cx| this.toggle_lock(window, cx))),
        );
        if let Some(doc) = document {
            let item = &doc.item;
            let id = item.id;
            let favorite = item.is_favorite;
            let favorite_only = owner.history.favorite_only();
            let pinned = item.pinned_in(favorite_only);
            let editable = item.kind().is_some_and(|kind| kind.is_text_like());
            let busy = owner.batch_mode
                || owner.batch_pending
                || owner.history.loading
                || owner.clear_all_pending
                || owner.confirmation.is_some()
                || owner.note_original.is_some();
            let target = self.owner.clone();
            let favorite_label = if favorite {
                label("取消收藏", "Unfavorite")
            } else {
                label("收藏", "Favorite")
            };
            let copy = self.owner.clone();
            let actions = self.owner.clone();
            let more = icon_button("detail-more", IconName::Ellipsis, label("更多", "More"))
                .small()
                .disabled(busy)
                .dropdown_menu(move |menu, _, _| {
                    let item = |label, icon: KitIcon, action| {
                        let owner = actions.clone();
                        PopupMenuItem::new(label)
                            .icon(Icon::new(icon).size(px(visual::ICON_SIZE)))
                            .on_click(move |_, _, cx| dispatch(&owner, id, &action, cx))
                    };
                    let pin_label = if pinned {
                        label("取消置顶记录", "Unpin record")
                    } else {
                        label("置顶记录", "Pin record")
                    };
                    menu.when(!favorite_only || favorite, |menu| {
                        menu.item(item(
                            pin_label,
                            if pinned {
                                KitIcon::PinOff
                            } else {
                                KitIcon::Pin
                            },
                            HistoryMenuAction::TogglePin { favorite_only },
                        ))
                    })
                    .when(editable, |menu| {
                        menu.item(item(
                            label("编辑正文", "Edit text"),
                            KitIcon::FileText,
                            HistoryMenuAction::Edit,
                        ))
                    })
                    .item(item(
                        label("编辑备注", "Edit note"),
                        KitIcon::FileText,
                        HistoryMenuAction::EditNote,
                    ))
                    .separator()
                    .item(item(
                        label("删除记录", "Delete record"),
                        KitIcon::Trash,
                        HistoryMenuAction::Delete,
                    ))
                });
            tools = tools
                .child(
                    icon_button("detail-favorite", IconName::Heart, favorite_label)
                        .selected(favorite)
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            dispatch(&target, id, &HistoryMenuAction::ToggleFavorite, cx);
                        }),
                )
                .child(
                    icon_button(
                        "detail-copy",
                        IconName::Copy,
                        label("复制整条", "Copy entire item"),
                    )
                    .disabled(busy || owner.paste_state.pending())
                    .on_click(move |_, _, cx| {
                        dispatch(&copy, id, &HistoryMenuAction::Copy, cx);
                    }),
                )
                .content(more);
        }
        TitleBar::new().bg(cx.theme().sidebar).child(
            h_flex()
                .flex_1()
                .min_w_0()
                .justify_between()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_medium()
                        .child(title(language)),
                )
                .child(
                    div()
                        .flex_none()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(tools),
                ),
        )
    }

    fn metadata(
        &self,
        doc: &Document,
        language: LanguagePreference,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let fields = doc.information.detail_fields(language);
        let count = fields.len();
        let available = window.viewport_size().width - px(64.);
        let columns = ((f32::from(available) / f32::from(cx.theme().font_size * 7.)).floor()
            as usize)
            .clamp(2, 6)
            .min(count.max(1));
        let visible = if self.expanded { count } else { columns };
        let mut summary = DescriptionList::vertical()
            .small()
            .bordered(false)
            .columns(columns);
        for (index, (name, value)) in fields.into_iter().take(visible).enumerate() {
            let cell = div()
                .id(("detail-field", index))
                .min_w_0()
                .text_sm()
                .truncate()
                .child(value.clone())
                .tooltip(move |window, cx| Tooltip::new(value.clone()).build(window, cx));
            summary = summary.item(name, cell.into_any_element(), 1);
        }
        let toggle = if self.expanded {
            tr(language, "收起信息", "Show less")
        } else {
            tr(language, "全部信息", "Show all fields")
        };
        h_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .child(div().flex_1().min_w_0().child(summary))
            .when(count > columns, |row| {
                row.child(
                    icon_button("detail-fields", IconName::Info, toggle)
                        .small()
                        .selected(self.expanded)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.expanded = !this.expanded;
                            cx.notify();
                        })),
                )
            })
    }
}

fn icon_button(id: &'static str, icon: impl Into<Icon>, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .size(px(visual::CONTROL_HEIGHT_COMPACT))
        .icon(icon.into().small())
        .tooltip(label)
        .accessibility_label(label)
}

/// Run record commands in the main Root so edit and delete use the same
/// dialogs, draft guards and original-format copy protocol as a history row.
fn dispatch(owner: &WeakEntity<ClipboardView>, id: i64, action: &HistoryMenuAction, cx: &mut App) {
    let Some(owner) = owner.upgrade() else { return };
    let main = owner.read(cx).main_window;
    let _ = main.update(cx, |_, window, cx| {
        owner.update(cx, |view, cx| {
            if view.detail.item(id).is_none() || window.has_active_dialog(cx) {
                return;
            }
            view.perform_history_menu_action(id, action, window, cx);
            if window.has_active_dialog(cx) {
                // The dropdown is still dismissing in the detail window. Give
                // the main Root the next frame even if the pointer stays here.
                window.defer(cx, |window, cx| {
                    if !window.has_active_dialog(cx) {
                        return;
                    }
                    if !native_window::is_window_shown(window)
                        || native_window::is_window_minimized(window)
                    {
                        native_window::set_window_visible(window, true);
                    }
                    native_window::activate_for_input(window);
                    window.refresh();
                });
            }
        });
    });
}

impl Render for DetailWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div();
        };
        let view = owner.read(cx);
        let language = view.language;
        let page = view.detail.page.clone();
        let document = match &page {
            Page::Ready(doc) => Some(doc.as_ref()),
            _ => None,
        };
        let loading = view.history.loading && !view.detail.locked();
        let mut root = window_shell(cx)
            .key_context("HistoryDetail")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &DismissOrHide, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &EditorEscape, window, cx| this.close(window, cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if !this.focus.is_focused(window)
                    || event.keystroke.modifiers != Modifiers::default()
                {
                    return;
                }
                let step = match event.keystroke.key.as_str() {
                    "up" => -1,
                    "down" => 1,
                    _ => return,
                };
                let _ = this.owner.update(cx, |owner, cx| {
                    if !owner.detail.locked() && !owner.history.loading {
                        owner.select(step, ScrollStrategy::Nearest, cx);
                    }
                });
            }))
            .child(self.header(view, document, cx));
        if let Some(doc) = document {
            let fields = self.metadata(doc, language, window, cx);
            let header = v_flex()
                .flex_none()
                .w_full()
                .h_auto()
                .max_h(relative(0.35))
                .px_3()
                .py_2()
                .gap_2()
                .bg(cx.theme().group_box)
                .border_b_1()
                .border_color(cx.theme().border)
                .child(fields)
                .when_some(doc.information.note.clone(), |header, note| {
                    header.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .whitespace_normal()
                            .child(note),
                    )
                })
                .overflow_y_scrollbar()
                .id(("detail-meta", doc.item.id as usize));
            return root.child(header).child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .overflow_hidden()
                    .p_2()
                    .child(doc.body.render(language, window, cx)),
            );
        }
        let status = v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .p_4()
            .gap_2();
        root = root.child(match page {
            Page::Error(message) => status.child(Alert::error("detail-error", message)).child(
                Button::new("detail-retry")
                    .small()
                    .label(tr(language, "重试", "Retry"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = this.owner.update(cx, |owner, cx| {
                            owner.detail.invalidate();
                            cx.notify();
                        });
                    })),
            ),
            Page::Missing => status.child(tr(language, "此记录已删除", "This item was deleted")),
            Page::Empty if !loading => status.child(tr(language, "未选择记录", "No item selected")),
            _ => status
                .child(Spinner::new().small())
                .child(tr(language, "正在加载", "Loading")),
        });
        root
    }
}

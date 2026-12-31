use super::file_cards::{copy_or_paste_label, save_as_suggested_name};
use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};

struct RowMenu<'a> {
    view: &'a Entity<ClipboardView>,
    id: i64,
    language: LanguagePreference,
    can_paste: bool,
    paste_pending: bool,
}

impl RowMenu<'_> {
    fn item(
        &self,
        label: impl Into<SharedString>,
        disabled: bool,
        action: HistoryMenuAction,
        key: Option<Kbd>,
    ) -> PopupMenuItem {
        menu_rows::note_menu_row(menu_rows::RowKind::Item);
        let label = label.into();
        let item = if let Some(key) = key.filter(|_| !disabled) {
            let name = label.clone();
            PopupMenuItem::element(move |_, _| {
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                    .child(key.clone().whitespace_nowrap())
            })
            .accessibility_label(name)
        } else {
            PopupMenuItem::new(label)
        };
        self.command(item, disabled, action)
    }

    // Submenu commands share the click path, but never add rows to the parent hit map.
    fn command(
        &self,
        item: PopupMenuItem,
        disabled: bool,
        action: HistoryMenuAction,
    ) -> PopupMenuItem {
        let view = self.view.clone();
        let id = self.id;
        let icon = match &action {
            HistoryMenuAction::Paste | HistoryMenuAction::PasteOriginal => IconName::Replace,
            HistoryMenuAction::PastePlainText
            | HistoryMenuAction::PasteAsFormat(_)
            | HistoryMenuAction::PasteTransformed(_)
            | HistoryMenuAction::Edit
            | HistoryMenuAction::EditNote => IconName::FileText,
            HistoryMenuAction::Copy | HistoryMenuAction::CopyPath => IconName::Copy,
            HistoryMenuAction::CopyAsFile | HistoryMenuAction::SaveAs(_) => IconName::File,
            HistoryMenuAction::Reveal => IconName::ExternalLink,
            HistoryMenuAction::Translate => IconName::Languages,
            HistoryMenuAction::ToggleFavorite => IconName::Heart,
            HistoryMenuAction::TogglePin { .. } => IconName::Pin,
            HistoryMenuAction::MoveToGroup => IconName::Folder,
            HistoryMenuAction::Select => IconName::Check,
            HistoryMenuAction::Locate => IconName::ClipboardList,
            HistoryMenuAction::Delete => IconName::Trash,
        };
        item.icon(Icon::new(icon).size(px(visual::ICON_SIZE)))
            .disabled(disabled)
            .on_click(move |_, _, cx| {
                run_history_menu_action(&view, id, &action, cx);
            })
    }

    fn conversions(
        &self,
        mut menu: PopupMenu,
        items: impl IntoIterator<Item = (&'static str, HistoryMenuAction)>,
    ) -> PopupMenu {
        let prefix = if self.can_paste {
            tr(self.language, "粘贴为", "Paste as")
        } else {
            tr(self.language, "复制为", "Copy as")
        };
        for (label, action) in items {
            menu = menu.item(self.command(
                PopupMenuItem::new(format!("{prefix} {label}")),
                self.paste_pending,
                action,
            ));
        }
        menu
    }
}

fn separated(menu: PopupMenu) -> PopupMenu {
    menu_rows::note_menu_row(menu_rows::RowKind::Separator);
    menu.separator()
}

fn run_history_menu_action(
    view: &Entity<ClipboardView>,
    id: i64,
    action: &HistoryMenuAction,
    cx: &mut App,
) {
    let main = view.read(cx).main_window;
    let _ = main.update(cx, |_, main_window, cx| {
        view.update(cx, |this, cx| {
            this.perform_history_menu_action(id, action, main_window, cx);
        });
    });
}

fn action_submenu(
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
    title: &'static str,
    build: impl FnOnce(PopupMenu) -> PopupMenu,
) -> PopupMenu {
    // Kit draws its Submenu inline; the native window layer hosts our child instead.
    let visible = PopupMenu::build(window, cx, |menu, _, _| {
        build(menu.min_w(px(216.)).max_w(px(320.)))
    });
    menu_rows::note_submenu_row(visible);
    menu.item(
        PopupMenuItem::element(move |_, cx| {
            div()
                .id(title)
                .flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(title)
                .child(
                    Icon::new(IconName::ChevronRight)
                        .xsmall()
                        .text_color(cx.theme().muted_foreground),
                )
        })
        .accessibility_label(title),
    )
}

impl ClipboardView {
    pub(super) fn perform_history_menu_action(
        &mut self,
        id: i64,
        action: &HistoryMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.history.loading
            || self.batch_pending
            || !self
                .history
                .items
                .iter()
                .flatten()
                .any(|item| item.id == id)
        {
            return;
        }
        // 单条进入多选：允许在 batch_mode 外（及内）勾选本条，不经全选。
        if matches!(action, HistoryMenuAction::Select) {
            self.toggle_selection(id, false, window, cx);
            return;
        }
        if self.batch_mode {
            return;
        }
        self.history.selected = Some(id);
        match action {
            HistoryMenuAction::Paste => self.paste_selected(id, window, cx),
            HistoryMenuAction::PasteOriginal => {
                self.copy_or_paste_generic(id, CopyMode::Original, window, cx)
            }
            HistoryMenuAction::PastePlainText => self.copy_or_paste_plain_text(id, window, cx),
            HistoryMenuAction::PasteAsFormat(format) => {
                self.copy_or_paste_format(id, *format, window, cx)
            }
            HistoryMenuAction::PasteTransformed(transform) => {
                self.copy_or_paste_transform(id, *transform, window, cx)
            }
            HistoryMenuAction::Copy => {
                self.send(
                    Command::Copy {
                        id,
                        mode: CopyMode::Original,
                        purpose: CopyPurpose::Copy,
                    },
                    cx,
                );
            }
            HistoryMenuAction::CopyPath => self.copy_or_paste_path(id, window, cx),
            HistoryMenuAction::CopyAsFile => self.copy_or_paste_image_file(id, window, cx),
            HistoryMenuAction::Edit => self.open_editor(id, true, window, cx),
            HistoryMenuAction::Translate => {
                self.start_translation(clipboard_platform::TranslationSource::History(id), cx)
            }
            HistoryMenuAction::EditNote => self.open_editor(id, false, window, cx),
            HistoryMenuAction::Reveal => {
                self.send(Command::RevealInExplorer(id), cx);
            }
            HistoryMenuAction::SaveAs(name) => self.start_save_as(id, name.clone(), cx),
            HistoryMenuAction::ToggleFavorite => {
                if self.send(Command::ToggleFavorite(id), cx) {
                    self.start_favorite_flash(id, cx);
                }
            }
            HistoryMenuAction::TogglePin { favorite_only } => {
                self.toggle_history_pin(id, *favorite_only, cx);
            }
            HistoryMenuAction::MoveToGroup => {
                if self.display.value.groups_enabled && !self.group_move_disabled() {
                    self.group_move_id = Some(id);
                }
            }
            HistoryMenuAction::Select => {}
            HistoryMenuAction::Locate => self.locate_in_timeline(id, window, cx),
            HistoryMenuAction::Delete => {
                self.request_delete_item(id, window, cx);
            }
        }
        cx.notify();
    }
    fn save_as_suggested_for(item: &DbClipboardItem) -> Option<String> {
        if item.content_type == "image" {
            item.image_path.as_deref().and_then(save_as_suggested_name)
        } else if item.content_type == "files" {
            clipboard_core::parse_file_paths_for_display(item.file_paths.as_deref())
                .into_iter()
                .next()
                .and_then(save_as_suggested_name)
        } else {
            None
        }
    }

    pub(super) fn history_row_menu(
        &self,
        row: Stateful<Div>,
        item: &DbClipboardItem,
        cx: &Context<Self>,
    ) -> AnyElement {
        if self.batch_mode {
            return row.into_any_element();
        }
        let id = item.id;
        let entity = cx.entity();
        row.on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            let view = entity.read(cx);
            if view.batch_mode || view.batch_pending || view.history.loading {
                return;
            }
            let Some(item) = view
                .history
                .items
                .iter()
                .flatten()
                .find(|item| item.id == id)
            else {
                return;
            };
            let is_image = item.content_type == "image";
            let is_files = item.content_type == "files";
            let kind = item.kind();
            let is_rich_item = kind.is_some_and(|kind| kind.is_rich());
            let is_text_item = matches!(item.content_type.as_str(), "text" | "url");
            let favorite = item.is_favorite;
            let favorite_only = view.history.favorite_only();
            let pinned = item.pinned_in(favorite_only);
            let text_like = kind.is_some_and(|kind| kind.is_text_like());
            let can_translate = text_like && view.translation.config.enabled;
            let translation_busy = view.translation.busy();
            let language = view.language;
            let can_paste = view.paste_state.target().is_some_and(|target| {
                view._tray.is_some() && paste::is_external_target(window, target)
            });
            let paste_pending = view.paste_state.pending();
            let prefer_plain = can_paste && text_like && view.plain_text_paste.value;
            let save_as_pending = view.save_as_pending.is_some();
            let save_as_name = Self::save_as_suggested_for(item);
            let editor_unavailable = view.todo_editor_unavailable();
            let groups_enabled = view.display.value.groups_enabled;
            let group_move_disabled = view.group_move_disabled();
            // 完整列表里定位到自身没有意义，只在筛选结果中提供。
            let can_locate = (view.located.is_none() && !view.search.read(cx).value().is_empty())
                || view.history.source_app().is_some()
                || view.history.favorite_only()
                || view.history.category() != ContentCategory::All;

            // Resolve against the list before switching to the separate native menu window.
            let activate = if paste_pending
                || view.reorder_pending
                || view.editor.id.is_some()
                || view.card_drag_active(cx)
            {
                None
            } else {
                Kbd::binding_for_action(&ActivateSelected, Some("HistoryList"), window)
            };
            let plain_text = if text_like && !paste_pending {
                Kbd::binding_for_action(&PastePlainTextSelected, Some("HistoryList"), window)
            } else {
                None
            };
            let delete = Kbd::binding_for_action(&DeleteSelected, Some("HistoryList"), window);
            let actions = RowMenu {
                view: &entity,
                id,
                language,
                can_paste,
                paste_pending,
            };
            menu_window::HistoryMenuWindow::open(
                event.position,
                window,
                cx,
                entity.clone(),
                |menu, window, cx| {
                    let menu = menu.min_w(px(240.)).max_w(px(320.));
                    let copy = tr(language, "复制", "Copy");
                    let menu = if can_paste {
                        menu.item(actions.item(
                            if prefer_plain {
                                tr(language, "粘贴纯文本", "Paste as plain text")
                            } else {
                                tr(language, "粘贴到原窗口", "Paste to previous window")
                            },
                            paste_pending,
                            HistoryMenuAction::Paste,
                            activate,
                        ))
                        .item(actions.item(
                            copy,
                            false,
                            HistoryMenuAction::Copy,
                            None,
                        ))
                    } else {
                        menu.item(actions.item(copy, false, HistoryMenuAction::Copy, activate))
                    };
                    let menu = menu
                        .when(prefer_plain, |menu| {
                            menu.item(actions.item(
                                tr(language, "按原格式粘贴", "Paste in original format"),
                                paste_pending,
                                HistoryMenuAction::PasteOriginal,
                                None,
                            ))
                        })
                        .when(text_like && !prefer_plain, |menu| {
                            menu.item(actions.item(
                                copy_or_paste_label(language, can_paste, "纯文本", "plain text"),
                                paste_pending,
                                HistoryMenuAction::PastePlainText,
                                plain_text,
                            ))
                        })
                        .when(is_rich_item, |menu| {
                            action_submenu(
                                menu,
                                window,
                                cx,
                                if can_paste {
                                    tr(language, "按格式粘贴", "Paste as format")
                                } else {
                                    tr(language, "按格式复制", "Copy as format")
                                },
                                |menu| {
                                    actions.conversions(
                                        menu,
                                        [
                                            (
                                                "HTML",
                                                HistoryMenuAction::PasteAsFormat(CopyFormat::Html),
                                            ),
                                            (
                                                "RTF",
                                                HistoryMenuAction::PasteAsFormat(CopyFormat::Rtf),
                                            ),
                                        ],
                                    )
                                },
                            )
                        })
                        .when(is_text_item, |menu| {
                            action_submenu(
                                menu,
                                window,
                                cx,
                                if can_paste {
                                    tr(language, "转换后粘贴", "Paste transformed")
                                } else {
                                    tr(language, "转换后复制", "Copy transformed")
                                },
                                |menu| {
                                    actions.conversions(
                                        menu,
                                        [
                                            (
                                                tr(language, "去除首尾空白", "Trim whitespace"),
                                                TextTransform::Trim,
                                            ),
                                            (
                                                tr(language, "去除换行", "Remove line breaks"),
                                                TextTransform::RemoveLineBreaks,
                                            ),
                                            (
                                                tr(language, "转大写", "UPPERCASE"),
                                                TextTransform::Uppercase,
                                            ),
                                            (
                                                tr(language, "转小写", "lowercase"),
                                                TextTransform::Lowercase,
                                            ),
                                            (
                                                tr(language, "翻转大小写", "Invert case"),
                                                TextTransform::InvertCase,
                                            ),
                                            (
                                                tr(language, "单词首字母大写", "Capitalize words"),
                                                TextTransform::CapitalizeWords,
                                            ),
                                            (
                                                tr(language, "驼峰转换", "camelCase"),
                                                TextTransform::CamelCase,
                                            ),
                                            ("Slugify", TextTransform::Slugify),
                                        ]
                                        .map(
                                            |(label, transform)| {
                                                (
                                                    label,
                                                    HistoryMenuAction::PasteTransformed(transform),
                                                )
                                            },
                                        ),
                                    )
                                },
                            )
                        })
                        .when(is_image, |menu| {
                            menu.item(actions.item(
                                if can_paste {
                                    tr(language, "作为文件粘贴", "Paste as file")
                                } else {
                                    tr(language, "作为文件复制", "Copy as file")
                                },
                                paste_pending,
                                HistoryMenuAction::CopyAsFile,
                                None,
                            ))
                        })
                        .when(is_image || is_files, |menu| {
                            menu.item(actions.item(
                                copy_or_paste_label(language, can_paste, "路径", "paths"),
                                paste_pending,
                                HistoryMenuAction::CopyPath,
                                None,
                            ))
                            .item(actions.item(
                                tr(language, "在资源管理器中显示", "Show in File Explorer"),
                                false,
                                HistoryMenuAction::Reveal,
                                None,
                            ))
                            .when_some(save_as_name, |menu, name| {
                                menu.item(actions.item(
                                    tr(language, "另存为", "Save as"),
                                    save_as_pending,
                                    HistoryMenuAction::SaveAs(name),
                                    None,
                                ))
                            })
                        });
                    let menu = separated(menu)
                        .when(text_like, |menu| {
                            menu.item(actions.item(
                                tr(language, "编辑", "Edit"),
                                editor_unavailable,
                                HistoryMenuAction::Edit,
                                None,
                            ))
                        })
                        .when(can_translate, |menu| {
                            menu.item(actions.item(
                                tr(language, "翻译", "Translate"),
                                translation_busy,
                                HistoryMenuAction::Translate,
                                None,
                            ))
                        })
                        .item(actions.item(
                            tr(language, "编辑备注", "Edit note"),
                            editor_unavailable,
                            HistoryMenuAction::EditNote,
                            None,
                        ));
                    let favorite_label = if favorite {
                        tr(language, "取消收藏", "Unfavorite")
                    } else {
                        tr(language, "收藏", "Favorite")
                    };
                    let pin_label = if pinned {
                        tr(language, "取消置顶", "Unpin")
                    } else {
                        tr(language, "置顶", "Pin")
                    };
                    let menu = separated(menu)
                        .item(
                            actions
                                .item(
                                    favorite_label,
                                    false,
                                    HistoryMenuAction::ToggleFavorite,
                                    None,
                                )
                                .checked(favorite),
                        )
                        .item(
                            actions
                                .item(
                                    pin_label,
                                    false,
                                    HistoryMenuAction::TogglePin { favorite_only },
                                    None,
                                )
                                .checked(pinned),
                        )
                        .item(actions.item(
                            tr(language, "选择", "Select"),
                            false,
                            HistoryMenuAction::Select,
                            None,
                        ))
                        .when(groups_enabled, |menu| {
                            menu.item(actions.item(
                                tr(language, "移动到分组", "Move to group"),
                                group_move_disabled,
                                HistoryMenuAction::MoveToGroup,
                                None,
                            ))
                        })
                        .when(can_locate, |menu| {
                            menu.item(actions.item(
                                tr(language, "定位到时间线", "Locate in timeline"),
                                false,
                                HistoryMenuAction::Locate,
                                None,
                            ))
                        });
                    separated(menu).item(
                        actions
                            .item(
                                tr(language, "删除", "Delete"),
                                false,
                                HistoryMenuAction::Delete,
                                delete,
                            )
                            .icon(
                                Icon::new(IconName::Trash)
                                    .size(px(visual::ICON_SIZE))
                                    .text_color(cx.theme().danger),
                            ),
                    )
                },
            );
        })
        .into_any_element()
    }
}

use super::file_cards::{copy_or_paste_label, save_as_suggested_name};
use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
pub(super) fn history_menu_item(
    label: impl Into<SharedString>,
    disabled: bool,
    view: Entity<ClipboardView>,
    id: i64,
    action: HistoryMenuAction,
) -> PopupMenuItem {
    menu_rows::note_menu_row(menu_rows::RowKind::Item);
    let label = label.into();
    let icon = match &action {
        HistoryMenuAction::Paste => IconName::Replace,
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
    PopupMenuItem::new(label)
        .icon(Icon::new(icon).size(px(visual::ICON_SIZE)))
        .disabled(disabled)
        .on_click(move |_, _, cx| {
            run_history_menu_action(&view, id, &action, cx);
        })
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

/// 「粘贴为/复制为」子菜单的公共构造：逐项列出 (标签, 动作)，
/// 样式与点击行为在两个子菜单（按格式/转换后）之间共享。
#[allow(clippy::too_many_arguments)]
fn transform_submenu(
    menu: PopupMenu,
    language: LanguagePreference,
    can_paste: bool,
    paste_pending: bool,
    id: i64,
    entity: &Entity<ClipboardView>,
    items: impl IntoIterator<Item = (&'static str, HistoryMenuAction)>,
) -> PopupMenu {
    let mut menu = menu.min_w(px(216.)).max_w(px(320.));
    let (menu_label, menu_label_en) = if can_paste {
        ("粘贴为", "Paste as")
    } else {
        ("复制为", "Copy as")
    };
    for (label, action) in items {
        menu = menu.item(
            PopupMenuItem::new(format!(
                "{} {label}",
                tr(language, menu_label, menu_label_en)
            ))
            .disabled(paste_pending)
            .on_click({
                let entity = entity.clone();
                move |_, _, cx| {
                    run_history_menu_action(&entity, id, &action, cx);
                }
            }),
        );
    }
    menu
}

#[allow(clippy::too_many_arguments)]
fn action_submenu<const N: usize>(
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
    title: &'static str,
    language: LanguagePreference,
    can_paste: bool,
    paste_pending: bool,
    id: i64,
    entity: Entity<ClipboardView>,
    items: [(&'static str, HistoryMenuAction); N],
) -> PopupMenu {
    // gpui-component always draws a real Submenu inline. Keep only the visible
    // entity here; the parent row below is visual and the window layer hosts this menu.
    let visible = PopupMenu::build(window, cx, move |menu, _, _| {
        transform_submenu(menu, language, can_paste, paste_pending, id, &entity, items)
    });
    menu_rows::note_submenu_row(visible);
    menu.item(PopupMenuItem::element(move |_, cx| {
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
    }))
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
                if !self.group_move_pending {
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
    fn save_as_suggested_for(&self, id: i64) -> Option<String> {
        let item = self
            .history
            .items
            .iter()
            .flatten()
            .find(|item| item.id == id)?;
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
        let id = item.id;
        let is_image = item.content_type == "image";
        let is_files = item.content_type == "files";
        let kind = item.kind();
        let is_rich_item = kind.is_some_and(|kind| kind.is_rich());
        let is_text_item = matches!(item.content_type.as_str(), "text" | "url");
        let favorite = item.is_favorite;
        let favorite_only = self.history.favorite_only();
        let pinned = item.pinned_in(favorite_only);
        let entity = cx.entity();
        let text_like = kind.is_some_and(|kind| kind.is_text_like());
        let can_translate = text_like && self.translation.config.enabled;
        let translation_busy = self.translation.busy();
        let language = self.language;
        let batch_mode = self.batch_mode;
        let can_paste = self.paste_state.target().is_some() && self._tray.is_some();
        let paste_pending = self.paste_state.pending();
        let save_as_pending = self.save_as_pending.is_some();
        let editor_unavailable = self.todo_editor_unavailable();
        let group_move_disabled = self.group_move_disabled();
        // 完整列表里定位到自身没有意义，只在筛选结果中提供。
        let can_locate = (self.located.is_none() && !self.search.read(cx).value().is_empty())
            || self.history.source_app().is_some()
            || self.history.favorite_only()
            || self.history.category() != ContentCategory::All;
        if batch_mode {
            row.into_any_element()
        } else {
            row.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                let entity = entity.clone();
                let save_as_name = entity.read(cx).save_as_suggested_for(id);
                menu_window::HistoryMenuWindow::open(
                    event.position,
                    window,
                    cx,
                    entity.clone(),
                    move |menu, window, cx| {
                        let menu = menu
                            .min_w(px(240.))
                            .max_w(px(320.))
                            .item(history_menu_item(
                                tr(language, "粘贴到原窗口", "Paste to previous window"),
                                !can_paste || paste_pending,
                                entity.clone(),
                                id,
                                HistoryMenuAction::Paste,
                            ))
                            .when(text_like, |menu| {
                                menu.item(history_menu_item(
                                    copy_or_paste_label(
                                        language,
                                        can_paste,
                                        "纯文本",
                                        "plain text",
                                    ),
                                    paste_pending,
                                    entity.clone(),
                                    id,
                                    HistoryMenuAction::PastePlainText,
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
                                    language,
                                    can_paste,
                                    paste_pending,
                                    id,
                                    entity.clone(),
                                    [
                                        (
                                            tr(language, "HTML", "HTML"),
                                            HistoryMenuAction::PasteAsFormat(CopyFormat::Html),
                                        ),
                                        (
                                            tr(language, "RTF", "RTF"),
                                            HistoryMenuAction::PasteAsFormat(CopyFormat::Rtf),
                                        ),
                                    ],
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
                                    language,
                                    can_paste,
                                    paste_pending,
                                    id,
                                    entity.clone(),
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
                                            (label, HistoryMenuAction::PasteTransformed(transform))
                                        },
                                    ),
                                )
                            })
                            .item(history_menu_item(
                                tr(language, "复制", "Copy"),
                                false,
                                entity.clone(),
                                id,
                                HistoryMenuAction::Copy,
                            ))
                            .when(is_image, |menu| {
                                menu.item(history_menu_item(
                                    if can_paste {
                                        tr(language, "作为文件粘贴", "Paste as file")
                                    } else {
                                        tr(language, "作为文件复制", "Copy as file")
                                    },
                                    paste_pending,
                                    entity.clone(),
                                    id,
                                    HistoryMenuAction::CopyAsFile,
                                ))
                            });
                        let menu = if is_image || is_files {
                            let menu = menu
                                .item(history_menu_item(
                                    copy_or_paste_label(language, can_paste, "路径", "paths"),
                                    paste_pending,
                                    entity.clone(),
                                    id,
                                    HistoryMenuAction::CopyPath,
                                ))
                                .item(history_menu_item(
                                    tr(language, "在资源管理器中显示", "Show in File Explorer"),
                                    false,
                                    entity.clone(),
                                    id,
                                    HistoryMenuAction::Reveal,
                                ));
                            match save_as_name.clone() {
                                Some(name) => menu.item(history_menu_item(
                                    tr(language, "另存为", "Save as"),
                                    save_as_pending,
                                    entity.clone(),
                                    id,
                                    HistoryMenuAction::SaveAs(name),
                                )),
                                None => menu,
                            }
                        } else {
                            menu
                        };
                        let menu = separated(menu)
                            .when(text_like, |menu| {
                                menu.item(history_menu_item(
                                    tr(language, "编辑", "Edit"),
                                    editor_unavailable,
                                    entity.clone(),
                                    id,
                                    HistoryMenuAction::Edit,
                                ))
                            })
                            .when(can_translate, |menu| {
                                menu.item(history_menu_item(
                                    tr(language, "翻译", "Translate"),
                                    translation_busy,
                                    entity.clone(),
                                    id,
                                    HistoryMenuAction::Translate,
                                ))
                            })
                            .item(history_menu_item(
                                tr(language, "编辑备注", "Edit note"),
                                editor_unavailable,
                                entity.clone(),
                                id,
                                HistoryMenuAction::EditNote,
                            ));
                        let menu = separated(menu)
                            .item(
                                history_menu_item(
                                    if favorite {
                                        tr(language, "取消收藏", "Unfavorite")
                                    } else {
                                        tr(language, "收藏", "Favorite")
                                    },
                                    false,
                                    entity.clone(),
                                    id,
                                    HistoryMenuAction::ToggleFavorite,
                                )
                                .checked(favorite),
                            )
                            .item(
                                history_menu_item(
                                    if pinned {
                                        tr(language, "取消置顶", "Unpin")
                                    } else {
                                        tr(language, "置顶", "Pin")
                                    },
                                    false,
                                    entity.clone(),
                                    id,
                                    HistoryMenuAction::TogglePin { favorite_only },
                                )
                                .checked(pinned),
                            )
                            .item(history_menu_item(
                                tr(language, "选择", "Select"),
                                false,
                                entity.clone(),
                                id,
                                HistoryMenuAction::Select,
                            ))
                            .item(history_menu_item(
                                tr(language, "移动到分组", "Move to group"),
                                group_move_disabled,
                                entity.clone(),
                                id,
                                HistoryMenuAction::MoveToGroup,
                            ))
                            .when(can_locate, |menu| {
                                menu.item(history_menu_item(
                                    tr(language, "定位到时间线", "Locate in timeline"),
                                    false,
                                    entity.clone(),
                                    id,
                                    HistoryMenuAction::Locate,
                                ))
                            });
                        separated(menu).item(
                            history_menu_item(
                                tr(language, "删除", "Delete"),
                                false,
                                entity.clone(),
                                id,
                                HistoryMenuAction::Delete,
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
}

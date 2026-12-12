use super::*;
use gpui_kit::component::Size;
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};

pub(super) const GENERAL: [ShortcutTarget; 3] = [
    ShortcutTarget::Main,
    ShortcutTarget::Sequence,
    ShortcutTarget::BatchMode,
];

#[derive(Clone, Copy)]
enum Rows {
    General,
    Slots { favorite: bool },
}

impl Rows {
    fn count(self) -> usize {
        match self {
            Self::General => GENERAL.len(),
            Self::Slots { .. } => 10,
        }
    }

    fn target(self, index: usize) -> ShortcutTarget {
        match self {
            Self::General => GENERAL[index],
            Self::Slots { favorite } => ShortcutTarget::Paste(favorite, index as u8 + 1),
        }
    }
}

pub(in crate::ui) struct ShortcutTables {
    pub(super) general: Entity<TableState<BindingTable>>,
    pub(super) slots: Entity<TableState<BindingTable>>,
    pub(super) reveal_editor: Rc<Cell<bool>>,
}

impl ShortcutTables {
    pub(in crate::ui) fn new(
        owner: &Entity<ClipboardView>,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> Self {
        let language = owner.read(cx).language;
        let settings = cx.weak_entity();
        let mut table = |rows| {
            let delegate = BindingTable {
                owner: owner.downgrade(),
                settings: settings.clone(),
                rows,
                language,
                width: px(480.),
                disabled: false,
            };
            cx.new(|cx| {
                TableState::new(delegate, window, cx)
                    .row_selectable(false)
                    .col_selectable(false)
                    .col_resizable(false)
                    .col_movable(false)
                    .sortable(false)
            })
        };
        Self {
            general: table(Rows::General),
            slots: table(Rows::Slots { favorite: false }),
            reveal_editor: Rc::new(Cell::new(false)),
        }
    }

    pub(in crate::ui) fn sync(&self, _window: &mut Window, cx: &mut Context<SettingsWindowView>) {
        // Rows read the live preferences, including any rollback. Kit caches the column headers.
        let Some(owner) = owner_state(&self.general.read(cx).delegate().owner, cx) else {
            return;
        };
        let language = owner.language;
        for table in [&self.general, &self.slots] {
            if table.read(cx).delegate().language != language {
                table.update(cx, |table, cx| {
                    table.delegate_mut().language = language;
                    table.refresh(cx);
                    cx.notify();
                });
            }
        }
    }

    pub(super) fn favorite(&self, cx: &App) -> bool {
        matches!(
            self.slots.read(cx).delegate().rows,
            Rows::Slots { favorite: true }
        )
    }

    pub(super) fn show_slots(&self, favorite: bool, cx: &mut App) {
        self.slots.update(cx, |table, cx| {
            table.delegate_mut().rows = Rows::Slots { favorite };
            cx.notify();
        });
    }
}

pub(super) struct BindingTable {
    owner: WeakEntity<ClipboardView>,
    settings: WeakEntity<SettingsWindowView>,
    rows: Rows,
    language: LanguagePreference,
    width: Pixels,
    disabled: bool,
}

pub(super) fn render_table(
    table: &Entity<TableState<BindingTable>>,
    disabled: bool,
    cx: &mut App,
) -> Div {
    let delegate = table.read(cx).delegate();
    let rows = delegate.rows;
    let language = delegate.language;
    if delegate.disabled != disabled {
        table.update(cx, |table, _| table.delegate_mut().disabled = disabled);
    }
    let title = match rows {
        Rows::General => tr(language, "快捷键", "Shortcuts"),
        Rows::Slots { favorite: false } => tr(language, "普通槽位", "Recent slots"),
        Rows::Slots { favorite: true } => tr(language, "收藏槽位", "Favorite slots"),
    };
    let measured = table.clone();
    div()
        .relative()
        .w_full()
        .min_w_0()
        .flex_none()
        .h(Size::Small.table_row_height() * (rows.count() + 1) as f32)
        .child(
            DataTable::new(table)
                .small()
                .bordered(false)
                .accessibility_label(title),
        )
        .on_prepaint(move |bounds, window, cx| {
            let width = bounds.size.width.floor();
            if width != measured.read(cx).delegate().width {
                window.on_next_frame(move |_, cx| {
                    measured.update(cx, |table, cx| {
                        table.delegate_mut().width = width;
                        table.refresh(cx);
                        cx.notify();
                    });
                });
            }
        })
}

impl BindingTable {
    fn actions(&self, target: ShortcutTarget, state: &ClipboardView) -> Div {
        let edit = self.settings.clone();
        let owner = self.owner.clone();
        let disabled = self.disabled || target.locked(state);
        let disable = tr(self.language, "停用", "Disable");
        h_flex()
            .w_full()
            .justify_end()
            .gap_1()
            .child(
                Button::new("edit")
                    .small()
                    .ghost()
                    .label(tr(self.language, "修改", "Edit"))
                    .disabled(disabled)
                    .on_click(move |_, window, cx| {
                        let _ = edit
                            .update(cx, |this, cx| this.begin_shortcut_edit(target, window, cx));
                    }),
            )
            .child(
                Button::new("disable")
                    .small()
                    .ghost()
                    .icon(IconName::Ban)
                    .tooltip(disable)
                    .accessibility_label(disable)
                    .disabled(disabled || target.binding(state).is_empty())
                    .on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |owner, cx| match target {
                            ShortcutTarget::Main => {
                                owner.select_hotkey(HotkeyPreference::Disabled, cx)
                            }
                            ShortcutTarget::Paste(favorite, slot) => {
                                owner.save_paste_shortcut(favorite, slot, "", cx)
                            }
                            ShortcutTarget::Sequence => {
                                owner.select_sequence_hotkey(String::new(), cx)
                            }
                            ShortcutTarget::BatchMode => {
                                owner.select_batch_hotkey(String::new(), cx)
                            }
                            ShortcutTarget::Translation => unreachable!("translation uses a draft"),
                        });
                    }),
            )
    }
}

impl TableDelegate for BindingTable {
    fn columns_count(&self, _: &App) -> usize {
        3
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.count()
    }

    fn column(&self, col: usize, _: &App) -> Column {
        let language = self.language;
        let action_width = px(104.);
        let label_width = (self.width * 0.34).clamp(px(140.), px(240.));
        match col {
            0 => Column::new(
                "action",
                match self.rows {
                    Rows::General => tr(language, "功能", "Action"),
                    Rows::Slots { .. } => tr(language, "槽位", "Slot"),
                },
            )
            .width(label_width),
            1 => Column::new("binding", tr(language, "快捷键", "Shortcut"))
                .width((self.width - label_width - action_width).max(px(120.))),
            _ => Column::new("controls", tr(language, "操作", "Controls"))
                .width(action_width)
                .text_right(),
        }
    }

    fn render_last_empty_col(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div().w_0()
    }

    fn cell_label(&self, row: usize, col: usize, cx: &App) -> Option<SharedString> {
        let target = self.rows.target(row);
        match col {
            0 => Some(target.label(self.language)),
            1 => {
                let binding = target.binding(owner_state(&self.owner, cx)?);
                Some(
                    if binding.is_empty() {
                        target.unset(self.language)
                    } else {
                        binding
                    }
                    .into(),
                )
            }
            _ => None,
        }
    }

    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(state) = owner_state(&self.owner, cx) else {
            return div();
        };
        let target = self.rows.target(row);
        let cell = h_flex().size_full().min_w_0().items_center();
        match col {
            0 => cell.child(target.label(self.language)),
            1 => {
                let binding = target.binding(state);
                cell.when(binding.is_empty(), |cell| {
                    cell.text_color(cx.theme().muted_foreground)
                })
                .child(shortcut_binding_display(
                    binding,
                    target.unset(self.language),
                ))
            }
            _ => cell.child(self.actions(target, state)),
        }
    }
}

use super::*;
use gpui_kit::component::{
    checkbox::Checkbox,
    table::{Column, TableDelegate},
    tooltip::Tooltip,
};

pub(super) struct AppRows {
    pub(super) owner: WeakEntity<ClipboardView>,
    pub(super) selected: HashSet<String>,
    pub(super) width: Pixels,
}

impl AppRows {
    pub(super) fn new(owner: WeakEntity<ClipboardView>) -> Self {
        Self {
            owner,
            selected: HashSet::new(),
            width: px(480.),
        }
    }

    fn label<'a>(&self, owner: &'a ClipboardView, ix: usize, col: usize) -> Option<&'a str> {
        let rule = owner.app_filter.value.rules.get(ix)?;
        match col {
            1 => Some(rule),
            2 if rule.contains(['*', '?']) => Some(tr(owner.language, "通配符", "Wildcard")),
            2 => Some(tr(owner.language, "包含", "Contains")),
            _ => None,
        }
    }

    fn checkbox(
        &self,
        name: &str,
        ix: usize,
        owner: &ClipboardView,
        cx: &Context<TableState<Self>>,
    ) -> Checkbox {
        let table = cx.weak_entity();
        let name = name.to_owned();
        Checkbox::new(("select-app", ix))
            .small()
            .accessibility_label(name.clone())
            .checked(self.selected.contains(&name))
            .disabled(owner.app_filter.pending)
            .on_change(move |checked, window, cx| {
                let _ = table.update(cx, |state, cx| {
                    let rows = state.delegate_mut();
                    if *checked {
                        rows.selected.insert(name.clone());
                    } else {
                        rows.selected.remove(&name);
                    }
                    cx.notify();
                });
                window.refresh();
            })
    }
}

impl TableDelegate for AppRows {
    fn columns_count(&self, _: &App) -> usize {
        3
    }

    fn rows_count(&self, cx: &App) -> usize {
        owner_state(&self.owner, cx).map_or(0, |owner| owner.app_filter.value.rules.len())
    }

    fn column(&self, col: usize, cx: &App) -> Column {
        let language = owner_state(&self.owner, cx)
            .map_or_else(LanguagePreference::default, |owner| owner.language);
        let selection_width = px(38.);
        let match_width = px(108.);
        match col {
            0 => Column::new("selection", tr(language, "选择", "Select")).width(selection_width),
            1 => Column::new("rule", tr(language, "规则", "Rule"))
                .width((self.width - selection_width - match_width).max(px(120.))),
            _ => Column::new("match", tr(language, "匹配", "Match")).width(match_width),
        }
    }

    fn render_th(
        &mut self,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if col != 0 {
            return div().child(self.column(col, cx).name).into_any_element();
        }
        let Some(owner) = owner_state(&self.owner, cx) else {
            return div().into_any_element();
        };
        let count = owner.app_filter.value.rules.len();
        let table = cx.weak_entity();
        Checkbox::new("select-all-rules")
            .small()
            .accessibility_label(tr(owner.language, "全选规则", "Select all rules"))
            .disabled(count == 0 || owner.app_filter.pending)
            .checked(count > 0 && self.selected.len() == count)
            .indeterminate(!self.selected.is_empty() && self.selected.len() < count)
            .on_change(move |checked, window, cx| {
                let _ = table.update(cx, |state, cx| {
                    let rows = state.delegate_mut();
                    rows.selected.clear();
                    if *checked && let Some(owner) = owner_state(&rows.owner, cx) {
                        rows.selected
                            .extend(owner.app_filter.value.rules.iter().cloned());
                    }
                    cx.notify();
                });
                window.refresh();
            })
            .into_any_element()
    }

    fn cell_label(&self, ix: usize, col: usize, cx: &App) -> Option<SharedString> {
        let owner = owner_state(&self.owner, cx)?;
        Some(self.label(owner, ix, col)?.to_owned().into())
    }

    fn render_td(
        &mut self,
        ix: usize,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return div().into_any_element();
        };
        if col == 0 {
            let Some(name) = owner.app_filter.value.rules.get(ix) else {
                return div().into_any_element();
            };
            return h_flex()
                .h_full()
                .child(self.checkbox(name, ix, owner, cx))
                .into_any_element();
        }
        let Some(name) = self.label(owner, ix, col) else {
            return div().into_any_element();
        };
        let label: SharedString = name.to_owned().into();
        let text = div()
            .id(("app-text", ix))
            .min_w_0()
            .truncate()
            .child(label.clone())
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx));
        if col == 2 {
            return text
                .text_color(cx.theme().muted_foreground)
                .into_any_element();
        }
        let app = owner
            .running_apps
            .iter()
            .find(|app| app.process.eq_ignore_ascii_case(name));
        h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(presentation::app_icon(
                app.and_then(|app| app.icon.as_deref()),
                rems(1.),
            ))
            .child(text)
            .into_any_element()
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return div();
        };
        let language = owner.language;
        let filter = &owner.app_filter.value;
        let message = if filter.enabled && filter.mode == AppFilterMode::Whitelist {
            tr(
                language,
                "白名单为空，仍记录所有应用",
                "Empty allowlist: all apps are recorded",
            )
        } else {
            tr(language, "暂无规则", "No rules")
        };
        h_flex()
            .size_full()
            .justify_center()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(message)
    }
}

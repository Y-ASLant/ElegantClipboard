use super::*;
use gpui_kit::component::{
    checkbox::Checkbox,
    table::{Column, TableDelegate},
    tooltip::Tooltip,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Rules,
    Running,
}

pub(super) struct AppRows {
    pub(super) owner: WeakEntity<ClipboardView>,
    source: Source,
    // Process and rule identities survive row reordering; indices do not.
    pub(super) selected: HashSet<String>,
    pub(super) invalid: bool,
    pub(super) refresh_failed: bool,
}

impl AppRows {
    pub(super) fn new(owner: WeakEntity<ClipboardView>, source: Source) -> Self {
        Self {
            owner,
            source,
            selected: HashSet::new(),
            invalid: false,
            refresh_failed: false,
        }
    }

    pub(super) fn clear(&mut self) {
        self.selected.clear();
        self.invalid = false;
    }

    pub(super) fn retain_running(&mut self, cx: &App) {
        if self.source == Source::Running
            && let Some(owner) = owner_state(&self.owner, cx)
        {
            self.selected
                .retain(|name| owner.running_apps.iter().any(|app| app.process == *name));
            self.invalid = false;
        }
    }

    fn entry<'a>(&self, owner: &'a ClipboardView, ix: usize) -> Option<&'a str> {
        match self.source {
            Source::Rules => owner.app_filter.value.rules.get(ix).map(String::as_str),
            Source::Running => owner.running_apps.get(ix).map(|app| app.process.as_str()),
        }
    }

    fn detail<'a>(&self, owner: &'a ClipboardView, ix: usize) -> Option<&'a str> {
        let language = owner.language;
        match self.source {
            Source::Rules => Some(if self.entry(owner, ix)?.contains(['*', '?']) {
                tr(language, "通配符", "Wildcard")
            } else {
                tr(language, "包含", "Contains")
            }),
            Source::Running => owner.running_apps.get(ix).map(|app| app.name.as_str()),
        }
    }

    fn checkbox(
        &self,
        name: &str,
        ix: usize,
        owner: &ClipboardView,
        cx: &Context<TableState<Self>>,
    ) -> Checkbox {
        let running = self.source == Source::Running;
        let existing = running
            && owner
                .app_filter
                .value
                .rules
                .iter()
                .any(|rule| rule.eq_ignore_ascii_case(name.trim()));
        let table = cx.weak_entity();
        let name = name.to_owned();
        Checkbox::new(("select-app", ix))
            .small()
            .accessibility_label(name.clone())
            .checked(existing || self.selected.contains(&name))
            .disabled(
                existing
                    || owner.app_filter.pending
                    || (running && (owner.running_apps_pending || self.refresh_failed)),
            )
            .on_change(move |checked, window, cx| {
                let _ = table.update(cx, |state, cx| {
                    let rows = state.delegate_mut();
                    if *checked {
                        rows.selected.insert(name.clone());
                    } else {
                        rows.selected.remove(&name);
                    }
                    rows.invalid = false;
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
        owner_state(&self.owner, cx).map_or(0, |owner| match self.source {
            Source::Rules => owner.app_filter.value.rules.len(),
            Source::Running => owner.running_apps.len(),
        })
    }

    fn column(&self, col: usize, cx: &App) -> Column {
        let language = owner_state(&self.owner, cx)
            .map_or_else(LanguagePreference::default, |owner| owner.language);
        match (self.source, col) {
            (_, 0) => Column::new("selection", tr(language, "选择", "Select")).width(px(38.)),
            (Source::Rules, 1) => Column::new("rule", tr(language, "规则", "Rule")).width(px(262.)),
            (Source::Rules, _) => {
                Column::new("match", tr(language, "匹配", "Match")).width(px(108.))
            }
            (Source::Running, 1) => {
                Column::new("process", tr(language, "进程名", "Process")).width(px(198.))
            }
            (Source::Running, _) => Column::new("app", tr(language, "应用", "App")).width(px(172.)),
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
        if self.source == Source::Running {
            return div().into_any_element();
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
                    rows.clear();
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
        let label = match col {
            1 => self.entry(owner, ix)?,
            2 => self.detail(owner, ix)?,
            _ => return None,
        };
        Some(label.to_owned().into())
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
        let Some(name) = self.entry(owner, ix) else {
            return div().into_any_element();
        };
        if col == 0 {
            return self.checkbox(name, ix, owner, cx).into_any_element();
        }
        let label: SharedString = if col == 1 {
            name
        } else {
            self.detail(owner, ix).unwrap_or_default()
        }
        .to_owned()
        .into();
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
        let app = match self.source {
            Source::Running => owner.running_apps.get(ix),
            Source::Rules => owner
                .running_apps
                .iter()
                .find(|app| app.process.eq_ignore_ascii_case(name)),
        };
        let icon = app.and_then(|app| app.icon.as_ref());
        h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(if let Some(path) = icon {
                img(PathBuf::from(path))
                    .size_4()
                    .flex_shrink_0()
                    .object_fit(ObjectFit::Contain)
                    .with_fallback(app_icon)
                    .into_any_element()
            } else {
                app_icon()
            })
            .child(text)
            .into_any_element()
    }

    fn loading(&self, cx: &App) -> bool {
        self.source == Source::Running
            && owner_state(&self.owner, cx).is_some_and(|owner| owner.running_apps_pending)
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
        let message = match self.source {
            Source::Running => tr(language, "没有找到可选应用", "No running apps found"),
            Source::Rules if filter.enabled && filter.mode == AppFilterMode::Whitelist => tr(
                language,
                "白名单为空，仍记录所有应用",
                "Empty allowlist: all apps are recorded",
            ),
            Source::Rules => tr(language, "暂无规则", "No rules"),
        };
        h_flex()
            .size_full()
            .justify_center()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(message)
    }
}

fn app_icon() -> AnyElement {
    Icon::new(AppIcon::SquareTerminal)
        .size_4()
        .into_any_element()
}

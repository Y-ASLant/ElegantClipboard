use super::*;
use clipboard_core::ContentCategory;
use clipboard_core::preferences::CategoryTabVisibility;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};

/// 分类标签的静态描述：(筛选值, 中文, 英文显示名, 英文无障碍名)。
/// 「收藏」用 `None` 与 `favorites` 开关配对，且无障碍名更长（Favorites vs Favs）。
/// 主窗口工具栏的可见标签与设置页的多选按钮共用同一份文案。
pub(super) const CATEGORY_TAB_SPECS: &[(Option<ContentCategory>, &str, &str, &str)] = &[
    (Some(ContentCategory::All), "全部", "All", "All"),
    (None, "收藏", "Favs", "Favorites"),
    (Some(ContentCategory::Text), "文本", "Text", "Text"),
    (Some(ContentCategory::Image), "图片", "Image", "Image"),
    (Some(ContentCategory::Url), "链接", "Link", "Link"),
    (Some(ContentCategory::Other), "其他", "Other", "Other"),
];

/// `CATEGORY_TAB_SPECS` 与 `CategoryTabVisibility` 字段的固定配对。
pub(super) fn category_tab_flags(tabs: &CategoryTabVisibility) -> [bool; 6] {
    [
        tabs.all,
        tabs.favorites,
        tabs.text,
        tabs.image,
        tabs.url,
        tabs.other,
    ]
}

pub(super) fn set_category_tab_visible(
    tabs: &mut CategoryTabVisibility,
    index: usize,
    visible: bool,
) {
    match index {
        0 => tabs.all = visible,
        1 => tabs.favorites = visible,
        2 => tabs.text = visible,
        3 => tabs.image = visible,
        4 => tabs.url = visible,
        5 => tabs.other = visible,
        _ => {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolbarTab {
    Category(Option<ContentCategory>),
    Todos,
}

impl ClipboardView {
    pub(super) fn toolbar_tabs(&self) -> Vec<ToolbarTab> {
        visible_toolbar_tabs(
            &self.display.value.category_tabs,
            self.todo_preference.value,
        )
    }

    pub(super) fn toolbar_tab_index(&self, tabs: &[ToolbarTab]) -> usize {
        let active = if self.todos_open {
            ToolbarTab::Todos
        } else if self.history.favorite_only() {
            ToolbarTab::Category(None)
        } else {
            ToolbarTab::Category(Some(self.history.category()))
        };
        tabs.iter().position(|tab| *tab == active).unwrap_or(0)
    }

    pub(super) fn render_category_filter(
        &self,
        available: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tabs = self.toolbar_tabs();
        let active = self.toolbar_tab_index(&tabs);
        let language = self.language;
        // Kit 1.0 sizes the medium segmented rail, gaps and label padding in rem.
        let rem = window.rem_size();
        let slot = (available - visual::segmented_rail_chrome(tabs.len(), rem)) / tabs.len() as f32;
        let font_size = visual::FILTER_LABEL_SIZE.to_pixels(rem);
        let label_padding = visual::segmented_label_padding(visual::SEGMENTED_MEDIUM_PADDING, rem);
        let fits = tabs.iter().all(|&tab| {
            let (label, _) = Self::toolbar_tab_text(tab, language);
            visual::toolbar_text_width(label.into(), font_size, window, cx) + label_padding <= slot
        });
        let filter = if fits {
            TabBar::new("history-category-tabs")
                .w_full()
                .segmented()
                .h(px(visual::CONTROL_HEIGHT))
                .max_width(slot)
                .last_empty_space(div().w_0())
                .selected_index(active)
                .children(tabs.iter().map(|&tab| {
                    let (label, accessible) = Self::toolbar_tab_text(tab, language);
                    Tab::new()
                        .min_w_0()
                        .w(slot)
                        .h(px(visual::CONTROL_HEIGHT))
                        .label(label)
                        .aria_label(accessible)
                        .flex_1()
                }))
                .on_click(cx.listener(move |this, index: &usize, window, cx| {
                    if let Some(&tab) = tabs.get(*index) {
                        this.select_toolbar_tab(tab, window, cx);
                    }
                }))
                .into_any_element()
        } else {
            let (label, accessible) = Self::toolbar_tab_text(tabs[active], language);
            let owner = cx.weak_entity();
            let category = tr(self.language, "分类", "Category");
            let full_label: SharedString = format!("{category}: {label}").into();
            let title = if visual::toolbar_text_width(full_label.clone(), font_size, window, cx)
                + px(visual::GROUP_SELECT_CHROME)
                <= available
            {
                full_label
            } else {
                label.into()
            };
            Button::new("history-category-menu")
                .outline()
                .w_full()
                .min_w_0()
                .px(px(visual::SPACE_2))
                .h(px(visual::CONTROL_HEIGHT))
                .dropdown_caret(true)
                .accessibility_label(format!("{category}: {accessible}"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(visual::FILTER_LABEL_SIZE)
                        .child(title),
                )
                .dropdown_menu(move |menu, _, _| {
                    let menu = menu.min_w(available).max_w(available);
                    tabs.iter().enumerate().fold(menu, |menu, (index, &tab)| {
                        let (_, name) = Self::toolbar_tab_text(tab, language);
                        let owner = owner.clone();
                        menu.item(PopupMenuItem::new(name).checked(index == active).on_click(
                            move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.select_toolbar_tab(tab, window, cx);
                                });
                            },
                        ))
                    })
                })
                .into_any_element()
        };
        div().flex_1().min_w_0().child(filter).into_any_element()
    }

    fn toolbar_tab_text(
        tab: ToolbarTab,
        language: LanguagePreference,
    ) -> (&'static str, &'static str) {
        match tab {
            ToolbarTab::Todos => (tr(language, "待办", "TODO"), tr(language, "待办", "TODO")),
            ToolbarTab::Category(filter) => CATEGORY_TAB_SPECS
                .iter()
                .find(|(spec, ..)| *spec == filter)
                .map(|(_, chinese, english, accessible)| {
                    (
                        tr(language, chinese, english),
                        tr(language, chinese, accessible),
                    )
                })
                .unwrap_or(("全部", "All")),
        }
    }

    pub(super) fn active_category_tab_visible(&self) -> bool {
        let tabs = &self.display.value.category_tabs;
        if self.history.favorite_only() {
            return tabs.favorites;
        }
        match self.history.category() {
            ContentCategory::All => tabs.all,
            ContentCategory::Text => tabs.text,
            ContentCategory::Image => tabs.image,
            ContentCategory::Url => tabs.url,
            ContentCategory::Other => tabs.other,
        }
    }
}

fn visible_toolbar_tabs(
    categories: &CategoryTabVisibility,
    todo: TodoPreference,
) -> Vec<ToolbarTab> {
    let mut tabs = Vec::new();
    for (visible, (filter, ..)) in category_tab_flags(categories)
        .into_iter()
        .zip(CATEGORY_TAB_SPECS)
    {
        if visible {
            tabs.push(ToolbarTab::Category(*filter));
        }
    }
    if todo.enabled {
        tabs.push(ToolbarTab::Todos);
    }
    tabs
}

#[cfg(test)]
mod tests {
    use super::{ToolbarTab, visible_toolbar_tabs};
    use clipboard_core::ContentCategory;
    use clipboard_core::preferences::{CategoryTabVisibility, TodoPreference};

    #[test]
    fn todo_visibility_appends_last_when_enabled() {
        let categories = CategoryTabVisibility {
            all: true,
            favorites: false,
            text: false,
            image: true,
            url: false,
            other: true,
        };
        let all = ToolbarTab::Category(Some(ContentCategory::All));
        let image = ToolbarTab::Category(Some(ContentCategory::Image));
        let other = ToolbarTab::Category(Some(ContentCategory::Other));
        assert_eq!(
            visible_toolbar_tabs(&categories, TodoPreference::default()),
            vec![all, image, other, ToolbarTab::Todos]
        );
        assert_eq!(
            visible_toolbar_tabs(
                &categories,
                TodoPreference {
                    enabled: false,
                    ..Default::default()
                }
            ),
            vec![all, image, other]
        );
    }
}

use super::*;
use gpui_kit::component::IndexPath;
use gpui_kit::component::empty::{Empty, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle};
use gpui_kit::component::searchable_list::{
    SearchableListDelegate, SearchableListItem, SearchableVec,
};

// Kit paints the entire row in Select and Combobox. A one-item section keeps
// the gap outside the hover and selection backgrounds, even after filtering.
pub(super) struct ChoiceList<T>(SearchableVec<T>);

impl<T: SearchableListItem> ChoiceList<T> {
    pub(super) fn new(items: impl Into<Vec<T>>) -> Self {
        Self(SearchableVec::new(items))
    }
}

pub(super) fn choice_index(index: usize) -> IndexPath {
    IndexPath::default().section(index)
}

impl<T: SearchableListItem + 'static> SearchableListDelegate for ChoiceList<T> {
    type Item = T;

    fn sections_count(&self, _: &App) -> usize {
        self.0.items_count(0)
    }

    fn items_count(&self, section: usize) -> usize {
        usize::from(section < self.0.items_count(0))
    }

    fn item(&self, ix: IndexPath) -> Option<&T> {
        if ix.row != 0 {
            return None;
        }
        self.0.item(IndexPath::new(ix.section))
    }

    fn position<V>(&self, value: &V) -> Option<IndexPath>
    where
        Self::Item: SearchableListItem<Value = V>,
        V: PartialEq,
    {
        self.0.position(value).map(|ix| choice_index(ix.row))
    }

    fn perform_search(&mut self, query: &str, window: &mut Window, cx: &mut App) -> Task<()> {
        self.0.perform_search(query, window, cx)
    }

    fn render_section_header(&self, _: usize, _: &mut Window, _: &mut App) -> Option<AnyElement> {
        Some(div().h(px(visual::DROPDOWN_ROW_GAP)).into_any_element())
    }
}

pub(super) fn list_empty(icon: impl Into<Icon>, message: &'static str) -> Empty {
    Empty::new().header(
        EmptyHeader::new()
            .media(
                EmptyMedia::new()
                    .with_variant(EmptyMediaVariant::Icon)
                    .child(icon.into()),
            )
            .title(EmptyTitle::new().child(message)),
    )
}

pub(super) fn search_empty(message: &'static str) -> Empty {
    list_empty(IconName::Search, message).p_2()
}

/// Retains only the list render boundary; all domain and interaction state stays
/// on ClipboardView. Rendering happens after the parent's borrow has ended.
pub(super) struct ListSurface {
    owner: WeakEntity<ClipboardView>,
    _owner_subscription: Subscription,
}

impl ListSurface {
    pub fn new(owner: &Entity<ClipboardView>, cx: &mut Context<Self>) -> Self {
        Self {
            owner: owner.downgrade(),
            _owner_subscription: cx.observe(owner, |_, _, cx| cx.notify()),
        }
    }
}

impl Render for ListSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self
            .owner
            .update(cx, |view, cx| {
                if view.todos_open {
                    view.sync_todo_layout(window, cx);
                } else {
                    view.sync_history_layout(window, cx);
                }
                if view.advance_list_scroll() {
                    window.request_animation_frame();
                }
                if view.todos_open {
                    let request = if view.card_drag_active(cx) {
                        view.todo_drag_source_id().zip(view.todo_drop_target)
                    } else if view.todo_reorder_pending {
                        view.drag_motion.request
                    } else {
                        None
                    };
                    let layout = view.todo_layout.borrow();
                    view.drag_motion.update(
                        request,
                        |id| layout.indexes.get(&id).copied(),
                        &layout.drag_offsets,
                    );
                    drop(layout);
                    view.render_todos(cx).into_any_element()
                } else {
                    if view.display.value.layout_mode
                        == clipboard_core::preferences::HistoryLayoutMode::List
                    {
                        let request = if view.card_drag_active(cx) {
                            view.drag_source_id().zip(view.drop_target)
                        } else if view.reorder_pending {
                            view.drag_motion.request
                        } else {
                            None
                        };
                        view.drag_motion.update(
                            request,
                            |id| view.history.item_index(id),
                            &view.row_offsets,
                        );
                    }
                    view.render_history_list(history_empty_state(view, cx), window, cx)
                        .into_any_element()
                }
            })
            .unwrap_or_else(|_| div().into_any_element());
        div().flex().flex_col().size_full().child(content)
    }
}

/// Caches measured search/toolbar presentation independently of list animation.
pub(super) struct ListChrome {
    owner: WeakEntity<ClipboardView>,
    pub height: Rc<Cell<Option<Pixels>>>,
    _owner_subscription: Subscription,
}

impl ListChrome {
    pub fn new(owner: &Entity<ClipboardView>, cx: &mut Context<Self>) -> Self {
        Self {
            owner: owner.downgrade(),
            height: Rc::new(Cell::new(None)),
            _owner_subscription: cx.observe(owner, |this, _, cx| {
                this.height.set(None);
                cx.notify();
            }),
        }
    }
}

impl Render for ListChrome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self
            .owner
            .update(cx, |view, cx| view.render_list_chrome(window, cx))
            .unwrap_or_else(|_| div().into_any_element());
        let height = self.height.clone();
        let entity = cx.entity_id();
        div().relative().w_full().flex_none().child(content).child(
            canvas(
                move |bounds, window, _| {
                    if height.replace(Some(bounds.size.height)) != Some(bounds.size.height) {
                        window.on_next_frame(move |_, cx| cx.notify(entity));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
    }
}

fn history_empty_state(
    view: &ClipboardView,
    cx: &App,
) -> (gpui_kit::assets::IconName, &'static str) {
    use gpui_kit::assets::IconName;

    let language = view.language;
    let (icon, zh, en) = if view.history.loading {
        (IconName::ClipboardList, "正在加载", "Loading")
    } else if view.history_reply_missed {
        (
            IconName::CircleX,
            "历史列表没有返回，可重试",
            "History did not load. You can retry.",
        )
    } else if view.history.source_app().is_some() || !view.search.read(cx).value().is_empty() {
        (IconName::Search, "没有匹配的记录", "No matching items")
    } else if view.history.favorite_only() {
        (
            IconName::Heart,
            "还没有收藏，点击记录上的“收藏”保留常用文本",
            "No favorites yet. Mark an item as a favorite to keep it handy.",
        )
    } else if view.history.group_id().is_some() {
        (
            IconName::FolderOpen,
            "该分组暂无可显示的记录",
            "There are no items in this group.",
        )
    } else {
        match view.history.category() {
            ContentCategory::Text => (IconName::Type, "还没有文本记录", "No text items yet."),
            ContentCategory::Image => (IconName::Image, "还没有图片记录", "No image items yet."),
            ContentCategory::Url => (IconName::Link, "还没有链接记录", "No link items yet."),
            ContentCategory::Other => (IconName::File, "还没有其他类型记录", "No other items yet."),
            _ if !view.monitoring => (
                IconName::Clipboard,
                "未启用剪贴板监听",
                "Clipboard monitoring is disabled.",
            ),
            _ if view.paused => (
                IconName::Clipboard,
                "暂停采集期间复制的内容不会保存",
                "Items copied while paused are not saved.",
            ),
            _ => (
                IconName::Clipboard,
                "复制一段文本，它会出现在这里",
                "Copy something and it will appear here.",
            ),
        }
    };
    (icon, tr(language, zh, en))
}

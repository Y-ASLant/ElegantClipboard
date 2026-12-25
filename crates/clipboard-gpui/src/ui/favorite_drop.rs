use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum FavoriteAction {
    #[default]
    Add,
    Remove,
    AlreadySaved,
}

#[derive(Default)]
pub(super) struct FavoriteDropZone {
    pub(super) bounds: Cell<Option<Bounds<Pixels>>>,
    pub(super) hovered: Cell<bool>,
    action: Cell<FavoriteAction>,
}

impl FavoriteDropZone {
    pub(super) fn begin(&self, favorites_only: bool, saved: bool) {
        self.hovered.set(false);
        self.action.set(if favorites_only {
            FavoriteAction::Remove
        } else if saved {
            FavoriteAction::AlreadySaved
        } else {
            FavoriteAction::Add
        });
    }

    fn label(&self, language: LanguagePreference) -> &'static str {
        match (self.action.get(), self.hovered.get()) {
            (FavoriteAction::AlreadySaved, _) => tr(language, "已收藏", "Already in favorites"),
            (FavoriteAction::Remove, true) => tr(language, "松手取消收藏", "Release to remove"),
            (FavoriteAction::Remove, false) => tr(
                language,
                "拖到这里取消收藏",
                "Drop to remove from favorites",
            ),
            (FavoriteAction::Add, true) => tr(language, "松手收藏", "Release to add"),
            (FavoriteAction::Add, false) => tr(language, "拖到这里收藏", "Drop to favorite"),
        }
    }

    pub(super) fn preview_hint(&self, language: LanguagePreference) -> Option<&'static str> {
        self.hovered.get().then(|| self.label(language))
    }

    pub(super) fn measure(&self, bounds: Bounds<Pixels>, window: &Window) {
        self.bounds
            .set(Some(bounds.intersect(&window.content_mask().bounds)));
    }

    pub(super) fn contains(&self, pointer: Point<Pixels>) -> bool {
        self.bounds
            .get()
            .is_some_and(|bounds| bounds.contains(&pointer))
    }

    pub(super) fn strip(self: &Rc<Self>, language: LanguagePreference, cx: &App) -> Stateful<Div> {
        let zone = self.clone();
        let hovered = self.hovered.get();
        let theme = cx.theme();
        let icon = match self.action.get() {
            FavoriteAction::Add => IconName::Heart,
            FavoriteAction::Remove => IconName::HeartOff,
            FavoriteAction::AlreadySaved => IconName::Check,
        };
        div()
            .id("favorite-drop")
            .relative()
            .w_full()
            .h(px(visual::CONTROL_HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(visual::SPACE_2))
            .rounded(theme.radius)
            .border(px(visual::BORDER_WIDTH))
            .border_dashed()
            .border_color(theme.ring.opacity(if hovered { 1. } else { 0.7 }))
            .text_color(theme.accent_foreground)
            .text_size(visual::FILTER_LABEL_SIZE)
            .when(hovered, |target| target.bg(theme.accent))
            .child(Icon::new(icon).size(px(visual::ICON_SIZE)))
            .child(self.label(language))
            .on_prepaint(move |bounds, window, _| zone.measure(bounds, window))
    }
}

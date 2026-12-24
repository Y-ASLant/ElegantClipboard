use super::*;
use clipboard_core::HistoryDetail;
use hover_information::HoverInformation;

mod body;
mod placement;
mod surface;
#[cfg(test)]
mod tests;

#[derive(Default)]
enum Slot {
    #[default]
    Closed,
    Opening(u64),
    Visible(AnyWindowHandle),
}

#[derive(Default)]
pub(super) struct Session {
    slot: Slot,
    cursor: Cursor,
    page: Page,
}

/// The window and its document have different lifetimes. Keep advancing the
/// generation even across a close/reopen of the same database record.
#[derive(Default)]
struct Cursor {
    id: Option<i64>,
    generation: u64,
    locked: bool,
    refresh: bool,
}

impl Cursor {
    fn advance(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    fn follow(&mut self, selected: Option<i64>) -> Option<(i64, u64)> {
        let next = if self.locked { self.id } else { selected };
        if self.id == next && !self.refresh {
            return None;
        }
        self.id = next;
        self.refresh = false;
        let generation = self.advance();
        next.map(|id| (id, generation))
    }

    fn accepts(&self, id: i64, generation: u64) -> bool {
        self.id == Some(id) && self.generation == generation
    }
}

#[derive(Clone, Default)]
enum Page {
    #[default]
    Empty,
    Loading,
    Ready(Rc<Document>),
    Missing,
    Error(SharedString),
}

struct Document {
    item: DbClipboardItem,
    information: HoverInformation,
    body: Rc<body::Body>,
}

impl Session {
    pub(super) fn is_open(&self) -> bool {
        !matches!(self.slot, Slot::Closed)
    }

    fn window(&self) -> Option<AnyWindowHandle> {
        match self.slot {
            Slot::Visible(handle) => Some(handle),
            _ => None,
        }
    }

    pub(super) fn item(&self, id: i64) -> Option<&DbClipboardItem> {
        match &self.page {
            Page::Ready(document) if document.item.id == id => Some(&document.item),
            _ => None,
        }
    }

    pub(super) fn locked(&self) -> bool {
        self.cursor.locked
    }

    fn reset(&mut self) {
        self.slot = Slot::Closed;
        self.cursor.locked = false;
        self.cursor.follow(None);
        self.page = Page::Empty;
    }

    pub(super) fn released(&mut self, id: WindowId) -> bool {
        if self.window().is_some_and(|w| w.window_id() == id) {
            self.reset();
            return true;
        }
        false
    }

    pub(super) fn close(&mut self, cx: &mut App) {
        let handle = self.window();
        self.reset();
        if let Some(handle) = handle {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    pub(super) fn invalidate(&mut self) {
        if self.cursor.id.is_some() && !matches!(self.page, Page::Missing) {
            self.cursor.refresh = true;
        }
    }

    pub(super) fn deleted(&mut self, id: i64) {
        if self.cursor.id == Some(id) {
            self.cursor.advance();
            self.cursor.refresh = false;
            self.page = Page::Missing;
        }
    }

    pub(super) fn follow_bounds(&self, main: &Window, cx: &mut App) {
        if !self.locked()
            && let Some(handle) = self.window()
        {
            let _ = handle.update(cx, |_, detail, cx| placement::follow(main, detail, cx));
        }
    }
}

impl ClipboardView {
    pub(super) fn can_open_detail(&self) -> bool {
        !self.todos_open
            && !self.batch_mode
            && !self.batch_pending
            && !self.history.loading
            && self.history.selected.is_some()
    }

    pub(super) fn toggle_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.detail.is_open() {
            self.detail.close(cx);
            cx.notify();
        } else if self.can_open_detail()
            && let Some(id) = self.history.selected
        {
            self.show_detail(id, window, cx);
        }
    }

    pub(super) fn show_detail(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.todos_open || self.batch_mode || self.history.loading || self.card_drag_active(cx) {
            return;
        }
        self.close_hover_preview("manual_detail", cx);
        self.history.selected = Some(id);
        self.detail.cursor.locked = false;
        window.focus(&self.list_focus, cx);
        cx.notify();
        if let Some(handle) = self.detail.window() {
            let _ = handle.update(cx, |_, detail, cx| {
                native_window::set_above(detail, false);
                if native_window::is_window_minimized(detail) {
                    native_window::set_window_visible(detail, true);
                }
                placement::follow(window, detail, cx);
                native_window::raise_front(detail);
            });
            return;
        }
        if self.detail.is_open() {
            return;
        }
        let token = self.detail.cursor.advance();
        self.detail.slot = Slot::Opening(token);
        let (display_id, bounds) = placement::initial(window, cx);
        let title = surface::title(self.language);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..TitleBar::title_bar_options()
            }),
            window_min_size: Some(size(px(340.), px(300.))),
            focus: false,
            show: true,
            app_id: Some("com.aslant.ElegantClipboard.detail".into()),
            ..TitleBar::window_options()
        };
        let current = move |view: &ClipboardView| {
            !view.exiting.get() && matches!(view.detail.slot, Slot::Opening(t) if t == token)
        };
        let owner = cx.weak_entity();
        let opening = cx.open_window(options, move |window, cx| {
            let Some(owner) = owner.upgrade().filter(|owner| current(owner.read(cx))) else {
                window.remove_window();
                let empty = cx.new(|_| gpui_kit::Empty);
                return cx.new(|cx| gpui_kit::base::Root::new(empty, window, cx));
            };
            apply_theme(owner.read(cx).theme, window, cx);
            acrylic::init_window_effect(window_effect::active(cx), window, cx);
            window.set_window_title(title);
            owner.update(cx, |view, cx| {
                view.detail.slot = Slot::Visible(window.window_handle());
                cx.notify();
            });
            let view = cx.new(|cx| surface::DetailWindow::new(&owner, window, cx));
            cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
        });
        let main = self.main_window;
        cx.spawn(async move |owner, cx| match opening.await {
            Ok(handle) => {
                let _ = handle.update(cx, |_, window, cx| {
                    if owner.upgrade().is_none_or(|owner| {
                        owner.read(cx).detail.window() != Some(window.window_handle())
                    }) {
                        window.remove_window();
                        return;
                    }
                    let _ = main.update(cx, |_, main, cx| placement::follow(main, window, cx));
                    native_window::raise_front(window);
                });
            }
            Err(error) => {
                let _ = owner.update(cx, |view, cx| {
                    if current(view) {
                        view.detail.reset();
                        let reason = tr(view.language, "无法打开详情", "Cannot open details");
                        view.set_feedback_message(format!("{reason}: {error}"));
                        view.is_error = true;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Observe the resolved selection, not individual navigation commands. A
    /// page arriving after Home/End or a filter change may supply the ID later.
    pub(super) fn sync_detail(&mut self, cx: &mut Context<Self>) {
        if !self.detail.is_open() {
            return;
        }
        if !self.detail.locked() && (self.todos_open || self.onboarding_visible()) {
            self.detail.close(cx);
            return;
        }
        if self.detail.window().is_none() {
            return;
        }
        let previous = self.detail.cursor.id;
        let request = self.detail.cursor.follow(self.history.selected);
        if self.detail.cursor.id.is_none() {
            if !matches!(self.detail.page, Page::Missing) {
                self.detail.page = Page::Empty;
            }
        } else if let Some((id, generation)) = request {
            if previous != Some(id) || !matches!(self.detail.page, Page::Ready(_)) {
                self.detail.page = Page::Loading;
            }
            if let Err(error) = self.service.send(Command::Detail { id, generation }) {
                self.detail.page = Page::Error(error.to_string().into());
            }
        }
    }

    pub(super) fn apply_detail(
        &mut self,
        id: i64,
        generation: u64,
        result: Result<Option<Box<HistoryDetail>>, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(handle) = self.detail.window() else {
            return false;
        };
        if !self.detail.cursor.accepts(id, generation) {
            return false;
        }
        self.detail.page = match result {
            Ok(Some(detail)) => {
                let HistoryDetail { mut item, content } = *detail;
                let information = HoverInformation::new(
                    &item,
                    None,
                    HoverPreviewDetails {
                        name: false,
                        path: false,
                        hint: false,
                        source_url: self.hover_preference.value.details.source_url,
                        ..Default::default()
                    },
                );
                let plain = item.text_content.take();
                // A favorite or note update must not reset scroll, text selection or zoom.
                let body = match &self.detail.page {
                    Page::Ready(old)
                        if old.item.id == id
                            && old.item.content_hash == item.content_hash
                            && old.item.content_type == item.content_type
                            && item.content_type != "files" =>
                    {
                        old.body.clone()
                    }
                    _ => {
                        let Ok(body) = handle.update(cx, |_, window, cx| {
                            body::Body::new(content, plain, window, cx)
                        }) else {
                            self.detail.reset();
                            return true;
                        };
                        Rc::new(body)
                    }
                };
                Page::Ready(Rc::new(Document {
                    item,
                    information,
                    body,
                }))
            }
            Ok(None) => Page::Missing,
            Err(error) => Page::Error(localize_service_message(self.language, error).into()),
        };
        true
    }
}

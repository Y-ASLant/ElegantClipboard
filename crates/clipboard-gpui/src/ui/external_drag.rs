use super::*;
use clipboard_platform::external_drag::{
    self as native, ExternalDragOptions, ExternalDragOutcome, PreparedExternalDrag,
};

mod preview;
use super::todo_drag::TodoDrag;
pub(super) use preview::DragPreview;

fn drag_screen_scale(window: &Window) -> f32 {
    if cfg!(target_os = "macos") {
        // AppKit reports screen positions in logical points.
        1.
    } else {
        window.scale_factor()
    }
}

fn drag_client_point(
    source: isize,
    pointer: native::DragPointerState,
    window: &Window,
) -> anyhow::Result<Point<Pixels>> {
    let (x, y) = native::drag_pointer_in_client(source, pointer, drag_screen_scale(window))?;
    Ok(point(px(x), px(y)))
}

#[derive(Clone)]
pub(super) enum CardDrag {
    History(Rc<HistoryDrag>),
    Todo(Rc<TodoDrag>),
}

impl CardDrag {
    fn id(&self) -> i64 {
        match self {
            Self::History(drag) => drag.id,
            Self::Todo(drag) => drag.id,
        }
    }

    fn size(&self) -> gpui_kit::Size<Pixels> {
        match self {
            Self::History(drag) => drag.size(),
            Self::Todo(drag) => drag.size.get(),
        }
    }

    fn history(&self) -> Option<&HistoryDrag> {
        match self {
            Self::History(drag) => Some(drag),
            Self::Todo(_) => None,
        }
    }

    fn valid(&self, view: &ClipboardView, cx: &App) -> bool {
        match self {
            Self::History(drag) => view.valid_drag(drag),
            Self::Todo(drag) => view.valid_todo_drag(drag, cx),
        }
    }

    fn drop_card(
        &self,
        view: &mut ClipboardView,
        pointer: Point<Pixels>,
        cx: &mut Context<ClipboardView>,
    ) {
        match self {
            Self::History(drag) => {
                if !view.drop_history_favorite_at(drag, pointer, cx) {
                    view.drop_history_card(drag, cx);
                }
            }
            Self::Todo(drag) => view.drop_todo(drag, cx),
        }
    }
}

enum DragPreparation {
    Internal,
    Requested,
    Prepared(Result<PreparedExternalDrag, String>),
}

pub(super) struct CardDragSession {
    token: u64,
    drag: CardDrag,
    native_active: bool,
    preparation: DragPreparation,
    release: Option<Point<Pixels>>,
    wake: async_channel::Sender<()>,
}

impl CardDragSession {
    pub(super) fn release_in_panel(&mut self, position: Point<Pixels>) {
        if !self.native_active && self.drag.history().is_some() && self.release.is_none() {
            // A frame may already be queued. Keep the release point on the session,
            // not in the wakeup: the cursor can leave the toolbar before that frame.
            self.release = Some(position);
            let _ = self.wake.try_send(());
        }
    }

    fn client_pointer(
        &self,
        source: isize,
        pointer: native::DragPointerState,
        window: &Window,
    ) -> anyhow::Result<Option<Point<Pixels>>> {
        if self.release.is_some() {
            return Ok(self.release);
        }
        if native::pointer_outside_source(source, pointer)? {
            return Ok(None);
        }
        drag_client_point(source, pointer, window).map(Some)
    }
}

impl ClipboardView {
    #[cfg(target_os = "linux")]
    pub(super) fn wayland_drag_payload(
        &mut self,
        drag: &HistoryDrag,
        cx: &mut Context<Self>,
    ) -> Option<ExternalDragPayload> {
        // GPUI invokes this once, synchronously, on leaving a Wayland window.
        if !self.valid_drag(drag) {
            return None;
        }
        let files = self.drag_ids(drag).and_then(|ids| {
            self.service
                .wayland_drag_files(&ids, drag.files_only.get())
                .map_err(|error| format!("{error:#}"))
        });
        match files {
            Ok(files) => {
                let files = drag.wayland_files.get_or_init(|| Rc::new(files));
                Some(ExternalDragPayload::Files(FileDragPaths::new(
                    files.entries(),
                )))
            }
            Err(error) => {
                self.set_feedback_message(error);
                self.is_error = true;
                cx.notify();
                None
            }
        }
    }
    pub(super) fn card_drag_active(&self, cx: &App) -> bool {
        self.external_drag.is_some() || cx.has_active_drag()
    }

    pub(super) fn drag_source_id(&self) -> Option<i64> {
        match &self.external_drag {
            Some(session) => session.drag.history().map(|drag| drag.id),
            None => self.history.selected,
        }
    }

    pub(super) fn active_history_drag(&self) -> Option<&HistoryDrag> {
        self.external_drag.as_ref()?.drag.history()
    }

    pub(super) fn todo_drag_source_id(&self) -> Option<i64> {
        match &self.external_drag.as_ref()?.drag {
            CardDrag::Todo(drag) => Some(drag.id),
            CardDrag::History(_) => None,
        }
    }

    pub(super) fn drag_image_path(&self) -> Option<PathBuf> {
        self.external_drag
            .as_ref()?
            .drag
            .history()?
            .card
            .thumbnail_path
            .clone()
    }

    pub(super) fn native_drag_active(&self) -> bool {
        self.external_drag
            .as_ref()
            .is_some_and(|session| session.native_active)
    }

    fn drag_ids(&self, drag: &HistoryDrag) -> Result<Vec<i64>, String> {
        if drag.batch_count == 0 {
            return Ok(vec![drag.id]);
        }
        let ids = self.selected_in_list_order();
        if ids.len() != drag.batch_count || !ids.contains(&drag.id) {
            return Err(tr(
                self.language,
                "所选记录已变化，请重新拖动",
                "Selection changed; drag again.",
            )
            .into());
        }
        Ok(ids)
    }

    fn external_payload(
        &mut self,
        drag: &HistoryDrag,
    ) -> Result<Option<PreparedExternalDrag>, String> {
        let Some(session) = &self.external_drag else {
            return Ok(None);
        };
        match &session.preparation {
            DragPreparation::Internal => {
                let token = session.token;
                let ids = self.drag_ids(drag)?;
                self.service
                    .send(Command::PrepareExternalDrag {
                        ids,
                        files_only: drag.files_only.get(),
                        token,
                    })
                    .map_err(|error| error.to_string())?;
                if let Some(session) = &mut self.external_drag {
                    session.preparation = DragPreparation::Requested;
                }
                Ok(None)
            }
            DragPreparation::Requested => Ok(None),
            DragPreparation::Prepared(result) => result.clone().map(Some),
        }
    }

    pub(super) fn begin_card_drag(
        &mut self,
        drag: CardDrag,
        cursor_offset: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.finish_external_drag(cx);
        let Some(source) = native_window::window_id(window) else {
            return false;
        };
        #[cfg(windows)]
        let input = native::DragInput::start(source, self.key_interceptor.as_ref());
        let dimensions = drag.size();
        if dimensions.width <= px(0.) || dimensions.height <= px(0.) {
            return false;
        }
        let scale = drag_screen_scale(window);
        let offset = (
            (f32::from(cursor_offset.x) * scale).round() as i32,
            (f32::from(cursor_offset.y) * scale).round() as i32,
        );
        let display_id = window.display(cx).map(|display| display.id());
        let auto_hide = self.drag_auto_hide.value
            && self._tray.is_some()
            && self.note_original.is_none()
            && self.confirmation.is_none()
            && !self.paste_state.pending()
            && !self.paste_state.merging()
            && !self.batch_pending
            && !self.group_delete_pending;
        self.drag_token = self.drag_token.wrapping_add(1);
        let token = self.drag_token;
        let (sender, receiver) = async_channel::bounded(1);
        self.external_drag = Some(CardDragSession {
            token,
            drag: drag.clone(),
            native_active: false,
            preparation: DragPreparation::Internal,
            release: None,
            wake: sender.clone(),
        });
        self.drag_release_pending = false;
        let main = window.window_handle();
        cx.spawn(async move |view, cx| {
            // Start after GPUI's on_drag callback installs its temporary drag.
            // Our session owns input from here, including OLE re-entry and release.
            let owned = update_clipboard_window(&view, main, cx, |this, window, cx| {
                if this.external_drag.as_ref().is_none_or(|session| session.token != token) { return false; }
                cx.stop_active_drag(window);
                true
            }).unwrap_or(false);
            if !owned { return; }
            let preview_hwnd = match preview::open(&view, &drag, display_id, token, cx).await {
                Ok(Some(hwnd)) => hwnd,
                Ok(None) => return,
                Err(error) => {
                    let _ = update_clipboard_window(&view, main, cx, |this, window, cx| {
                        if this.external_drag.as_ref().is_some_and(|session| session.token == token) {
                            window.release_pointer();
                            this.fail_card_drag(format!("{error:#}"), cx);
                        }
                    });
                    return;
                }
            };
            let configured = (|| -> anyhow::Result<()> {
                native::configure_drag_preview(preview_hwnd, true)?;
                let pointer = native::poll_drag_pointer()?;
                // Move first: a reused popup may still belong to another DPI monitor.
                native::move_drag_preview(preview_hwnd, pointer.x - offset.0, pointer.y - offset.1)?;
                let preview_scale = native::drag_preview_scale(preview_hwnd)?;
                native::resize_drag_preview(preview_hwnd,
                    (f32::from(dimensions.width) * preview_scale).ceil() as i32,
                    (f32::from(dimensions.height) * preview_scale).ceil() as i32)
            })();
            if let Err(error) = configured {
                let _ = view.update(cx, |this, cx| this.fail_card_drag(format!("{error:#}"), cx));
                return;
            }
            let mut last_position = None;
            let frame_pending = Rc::new(Cell::new(false));
            let wait_for_input = async |cx: &mut AsyncApp| {
                if !frame_pending.replace(true) {
                    let signal = sender.clone();
                    let pending = frame_pending.clone();
                    if main.update(cx, |_, window, _| {
                        window.on_next_frame(move |_, _| {
                            pending.set(false);
                            let _ = signal.try_send(());
                        });
                    }).is_err() { return false; }
                }
                let mut frame = std::pin::pin!(receiver.recv());
                let mut watchdog = std::pin::pin!(cx.background_executor().timer(Duration::from_millis(100)));
                std::future::poll_fn(|context| {
                    use std::{future::Future, task::Poll};
                    if frame.as_mut().poll(context).is_ready() || watchdog.as_mut().poll(context).is_ready() {
                        Poll::Ready(())
                    } else { Poll::Pending }
                }).await;
                true
            };
            loop {
                let pointer = match native::poll_drag_pointer() {
                    Ok(pointer) => pointer,
                    Err(error) => {
                        let _ = view.update(cx, |this, cx| this.fail_card_drag(format!("{error:#}"), cx));
                        break;
                    }
                };
                // On a quick drag (especially with a reused preview), the physical
                // button can be up before GPUI dispatches the queued MouseUp. Give
                // that event one frame to arrive, retaining the first sample as fallback.
                if !pointer.left_button_down && drag.history().is_some()
                    && view.read_with(cx, |this, _| this.external_drag.as_ref()
                        .is_some_and(|session| session.token == token && session.release.is_none()))
                        .unwrap_or(false)
                    && !wait_for_input(cx).await
                {
                    break;
                }
                let state = update_clipboard_window(&view, main, cx, |this, window, cx| {
                    let session = this.external_drag.as_ref().filter(|session| session.token == token)?;
                    let held = session.release.is_none() && pointer.left_button_down;
                    #[cfg(windows)]
                    if input.interrupted(held) {
                        this.cancel_card_drag(window, cx);
                        return None;
                    }
                    // A focused panel handles Escape through DismissOrHide. Polling
                    // too could cancel first and then let the same key hide the panel.
                    if !window.is_window_active() && native::drag_escape_pressed() {
                        this.cancel_card_drag(window, cx);
                        return None;
                    }
                    if !drag.valid(this, cx) {
                        this.fail_card_drag(tr(this.language,
                            "列表已变化，拖动已取消", "The list changed; drag cancelled.").into(), cx);
                        return None;
                    }
                    let client_pointer = match session.client_pointer(source, pointer, window) {
                        Ok(position) => position,
                        Err(error) => {
                            this.fail_card_drag(format!("{error:#}"), cx);
                            return None;
                        }
                    };
                    if let Some(position) = client_pointer {
                        this.update_card_drag_target(&drag, position, cx);
                    } else {
                        this.card_drag_direction = 0;
                        this.set_favorite_drop_hovered(false, cx);
                        if this.display.value.layout_mode == clipboard_core::preferences::HistoryLayoutMode::Masonry
                            && this.drop_target.take().is_some()
                        {
                            this.clear_masonry_drag_preview();
                            this.list_surface.update(cx, |_, cx| cx.notify());
                        }
                    }
                    if !held {
                        // Polling remains the fallback when the panel never received MouseUp.
                        if let Some(pointer) = client_pointer {
                            drag.drop_card(this, pointer, cx);
                            this.finish_external_drag(cx);
                        } else if matches!(drag, CardDrag::Todo(_)) {
                            this.place_todo_desk_note(
                                drag.id(),
                                pointer.x - offset.0,
                                pointer.y - offset.1,
                                cx,
                            );
                            this.finish_external_drag(cx);
                        } else {
                            this.fail_card_drag(tr(this.language,
                                "拖放尚未就绪，请按住卡片移出窗口后再松开",
                                "Drag was not ready. Hold the card outside the window before releasing.").into(), cx);
                        }
                        return None;
                    }
                    let payload = if client_pointer.is_none() && let Some(history) = drag.history() {
                        match this.external_payload(history) {
                            Ok(payload) => payload,
                            Err(error) => { this.fail_card_drag(error, cx); return None; }
                        }
                    } else { None };
                    this.external_drag.as_mut()?.native_active = payload.is_some();
                    Some(payload)
                });
                let Ok(Some(payload)) = state else { break; };
                let position = (pointer.x - offset.0, pointer.y - offset.1);
                // Native movement may re-enter GPUI. Never hold App/Window borrows here.
                if last_position != Some(position) {
                    let movement = native::move_drag_preview(preview_hwnd, position.0, position.1)
                        .and_then(|_| if last_position.is_none() { native::show_drag_preview(preview_hwnd) } else { Ok(()) });
                    if let Err(error) = movement {
                        let _ = view.update(cx, |this, cx| this.fail_card_drag(format!("{error:#}"), cx));
                        break;
                    }
                    last_position = Some(position);
                }
                if let Some(payload) = payload {
                    let options = ExternalDragOptions {
                        source_window: source,
                        preview_window: Some(preview_hwnd),
                        preview_offset: offset,
                        auto_hide,
                    };
                    #[cfg(target_os = "linux")]
                    let result = cx.background_executor().spawn(async move {
                        native::run_external_drag(payload, options)
                    }).await;
                    #[cfg(target_os = "macos")]
                    let result = native::run_external_drag(payload, options);
                    #[cfg(windows)]
                    let result = native::run_external_drag(payload, options, &input);
                    let keep = update_clipboard_window(&view, main, cx, |this, window, cx| {
                        let Some(session) = this.external_drag.as_mut().filter(|session| session.token == token) else { return false; };
                        session.native_active = false;
                        // OLE may have delivered framework file-drop events. They never own our session.
                        cx.stop_active_drag(window);
                        match result {
                            Ok(ExternalDragOutcome::ReturnedToSource) => true,
                            Ok(ExternalDragOutcome::ReleasedInSource) => {
                                match native::poll_drag_pointer()
                                    .and_then(|pointer| drag_client_point(source, pointer, window))
                                {
                                    Ok(pointer) => {
                                        this.update_card_drag_target(&drag, pointer, cx);
                                        drag.drop_card(this, pointer, cx);
                                        this.finish_external_drag(cx);
                                    }
                                    Err(error) => this.fail_card_drag(format!("{error:#}"), cx),
                                }
                                false
                            }
                            Ok(ExternalDragOutcome::Cancelled) => {
                                window.release_pointer();
                                this.finish_external_drag(cx);
                                false
                            }
                            Ok(ExternalDragOutcome::Dropped) => {
                                if let DragPreparation::Prepared(Ok(data)) = &session.preparation {
                                    this.service.retain_dropped_files(data);
                                }
                                this.finish_external_drag(cx);
                                if auto_hide {
                                    this.hide_window(window, cx);
                                }
                                false
                            }
                            Err(error) => { this.fail_card_drag(format!("{error:#}"), cx); false }
                        }
                    }).unwrap_or(false);
                    if !keep { break; }
                    last_position = None;
                }
                if !wait_for_input(cx).await { break; }
            }
            let cleanup = view.update(cx, |this, cx| {
                if this.external_drag.as_ref().is_some_and(|session| session.token != token) { return None; }
                if this.external_drag.is_some() { this.finish_external_drag(cx); }
                Some(this.drag_token == token && this.drag_release_pending)
            });
            if let Ok(Some(_release_capture)) = cleanup {
                #[cfg(windows)]
                if _release_capture { input.release_capture(); }
                let _ = native::hide_drag_preview(preview_hwnd);
            }
        }).detach();
        true
    }

    pub(super) fn update_card_drag_target(
        &mut self,
        drag: &CardDrag,
        pointer: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if drag.history().is_some_and(|drag| drag.batch_count > 0) {
            return;
        }
        let over_favorites = drag
            .history()
            .is_some_and(|drag| self.history_favorite_drop_at(drag, pointer));
        self.set_favorite_drop_hovered(over_favorites, cx);
        let scroll_bounds = if self.todos_open {
            self.todo_scroll.bounds()
        } else {
            self.scroll.bounds()
        };
        let bounds = (scroll_bounds.size.width > px(0.) && scroll_bounds.size.height > px(0.))
            .then_some(scroll_bounds)
            .or_else(|| self.drag_viewport.get());
        let Some(bounds) = bounds else {
            return;
        };
        let inside = bounds.contains(&pointer);
        let direction = if !inside {
            0
        } else if pointer.y < bounds.top() + px(visual::DRAG_EDGE_ZONE) {
            -1
        } else if pointer.y > bounds.bottom() - px(visual::DRAG_EDGE_ZONE) {
            1
        } else {
            0
        };
        let target = if inside && drag.valid(self, cx) {
            match drag {
                CardDrag::History(drag) => self.history_drag_target(
                    drag,
                    bounds.top(),
                    Point::new(pointer.x - bounds.left(), pointer.y),
                ),
                CardDrag::Todo(drag) => self.todo_drag_target(drag, bounds.top(), pointer.y, cx),
            }
        } else {
            self.drag_motion.hovered = None;
            None
        };
        if target.is_none() {
            self.clear_masonry_drag_preview();
        }
        let current = match drag {
            CardDrag::History(_) => &mut self.drop_target,
            CardDrag::Todo(_) => &mut self.todo_drop_target,
        };
        if *current != target || self.card_drag_direction != direction {
            *current = target;
            self.card_drag_direction = direction;
            self.list_surface.update(cx, |_, cx| cx.notify());
        }
    }

    pub(super) fn apply_external_drag_prepared(
        &mut self,
        token: u64,
        result: Result<PreparedExternalDrag, String>,
    ) -> bool {
        let Some(session) = self
            .external_drag
            .as_mut()
            .filter(|session| session.token == token)
        else {
            return false;
        };
        session.preparation = DragPreparation::Prepared(result);
        true
    }

    fn fail_card_drag(&mut self, error: String, cx: &mut Context<Self>) {
        self.set_feedback_message(error);
        self.is_error = true;
        self.finish_external_drag(cx);
    }

    pub(super) fn cancel_card_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_active_drag(window);
        window.release_pointer();
        self.drag_release_pending = true;
        self.finish_external_drag(cx);
    }

    pub(super) fn finish_external_drag(&mut self, cx: &mut Context<Self>) {
        self.history_drag_uses_gpui = false;
        self.favorite_drop.hovered.set(false);
        if self.external_drag.take().is_some() {
            self.drag_release_pending = true;
            if let Some(popup) = self.drag_preview_window {
                let _ = popup.update(cx, |preview, _, cx| {
                    preview.card = None;
                    cx.notify();
                });
            }
        }
        if !self.reorder_pending {
            self.drop_target = None;
            self.clear_masonry_drag_preview();
        }
        self.card_drag_direction = 0;
        if !self.todo_reorder_pending {
            self.todo_drop_target = None;
        }
        self.finish_drag_updates(cx);
        cx.notify();
    }
}
